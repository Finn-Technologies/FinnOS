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
import signal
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
    raise RuntimeError(message() if callable(message) else message)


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

    def still(self, name, ready):
        """Wait for a static form to finish hover and press transitions."""
        last = None
        since = 0

        def steady(data):
            nonlocal last, since
            if last != data:
                last, since = data, time.monotonic()
            return time.monotonic() - since >= 0.2 and ready(data)

        return self.capture(name, steady)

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

    def form_action(self, *steps):
        """Park over the Settings heading, outside controls that change below."""
        self.act(*steps, dict(action="pointer", x=750, y=210))


def click(x, y):
    return dict(action="pointer", x=x, y=y, button="left")


def settings_restore_ready(data):
    """The window geometry can arrive before Maximize loses its highlight."""
    from PIL import Image, ImageStat
    with Image.open(io.BytesIO(data)) as image:
        # The review captures both output scales at 1280 × 832. Check the
        # restore glyph and compare the fill above it with the adjacent
        # Minimize button. Neither button is under the pointer at (960,186).
        if image.size != (1280, 832):
            return False
        strip = image.crop((1184, 0, 1248, 40)).convert("L")
        low, high = strip.crop((9, 13, 25, 27)).getextrema()
        restore = ImageStat.Stat(strip.crop((5, 8, 27, 12))).mean[0]
        minimize = ImageStat.Stat(strip.crop((35, 8, 57, 12))).mean[0]
        return high - low > 120 and abs(restore - minimize) < 3


def check_switch_descriptions(data, *centers):
    """Check below the title and clear of the knob in a normal Settings window."""
    from PIL import Image
    with Image.open(io.BytesIO(data)) as image:
        for y in centers:
            lo, hi = image.crop((533, y + 9, 663, y + 18)).convert("L").getextrema()
            if hi - lo < 55:
                raise RuntimeError(f"Missing switch description at y={y}")


def form_error(data):
    """A busy caption in the same footer is not a failed save."""
    from PIL import Image
    with Image.open(io.BytesIO(data)) as frame:
        crop = frame.crop((502, 636, 902, 663)).convert("RGB")
        pixels = (crop.getpixel((x, y)) for y in range(crop.height) for x in range(crop.width))
        return any(r - max(g, b) > 65 for r, g, b in pixels)


def missing_surface_event(trace, wait_for_frame, start=0):
    # Decoration subsurfaces can commit before the application does.
    role = re.search(r"\.get_xdg_surface\(new id xdg_surface[#@]\d+, (wl_surface[#@]\d+)\)", trace)
    if not role:
        return "submission"
    surface = role[1]
    _, attach, after = trace[start:].partition(surface + ".attach(wl_buffer")
    requests, commit, events = after.partition(surface + ".commit()")
    if not attach or not commit:
        return "submission"
    if not wait_for_frame:
        return None
    frame = re.search(re.escape(surface) + r"\.frame\(new id (wl_callback[#@]\d+)\)", requests)
    return None if frame and frame[1] + ".done(" in events else "callback"


def qt_disconnects(compositor, bin_dir, root, cycles, live_scale=False, pairs=1):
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
        print(f"Testing {2 * pairs} concurrent Qt clients per cycle", flush=True)
        # Alternate disconnects just after commit with disconnects after a
        # frame callback. A final fresh client checks that Qt still dispatches.
        for n in range(cycles + 1):
            final = n == cycles
            names = ["finn-settings-native"] if final else [
                "finn-settings-native", "finn-calculator-native"
            ] * pairs
            with contextlib.ExitStack() as group:
                running = []
                offsets = {}
                for index, name in enumerate(names):
                    # Concurrent copies must not share their protocol trace.
                    trace = root / f"{name}-{index // 2 + 1}.log"
                    log = group.enter_context(trace.open("w"))
                    child = group.enter_context(process([bin_dir / name], clients, stderr=log))
                    running.append((child, trace))

                waiting = []

                def pending_count(preferred, callback):
                    alive()
                    waiting.clear()
                    for child, trace in running:
                        events = trace.read_text(errors="replace")
                        if child.poll() is not None or re.search(r"wl_display[#@]1\.error\(", events):
                            raise RuntimeError(f"{trace.stem} failed in Qt cycle {n + 1}\n{events[-1500:]}")
                        start = offsets.get(trace, 0)
                        if preferred is not None:
                            # A repaint from the previous resize may already
                            # be queued. Count only a buffer submitted after
                            # this client's new fractional preference.
                            start = events.find(f".preferred_scale({preferred})", start)
                            if start < 0:
                                waiting.append(trace.stem + " (scale)")
                                continue
                        missing = missing_surface_event(events, callback, start)
                        if missing:
                            waiting.append(f"{trace.stem} ({missing})")
                    return len(waiting)

                def wait_frames(stage, preferred=None):
                    # Software rendering can serialize work across windows.
                    # Count submissions separately from returned callbacks,
                    # and renew the deadline only when more clients finish.
                    # A single pair retains its original 45s deadline.
                    started = time.monotonic()
                    multiple = len(running) > 2
                    need_frame = final or n % 2 == 0
                    phases = (False, True) if multiple and need_frame else (need_frame,)
                    for callback in phases:
                        remaining = len(running) if multiple else 1
                        while remaining:
                            wait_until(lambda: pending_count(preferred, callback) < remaining,
                                       lambda: f"Qt cycle {n + 1} waiting for {stage} from {', '.join(waiting)}")
                            remaining = len(waiting)
                    elapsed = time.monotonic() - started
                    if elapsed >= 30:
                        print(f"Qt cycle {n + 1} took {elapsed:.1f}s for {stage}", flush=True)

                wait_frames("first frame" if final or n % 2 == 0 else "submission")
                if live_scale and n == 0:
                    for percent in (125, 150, 175, 200, 225, 250, 275, 300, 75, 100):
                        for _, trace in running:
                            offsets[trace] = len(trace.read_text(errors="replace"))
                        temp = prefs.with_suffix(".tmp")
                        temp.write_text(f"dark={int(dark)}\nscale={percent / 100:.2f}\n")
                        temp.replace(prefs)
                        # wp_fractional_scale_v1 uses units of 1/120.
                        wait_frames(f"callbacks at {percent}%", percent * 120 // 100)
                        print(f"Settings and Calculator frame callbacks at {percent}%", flush=True)
                if not final and n % 2 == 0:
                    # A single frame may never exercise the next shared-memory
                    # buffer. Force another redraw while Qt owns the first one.
                    for _, trace in running:
                        offsets[trace] = len(trace.read_text(errors="replace"))
                    dark = not dark
                    prefs.write_text(f"dark={int(dark)}\n")
                    wait_frames("theme repaint")
                for child, _ in (running if n % 2 else reversed(running)):
                    child.terminate()
            alive()
        print(f"Qt survived {cycles * pairs} paired client disconnects and delivered a fresh frame")


def radio_fixtures(root, env, power=False, many=False):
    """Use named, disposable samples. No radio service or network access."""
    cases = {
        # A failed NetworkManager query can now read local addresses.
        # Keep the offline broker review on its own private helper too.
        "ip -brief address show": "enp2s0 UP 192.0.2.8/24",
        "nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status": "wlan0:wifi:connected:Example",
        "nmcli -t -f WIFI-HW,WIFI general": "enabled:enabled",
        "nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list --rescan no":
            "*:Example:73:WPA3\n:Test\\:Guest:47:WPA2\n:Lab:33:\n:Studio:60:WPA2",
        "bluetoothctl show": "Controller 02:00:00:00:00:00\n Alias: Test adapter\n Powered: yes",
        "bluetoothctl devices Paired":
            "Device 02:00:00:00:00:01 Test keyboard\nDevice 02:00:00:00:00:02 Test mouse",
        "bluetoothctl devices Connected": "Device 02:00:00:00:00:01 Test keyboard",
        "bluetoothctl devices":
            "Device 02:00:00:00:00:01 Test keyboard\nDevice 02:00:00:00:00:02 Test mouse",
    }
    if power or many:
        cases["nmcli -t networking connectivity"] = "unknown"
    if many:
        cases["nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status"] = "\n".join(
            f"wlan{i}:wifi:disconnected:" for i in range(7))
        cases["ip -brief address show"] = "\n".join(
            f"fixture{i} UP 192.0.2.{i}/24" for i in range(1, 10))
        cases["nmcli -t -f NAME,UUID,TYPE,AUTOCONNECT,ACTIVE connection show"] = "\n".join(
            f"Example {i}:00000000-0000-4000-8000-00000000000{i}:802-11-wireless:yes:no"
            for i in range(1, 10))
    directory = root / "fixtures"
    directory.mkdir()
    mutations = """
state = me.with_suffix(".power")
mode = me.with_name("mode").read_text().strip()
on = not state.exists() or state.read_text() == "on"
if command in ("nmcli radio wifi off", "nmcli radio wifi on", "bluetoothctl power off", "bluetoothctl power on"):
    if mode == "deny":
        sys.exit(1)
    if mode != "ignored":
        state.write_text(sys.argv[-1])
    sys.exit(0)
if command == "ip -brief address show" and mode == "lost":
    cases[command] = "lo UNKNOWN 127.0.0.1/8 ::1/128"
elif command == "ip -brief address show" and mode == "link-local":
    cases[command] = "enp2s0 UP fe80::1234/64"
elif command.endswith(" dev status") and mode in ("no-service", "link-local"):
    sys.exit(1)
elif command.endswith(" dev status") and mode == "unmanaged":
    cases[command] = "enp2s0:ethernet:unmanaged:"
elif command.endswith(" dev status") and mode in ("wired", "unplugged"):
    cases[command] = "enp2s0:ethernet:" + ("connected:Library" if mode == "wired" else "disconnected:")
elif command.endswith(" dev status"):
    device = "wlan7" if mode == "replaced" else "wlan0"
    cases[command] = device + (":wifi:connected:Example" if on else ":wifi:unavailable:")
elif command.endswith(" WIFI-HW,WIFI general"):
    if mode == "legacy":
        sys.exit(1)
    cases[command] = ("disabled" if mode == "blocked" else "enabled") + (":enabled" if on else ":disabled")
elif command.endswith(" WIFI general"):
    cases[command] = "enabled" if on else "disabled"
elif command == "bluetoothctl show":
    address = {"replaced": "02:00:00:00:00:07", "legacy": "unknown"}.get(mode, "02:00:00:00:00:00")
    powered = "unknown" if mode == "blocked" else "yes" if on else "no"
    cases[command] = f"Controller {address}\\n Alias: Test adapter\\n Powered: {powered}"
"""
    # A passive sample can see the fixture go offline between the device
    # inventory and the hardware check. Like wifi::with_power, distinguish
    # a failed hardware query from a successful one before allowing the
    # software-only fallback. Service may return before that read starts.
    hardware = "nmcli -t -f WIFI-HW,WIFI general"
    fallback = "nmcli -t -f WIFI general"
    replies = dict(cases)
    if not power:
        replies[fallback] = "enabled"
    for name in sorted({command.split()[0] for command in cases}):
        script = directory / name
        script.write_text(
            f"#!{sys.executable}\n"
            "import pathlib, sys\n"
            "me = pathlib.Path(__file__)\n"
            "command = ' '.join([me.name, *sys.argv[1:]])\n"
            "offline = me.with_name('offline').exists()\n"
            f"failed = offline and not {power!r} and command == {hardware!r}\n"
            "with me.with_name('calls').open('a') as log:\n"
            "    print('offline ' + command if failed else command, file=log)\n"
            "if offline:\n"
            "    sys.exit(1)\n"
            f"cases = {replies!r}\n"
            + (mutations if power else "")
            + "print(cases[command])\n"
        )
        script.chmod(0o700)

    def verify():
        commands = (directory / "calls").read_text().splitlines()
        if power:
            # Ignore only known passive queries, including the legacy
            # hardware fallback. Every other command must be accounted for.
            return [c for c in commands if c not in cases and c != fallback]
        failed = 0
        observed = set()
        for command in commands:
            if command == "offline " + hardware:
                failed += 1
            elif command == fallback and failed:
                failed -= 1
            else:
                observed.add(command)
        if observed != set(cases):
            raise RuntimeError(f"Unexpected radio queries: {commands}")

    path = str(directory) if power else str(directory) + os.pathsep + env["PATH"]
    return dict(env, PATH=path), verify


def wifi_page_trace(log, expected, snapshot):
    """Allow only the visible Wi-Fi page's ordered passive reads."""
    commands = log.read_text().splitlines()
    if commands == expected:
        return True
    entering = expected[-1:] == ["saved"]
    end = len(expected) - int(entering)
    start = end - len(snapshot)
    if start < 0 or expected[start:end] != snapshot or commands[:start] != expected[:start]:
        return False
    reads = commands[start:]
    if entering:
        # A final cache query can finish while the saved list opens.
        if reads.count("saved") != 1 or reads.index("saved") < len(snapshot):
            return False
        reads.remove("saved")
    if len(reads) < len(snapshot) or any(q != snapshot[i % len(snapshot)]
                                         for i, q in enumerate(reads)):
        return False
    if entering:
        if len(reads) % len(snapshot):
            return False
        # Retain this exact prefix for all the subsequent profile checks.
        expected[:] = commands
    return True


def wifi_devices(client, desktop, env, root):
    """Keep every discovery and link request inside two private command fixtures."""
    from PIL import Image, ImageStat

    home = root / "devices"
    home.mkdir()
    mode, log = home / "mode", home / "calls"
    mode.write_text("normal")
    log.touch()
    helper = f"#!{sys.executable}\n" + r'''
from pathlib import Path
import sys
home = Path(__file__).parent
command = " ".join(sys.argv[1:])
mode = (home / "mode").read_text()
active = home / "linked"
connected = active.exists()
uuid = "e1285c26-4f23-4514-8a01-113d374bef77"
device = "guest0"
root = "/org/freedesktop/NetworkManager"
daemon = "org.freedesktop.NetworkManager"
owner = ":1.49" if mode == "restart" else ":1.42"
path = root + "/Settings/5"
adapter = root + ("/Devices/22" if mode == "removed" else "/Devices/2")
current = root + "/ActiveConnection/21"
name = "Review"
yes = "yes" if connected else "no"
state = "connected" if connected else "disconnected"
if mode == "busy":
    state = "connecting"
def record(action):
    with (home / "calls").open("a") as log:
        print(action, file=log)
def unexpected():
    record("unexpected " + command)
    sys.exit(2)

if Path(__file__).name == "busctl":
    first = "--system --no-pager --allow-interactive-authorization=no --timeout=5s "
    if not command.startswith(first):
        unexpected()
    args = command[len(first):]
    prefix = f"call {owner} {root} {daemon} "
    if args == f"call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s {daemon}":
        record("owner")
        print(f's "{owner}"')
    elif args == f"get-property {owner} {adapter} {daemon}.Device AvailableConnections":
        record("available")
        print(f'ao 1 "{path}0"' if mode == "absent" else f'ao 1 "{path}"')
    elif args == prefix + f"ActivateConnection ooo {path} {adapter} /" and not connected:
        record("activate")
        if mode == "denied":
            sys.exit(1)
        if mode == "normal":
            active.touch()
        elif mode != "unchanged":
            unexpected()
        print(f'o "{current}"')
    elif args == prefix + f"DeactivateConnection o {current}" and connected and mode in ("normal", "denied"):
        record("deactivate")
        if mode == "denied":
            sys.exit(1)
        active.unlink()
    else:
        unexpected()
elif command == "-t -f DEVICE,TYPE,STATE,CONNECTION dev status":
    record("adapters")
    print(f"{device}:wifi:{state}:" + (name if connected else ""))
elif command == "-t -f WIFI-HW,WIFI general":
    record("radio")
    print("disabled:enabled" if mode == "blocked" else "enabled:enabled")
elif command == "-t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list --rescan no":
    record("cache")
    print(("*" if connected else "") + ":Campus:66:WPA3")
elif command == "-t -f NAME,UUID,TYPE,AUTOCONNECT,ACTIVE connection show":
    record("saved")
    print(f"{name}:{uuid}:802-11-wireless:no:{yes}")
elif command == "-t -e no -m multiline -f connection.id,connection.uuid,connection.type,connection.autoconnect,connection.autoconnect-priority,connection.metered,802-11-wireless.ssid,802-11-wireless.hidden,802-11-wireless.cloned-mac-address,802-11-wireless.mode,802-11-wireless-security.key-mgmt,GENERAL.STATE,GENERAL.DEVICES,GENERAL.UUID connection show uuid " + uuid:
    record("profile")
    print(f"connection.id:{name}\nconnection.uuid:{uuid}\nconnection.type:802-11-wireless")
    print("connection.autoconnect:no\nconnection.autoconnect-priority:0\nconnection.metered:no")
    print("802-11-wireless.ssid:" + ("Other" if mode == "replaced" else "Campus"))
    print("802-11-wireless.hidden:no\n802-11-wireless.mode:infrastructure")
    print("802-11-wireless.cloned-mac-address:stable\n802-11-wireless-security.key-mgmt:sae")
    if connected:
        print(f"GENERAL.STATE:activated\nGENERAL.DEVICES:{device}\nGENERAL.UUID:{uuid}")
elif command == "-t -f NAME,UUID,TYPE,ACTIVE,STATE,DBUS-PATH,ACTIVE-PATH connection show":
    record("identities")
    print(f"{name}:{uuid}:802-11-wireless:{yes}:" + (f"activated:{path}:{current}" if connected else f":{path}:"))
    # Identical profile names are legal, including a UUID which is not available.
    print(f"{name}:9bba7f04-7d82-4c21-b606-45f3483b2680:802-11-wireless:no::{root}/Settings/50:")
elif command == "-t -f DEVICE,TYPE,STATE,CON-UUID,DBUS-PATH dev status":
    record("devices")
    target = f"{device}:wifi:{state}:" + (uuid if connected else "") + ":" + adapter
    other = f"w0:wifi:unmanaged::{root}/Devices/1"
    print(other + "\n" + target if connected else target + "\n" + other)
else:
    unexpected()
'''
    for tool in ("busctl", "nmcli"):
        path = home / tool
        path.write_text(helper)
        path.chmod(0o700)
    prefs = root / ".config/finn/settings"
    keep = prefs.read_bytes()
    private = dict(env, PATH=str(home), DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/missing")
    expected = []

    def key(name):
        return dict(action="key", chord=name)

    def step(name, action, checks, rows, scenario="normal", warning=False, button=None):
        mode.write_text(scenario)
        expected.extend(checks.split())
        if action is not None:
            desktop.form_action(action)
        wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                   f"No NetworkManager response for {name}")

        def ready(data):
            if form_error(data) != warning:
                return False
            with Image.open(io.BytesIO(data)) as frame:
                mono = frame.convert("L")

                def ink(box):
                    return ImageStat.Stat(mono.crop(box)).stddev[0] > 7

                if not ink((874, 478, 1015, 507)):
                    return False
                for n, y in enumerate((234, 294, 354, 414), 1):
                    if ink((509, y, 706, y + 42)) != (n <= rows):
                        return False
                if button is not None:
                    for n, y in enumerate((354, 414), 3):
                        if ink((918, y + 11, 1016, y + 36)) != (button == n):
                            return False
            return True

        desktop.still("wifi-" + name, ready)
        if name in ("initial", "back-wifi", "saved"):
            wait_until(lambda: wifi_page_trace(log, expected, ["adapters", "radio", "cache"]),
                       f"Unexpected Wi-Fi page queries on {name}")
        elif expected != log.read_text().splitlines():
            raise RuntimeError(f"Unexpected connection request in {name}")
        if prefs.read_bytes() != keep:
            raise RuntimeError(f"Unexpected preference write in {name}")

    with process([client, "--page=wifi"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        base = "owner profile identities radio devices owner"
        idle = base + " available"
        start = idle + " owner activate " + base
        stop = base + " owner deactivate " + base
        connect, disconnect = click(962, 377), click(965, 437)
        step("initial", None, "adapters radio cache", 3)
        step("saved", click(780, 584), "saved", 1)
        step("profile", click(979, 256), "profile", 4)
        step("devices", click(971, 256), idle, 4, button=3)
        step("unmanaged", disconnect, "", 4, button=3)
        for scenario in ("blocked", "busy", "absent", "removed", "restart", "replaced"):
            before = "owner profile" if scenario == "replaced" else (
                idle if scenario in ("absent", "restart") else base)
            after = "owner profile" if scenario == "replaced" else (
                idle if scenario in ("absent", "removed", "restart") else base)
            enabled = scenario in ("removed", "restart")
            step(scenario, connect, f"{before} {after}", 1 if scenario == "replaced" else 4,
                 scenario, True, 3 if enabled else 0)
            step(scenario + "-refresh", key("F5"), idle, 4, button=3)
        for scenario in ("denied", "unchanged"):
            step(scenario, connect, f"{start} {idle}", 4, scenario, True, 3)
            step(scenario + "-refresh", key("F5"), idle, 4, button=3)
        step("active", connect, f"{start} {base}", 4, button=4)
        if not (home / "linked").exists():
            raise RuntimeError("Activation did not reach the selected profile")
        # The connected device moved down a row. Follow its object path.
        step("disconnect-denied", key("Space"), f"{stop} {base}", 4, "denied", True, 4)
        step("inactive", key("Enter"), f"{stop} {idle}", 4, button=3)
        if (home / "linked").exists():
            raise RuntimeError("The selected link was not disconnected")
        step("reconnect", key("Space"), f"{start} {base}", 4, button=4)
        step("back-profile", key("Escape"), "profile", 4)
        step("back-saved", key("Escape"), "saved", 1)
        step("back-wifi", key("Escape"), "adapters radio cache", 3)
        if settings.poll() is not None:
            raise RuntimeError("Settings exited during Wi-Fi connection review")
        (desktop.destination / "device-commands.txt").write_bytes(log.read_bytes())


def wifi_scan(client, desktop, env, root):
    """Keep all radio queries, including scan requests, inside one fixture."""
    from PIL import Image

    directory = root / "scan"
    directory.mkdir()
    mode, log = directory / "mode", directory / "calls"
    log.touch()
    mode.write_text("normal")
    status = "-t -f DEVICE,TYPE,STATE,CONNECTION dev status"
    radio = "-t -f WIFI-HW,WIFI general"
    cached = "-t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list --rescan no"
    request = "--wait 8 dev wifi rescan ifname "
    helper = directory / "nmcli"
    helper.write_text(f"#!{sys.executable}\n" +
                      f"status, radio, cached, request = {status!r}, {radio!r}, {cached!r}, {request!r}\n" + r"""
from pathlib import Path
import sys
root = Path(__file__).parent
mode = (root / "mode").read_text()
command = " ".join(sys.argv[1:])
with (root / "calls").open("a") as log:
    print(command, file=log)
if command == status and mode == "many":
    for i in range(7):
        print(f"wlan{i}:wifi:disconnected:")
elif command == status:
    print("wlan0:wifi:connected:Lab")
    name = "wlan9" if mode == "replaced" else "wlan1"
    state = "unmanaged" if mode == "unmanaged" else "disconnected"
    print(f"{name}:wifi:{state}:")
elif command == radio:
    print({"blocked": "disabled:enabled", "off": "enabled:disabled",
           "unknown": "missing:enabled"}.get(mode, "enabled:enabled"))
elif command == cached:
    print(":wlan1:82:WPA2")
    if mode in ("active", "ambiguous"):
        print("*:Café:41:")
    if mode == "ambiguous":
        print("*::72:WPA3")
    if (root / "seen").exists():
        print(":Museum:91:WPA3")
elif command in (request + "wlan0", request + "wlan1", request + "wlan4"):
    if mode == "deny":
        sys.exit(1)
    if mode == "remove":
        (root / "mode").write_text("replaced")
    (root / "seen").touch()
else:
    sys.exit(2)
""")
    helper.chmod(0o700)
    prefs = root / ".config/finn/settings"
    keep = prefs.read_bytes()
    private = dict(env, PATH=str(directory), DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/absent")
    expected_requests = []
    first, second = click(960, 317), click(960, 377)
    read = [status, radio]
    snapshot = read + [cached]
    previous_radio = None
    cached_row = None

    def key(name):
        return dict(action="key", chord=name)

    def step(name, scenario, actions, queries, warning=False, networks=True, paged=False):
        nonlocal previous_radio, cached_row
        start = 0 if name == "initial" else len(log.read_text().splitlines())
        mode.write_text(scenario)
        expected_requests.extend(q for q in queries if q not in snapshot)
        desktop.form_action(*actions)

        def radio_row(frame):
            return frame.crop((512, 236, 1024, 280)).tobytes()

        def network_row(frame):
            return frame.crop((512, 416, 1024, 456)).tobytes()

        def visible(data):
            # A slow screenshot can straddle the next passive read. Require
            # every foreground query in order in this step's own trace.
            received = iter(log.read_text().splitlines()[start:])
            if not all(query in received for query in queries):
                return False
            with Image.open(io.BytesIO(data)) as frame:
                # A completed query may precede presentation. Blocked, Off
                # and Unknown have identical adapter rows and no networks.
                if (name in ("blocked", "off", "unknown", "unmanaged")
                        and radio_row(frame) == previous_radio):
                    return False
                image = frame.convert("L")

                def ink(x, y):
                    low, high = image.crop((x, y, x + 100, y + 22)).getextrema()
                    return high - low > 85

                notice = frame.crop((505, 564, 866, 596)).convert("RGB")
                red = any(r - max(g, b) > 60 for _, (r, g, b) in
                          notice.getcolors(notice.width * notice.height))
                if scenario == "many":
                    # The cached badge can overlap the top of the Scan label.
                    # Check its lower half and the first button's focus ring.
                    button = frame.crop((909, 293, 1025, 339)).convert("RGB")
                    blue = sum(n for n, (r, g, b) in button.getcolors(button.width * button.height)
                               if b - r > 90 and b - g > 55)
                    return (not red and ink(914, 434) and ink(914, 306)
                            and (blue > 300) == (name in ("focus-first", "focus-fifth"))
                            and ink(542, 479) == paged)
                # Restoring management leaves the radio summary unchanged.
                # Only the managed second adapter has a Scan button.
                if name == "restored" or scenario == "unmanaged":
                    if ink(914, 374) != (name == "restored"):
                        return False
                # An ambiguous connection and an idle adapter have the same
                # radio summary. Wait for the cached row to replace Café.
                if name == "no-active" and network_row(frame) != cached_row:
                    return False
                # The short, literal SSID replaces the longer radio description
                # only when one named network and one device are active.
                summary = ink(574, 257) != (scenario == "active")
                return (summary and red == warning and ink(889, 479) and ink(513, 354)
                        and ink(513, 414) == networks)

        presented = desktop.still("scan-" + name, visible)
        with Image.open(io.BytesIO(presented)) as frame:
            previous_radio = radio_row(frame)
            if name == "restored":
                cached_row = network_row(frame)
        requests = [q for q in log.read_text().splitlines() if q not in snapshot]
        if requests != expected_requests or prefs.read_bytes() != keep:
            raise RuntimeError(f"Unexpected Wi-Fi commands or preferences on {name}: {requests}")

    with process([client, "--page=wifi"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        step("initial", "normal", [], snapshot)
        step("cached-name", "normal", [click(960, 437)], [])
        step("second", "normal", [second], read + [request + "wlan1"] + snapshot)
        step("denied", "deny", [key("Space")], read + [request + "wlan1"] + snapshot, True)
        step("refresh", "normal", [key("F5")], snapshot)
        step("replaced", "replaced", [second], read + snapshot, True)
        step("reset", "normal", [key("F5")], snapshot)
        step("removed", "remove", [second], read + [request + "wlan1"] + snapshot, True)
        for state in ["blocked", "off", "unknown", "unmanaged"]:
            enabled = state == "unmanaged"
            step(state, state, [key("F5")], snapshot if enabled else read, networks=enabled)
            step(state + "-blocked", state, [second], [], networks=enabled)
        step("restored", "normal", [key("F5")], snapshot)
        step("first", "normal", [first], read + [request + "wlan0"] + snapshot)
        step("active", "active", [key("F5")], snapshot)
        step("badge", "active", [click(973, 437)], [])
        step("ambiguous", "ambiguous", [key("F5")], snapshot)
        step("no-active", "normal", [key("F5")], snapshot)
        step("many", "many", [key("F5")], snapshot)
        step("focus-first", "many", [first], read + [request + "wlan0"] + snapshot)
        step("page-down", "many", [key("PageDown")], [], paged=True)
        step("no-retarget", "many", [key("Enter")], [], paged=True)
        step("focus-fifth", "many", [first], read + [request + "wlan4"] + snapshot, paged=True)
        step("queued", "many", [key("PageUp"), key("Enter")], [])
        if settings.poll() is not None:
            raise RuntimeError("Settings exited during Wi-Fi review")
        (desktop.destination / "scan-commands.txt").write_bytes(log.read_bytes())


def radio_power(client, desktop, env, root, pause):
    """Power changes run only against private helpers on the test PATH."""
    from PIL import Image

    clients, commands = radio_fixtures(root, env, power=True)
    directory = root / "fixtures"
    away = dict(action="pointer", x=168, y=130)
    mode = directory / "mode"
    log = directory / "calls"
    log.touch()
    expected = []

    def calls():
        return log.read_text().splitlines()

    def visible(data, rows, warning, switched_on):
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("L")
            # A legacy controller can show the same rows and power label
            # as a restored controller before the switch is presented.
            track = image.crop((973, 244, 1015, 270)).convert("RGB")
            blue = sum(n for n, (r, g, b) in track.getcolors(track.width * track.height)
                       if b > r + 70 and b > g + 30)
            notice = image.crop((505, 564, 866, 596)).convert("RGB")
            red = any(r - max(g, b) > 60 for r, g, b in
                      (notice.getpixel((x, y)) for y in range(notice.height)
                       for x in range(notice.width)))

        def ink(rect):
            low, high = frame.crop(rect).getextrema()
            return high - low > 90
        titles = [ink((513, y, 759, y + 24)) for y in (234, 294, 354, 414)]
        return (red == warning and (blue > 300) == switched_on and ink((889, 479, 990, 505))
                and titles == [i < rows for i in range(4)])

    for page, query, prefix, count in (
        ("wifi", "nmcli -t -f WIFI-HW,WIFI general", "nmcli radio wifi ", 4),
        ("bluetooth", "bluetoothctl show", "bluetoothctl power ", 3),
    ):
        mode.write_text("normal")
        with process([client, "--page=" + page], clients) as settings:
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            wait_until(lambda: query in calls(), "Private radio helper was not invoked")
            desktop.act(away)
            pause(0.8)
            desktop.capture(page + "-initial", lambda data: visible(data, count, False, True))

            # Change only the fixture, with no input or refresh request.
            power = directory / (prefix.split()[0] + ".power")
            for value, rows in (("off", count - 2), ("on", count)):
                before = calls().count(query)
                temporary = power.with_suffix(".next")
                temporary.write_text(value)
                temporary.replace(power)
                desktop.still(page + "-external-" + value,
                              lambda data: calls().count(query) > before
                              and visible(data, rows, False, value == "on"))
                if commands() != expected or power.read_text() != value:
                    raise RuntimeError(f"Passive {page} read issued a command: {commands()}")

            def check(name, scenario, action, rows, value=None, warning=False, previous=None):
                mode.write_text(scenario)
                start = len(calls())
                desktop.act(action, away)
                if value is not None:
                    expected.append(prefix + value)

                def readback():
                    sample = calls()[start:]
                    if value is None:
                        return sample.count(query) >= (1 if action.get("chord") == "F5" else 2)
                    # Two passive reads can both precede a slow click. Check
                    # the actual request and the queries on either side.
                    if prefix + value not in sample:
                        return False
                    at = sample.index(prefix + value)
                    return query in sample[:at] and query in sample[at + 1:]

                wait_until(readback, f"No readback for {name}")
                pause(0.35)
                switched_on = rows == count and scenario != "legacy"
                # Two consecutive failures have identical controls. Wait
                # for the replacement warning to reach the screen.
                def caption(data):
                    with Image.open(io.BytesIO(data)) as image:
                        return image.crop((505, 564, 866, 596)).tobytes()

                frame = desktop.capture(page + "-" + name, lambda data:
                                        visible(data, rows, warning, switched_on)
                                        and (previous is None or caption(data) != caption(previous)))
                if commands() != expected:
                    raise RuntimeError(f"Unexpected radio actions during {name}: {commands()}")
                return frame

            toggle = click(988, 257)
            refresh = dict(action="key", chord="F5")
            check("off", "normal", toggle, count - 2, "off")
            check("on", "normal", dict(action="key", chord="Space"), count, "on")
            check("denied", "deny", dict(action="key", chord="Enter"), count, "off", True)
            check("refresh", "normal", refresh, count)
            unchanged = check("unchanged", "ignored", toggle, count, "off", True)
            check("replaced", "replaced", toggle, count, warning=True, previous=unchanged)
            for state, rows in (("blocked", count - 2), ("legacy", count)):
                check("inactive-" + state, state, refresh, rows)
                desktop.act(toggle, away)
                pause(0.8)
                if commands() != expected:
                    raise RuntimeError(f"Inactive {page} switch accepted a click")
            check("restored", "normal", refresh, count)
            desktop.act(click(1020, 186))
            if settings.wait(timeout=30):
                raise RuntimeError(f"{page} exited abnormally")
            wait_until(lambda: not desktop.windows(), f"{page} window leaked")
    (desktop.destination / "radio-commands.txt").write_text(log.read_text())
    print("Verified both radio switches, keyboard, rejection, missing changes, replacement and disabled targets")
    wired_only(client, desktop, env, root)
    bluetooth_devices(client, desktop, env, root, pause)


def wired_only(client, desktop, env, root):
    """A wired-only machine can reach Network without querying the radio."""
    from PIL import Image

    # A passive sample from the preceding client may finish after its
    # window closes. Keep the strict command check on a separate PATH.
    directory = root / "wired"
    directory.mkdir()
    clients, _ = radio_fixtures(directory, env, power=True)
    mode = directory / "fixtures/mode"
    log = directory / "fixtures/calls"
    away = dict(action="pointer", x=168, y=130)
    mode.write_text("wired")
    devices = "nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status"
    addresses = "ip -brief address show"

    def calls():
        return log.read_text().splitlines()

    def stage(name):
        changed = mode.with_suffix(".next")
        changed.write_text(name)
        changed.replace(mode)

    def ink(frame, rect):
        low, high = frame.crop(rect).getextrema()
        return high - low > 90

    def status(data, connected):
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("L")
        return (ink(frame, (513, 234, 759, 258)) and not ink(frame, (939, 245, 1009, 270))
                and ink(frame, (513, 294, 759, 318)) == connected
                and ink(frame, (939, 306, 1009, 329)) == connected
                and not ink(frame, (513, 354, 759, 378)) and ink(frame, (889, 479, 990, 505)))

    def overview(data):
        if addresses not in calls():
            return False
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("L")
        # A slow renderer can leave the old Wi-Fi rows on screen after
        # ip finishes. Require both summary cards and the address row.
        return has_network_overview(frame) and ink(frame, (513, 317, 709, 350))

    with process([client, "--page=wifi"], clients) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.act(away)
        desktop.still("wifi-wired", lambda data: status(data, True))
        if set(calls()) != {devices}:
            raise RuntimeError(f"Unexpected queries before opening Network: {calls()}")
        desktop.act(click(973, 317), away)
        first = desktop.still("wifi-open-network", overview)
        # No refresh or navigation. The visible overview must retire
        # both summary cards and rows together, then recover in place.
        for name, connected in (("lost", False), ("wired", True)):
            before = len(calls())
            stage(name)

            def present(data):
                if addresses not in calls()[before:]:
                    return False
                if connected:
                    return overview(data) and data == first
                return status(data, False) and not overview(data)

            desktop.still("network-" + name, present)
        desktop.act(click(890, 186), away)
        desktop.still("wifi-back-wired", lambda data: status(data, True))
        # No manual refresh. Removing the cable must retire the button.
        # The unmanaged and no-service cases need a new kernel reading.
        def sample(name, connected, previous=None):
            before = len(calls())
            stage(name)

            def ready(data):
                reads = calls()[before:]
                return (devices in reads and (name == "unplugged" or addresses in reads)
                        and status(data, connected)
                        and (previous is None or detail(data) != detail(previous)))

            return desktop.still("wifi-" + name, ready)

        def detail(data):
            with Image.open(io.BytesIO(data)) as image:
                return image.crop((513, 263, 767, 287)).tobytes()

        sample("unplugged", False)
        unmanaged = sample("unmanaged", True)
        sample("no-service", True, unmanaged)
        sample("link-local", False)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Wired review exited abnormally")
        wait_until(lambda: not desktop.windows(), "Wired review window leaked")
    (desktop.destination / "wired-commands.txt").write_text(log.read_text())
    if set(calls()) - {devices, addresses, "nmcli -t networking connectivity"}:
        raise RuntimeError(f"Unexpected wired commands: {calls()}")
    print("Verified Network, Back, passive cable removal, unmanaged Ethernet and service loss")


def bluetooth_devices(client, desktop, env, root, pause):
    """Use one private controller, duplicate aliases and an unpaired connection."""
    from PIL import Image

    directory = root / "blue"
    directory.mkdir()
    log = directory / "calls"
    log.touch()
    state = directory / "connected"
    state.write_text("no")
    mode = directory / "mode"
    mode.write_text("normal")
    helper = directory / "bluetoothctl"
    helper.write_text(f"#!{sys.executable}\n" + r"""
import pathlib, sys
root = pathlib.Path(__file__).parent
state = root / "connected"
connected = state.read_text()
mode = (root / "mode").read_text()
target = "02:00:00:00:00:04"
args = sys.argv[1:]
with (root / "calls").open("a") as f:
    print(" ".join(args), file=f)
if args == ["show"]:
    address = "02:00:00:00:01:00" if mode == "swapped" else "02:00:00:00:00:00"
    print(f"Controller {address} (public)\n Alias: Test adapter\n Powered: yes")
    if mode != "unknown":
        print(" Discovering: " + ("yes" if mode == "active" else "no"))
elif args == ["--timeout", "5", "scan", "on"]:
    if mode == "rejected":
        # BlueZ 5.82 can time out with status zero after this rejection.
        print("Failed to start discovery: org.bluez.Error.Rejected")
    elif mode == "missing":
        print("SetDiscoveryFilter success")
    elif mode == "exit":
        sys.exit(1)
    else:
        print("Discovery started")
        (root / "mode").write_text("swapped" if mode == "removed" else "cached")
elif args == ["devices", "Paired"]:
    for n in range(1, 5):
        print(f"Device 02:00:00:00:00:0{n} Headphones")
elif args == ["devices", "Connected"]:
    print("Device 02:00:00:00:00:FF Unpaired")
    if connected == "yes":
        print(f"Device {target} Headphones")
elif args == ["devices"]:
    print("Device 02:00:00:00:00:ff Old connection")
    print(f"Device {target} Stale alias")
    if mode in ("cached", "invalid"):
        print("Device 02:00:00:00:00:05 Headphones")
    if mode == "invalid":
        print("Device 02:00:00:00:00:05 Duplicate")
    if mode == "unavailable":
        sys.exit(1)
elif args == ["info", target]:
    print(f"Device {target} (public)")
    print("Alias: " + ("Replacement" if mode == "renamed" else "Headphones"))
    print("Paired: " + ("no" if mode == "forgotten" else "yes"))
    print("Blocked: " + ("yes" if mode == "blocked" else "no"))
    print("Connected: " + ("yes" if mode == "external" else connected))
elif args == ["disconnect" if connected == "yes" else "connect", target]:
    if mode == "denied":
        sys.exit(1)
    if mode != "unchanged":
        state.write_text("no" if connected == "yes" else "yes")
    print("Connection successful")
else:
    sys.exit(2)
""")
    helper.chmod(0o700)
    address = "02:00:00:00:00:04"
    expected = []
    expected_state = "no"

    def calls():
        return log.read_text().splitlines()

    def requests():
        reads = {"show", "devices Paired", "devices Connected", "devices"}
        return [line for line in calls() if line not in reads]

    def writes():
        return [line for line in requests() if line != "info " + address]

    def verify():
        if writes() != expected or state.read_text() != expected_state:
            raise RuntimeError(f"Unexpected Bluetooth state or commands: {calls()}")

    def visible(data, second=False, warning=False, cached=False):
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("L")
            notice = image.crop((505, 564, 860, 596)).convert("RGB")
            red = any(r - max(g, b) > 60 for r, g, b in notice.getdata())

        def ink(box):
            lo, hi = frame.crop(box).getextrema()
            return hi - lo > 80

        return (red == warning and ink((511, 293, 711, 317))
                and ink((510, 412, 711, 440)) != second
                and ink((510, 353, 711, 378)) == (not second or cached)
                and ink((516, 479, 650, 506)) == second
                and ink((886, 479, 1009, 506)))

    button = click(965, 317)
    def key(chord):
        return dict(action="key", chord=chord)

    def step(name, action, second, warning=False, read=True, cached=False):
        start = len(calls())
        sent = expected[len(writes()):]
        desktop.form_action(action)
        if read:
            def readback():
                sample = iter(calls()[start:])
                return all(cmd in sample for cmd in sent) and "devices Connected" in sample

            wait_until(readback, f"Missing Bluetooth refresh during {name}")
        desktop.still("device-" + name, lambda data: visible(data, second, warning, cached))
        verify()

    with process([client, "--page=bluetooth"], dict(env, PATH=str(directory))) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.still("device-first", visible)
        before = requests()
        desktop.form_action(button)
        pause(.4)
        if requests() != before:
            raise RuntimeError("An unpaired connection exposed an action")
        step("second", key("PageDown"), True, read=False)
        expected.append("connect " + address)
        expected_state = "yes"
        step("connect", button, False)
        expected.append("disconnect " + address)
        expected_state = "no"
        step("disconnect", key("Space"), True)
        for case in ("renamed", "forgotten", "blocked", "external", "denied", "unchanged", "swapped"):
            mode.write_text(case)
            if case in ("denied", "unchanged"):
                expected.append("connect " + address)
            step(case, button, True, warning=True)
        mode.write_text("normal")
        step("recovered", key("F5"), False)
        for case in ("cached", "invalid", "unavailable"):
            mode.write_text(case)
            step(case + "-first", key("F5"), False)
            step(case + "-last", key("PageDown"), True, read=False, cached=case == "cached")
            previous = requests()
            desktop.act(click(965, 377))
            pause(.4)
            if requests() != previous:
                raise RuntimeError("A cache-only device exposed a connection action")
        scan = click(960, 539)
        command = "--timeout 5 scan on"

        def inactive():
            previous = requests()
            desktop.form_action(scan)
            pause(.4)
            if requests() != previous:
                raise RuntimeError("An inactive controller accepted a discovery request")

        inactive()
        mode.write_text("unknown")
        step("unknown", key("F5"), False)
        inactive()
        mode.write_text("normal")
        step("scan-ready", key("F5"), False)
        expected.append(command)
        step("scan", scan, False)
        step("scan-result", key("PageDown"), True, read=False, cached=True)
        for case in ("rejected", "missing", "exit", "removed"):
            mode.write_text(case)
            expected.append(command)
            step("scan-" + case, key("Space"), False, warning=True)
        # The page now shows the replacement. Reject another change
        # before sending, then reject an already active external scan.
        mode.write_text("normal")
        step("scan-stale", scan, False, warning=True)
        mode.write_text("active")
        step("scan-busy", scan, False, warning=True)
        inactive()
        mode.write_text("normal")
        step("scan-reset", key("F5"), False)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Bluetooth Settings exited abnormally")
    (desktop.destination / "device-commands.txt").write_text(log.read_text())
    print("Verified Bluetooth pairing, identity, paging, scan requests, rejection and discovery state")


def has_power_badge(image, box):
    badge = image.crop(box).convert("RGB")
    colors = badge.getcolors(badge.width * badge.height)
    return sum(n for n, (r, g, b) in colors if g - max(r, b) > 36) >= 180


def refresh_enabled(frame, rect):
    from PIL import Image

    # During the first read Sound dims Refresh and Network omits
    # it. In both themes the enabled label spans over 220 levels
    # of luminance in the JPEG, the dimmed label under 180.
    with Image.open(io.BytesIO(frame)) as image:
        low, high = image.crop(rect).convert("L").getextrema()
        return high - low > 200


def sound_output_ready(frame):
    return refresh_enabled(frame, (920, 460, 996, 485))


def device_list_ready(data, shift=0):
    from PIL import Image

    # A pending device read hides Refresh. Check both actions so a
    # heading or a loading message cannot satisfy the condition.
    with Image.open(io.BytesIO(data)) as image:
        frame = image.convert("L")
    for rect in ((899, 483 + shift, 980, 504 + shift),
                 (680, 528 + shift, 850, 550 + shift)):
        low, high = frame.crop(rect).getextrema()
        if high - low < 85:
            return False
    return True


def calculation_ready(data):
    from PIL import Image

    # A restored window must match the completed calculation.
    # The first frame can still show RAD and a zero. The small
    # expression reaches further left, and only the final two
    # digits of the readout should be occupied at both scales.
    with Image.open(io.BytesIO(data)) as frame:
        def ink(box):
            low, high = frame.crop(box).convert("L").getextrema()
            return high - low > 85

        return (ink((758, 237, 778, 252)) and ink((772, 263, 784, 297))
                and ink((786, 263, 808, 297)) and not ink((693, 263, 770, 297)))


def launch_clients(broker, bin_dir, desktop, env, root, pause):
    """Match private broker launches to direct launches of the reviewed clients."""
    from PIL import Image

    registry = root / "registry"
    marker = root / "installed"
    registry.write_text(
        "settings|Settings|settings-app.svg|./finn-settings-native|Settings\n"
        "calculator|Calculator|calculator.svg|./finn-calculator-native|Calculator\n"
    )
    prefs = root / ".config/finn/settings"
    before = prefs.read_bytes()
    endpoint = env["FINN_SESSION_SOCK"]
    # Only MCP should use the test catalogue. Some pages delegate back
    # to full Settings. Never send that request to another native preview.
    clients = dict(env, FINN_SESSION_SOCK=str(root / "unused.sock"))

    def catalogue(installed):
        marker.write_text("".join(app + "\n" for app in installed))
        expected = [dict(id=app, name=app.title()) for app in installed]
        if json.loads(desktop.call("list_apps")[0]["text"]) != expected:
            raise RuntimeError(f"Private catalogue mismatch for {installed}")

    def absent(app):
        try:
            desktop.call("launch_app", id=app)
        except RuntimeError as e:
            if f"app is not installed: {app}" not in str(e):
                raise
        else:
            raise RuntimeError(f"Broker launched {app} without its marker")
        if desktop.windows():
            raise RuntimeError(f"Unexpected window after refusing {app}")

    def launch(app):
        if desktop.call("launch_app", id=app)[0]["text"] != "Launch accepted":
            raise RuntimeError(f"MCP could not launch {app}")

    def capture(name, ready, *, calculator=False):
        if calculator:
            desktop.expect(app="finn-calculator-native", focused=True, x=450, y=146,
                           width=380, height=540, minimized=False, maximized=False)
        else:
            desktop.expect(app="finn-settings-native", focused=True, x=240, y=166,
                           width=800, height=500, minimized=False, maximized=False)
        desktop.act(dict(action="pointer", x=168, y=130))
        if calculator:
            pause(0.8)
            desktop.act(dict(action="type", text="2+3*4"), dict(action="key", chord="Enter"))
        frame = desktop.still(name, ready)
        desktop.act(click(810, 166) if calculator else click(1020, 186))
        wait_until(lambda: not desktop.windows(), f"Surface leaked on {name}")
        return frame

    def direct(app, name, ready, *args):
        with process([bin_dir / ("finn-" + app + "-native"), *args], clients) as child:
            result = capture("direct-" + name, ready, calculator=app == "calculator")
            if child.wait(timeout=30):
                raise RuntimeError(f"Direct launch of {app} failed")
        return result

    def identity(data):
        # Match the sidebar, page heading and OS card. The other cards
        # contain live CPU, GPU, memory and disk readings.
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("RGB")
        return (frame.crop((240, 166, 760, 384)).tobytes(),
                frame.crop((240, 384, 490, 666)).tobytes())

    def about_ready(data):
        with Image.open(io.BytesIO(data)) as image:
            low, high = image.crop((508, 288, 756, 321)).convert("L").getextrema()
        return high - low > 85

    with process([broker, "--socket", endpoint, "--registry", registry, "--installed", marker],
                 clients, cwd=bin_dir):
        wait_until(lambda: Path(endpoint).is_socket(), "No private launch broker")
        catalogue([])
        absent("settings")
        catalogue(["settings", "calculator"])
        about = identity(direct("settings", "about", about_ready, "--page=about"))
        launch("settings")
        capture("launch-settings", lambda data: identity(data) == about)

        # MCP launches by ID only. Replay the shell's positional argument
        # and the single-option form through the same broker socket.
        displays = direct("settings", "displays", device_list_ready, "--page=displays")
        for name, arg in (("search", "display"), ("alias", "--page=display")):
            with socket.socket(socket.AF_UNIX) as conn:
                conn.settimeout(10)
                conn.connect(endpoint)
                conn.sendall(f"APP.LAUNCH settings\t{arg}\n".encode())
                with conn.makefile("rb") as reply:
                    if reply.readline(4096) != b"OK launched\n":
                        raise RuntimeError(f"Broker refused Settings shortcut {arg}")
            capture("launch-" + name, lambda data: data == displays)

        result = direct("calculator", "calculator", calculation_ready)
        launch("calculator")
        capture("launch-calculator", lambda data: data == result, calculator=True)
        catalogue(["settings"])
        absent("calculator")
    if prefs.read_bytes() != before:
        raise RuntimeError("Launch checks changed preferences")
    print("Verified app IDs, both Display shortcuts, Calculator input and missing installed markers")


def settings_routes(broker, client, desktop, env, root, pause, changed):
    """Exercise the real user broker, dispatching only to a private argv recorder."""
    from PIL import Image

    native = subprocess.check_output([client, "--list-native-pages"], env=env,
                                     text=True, timeout=20).splitlines()
    (desktop.destination / "native-pages.txt").write_text("\n".join(native) + "\n")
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

    def check_shortcut(alias, page, y, *, positional=False):
        if alias in ("keyboard", "privacy") and "language" not in native:
            # The pinned SDK lacks both the keyboard and Security controls.
            subprocess.run([client, "--page=" + alias], env=env, timeout=20, check=True)
            received(alias)
            return

        def ready(data):
            if page == "displays":
                return device_list_ready(data)
            # Wait for the full Settings button and Refresh or Security.
            with Image.open(io.BytesIO(data)) as image:
                frame = image.convert("L")
            other = (906, 482, 976, 506) if page == "language" else (940, 580, 1010, 602)
            for box in ((660, y - 11, 829, y + 11), other):
                low, high = frame.crop(box).getextrema()
                if high - low < 85:
                    return False
            return True

        prefs = root / ".config/finn/settings"
        before = prefs.read_bytes()
        for name in (page, alias):
            arg = name if positional and name == alias else "--page=" + name
            with process([client, arg], env) as settings:
                desktop.expect(x=240, y=166, width=800, height=500, focused=True)
                desktop.act(dict(action="pointer", x=168, y=130))
                if name == page:
                    reference = desktop.still("shortcut-" + page, ready)
                else:
                    desktop.still("shortcut-" + alias, lambda data: data == reference)
                    if [json.loads(line) for line in output.read_text().splitlines()] != expected:
                        raise RuntimeError(f"Unexpected launch while opening {alias}")
                    desktop.act(click(720, y))
                    received(page)
                desktop.act(click(1020, 186))
                if settings.wait(timeout=30):
                    raise RuntimeError(f"Settings failed on {name}")
                wait_until(lambda: not desktop.windows(), f"Surface leaked on {name}")
        if prefs.read_bytes() != before:
            raise RuntimeError(f"Opening {alias} changed preferences")

    def check_mouse():
        prefs = root / ".config/finn/settings"
        extra = "# preserve\ncustom=retained\ndark_schedule=0\n"
        prefs.write_text(prefs.read_text() + extra + "pointer_speed=0.50\n"
                         "trackpad_speed=0.85\nscroll_speed=1.00\nfinger_speed=1.00\n"
                         "tap_to_click=1\nnatural_scroll=1\ncursor_size=34\n")
        desktop.act(click(650, 351))
        # The first frame may still show General or a pending read.
        def loaded(data):
            with Image.open(io.BytesIO(data)) as image:
                frame = image.convert("L")
            for y in (286, 334, 382, 430):
                low, high = frame.crop((707, y - 3, 739, y + 4)).getextrema()
                if high - low < 45:
                    return False
            return True

        start = desktop.capture("pointer-settings", loaded)
        check_switch_descriptions(start, 487, 534)
        pending = changed(start, (502, 233, 706, 251), 1)
        rows = dict(pointer_speed=286, trackpad_speed=334, scroll_speed=382,
                    finger_speed=430, tap_to_click=487, natural_scroll=534)

        def change(action, field, value):
            y = rows[field]
            updated = changed(desktop.screenshot(), (971, y - 12, 1018, y + 12), 1)
            desktop.act(action)

            def saved():
                lines = prefs.read_text().splitlines()
                if [s for s in lines if s.startswith(field + "=")] != [field + "=" + value]:
                    return False
                # A disk write can complete before the UI re-enables input.
                frame = desktop.screenshot()
                return not pending(frame) and updated(frame)

            wait_until(saved, f"Missing preference {field}={value}")

        change(click(826, 286), "pointer_speed", "1.00")
        change(key("Right"), "pointer_speed", "1.05")
        change(click(691, 334), "trackpad_speed", "0.25")
        change(click(961, 382), "scroll_speed", "3.00")
        change(click(691, 430), "finger_speed", "0.25")
        change(key("End"), "finger_speed", "3.00")
        change(key("Home"), "finger_speed", "0.25")
        change(click(995, 487), "tap_to_click", "0")
        change(click(995, 534), "natural_scroll", "0")
        change(key("Space"), "natural_scroll", "1")
        after = desktop.still("pointer-adjusted", changed(start, (682, 260, 970, 454), 1))
        if extra not in prefs.read_text():
            raise RuntimeError("Pointer save lost unrelated settings")

        # Tab from Natural scrolling to Refresh. A modified Space must
        # leave the switch alone. Wait for focus before testing the read.
        saved = prefs.read_bytes()
        stamp = prefs.stat().st_mtime_ns
        ring = (518, 569, 574, 576)

        def refresh_focused(data):
            if prefs.read_bytes() != saved or prefs.stat().st_mtime_ns != stamp:
                raise RuntimeError("Shift+Space rewrote the pointer preferences")
            return loaded(data) and focus_ring(data, ring)

        desktop.form_action(key("Shift+Space"), key("Tab"))
        desktop.still("pointer-refresh", refresh_focused)

        # Only the explicit read should expose this error. The passive
        # observer keeps the last good values. Retry without another Tab.
        backup = root / "pointer-before-refresh"
        prefs.rename(backup)
        prefs.mkdir()
        try:
            desktop.form_action(key("Space"))
            desktop.still("pointer-read-error", lambda d: not loaded(d) and focus_ring(d, ring))
        finally:
            prefs.rmdir()
            backup.rename(prefs)
        desktop.form_action(key("Space"))
        desktop.still("pointer-read-retry", lambda d: loaded(d) and focus_ring(d, ring))
        if prefs.read_bytes() != saved or prefs.stat().st_mtime_ns != stamp:
            raise RuntimeError("Retry changed the saved pointer preferences")

        # Exercise a complete external edit while the page stays open.
        # The Sway test holds a real slider press across a conflicting edit.
        values = dict(pointer_speed="0.65", trackpad_speed="1.65", scroll_speed="0.40",
                      finger_speed="3.00", tap_to_click="1", natural_scroll="0")
        replacement = []
        for line in prefs.read_text().splitlines(keepends=True):
            name = line.partition("=")[0]
            replacement.append(f"{name}={values[name]}\n" if name in values else line)
        external = "".join(replacement)
        if any(f"{name}={value}" not in external.splitlines() for name, value in values.items()):
            raise RuntimeError("Missing field in the external pointer edit")
        fields = [changed(after, (971, y - 12, 1018, y + 12), 1) for y in rows.values()]
        prefs.write_text(external)
        desktop.still("pointer-external", lambda frame:
                      loaded(frame) and not pending(frame) and all(field(frame) for field in fields))
        if prefs.read_text() != external:
            raise RuntimeError("Viewing external pointer changes rewrote settings")
        change(click(826, 286), "pointer_speed", "1.00")
        expected = external.replace("pointer_speed=0.65", "pointer_speed=1.00")
        if sorted(prefs.read_text().splitlines()) != sorted(expected.splitlines()):
            raise RuntimeError("Mouse speed save changed an unrelated preference")
        desktop.still("pointer-recovered", lambda frame: loaded(frame) and not pending(frame))

        def at_size(data, size):
            # The MCP image is 1280 px wide at both display scales.
            # Find the white thumb inside the 4 px track. Its center moves
            # about 6 px per step, so test each visible edge as well.
            x = round(527 + (size - 16) * (1003 - 527) / 80)
            with Image.open(io.BytesIO(data)) as image:
                gray = image.convert("L")
            if gray.crop((x - 6, 403, x + 6, 405)).getextrema()[0] < 210:
                return False
            edges = [p for p in (x - 11, x + 11) if 527 <= p < 1003]
            return all(gray.getpixel((p, 403)) < 200 for p in edges) and not loaded(data)

        before = prefs.read_text()
        desktop.form_action(click(975, 215))
        opened = desktop.still("pointer-size", lambda frame: at_size(frame, 34))
        if prefs.read_text() != before:
            raise RuntimeError("Opening pointer size rewrote settings")
        saving = changed(opened, (502, 508, 984, 548), 1)
        for steps, size in (((key("End"),), 96), ((key("Left"),), 95),
                            ((key("Home"),), 16), ((click(576, 457),), 28),
                            ((key("Right"),), 29),
                            ((key("Tab"), key("Right"), key("Space")), 36),
                            ((key("Left"),), 35),
                            ((key("Tab"), key("End"), key("Space")), 64),
                            ((key("Tab"), key("Right"), key("Home"), key("Right"),
                              key("Right"), key("Space")), 48)):
            # After selecting a preset the slider must take focus again.
            desktop.form_action(*steps)
            updated = [f"cursor_size={size}" if line == "cursor_size=34" else line
                       for line in before.splitlines()]
            wait_until(lambda: sorted(prefs.read_text().splitlines()) == sorted(updated),
                       f"Unexpected pointer settings after selecting {size} px")
            desktop.still(f"pointer-size-{size}", lambda frame:
                          at_size(frame, size) and not saving(frame))
        desktop.form_action(key("Escape"))
        desktop.still("pointer-size-closed", lambda frame: loaded(frame) and not pending(frame))
        if desktop.scale == 1:
            # From Pointer size, pass four sliders, two switches and Refresh.
            desktop.form_action(*[key("Tab") for _ in range(8)])
            desktop.still("pointer-handoff", lambda d: focus_ring(d, (644, 569, 972, 576)))
            desktop.act(key("Space"))
        else:
            desktop.act(click(755, 590))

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

    def check_compatibility():
        # The Rust broker cannot answer COMPAT.STATUS yet. Exercise the
        # installed protocol and its unsupported-command fallback privately.
        endpoint = root / "compat.sock"
        runtime = root / "fixtures/finn-ohos"
        marker = root / "unexpected-runtime"
        runtime.write_text(f"#!{sys.executable}\nfrom pathlib import Path\n"
                           f"Path({str(marker)!r}).touch()\n")
        runtime.chmod(0o700)
        test_env = dict(clients, FINN_SESSION_SOCK=str(endpoint))
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            listener.bind(str(endpoint))
            listener.listen(1)
            listener.settimeout(30)

            def respond(reply):
                channel, _ = listener.accept()
                with channel:
                    channel.settimeout(5)
                    if channel.makefile("rb").readline(128) != b"COMPAT.STATUS\n":
                        raise RuntimeError("Unexpected compatibility request")
                    channel.sendall(reply)

            with process([client, "--page=compat"], test_env) as settings:
                respond(b"OK arch=x86_64|flatpak=1|wine=1|prefix_ready=0|finn_win=1|"
                        b"android=0|appimage_fuse=1|xwayland=0\n")
                desktop.expect(x=240, y=166, width=800, height=500, focused=True)
                # Row ink can already be visible during the compositor's
                # opening transition, before the window reaches full size.
                desktop.still("fixture-compat", device_page(4, following=True))
                desktop.act(key("PageDown"))
                desktop.still("fixture-compat-next", device_page(3, previous=True))
                desktop.act(key("F5"))
                respond(b"ERR unknown command\n")
                desktop.still("fixture-compat-path", device_page(4, following=True))
                desktop.act(key("PageDown"))
                desktop.still("fixture-compat-path-next", device_page(1, previous=True))
                desktop.act(click(1020, 186))
                if settings.wait(timeout=30) or marker.exists():
                    raise RuntimeError("Runtime inspection failed or executed a candidate")
                wait_until(lambda: not desktop.windows(), "Compatibility surface leaked")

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
            desktop.form_action(click(720, 539))
            footer = (502, 640, 1028, 664)

            def error_visible(data):
                with Image.open(io.BytesIO(data)) as frame:
                    pixels = frame.crop(footer).convert("RGB")
                    values = (pixels.getpixel((x, y)) for y in range(pixels.height)
                              for x in range(pixels.width))
                    return sum(r - max(g, b) > 35 for r, g, b in values) > 30

            desktop.still("route-unavailable", error_visible)
            if output.stat().st_size:
                raise RuntimeError("Uninstalled app received a launch request")
            marker.write_text("settings\n")
            desktop.act(key("Ctrl+F"), dict(action="type", text="missing"))
            # An intermediate query can already have no matches. Retain
            # the completed text too, before clicking the clear button.
            desktop.still("route-empty", changed(about, (252, 320, 480, 640), 3))
            desktop.act(click(462, 245))
            pause(0.4)
            desktop.act(dict(action="type", text="wifx"), key("Shift+Left"),
                        dict(action="type", text="i"), key("Down"), key("Enter"))
            pause(1.3)
            has_message = changed(about, footer, 0.5)

            def next_sidebar(before, y, ready):
                # The recorder can reply before Settings has even presented
                # the busy frame. Require a new hover on the destination and
                # the radio controls in the same frame, then click once.
                hovered = changed(before, (354, y - 8, 458, y + 8), 2)
                desktop.act(dict(action="pointer", x=320, y=y))

                def interactive():
                    data = desktop.screenshot()
                    return hovered(data) and ready(data) and not has_message(data)

                wait_until(interactive, f"Sidebar did not recover at y={y}")
                desktop.act(click(320, y))

            first_wifi = device_page(4, following=True)
            wifi = desktop.still("route-retry", lambda data: first_wifi(data) and not has_message(data))
            desktop.act(click(720, 539))
            received("wifi")
            next_sidebar(wifi, 339, first_wifi)
            desktop.capture("fixture-bluetooth", device_page(3))
            offline.touch()
            desktop.act(key("F5"))
            desktop.capture("fixture-bluetooth-offline", device_page(1))
            offline.unlink()
            desktop.act(key("F5"))
            bluetooth = desktop.capture("fixture-bluetooth-recovered", device_page(3))
            verify_radios()
            desktop.act(click(720, 539))
            received("bluetooth")
            next_sidebar(bluetooth, 436, device_page(3))
            # About is several pages back. A slow client can still be
            # presenting Bluetooth here, which also differs from About.
            heading = (502, 196, 672, 223)
            # Keep the final hover state as the reference for history.
            general = desktop.still("route-general", changed(bluetooth, heading, 1))
            left_general = changed(general, heading, 1)

            def list_actions(shift=0, hovered=None):
                # Check just the controls, without retaining any local user data.
                data = desktop.screenshot()
                if not left_general(data) or (hovered is not None and not hovered(data)):
                    return False
                return device_list_ready(data, shift)

            for page, y in (("language", 313), ("mouse", 351), ("users", 389),
                            ("deepsystem", 427), ("compat", 503), ("updates", 541),
                            ("general", 590)):
                if page == "mouse" and page in native:
                    check_mouse()
                else:
                    desktop.act(click(650, y))
                    if page in ("users", "language", "compat", "deepsystem") and page in native:
                        # The integrated Users page reserves one extra header
                        # for Accounts and its filter. The pinned SDK still
                        # uses the short list and delegates Compatibility.
                        shift = 44 if page == "users" and "compat" in native else 0
                        wait_until(lambda: list_actions(shift), f"{page} did not finish loading")
                        # The same controls are present before and after F5.
                        # A fresh hover must reach the restored button before
                        # the click. Do not retain account list screenshots.
                        button_y = 539 + shift
                        hovered = changed(desktop.screenshot(),
                                          (529, button_y - 8, 597, button_y + 8), 2)
                        desktop.act(key("F5"), dict(action="pointer", x=720, y=button_y))
                        wait_until(lambda: list_actions(shift, hovered), f"{page} did not refresh")
                        if page == "deepsystem":
                            desktop.capture("route-assistant", left_general)
                        if page in ("language", "deepsystem", "compat") and desktop.scale == 1:
                            desktop.form_action(key("Shift+Tab"))
                            desktop.still(page + "-handoff", lambda d: focus_ring(d, (532, 518, 1004, 525)))
                            desktop.act(key("Space"))
                        else:
                            desktop.act(click(720, button_y))
                received(page)
                pause(1.3)
                if page in ("mouse", "users", "language", "compat", "deepsystem") and page in native:
                    desktop.act(key("Ctrl+["))
                    wait_until(lambda: not left_general(desktop.screenshot()), "Missing General")
            desktop.act(click(650, 465))
            wait_until(list_actions, "Power did not finish loading")
            # Keep the hovered Power row out of the General comparison.
            differs = changed(general, (502, 292, 1028, 410), 1)

            def has_summary(data):
                if not (differs(data) and left_general(data)):
                    return False
                with Image.open(io.BytesIO(data)) as image:
                    # Power is revealed at the bottom, or one row above
                    # Compatibility after End. Check a whole badge at either
                    # center without counting the adjacent assistant icon.
                    if "compat" in native and not any(
                            has_power_badge(image, (256, y - 14, 284, y + 14))
                            for y in (579, 620)):
                        return False
                    frame = image.convert("L")
                # Require a label and value on each of the two Power cards.
                for x in (510, 779):
                    for y in (245, 266):
                        low, high = frame.crop((x, y, x + 200, y + 19)).getextrema()
                        if high - low < 50:
                            return False
                return True

            power = desktop.still("route-power", has_summary)
            # Battery percentages may change between visits. Compare labels.
            left_power = changed(power, (502, 244, 1028, 264), 1)
            desktop.form_action(key("F5"))
            wait_until(list_actions, "Power did not refresh")
            desktop.still("route-power-refresh", lambda data: has_summary(data) and not left_power(data))
            # Delegated launches must never become entries in native history.
            desktop.act(dict(action="pointer", x=320, y=436), key("Ctrl+["))
            desktop.still("route-back", lambda frame: not differs(frame))
            desktop.act(key("Ctrl+]"))
            pause(1.3)
            desktop.capture("route-forward", lambda frame: has_summary(frame) and not left_power(frame))
            if "compat" in native:
                # Go back to General, expose the last sidebar row and
                # select Power directly. The resulting full-settings call
                # must carry the same key as the original General link.
                desktop.form_action(key("Ctrl+["), key("Ctrl+f"), key("Down"), key("End"))
                moved = changed(general, (254, 283, 292, 630), 8)
                def at_end(data):
                    with Image.open(io.BytesIO(data)) as image:
                        return (moved(data) and not differs(data)
                                and has_power_badge(image, (256, 565, 284, 593)))

                desktop.still("route-sidebar-end", at_end)
                desktop.form_action(click(320, 579))
                pause(1.3)
                desktop.still("route-sidebar-power", lambda data: has_summary(data) and not left_power(data))
            desktop.act(click(720, 539))
            received("power")
            desktop.act(click(1020, 186))
            if settings.wait(timeout=30):
                raise RuntimeError("Settings failed during sidebar routing")
            wait_until(lambda: not desktop.windows(), "Settings route surface leaked")
        for page, y in (("network", 539), ("appearance", 552), ("sound", 539), ("displays", 539)):
            with process([client, "--page=" + page], env) as settings:
                desktop.expect(x=240, y=166, width=800, height=500, focused=True)
                if page == "displays":
                    before = desktop.still("route-displays", device_list_ready)
                    desktop.form_action(click(950, 493))
                    # Focus returns to Refresh when the snapshot is ready.
                    # Reject both the old frame and the pending read.
                    refreshed = changed(before, (850, 471, 1032, 515), 2)
                    desktop.still("route-displays-refresh",
                                  lambda data: device_list_ready(data) and refreshed(data))
                elif page == "network":
                    # The full Settings link is usable during the initial
                    # read. Wait for Refresh before recording the page.
                    desktop.still("route-network", device_list_ready)
                elif page == "sound":
                    desktop.form_action(key("Ctrl+o"))
                    desktop.still("route-sound", sound_output_ready)
                else:
                    pause(1.3)
                    desktop.capture("route-" + page)
                if desktop.scale == 1 and (page == "sound" or "compat" in native):
                    # Display already has Refresh focused. Other pages
                    # start with focus outside the detail controls.
                    if page == "displays":
                        desktop.form_action(key("Tab"))
                    else:
                        back = {"sound": 1, "network": 4, "appearance": 3}[page]
                        desktop.form_action(*(key("Shift+Tab") for _ in range(back)))
                    edge = (532, y - 21, 844, y - 14)
                    desktop.still(page + "-handoff", lambda d: focus_ring(d, edge))
                    desktop.act(key("Space"))
                else:
                    desktop.act(click(720, y))
                received(page)
                desktop.act(click(1020, 186))
                if settings.wait(timeout=30):
                    raise RuntimeError(f"Settings failed on {page}")
                wait_until(lambda: not desktop.windows(), f"Surface leaked on {page}")
        # The Rust shell passes exactly one bare argument through APP.LAUNCH.
        check_shortcut("display", "displays", 539, positional=True)
        check_shortcut("keyboard", "language", 539)
        check_shortcut("privacy", "general", 590)
        if "compat" in native:
            check_compatibility()
        for invalid in (["--page=missing"], ["--page=wifi", "--page=sound"],
                        ["display", "sound"], ["display-extra"], ["updates"]):
            if not subprocess.run([client, *invalid], env=env, timeout=20,
                                  stderr=subprocess.PIPE).returncode:
                raise RuntimeError("Bad Settings arguments accepted")
        if [json.loads(line) for line in output.read_text().splitlines()] != expected:
            raise RuntimeError("Extra Settings launch request")
        (desktop.destination / "launches.json").write_text(json.dumps(expected, indent=2))


def sound_mute_caption(image):
    # The speaker changes with gain even while the output is unmuted.
    # Compare the localized action to the right of every speaker state.
    return image.crop((818, 462, 878, 484)).convert("L")


def sound_buttons_ready(image, target, unmuted):
    """Check the real gain limits even when mute hides the slider level."""
    from PIL import ImageChops, ImageStat

    # Disabled buttons have a shaded fill. Sample away from the glyphs
    # and edges, relative to Refresh in the same light or dark frame.
    def fill(left):
        return ImageStat.Stat(image.crop((left, 460, left + 9, 464)).convert("L")).mean[0]

    reference = fill(905)
    for left, disabled in ((522, target["volume"] == 0), (652, target["volume"] >= 100)):
        if (abs(fill(left) - reference) > 15) != disabled:
            return False
    if unmuted is None:
        return not target["muted"]
    # Compare against the initial localized Mute caption. Allow JPEG
    # noise while requiring a visible change to Unmute.
    delta = ImageChops.difference(unmuted, sound_mute_caption(image))
    return (sum(delta.histogram()[61:]) > 30) == target["muted"]


def sound_readback(lines, commands):
    """Ignore passive samples until the last expected write has a readback."""
    completed = 0
    confirmed = False
    for line in lines:
        if line.startswith("get-volume "):
            confirmed = completed == len(commands)
        elif line != "status":
            if completed == len(commands) or line != commands[completed]:
                raise RuntimeError(f"Unexpected audio command {line!r} for {commands}")
            completed += 1
    return confirmed


def sound_fixture(client, desktop, env, root, pause):
    """Test routing and mutations with a private wpctl fixture, never the host service."""
    from PIL import Image

    directory = root / "audio"
    directory.mkdir()
    slider = "mouse" in subprocess.check_output(
        [client, "--list-native-pages"], env=env, text=True, timeout=20).splitlines()
    state = directory / "devices.json"
    calls = directory / "calls"
    state.write_text(json.dumps(dict(active=11, volume=95, muted=False,
                                     names={"11": "Test speakers", "22": "Test headphones"})))
    calls.touch()
    helper = directory / "wpctl"
    helper.write_text(f"#!{sys.executable}\n" + r'''
import json, pathlib, sys
root = pathlib.Path(__file__).parent
path = root / "devices.json"
data = json.loads(path.read_text())
args = sys.argv[1:]
active = str(data["active"])
mode = data.get("mode", "normal")
if args == ["status"]:
    print("Audio\n ├─ Sinks:")
    for number, name in data["names"].items():
        print(" │", "*" if number == active else " ", number + ".", name)
    print(" ├─ Sources:\n │  30. Test microphone")
elif args == ["get-volume", active]:
    print("Volume:", data["volume"] / 100, "[MUTED]" if data["muted"] else "")
elif args == ["set-default", "22"]:
    data["active"] = 22
elif args == ["set-volume", "--limit", "1.0", active, "5%+"]:
    data["volume"] = min(100, data["volume"] + 5)
elif args == ["set-volume", active, "5%-"]:
    data["volume"] -= 5
elif args in (["set-mute", active, "1"], ["set-mute", active, "0"]):
    if mode == "normal":
        data["muted"] = args[-1] == "1"
elif len(args) == 5 and args[:4] == ["set-volume", "--limit", "1.0", active]:
    if mode == "normal":
        data["volume"] = round(float(args[4]) * 100)
else:
    with (root / "calls").open("a") as log:
        print("unexpected", *args, file=log)
    sys.exit(1)
if args[0].startswith("set-"):
    updated = path.with_suffix(".write")
    updated.write_text(json.dumps(data))
    updated.replace(path)
with (root / "calls").open("a") as log:
    print(*args, file=log)
if mode == "denied" and args[0].startswith("set-"):
    sys.exit(1)
''')
    helper.chmod(0o700)
    isolated = dict(env, PATH=str(directory), PIPEWIRE_RUNTIME_DIR=str(root),
                    PIPEWIRE_REMOTE="private-test", PULSE_SERVER="unix:" + str(root / "no-pulse"))

    def count():
        return len(calls.read_text().splitlines())

    def replace_devices(devices):
        # A passive read can start between two actions. Never expose
        # a partial JSON document to the private helper.
        temporary = state.with_suffix(".tmp")
        temporary.write_text(json.dumps(devices))
        temporary.replace(state)

    def has_ink(image, rect):
        low, high = image.crop(rect).convert("L").getextrema()
        return high - low > 100

    # With one device the slider spans the row. Inspect the center of
    # the Change caption, between the level label and the slider track.
    change = (942, 425, 1008, 430)
    away = dict(action="pointer", x=140, y=120)
    previous = None
    unmuted = None

    def feedback(image):
        # The J713 advisory can occupy this space, moving the audio
        # error down one row. Only the error uses the danger color.
        area = image.crop((504, 570, 850, 620)).convert("RGB")
        colors = area.getcolors(area.width * area.height)
        if any(r - max(g, b) > 65 for _, (r, g, b) in colors):
            return area.tobytes()
        return None

    def ready(name, before, can_change=True, commands=(), warning=False):
        nonlocal previous, unmuted
        wait_until(lambda: sound_readback(calls.read_text().splitlines()[before:], commands),
                   lambda: f"No fixture readback for {name} after {commands}: {calls.read_text()}")
        pause(0.1)
        target = json.loads(state.read_text())
        volume = 0 if target["muted"] else target["volume"]

        def visible(data):
            with Image.open(io.BytesIO(data)) as image:
                # A completed helper read can precede presentation. Reject
                # pending output, the previous gain and stale feedback.
                if (has_ink(image, change) != can_change
                        or not has_ink(image, (515, 409, 610, 418))
                        or not sound_buttons_ready(image, target, unmuted)):
                    return False
                # Adjacent failure cases exercise different messages.
                status = feedback(image)
                if (status is not None) != warning or (warning and status == previous):
                    return False
                if slider:
                    # The knob covers the last 9 px of the blue track.
                    # Allow JPEG bleed, but less than half a 5% step.
                    width = 392 if can_change else 484
                    strip = image.crop((523, 439, 523 + width, 440)).convert("RGB")
                    blue = sum(n for n, (r, _, b) in strip.getcolors(width) if b - r > 50)
                    if abs(blue - max(0, width * volume / 100 - 9)) > 6:
                        return False
                return True

        data = desktop.still("fixture-" + name, visible)
        if warning:
            alert = "stale" if name == "stale-output" else name
            data = desktop.capture("fixture-" + alert + "-warning", visible)
        with Image.open(io.BytesIO(data)) as image:
            previous = feedback(image)
            if unmuted is None:
                unmuted = sound_mute_caption(image)

    def choose(name):
        desktop.act(click(972, 428), away)
        # Both names start at the same inset. Only the default has an
        # Active label on the right. Check that readback before clicking.
        active = 288 if json.loads(state.read_text())["active"] == 11 else 332

        def visible(data):
            with Image.open(io.BytesIO(data)) as image:
                if has_ink(image, change):
                    return False
                for y in (288, 332):
                    if not has_ink(image, (534, y - 8, 644, y + 8)):
                        return False
                    # The active accent can be blue on a dark tile.
                    label = image.crop((966, y - 9, 1018, y + 9)).convert("RGB")
                    if (max(hi - lo for lo, hi in label.getextrema()) > 70) != (y == active):
                        return False
                return True

        desktop.still("fixture-" + name, visible)

    expected = ["set-default 22", "set-volume --limit 1.0 22 5%+",
                "set-mute 22 1", "set-volume 22 5%-"]

    prefs = root / ".config/finn/settings"

    def saved_sounds(name, enabled, low):
        # The disabled preview has a 150 px alert bar, independent of
        # wpctl's live output gain. Both scales produce 1280 px captures.
        def shown(data):
            with Image.open(io.BytesIO(data)) as image:
                def tone(x, y):
                    patch = image.crop((x - 2, y - 2, x + 3, y + 3)).convert("L")
                    return sum(patch.tobytes()) / 25

                # The low and high volume glyphs are loaded lazily. A
                # missing glyph leaves its end of the bar blank.
                for x in (817, 1004):
                    low_ink, high_ink = image.crop((x, 270, x + 16, 286)).convert("L").getextrema()
                    if high_ink - low_ink < 60:
                        return False
                for y, on in zip((310, 342, 374), enabled):
                    # The white knob moves between the two ends of the track.
                    delta = tone(1012, y) - tone(1000, y)
                    if (delta if on else -delta) < 18:
                        return False
                start, middle, end = (tone(x, 278) for x in (858, 920, 978))
                # Surfaces invert between light and dark palettes.
                return (abs(start - end) > 18
                        and abs(middle - (end if low else start)) < 12)

        data = desktop.still("fixture-saved-" + name, shown)
        with Image.open(io.BytesIO(data)) as image:
            return image.crop((502, 230, 1028, 390)).tobytes()

    def check_saved_sounds():
        desktop.act(away)
        initial = prefs.read_bytes()
        baseline = saved_sounds("default", (True, True, True), False)
        # The selector and playback symbols are both disabled.
        for x, y in ((980, 246), (1012, 246), (910, 278), (1008, 310), (1008, 342), (1008, 374)):
            desktop.act(click(x, y), away)
        if saved_sounds("inert", (True, True, True), False) != baseline or prefs.read_bytes() != initial:
            raise RuntimeError("An unavailable interface sound control was activated")
        alternate = initial + (b"alert_sound=Glass\nalert_volume=25\nstartup_sound=0\n"
                               b"ui_sounds=1\nvolume_feedback=0\n")
        tmp = prefs.with_suffix(".next")
        tmp.write_bytes(alternate)
        tmp.replace(prefs)
        desktop.act(dict(action="key", chord="F5"), away)
        saved_sounds("alternate", (False, True, False), True)
        if prefs.read_bytes() != alternate:
            raise RuntimeError("Sound refresh wrote preferences")
        # Only a manual refresh reloads these preferences. Move back
        # by two Tab stops and repeat without moving focus.
        desktop.form_action(*(dict(action="key", chord="Shift+Tab") for _ in range(2)))
        desktop.still("fixture-refresh-focus", lambda d: focus_ring(d, (910, 452, 989, 458)))
        for content, name, switches, low in [
            (initial, "initial-again", (True, True, True), False),
            (alternate, "alternate-again", (False, True, False), True),
        ]:
            tmp.write_bytes(content)
            tmp.replace(prefs)
            stamp = prefs.stat().st_mtime_ns
            desktop.form_action(dict(action="key", chord="Space"))
            saved_sounds(name, switches, low)
            if prefs.read_bytes() != content or prefs.stat().st_mtime_ns != stamp:
                raise RuntimeError("Sound refresh wrote preferences")
        print("Verified disabled interface sound controls and manual preference reload")
        return alternate

    def level(name, action, value, muted, *commands, mode="normal", warning=False):
        original = json.loads(state.read_text())
        original["mode"] = mode
        replace_devices(original)
        before = count()
        desktop.act(action, away)
        ready(name, before, commands=commands, warning=warning)
        data = json.loads(state.read_text())
        expected.extend(commands)
        if (data["volume"], data["muted"]) != (value, muted):
            raise RuntimeError(f"Wrong level or mute state after {name}: {data}")

    with process([client, "--page=sound"], isolated) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.form_action(dict(action="key", chord="Ctrl+o"))
        ready("audio", 0)
        if slider:
            alternate = check_saved_sounds()
        # Simulate a hardware key, a second client and a hot-unplug.
        # No input to Settings here. The 0% and 100% limits are visible
        # even in a standalone build without a slider.
        original = json.loads(state.read_text())
        for name, updates in [
            ("external-zero", dict(volume=0)),
            ("external-max", dict(volume=100, muted=True)),
            ("external-alone", dict(volume=35, names={"11": "Test speakers"})),
            ("external-restored", {}),
        ]:
            changed = dict(original, **updates)
            before = count()
            replace_devices(changed)
            ready(name, before, can_change=len(changed["names"]) > 1)
        if any(line.startswith("set-") for line in calls.read_text().splitlines()):
            raise RuntimeError("Background updates changed audio settings")
        print("Verified external volume, mute, output removal and recovery without input")
        # The active sink is the first row. Move past it to the second
        # page, then to the last sink and back without routing any audio.
        names = {**original["names"], **{str(n): f"Auxiliary {n}" for n in range(33, 100, 11)}}
        expanded = dict(original, names=names, volume=100)
        before = count()
        replace_devices(expanded)
        ready("many", before)
        choose("key-outputs")

        def output_page(has_previous, has_next):
            def visible(data):
                with Image.open(io.BytesIO(data)) as image:
                    return (has_ink(image, (534, 280, 644, 296))
                            and has_ink(image, (530, 483, 642, 501)) == has_previous
                            and has_ink(image, (727, 483, 802, 501)) == has_next)
            return visible

        desktop.act(*(dict(action="key", chord="Down") for _ in range(4)))
        desktop.still("fixture-key-fifth", output_page(True, True))
        desktop.act(dict(action="key", chord="End"))
        desktop.still("fixture-key-end", output_page(True, False))
        desktop.act(dict(action="key", chord="Home"))
        desktop.still("fixture-key-home", output_page(False, True))
        if json.loads(state.read_text()) != expanded:
            raise RuntimeError("Keyboard navigation changed an output")
        desktop.act(dict(action="key", chord="Escape"))
        before = count()
        replace_devices(original)
        ready("key-cancel", before)
        choose("outputs")
        steps = [("headphones", 725, 332), ("limit", 700, 473),
                 ("mute", 800, 473), ("lower", 570, 473)]
        for (name, x, y), command in zip(steps, expected):
            before = count()
            desktop.act(click(x, y), away)
            ready(name, before, commands=(command,))
        data = json.loads(state.read_text())
        if (data["active"], data["volume"], data["muted"]) != (22, 95, True):
            raise RuntimeError("Unexpected fixture output, volume or mute")
        level("ignored-mute", click(832, 473), 95, True, "set-mute 22 0",
              mode="ignored", warning=True)
        if slider:
            half = click(719, 439)
            gain = "set-volume --limit 1.0 22 "
            # A command that failed or did nothing must never unmute the old gain.
            level("denied", half, 95, True, gain + "0.50", mode="denied", warning=True)
            level("ignored", half, 95, True, gain + "0.50", mode="ignored", warning=True)
            data["volume"] = 69
            replace_devices(data)
            level("external", half, 69, True, warning=True)
            data["names"]["22"] = "Display"
            replace_devices(data)
            level("replaced", half, 69, True, warning=True)
            level("half", half, 50, False, gain + "0.50", "set-mute 22 0")
            for chord, value in (("Right", 55), ("Left", 50), ("Home", 0), ("End", 100)):
                level(chord.lower(), dict(action="key", chord=chord),
                      value, False, gain + f"{value / 100:.2f}")
            level("remute", click(832, 473), 100, True, "set-mute 22 1")
            saved_sounds("remute", (False, True, False), True)

            def key(chord):
                return dict(action="key", chord=chord)

            # Keep focus across both replies. At 100% the disabled
            # plus button must drop out of the reverse Tab order.
            level("key-modified", key("Shift+Space"), 100, True)
            level("key-unmute", key("Space"), 100, False, "set-mute 22 0")
            level("key-mute", key("Space"), 100, True, "set-mute 22 1")
            desktop.form_action(key("Shift+Tab"))
            level("key-lower", key("Space"), 95, True, "set-volume 22 5%-")
            desktop.form_action(key("Tab"))
            level("key-raise", key("Space"), 100, True, "set-volume --limit 1.0 22 5%+")
            print("Verified keyboard mute, unmute, lower and raise with a simulated device")
            data = json.loads(state.read_text())
        choose("new-default")
        # Simulate unplug and id reuse after the picker was drawn.
        data["names"]["11"] = "Replacement output"
        replace_devices(data)
        before = count()
        desktop.act(click(725, 288), away)
        ready("stale-output", before, warning=True)
        del data["names"]["11"]
        replace_devices(data)
        before = count()
        desktop.act(dict(action="key", chord="F5"))
        ready("unplug", before, can_change=False)
        if slider:
            saved_sounds("after-output-changes", (False, True, False), True)
            if prefs.read_bytes() != alternate:
                raise RuntimeError("Output controls changed interface sound preferences")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Sound fixture client exited abnormally")
    actual = calls.read_text().splitlines()
    mutations = [s for s in actual if not s.startswith(("status", "get-volume "))]
    if mutations != expected:
        raise RuntimeError(f"Unexpected audio commands: {actual}")
    (desktop.destination / "audio-commands.txt").write_text(calls.read_text())
    print("Verified output switch, volume, mute, hot-unplug and id reuse with a private fixture")
    if slider:
        print("Verified gain, unmute ordering, write failures, stale edits and keyboard adjustment")


def schedule_fixture(bin_dir, desktop, env, root, dark, settle=0):
    """Cross midnight in a private process timezone without changing the host clock."""
    from PIL import Image, ImageStat

    prefs = root / ".config/finn/settings"
    start, end = (1200, 0) if dark else (0, 420)
    original = (f"dark={int(not dark)}\ndark_schedule=1\ndark_start={start}\n"
                f"dark_end={end}\neye_schedule=1\nother=preserve\n")
    prefs.write_text(original)
    stamp = prefs.stat().st_mtime_ns
    # Allow slower guests time to map both windows before the transition.
    # The clients must stay open across the same clock boundary.
    midnight = int(time.time()) + 22 + settle
    # POSIX TZ gives the amount to add to local civil time to obtain UTC.
    offset = (midnight + 43200) % 86400 - 43200
    h, rem = divmod(abs(offset), 3600)
    m, s = divmod(rem, 60)
    clients = dict(env, TZ=f"FST{'-' if offset < 0 else '+'}{h:02}:{m:02}:{s:02}")

    def both(expected):
        def visible(data):
            with Image.open(io.BytesIO(data)) as img:
                frame = img.convert("L")
            # Exposed sidebar of Settings and the Calculator keypad.
            levels = [ImageStat.Stat(frame.crop(rect)).mean[0]
                      for rect in ((298, 265, 423, 612), (480, 320, 790, 649))]
            return all(level < 95 if expected else level > 165 for level in levels)
        return visible

    with contextlib.ExitStack() as stack:
        # Keep live device readings out of the comparison and let both
        # opening animations finish before checking the initial theme.
        settings = stack.enter_context(process([bin_dir / "finn-settings-native", "--page=appearance"], clients))
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        calc = stack.enter_context(process([bin_dir / "finn-calculator-native"], clients))
        wait_until(lambda: len(desktop.windows()) == 2, "Expected both scheduled clients")
        desktop.still("schedule-before", both(dark))
        remaining = midnight - time.time()
        if remaining <= 0:
            raise RuntimeError("Missed the initial schedule window. Try a larger --settle value.")
        print(f"Verified both initial appearances {remaining:.2f} s before local midnight")
        time.sleep(max(0, midnight - time.time()))
        desktop.still("schedule-after", both(not dark))
        if (prefs.read_text() != original or prefs.stat().st_mtime_ns != stamp):
            raise RuntimeError("Scheduled transition wrote the shared preferences")
        manual = prefs.with_name("manual")
        manual.write_text(f"dark={int(dark)}\ndark_schedule=0\n")
        manual.replace(prefs)
        desktop.still("schedule-manual", both(dark))
        desktop.act(click(810, 166))
        if calc.wait(timeout=30):
            raise RuntimeError("Scheduled Calculator exited abnormally")
        desktop.expect(focused=True)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Scheduled Settings exited abnormally")
        wait_until(lambda: not desktop.windows(), "Scheduled surface leaked")
    print("Verified local midnight, unchanged settings and manual override in both clients")


def schedule_fields_visible(data):
    """All four time values in an 800×500 Settings window centered in a 1280×832 frame."""
    from PIL import Image
    with Image.open(io.BytesIO(data)) as img:
        frame = img.convert("L")
    for y in (406, 507):
        for x in (714, 977):
            low, high = frame.crop((x - 24, y - 10, x + 24, y + 10)).getextrema()
            if high - low < 85:
                return False
    return True


def schedule_editor(client, desktop, env, root, dark, pause, changed):
    """Use only the private user's preferences. This does not test tint output."""
    from PIL import Image

    prefs = root / ".config/finn/settings"
    keep = "# preserve\ncustom=retained\n"
    original = (f"dark={int(dark)}\neye_care=0\neye_schedule=0\ndark_schedule=0\n"
                "eye_start=1200\neye_end=420\ndark_start=1200\ndark_end=420\n" + keep)
    prefs.write_text(original)

    def key(chord):
        return dict(action="key", chord=chord)

    def type_time(value):
        return dict(action="type", text=value)

    fields = schedule_fields_visible

    def notice(data):
        # The two lines below the schedule and wallpaper buttons stay
        # visible even when the current theme is already light.
        with Image.open(io.BytesIO(data)) as img:
            gray = img.convert("L")
        for y in (632, 648):
            low, high = gray.crop((502, y - 6, 668, y + 6)).getextrema()
            if high - low < 55:
                return False
        return True

    def saved(**expected):
        def match():
            text = prefs.read_text()
            lines = text.splitlines()
            return keep in text and all(
                [s for s in lines if s.startswith(k + "=")] == [f"{k}={v}"]
                for k, v in expected.items())
        wait_until(match, f"Missing schedule values {expected}")

    # Keep the review session near noon, outside the chosen intervals.
    clients = dict(env, TZ=f"FST{time.gmtime().tm_hour - 12:+d}")
    with process([client, "--page=appearance"], clients) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(0.5)
        desktop.act(click(732, 596))
        initial = desktop.still("editor", fields)
        check_switch_descriptions(initial, 281)
        # The unchanged form skips Save. Reverse traversal reaches
        # Refresh, then Cancel. Reopen from the restored button.
        desktop.act(key("Shift+Tab"), key("Shift+Tab"), key("Space"))
        wait_until(lambda: not fields(desktop.screenshot()), "Space did not cancel schedules")
        if prefs.read_text() != original:
            raise RuntimeError("Cancelling schedules wrote preferences")
        desktop.act(key("Space"))
        desktop.still("editor-key-return", fields)
        moved = changed(initial, (690, 396, 738, 416), 4)
        later = original.replace("eye_start=1200", "eye_start=1275")
        prefs.write_text(later)
        desktop.act(key("Shift+Tab"), key("Space"))
        desktop.still("editor-key-refresh", lambda frame: fields(frame) and moved(frame))
        if prefs.read_text() != later:
            raise RuntimeError("Refreshing schedules replaced the external edit")
        prefs.write_text(original)
        # An intervening frame can temporarily remove Refresh. Space
        # should read the next value without another trip through Tab.
        desktop.act(key("Space"))
        desktop.still("editor-key-again", lambda frame: fields(frame) and not moved(frame))
        if prefs.read_text() != original:
            raise RuntimeError("The second schedule refresh changed the file")
        prefs.write_text(later)
        desktop.act(key("Enter"))
        desktop.still("editor-key-enter", lambda frame: fields(frame) and moved(frame))
        if prefs.read_text() != later:
            raise RuntimeError("Enter on Refresh changed the file")
        prefs.write_text(original)
        desktop.act(key("F5"))
        desktop.still("editor-key-reset", lambda frame: fields(frame) and not moved(frame))
        desktop.act(click(980, 364), click(714, 406), type_time("2460"))
        warning = (505, 542, 812, 564)
        invalid = desktop.still("editor-invalid", changed(initial, warning, 1))
        desktop.act(click(945, 592), click(714, 406), type_time("0715"),
                    click(977, 406), type_time("0715"))
        pause(0.6)
        desktop.act(click(945, 592))
        pause(0.5)
        if prefs.read_text() != original:
            raise RuntimeError("Invalid or equal times were saved")
        # Replace just the hours, then make the minutes invalid. Undo must
        # restore the untouched minutes and keep the edited hours for Save.
        desktop.act(click(714, 406), type_time("1930"), key("Home"),
                    key("Shift+Right"), key("Shift+Right"), type_time("20"))
        ready = desktop.still("editor-hours", changed(invalid, warning, 1))
        desktop.act(key("End"), key("Shift+Left"), key("Shift+Left"), type_time("99"))
        desktop.still("editor-minutes", changed(ready, warning, 1))
        if prefs.read_text() != original:
            raise RuntimeError("A partial time edit wrote preferences before Save")
        desktop.act(key("Ctrl+Z"), click(977, 406), key("Up"),
                    click(980, 465), click(714, 507), type_time("2215"),
                    click(977, 507), type_time("0545"))
        desktop.still("editor-valid", changed(invalid, (876, 579, 1010, 605), 45))
        # From the final clock, pass Cancel and Refresh to reach Save.
        desktop.act(key("Tab"), key("Tab"), key("Tab"), key("Space"))
        saved(eye_care=0, eye_schedule=1, eye_start=1230, eye_end=436,
              dark_schedule=1, dark_start=1335, dark_end=345)
        wait_until(lambda: not fields(desktop.screenshot()), "Schedule editor did not close")
        first = desktop.still("editor-notice", notice)
        # A second writer changes only the start time. No other part
        # of the theme changes and there is no input to force a repaint.
        hours = (551, 624, 715, 640)
        old = prefs.read_text()
        revised = old.replace("dark_start=1335", "dark_start=1365")
        pending = prefs.with_name("new-hours")
        pending.write_text(revised)
        pending.replace(prefs)
        updated = changed(first, hours, 1)
        desktop.still("editor-later", lambda data: notice(data) and updated(data))
        if prefs.read_text() != revised:
            raise RuntimeError("Reading the changed hours modified the schedule")
        pending.write_text(old)
        pending.replace(prefs)
        desktop.still("editor-original", lambda data: notice(data) and not updated(data))
        # A successful Save closes the editor and restores its opener.
        desktop.act(key("Enter"))
        desktop.still("editor-reopened", fields)
        before = prefs.read_text()
        desktop.act(click(714, 507), type_time("2315"), key("Escape"))
        wait_until(lambda: not fields(desktop.screenshot()), "Escape did not cancel")
        if prefs.read_text() != before:
            raise RuntimeError("Cancelled edit was saved")
        desktop.act(click(732, 596))
        wait_until(lambda: fields(desktop.screenshot()), "Missing schedules on reopen")
        # The user is still looking at 22:15, but another writer has saved
        # 23:00. Committing this draft must not replace the newer interval.
        external = before.replace("dark_start=1335", "dark_start=1380")
        prefs.write_text(external)
        reference = desktop.screenshot()
        desktop.act(click(714, 507), type_time("2305"))
        desktop.still("editor-draft", changed(reference, (876, 579, 1010, 605), 45))
        desktop.act(click(945, 592))
        desktop.still("editor-conflict", lambda frame: form_error(frame) and fields(frame))
        if prefs.read_text() != external:
            raise RuntimeError("Stale schedule replaced an external change")
        desktop.act(key("F5"))
        desktop.still("editor-refreshed", lambda frame: not form_error(frame) and fields(frame))
        desktop.act(click(980, 281))
        desktop.still("editor-manual", changed(reference, (876, 579, 1010, 605), 45))
        # Check the other focus path. A failed save keeps focus on Save.
        reviewed = prefs.read_text()
        concurrent = reviewed.replace("eye_start=1230", "eye_start=1250")
        if concurrent == reviewed:
            raise RuntimeError("Missing Eye Care interval in schedule fixture")
        prefs.write_text(concurrent)
        desktop.act(click(945, 592))
        desktop.still("editor-retry", lambda frame: form_error(frame) and fields(frame))
        if prefs.read_text() != concurrent:
            raise RuntimeError("Manual override replaced a changed interval")
        prefs.write_text(reviewed)
        desktop.act(key("Enter"))
        saved(eye_care=1, eye_schedule=0, eye_start=1230, eye_end=436,
              dark_schedule=1, dark_start=1380, dark_end=345)
        (desktop.destination / "editor-saved.txt").write_text(prefs.read_text())
        wait_until(lambda: not fields(desktop.screenshot()), "Editor did not close after refresh")
        desktop.still("editor-active", notice)
        # Choosing Light while it is already light overrides only Dark Mode.
        desktop.act(click(630, 286))
        saved(eye_care=1, eye_schedule=0, eye_start=1230, eye_end=436,
              dark=0, dark_schedule=0, dark_start=1380, dark_end=345)
        desktop.still("editor-overridden", lambda data: not notice(data))
        (desktop.destination / "editor-override.txt").write_text(prefs.read_text())
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Editor exited abnormally")
    print("Verified validation, save, cancel, conflicts, live hours and both manual overrides")
    print("Verified Space on Cancel, Refresh and Save in Schedules")
    print("Verified consecutive schedule reads with Space, Enter and F5")


def has_network_overview(frame):
    # Require the label and value in each card above the interface list.
    for x in (512, 781):
        for y in (245, 266):
            low, high = frame.crop((x, y, x + 211, y + 19)).convert("L").getextrema()
            if high - low < 50:
                return False
    return True


def translation_fixture(client, desktop, env, root, pause, changed):
    """Change only the private desktop's language. Check titles and actual page repaint."""
    from PIL import Image, ImageChops

    if "language" not in subprocess.check_output(
            [client, "--list-native-pages"], env=env, text=True).splitlines():
        raise RuntimeError("Build Settings with sdk-preferences")
    locale = root / ".config/finn/locale.conf"
    prefs = locale.with_name("settings")
    original = prefs.read_bytes()
    helpers = root / "network-fixture"
    helpers.mkdir()
    ip = helpers / "ip"
    calls = helpers / "calls"
    ip.write_text(f"#!{sys.executable}\n" + r"""
import pathlib, sys
if sys.argv[1:] != ["-brief", "address", "show"]:
    sys.exit(2)
with pathlib.Path(__file__).with_name("calls").open("a") as log:
    print("read", file=log)
sample = pathlib.Path(__file__).with_name("addresses")
if sample.exists():
    print(sample.read_text())
    sys.exit()
for n in range(4):
    print(f"eth{n} UP 192.0.2.{n + 1}/24")
print("Display DOWN")
""")
    ip.chmod(0o700)

    def switch(code, title):
        temporary = locale.with_suffix(".new")
        temporary.write_text(f'LANG="{code}.UTF-8"\nLC_ALL={code}.UTF-8\n')
        temporary.replace(locale)
        desktop.expect(title=title, app="finn-settings-native", focused=True)

    def key(chord):
        return dict(action="key", chord=chord)

    def enter(text):
        return dict(action="type", text=text)

    # The compositor can observe set_title before the corresponding commit.
    # Confirm the distinct Fixel label widths and presence of the query's
    # clear control. Ignore hover animation and the insertion point.
    def presented(language, searching=False):
        def ready(data):
            with Image.open(io.BytesIO(data)) as frame:
                def ink(rect):
                    lo, hi = frame.crop(rect).convert("L").getextrema()
                    return hi - lo > 85

                if not ink((252, 200, 298, 218)):
                    return False
                actual = ("de" if ink((327, 200, 360, 218))
                          else "en" if ink((308, 200, 316, 218)) else "tr")
                clear = ink((455, 238, 472, 251))
                bottom_badge = ink((267, 606, 278, 621))
                # A single "d" has a clear control too. Wait for the
                # upright stroke in the last letter of "darstel" and
                # reject the longer German prefix from the prior frame.
                if searching and (not ink((325, 239, 328, 252)) or ink((333, 239, 350, 252))):
                    return False
                return actual == language and clear == searching and bottom_badge != searching
        return ready

    page = (508, 252, 1000, 510)
    with process([client, "--page=general"], dict(env, LANG="C", PATH=str(helpers))) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, title="Settings", focused=True)
        pause(1)
        # At 2× a scaled version of the first buffer can satisfy the
        # title checks before the full-resolution repaint arrives.
        desktop.still("english-general", presented("en"))

        def first_letter(data):
            # Appearance, Display and Mouse & Touchpad precede Power.
            # The first eight destinations alone used to give two results.
            with Image.open(io.BytesIO(data)) as frame:
                return has_power_badge(frame, (256, 407, 284, 435))

        desktop.act(key("Ctrl+F"), enter("p"))
        desktop.capture("english-first-letter", first_letter)

        def sound_result(data, prefix=False):
            with Image.open(io.BytesIO(data)) as frame:
                def ink(box):
                    lo, hi = frame.crop(box).convert("L").getextrema()
                    return hi - lo > 65

                # Require two separate lines, the red Sound badge and
                # no following result. A centered page title fails this.
                badge = frame.crop((257, 285, 283, 311)).convert("RGB")
                colors = badge.getcolors(badge.width * badge.height)
                red = sum(n for n, (r, g, b) in colors if r - max(g, b) > 90)
                complete = (ink((335, 239, 341, 252)) and not ink((347, 239, 380, 252))
                            if prefix else ink((366, 239, 372, 252)))
                return (complete and red > 150 and ink((293, 284, 350, 293))
                        and ink((293, 303, 395, 313)) and not ink((293, 325, 392, 350)))

        # English and translated captions must lead to the same result.
        # Keep the English query across a language change, then replace
        # it with the German prefix without leaving the field.
        caption = (293, 301, 454, 314)
        desktop.act(key("Ctrl+F"), enter("output volume"))
        english = desktop.still("setting-en", sound_result)
        switch("de_DE", "Einstellungen")
        translated = changed(english, caption, 3)
        localized = desktop.still("setting-de", lambda data: sound_result(data) and translated(data))
        desktop.act(key("Ctrl+A"), enter("ausgangs"))
        different = changed(localized, caption, 1)
        desktop.still("setting-prefix-de", lambda data:
                      sound_result(data, prefix=True) and not different(data))
        switch("en_US", "Settings")
        desktop.act(key("Ctrl+F"), enter("darstel"))
        desktop.capture("english-query", presented("en", searching=True))
        switch("de_DE", "Einstellungen")
        german = desktop.capture("german-query", presented("de", searching=True))
        # Finish the same query without refocusing or replacing its prefix.
        desktop.act(enter("lung"), key("Enter"))
        different = changed(german, page, 5)
        appearance = desktop.capture("german-appearance", lambda data:
                                     presented("de")(data) and different(data))
        # Leave one digit missing. Translating a pending form must not
        # reload it, reset its focus or silently turn Save back on.
        def schedule(data, invalid):
            with Image.open(io.BytesIO(data)) as frame:
                # In Appearance the top field overlaps a color sample.
                # Require digits in both rows before treating it as open.
                for y in (406, 507):
                    field = frame.crop((689, y - 10, 737, y + 10)).convert("L")
                    lo, hi = field.getextrema()
                    if hi - lo <= 85:
                        return False
                message = frame.crop((505, 545, 750, 562)).convert("RGB")
                pixels = (message.getpixel((x, y)) for x in range(message.width)
                          for y in range(message.height))
                return any(r - max(g, b) > 65 for r, g, b in pixels) == invalid

        away = dict(action="pointer", x=140, y=120)
        desktop.act(click(732, 596), away)
        opened = changed(appearance, page, 4)
        desktop.capture("schedule-de", lambda frame: opened(frame) and schedule(frame, False))
        desktop.act(click(714, 406), key("BackSpace"), away)
        wait_until(lambda: schedule(desktop.screenshot(), True), "Incomplete time did not invalidate")
        pause(0.4)
        draft = desktop.capture("incomplete-de", lambda frame: schedule(frame, True))
        switch("tr_TR", "Ayarlar")
        warning = changed(draft, (505, 545, 797, 562), 2)
        translated = desktop.capture("incomplete-tr", lambda frame:
                                     presented("tr")(frame) and schedule(frame, True) and warning(frame))
        # Hover fades can shift the entire field's luminance slightly.
        # A replaced digit changes a stroke by at least the ink threshold.
        def digits(data):
            def value(frame):
                with Image.open(io.BytesIO(frame)) as image:
                    return image.crop((689, 396, 737, 416)).convert("L")
            return ImageChops.difference(value(draft), value(data)).getextrema()[1] > 85

        if digits(translated):
            raise RuntimeError("Language change altered a partial time")
        desktop.act(enter("5"))
        desktop.capture("completed-tr", lambda frame: digits(frame) and schedule(frame, False))
        desktop.act(key("Escape"))
        turkish = desktop.capture("turkish-appearance", lambda frame:
                                  presented("tr")(frame) and not schedule(frame, False))
        if prefs.read_bytes() != original:
            raise RuntimeError("Language change committed a schedule draft")
        desktop.act(key("Ctrl+F"), enter("genel"), key("Enter"))
        general = desktop.capture("turkish-general", changed(turkish, page, 5))
        # English queries remain usable on a translated desktop.
        desktop.act(key("Ctrl+F"), enter("appearance"), key("Enter"))
        again = desktop.capture("english-alias", changed(general, page, 5))
        if changed(turkish, page, 1)(again):
            raise RuntimeError("English query opened a different page")
        switch("fr_FR", "Settings")
        desktop.capture("fallback", presented("en"))
        # The last page contains one interface whose raw name is also a
        # catalog key. Only its state and explanatory text may change.
        opened = time.monotonic()
        desktop.act(key("Ctrl+F"), enter("network"), key("Enter"))

        def network(data, pages):
            with Image.open(io.BytesIO(data)) as frame:
                def ink(rect):
                    lo, hi = frame.crop(rect).convert("L").getextrema()
                    return hi - lo > 85
                return (has_network_overview(frame) and ink((513, 319, 567, 338))
                        and ink((513, 379, 567, 398)) == ("n" in pages)
                        and ink((727, 481, 801, 505)) == ("n" in pages)
                        and ink((547, 481, 632, 505)) == ("p" in pages))

        desktop.capture("network-first", lambda data: network(data, "n"))
        desktop.act(key("PageDown"))
        desktop.capture("network-second", lambda data: network(data, "pn"))
        desktop.act(key("PageDown"))
        previous = desktop.capture("network-last", lambda data: network(data, "p"))
        for code, title, language in (("de_DE", "Einstellungen", "de"),
                                      ("tr_TR", "Ayarlar", "tr")):
            switch(code, title)
            state = changed(previous, (933, 319, 1019, 341), 2)
            detail = changed(previous, (512, 342, 696, 363), 2)
            caption = changed(previous, (512, 245, 742, 263), 2)
            current = desktop.capture("network-" + language, lambda data:
                                      presented(language)(data) and network(data, "p")
                                      and state(data) and detail(data) and caption(data))
            if changed(previous, (512, 319, 604, 339), 1)(current):
                raise RuntimeError("Translation changed a literal interface name")
            previous = current
        def verify_reads(manual):
            # Only the initial read, F5 and the regular three-second
            # samples are allowed. Paging and translation do not refresh.
            rows = calls.read_text().splitlines()
            limit = 1 + manual + int((time.monotonic() - opened) / 3)
            if rows != ["read"] * len(rows) or not 1 + manual <= len(rows) <= limit:
                raise RuntimeError(f"Unexpected Network reads: {rows} (limit {limit})")

        verify_reads(0)

        def unreadable(data):
            with Image.open(io.BytesIO(data)) as frame:
                def ink(rect):
                    lo, hi = frame.crop(rect).convert("L").getextrema()
                    return hi - lo > 65
                # An error must replace both cards and all data rows.
                # Refresh returns only when the helper has finished.
                return (not has_network_overview(frame) and ink((512, 245, 826, 270))
                        and not ink((512, 314, 930, 428)) and ink((887, 480, 998, 505)))

        addresses = helpers / "addresses"
        addresses.write_text("Display UP 192.0.2.8/24\nbad UP malformed\n")
        desktop.still("network-invalid", unreadable)
        verify_reads(0)
        addresses.write_text("Display UP 192.0.2.8/24\n")
        desktop.act(key("F5"))
        restored = desktop.still("network-recovered", lambda data: network(data, ""))
        verify_reads(1)
        # The window is still in Turkish. Compare the detail area with
        # each previous visit. Without the spelling for Ağ, "ag" can
        # match the English title of Language & Keyboard first.
        different = changed(again, page, 1)
        desktop.act(key("Ctrl+F"), enter("gorunum"), key("Enter"))
        desktop.still("appearance-keyboard-tr", lambda data:
                      presented("tr")(data) and not different(data))
        reads = calls.read_text().splitlines()
        different = changed(restored, page, 1)
        desktop.act(key("Ctrl+F"), enter("ag"), key("Enter"))
        desktop.still("network-keyboard-tr", lambda data:
                      presented("tr")(data) and network(data, "") and not different(data)
                      and len(calls.read_text().splitlines()) > len(reads))
        verify_reads(2)
        if prefs.read_bytes() != original:
            raise RuntimeError("Translation changed unrelated preferences")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings failed during translation review")
        wait_until(lambda: not desktop.windows(), "Translated window leaked")
    print("Verified live translations, search, focus, schedule draft, fallback and network identity")


def language_editor(client, desktop, env, root, dark, changed):
    """Exercise real locale and XKB helpers with a temporary home and no system writes."""
    from PIL import Image

    if "language" not in subprocess.check_output(
            [client, "--list-native-pages"], env=env, text=True).splitlines():
        raise RuntimeError("Build Settings with sdk-preferences")
    installed = subprocess.check_output(["locale", "-a"], text=True, env=env)
    if "de_de.utf8" not in installed.lower().replace("utf-8", "utf8").splitlines():
        raise RuntimeError("Install the de_DE.UTF-8 locale on the review host")
    subprocess.run(["xkbcli", "compile-keymap", "--layout", "fr"],
                   env=env, timeout=10, check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["xkbcli", "compile-keymap", "--layout", "tr", "--variant", "f"],
                   env=env, timeout=10, check=True, stdout=subprocess.DEVNULL)
    prefs = root / ".config/finn/settings"
    locale = prefs.with_name("locale.conf")
    prefix = f"dark={int(dark)}\n# keep\ncustom=retained\n"
    # A second pair with extra Unicode spaces must not select Turkish F.
    unrelated = "\u3000kb_layout=tr\nkb_variant\u00a0=f\n"
    base = prefix + "kb_layout=us\nkb_variant=intl\n" + unrelated
    keep = prefix + unrelated
    prefs.write_text(base)
    # These spaces are part of the key. Saving a new language must
    # preserve the unrelated entries, including their exact spelling.
    other = "# keep\nLC_TIME=C\n\u00a0LANG=en_US.UTF-8\nLC_ALL\u202f=tr_TR.UTF-8\n"
    original = other + "LANG=en_US.UTF-8\nLC_ALL=en_US.UTF-8\n"
    locale.write_text(original)

    def key(chord):
        return dict(action="key", chord=chord)

    def ink(data, rect):
        with Image.open(io.BytesIO(data)) as image:
            low, high = image.crop(rect).convert("L").getextrema()
        return high - low > 85

    def overview(data):
        # Read the full Settings link inside the label. The edges of
        # Cancel and Save can otherwise pass for this text in a draft.
        return (ink(data, (906, 482, 976, 506)) and ink(data, (721, 534, 747, 546))
                and ink(data, (513, 238, 672, 256)))

    def picker(name):
        return desktop.still(name, lambda frame: not overview(frame) and
                             ink(frame, (575, 528, 682, 550)) and
                             ink(frame, (510, 302, 707, 325)))

    def reopen(name):
        # No intervening click or Tab. Space must reach the row that
        # opened the editor. Leaving again must keep both files intact.
        before = locale.read_bytes(), prefs.read_bytes()
        desktop.act(key("Space"))
        picker(name + "-reopened")
        desktop.act(key("Escape"))
        desktop.still(name + "-returned", overview)
        if (locale.read_bytes(), prefs.read_bytes()) != before:
            raise RuntimeError(f"{name} keyboard navigation changed preferences")

    def choose(name, y, word):
        desktop.form_action(click(668, y))
        options = picker(name + "-options")
        desktop.act(dict(action="type", text=word), key("Enter"))
        return desktop.still(name + "-draft", changed(options, (799, 530, 1000, 549), 35))

    def conflict(name, draft):
        desktop.form_action(click(888, 539))
        warning = changed(draft, (505, 570, 797, 596), 2)
        # A fast rejection can skip the busy frame. The draft's Save
        # ring must still be gone before Enter can activate it again.
        unfocused = changed(draft, (818, 517, 967, 524), 25)
        desktop.still(name, lambda frame: warning(frame) and unfocused(frame) and
                      ink(frame, (725, 603, 808, 629)))

    # The compositor captures the 800×500 client at the same logical
    # position at both scales. All five notices occupy this strip.
    notice = (552, 618, 722, 642)

    def confirmation(data):
        from PIL import ImageChops

        if not ink(data, notice) or not overview(data):
            return False
        with Image.open(io.BytesIO(data)) as image:
            red, green, blue = image.crop((480, 618, 566, 642)).convert("RGB").split()
        excess = ImageChops.subtract(green, ImageChops.lighter(red, blue))
        # Require a cluster, so one JPEG artifact cannot stand in for the dot.
        return sum(excess.histogram()[45:]) >= 8

    def submit(name, path, expected):
        desktop.act(key("Space" if name in ("language", "layout-sample") else "Enter"))
        wait_until(lambda: path.read_text() == expected, f"{name} save did not match")
        # The short confirmation can arrive before the locale watcher
        # updates the window title. Check the text and the green success
        # dot on the overview while the confirmation is visible.
        wait_until(lambda: confirmation(desktop.screenshot()),
                   f"Missing {name} save confirmation")
        if name == "language":
            desktop.expect(title="Einstellungen", app="finn-settings-native", focused=True)
        # Keep the saved frame comparable even on a slower compositor.
        # Wait for both the German sidebar title and the clear notice area.
        return desktop.still(name + "-saved", lambda frame:
                             overview(frame) and ink(frame, (327, 200, 360, 218)) and
                             not ink(frame, notice))

    def general(data, *, long):
        # The full US International caption takes the available width.
        # The localized Turkish F label fits near the chevron.
        return (not overview(data) and ink(data, (512, 303, 670, 325))
                and ink(data, (931, 303, 990, 325))
                and ink(data, (812, 303, 892, 325)) == long)

    # The keyboard watcher also notices layout changes. Require a
    # fresh locale query for each explicit Refresh, then let the real
    # tool report the installed languages.
    import shutil

    locale_tool = shutil.which("locale", path=env.get("PATH"))
    if not locale_tool:
        raise RuntimeError("Missing locale helper")
    helpers = root / "language-tools"
    helpers.mkdir()
    reads = helpers / "locale.log"
    reads.touch()
    probe = helpers / "locale"
    probe.write_text('#!/bin/sh\nif [ "$#" = 1 ] && [ "$1" = -a ]; then\n'
                     '    echo read >> "$0.log"\nfi\nexec "$REAL_LOCALE" "$@"\n')
    probe.chmod(0o700)
    private = dict(env, REAL_LOCALE=os.path.abspath(locale_tool),
                   PATH=str(helpers) + os.pathsep + env.get("PATH", os.defpath))
    with process([client, "--page=general"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.still("keyboard-general", lambda data: general(data, long=True))
        desktop.form_action(click(955, 313))
        desktop.still("language", overview)
        # Read a different layout and then restore the original one,
        # without tabbing back to Refresh or editing either file.
        desktop.form_action(key("Shift+Tab"), key("Shift+Tab"))

        def refresh_focused(frame):
            return overview(frame) and focus_ring(frame, (874, 473, 998, 481))

        initial = desktop.still("language-refresh", refresh_focused)
        other_layout = changed(initial, (514, 310, 721, 338), 2)
        for name, text, different in (("alternate", keep + "kb_layout=fr\nkb_variant=\n", True),
                                      ("original", base, False)):
            prefs.write_text(text)
            stamp = prefs.stat().st_mtime_ns, locale.stat().st_mtime_ns
            before = reads.read_bytes()
            desktop.act(key("Space"))
            wait_until(lambda: reads.read_bytes() != before, f"Missing {name} locale refresh")
            desktop.still("language-refresh-" + name, lambda d:
                          refresh_focused(d) and other_layout(d) == different)
            if reads.read_bytes() != before + b"read\n":
                raise RuntimeError("Unexpected number of locale reads during Refresh")
            if (prefs.read_text() != text or locale.read_text() != original or
                    stamp != (prefs.stat().st_mtime_ns, locale.stat().st_mtime_ns)):
                raise RuntimeError("Refresh rewrote a language preference")

        # Reach the next layout without tabbing through paging controls.
        # The first page starts with US, UK, German and French.
        desktop.form_action(click(668, 317))
        first = picker("layout-key-options")
        previous = (576, 485, 690, 506)
        following = (851, 485, 939, 506)
        fourth = changed(first, (604, 418, 907, 420), 18)
        desktop.act(*(key("Down") for _ in range(4)))
        at_edge = desktop.still("layout-key-fourth", lambda d: fourth(d) and not ink(d, previous))
        desktop.act(key("Down"))
        desktop.still("layout-key-fifth", lambda d: ink(d, previous) and ink(d, following))
        desktop.act(key("End"))
        desktop.still("layout-key-end", lambda d: ink(d, previous) and not ink(d, following))
        desktop.act(key("Home"))
        desktop.still("layout-key-home", lambda d: not ink(d, previous) and ink(d, following))
        desktop.act(*(key("Down") for _ in range(4)))
        desktop.still("layout-key-fifth-again", lambda d: ink(d, previous) and ink(d, following))
        desktop.act(key("Up"))
        desktop.still("layout-key-back", lambda d: not ink(d, previous) and fourth(d))
        desktop.act(key("Space"))
        desktop.still("layout-key-draft", changed(at_edge, (799, 530, 1000, 549), 35))
        desktop.form_action(key("Shift+Tab"))
        desktop.still("layout-cancel-focus", lambda d: focus_ring(d, (528, 518, 734, 525)))
        desktop.act(key("Space"))
        desktop.still("layout-key-cancelled", overview)
        if prefs.read_text() != base or locale.read_text() != original:
            raise RuntimeError("Keyboard navigation or cancellation changed the layout")

        # The test field must never redirect typing to sidebar search.
        desktop.form_action(click(633, 437), dict(action="type", text="qwertz"))
        # A final pixel of window animation also changes this area. Wait
        # for the sample's clear icon to appear and the hint to disappear.
        def has_sample(frame):
            return (ink(frame, (1001, 428, 1023, 446)) and
                    ink(frame, (514, 430, 561, 444)) and
                    not ink(frame, (594, 429, 691, 445)))

        typed = desktop.still("layout-test", has_sample)
        if not all(ink(typed, (254, y, 284, y + 20)) for y in (330, 608)):
            raise RuntimeError("Keyboard sample filtered the sidebar")

        # Both regions use English labels. Only the saved value should
        # change, without reloading the page or clearing the sample.
        preferred = changed(typed, (514, 258, 715, 279), 1)
        region = original.replace("en_US", "en_GB")
        locale.write_text(region)
        desktop.still("language-region", lambda frame:
                      overview(frame) and has_sample(frame) and preferred(frame))
        if locale.read_text() != region or prefs.read_text() != base:
            raise RuntimeError("Observing the language changed a preference")

        # Replace both saved keyboard fields while the typing sample has
        # focus. The active seat remains available throughout the probe.
        layout = changed(typed, (514, 318, 731, 339), 2)
        variant = changed(typed, (514, 378, 731, 399), 2)
        alternate = keep + "kb_layout=tr\nkb_variant=f\n"
        prefs.write_text(alternate)
        desktop.still("keyboard-live", lambda frame: overview(frame) and
                      has_sample(frame) and layout(frame) and variant(frame))
        if prefs.read_text() != alternate or locale.read_text() != region:
            raise RuntimeError("Observing a keyboard changed a preference")
        prefs.write_text(base)
        desktop.still("keyboard-returned", lambda frame: overview(frame) and
                      has_sample(frame) and not layout(frame) and not variant(frame))

        # The sample and filter clear buttons must return focus to their
        # own field. Neither may dismiss the page or submit the draft.
        before = locale.read_bytes(), prefs.read_bytes()
        desktop.form_action(key("Tab"), key("Space"))
        desktop.still("language-clear-test", lambda d: overview(d) and not has_sample(d)
                      and ink(d, (594, 429, 691, 445)))
        desktop.form_action(click(668, 317))
        picker("layout-pages")
        desktop.act(dict(action="type", text="uk"))
        desktop.still("language-filter-typed", lambda d: ink(d, (999, 265, 1026, 280)))
        desktop.form_action(key("Tab"), key("Space"))
        desktop.still("language-clear-filter", lambda d: not ink(d, previous)
                      and ink(d, following) and not ink(d, (999, 265, 1026, 280)))
        desktop.form_action(*(key("Down") for _ in range(4)), key("Tab"))
        desktop.still("layout-page-next", lambda d: focus_ring(d, (790, 477, 996, 484)))
        desktop.act(key("Space"))
        desktop.still("layout-page-middle", lambda d: ink(d, previous) and ink(d, following))
        desktop.form_action(key("Shift+Tab"))
        desktop.still("layout-page-previous", lambda d: focus_ring(d, (528, 477, 734, 484)))
        desktop.act(key("Space"))
        desktop.still("layout-page-first", lambda d: not ink(d, previous) and ink(d, following))
        desktop.act(key("Escape"))
        desktop.still("language-pages-cancelled", overview)
        if (locale.read_bytes(), prefs.read_bytes()) != before:
            raise RuntimeError("Clearing fields or paging rewrote a language preference")

        # Wait for a watcher tick during an edit. A fresh title must
        # not authorize the old picker to overwrite the new locale.
        draft = choose("language-stale", 257, "deutsch")
        external = original.replace("en_US", "tr_TR")
        locale.write_text(external)
        desktop.expect(title="Ayarlar", app="finn-settings-native", focused=True)
        conflict("language-conflict", draft)
        if locale.read_text() != external:
            raise RuntimeError("A stale language edit replaced a newer preference")
        desktop.act(key("Escape"))
        # "Türkçe" is shorter than the previous English region.
        desktop.still("language-cancelled", lambda frame:
                      overview(frame) and ink(frame, (514, 259, 551, 278)) and
                      not ink(frame, (570, 259, 689, 278)))
        reopen("language-cancel")
        # Compare the restored value with the original unfocused row.
        desktop.act(key("Tab"))
        locale.write_text(original)
        desktop.expect(title="Settings", app="finn-settings-native", focused=True)
        desktop.still("language-restored", lambda frame: overview(frame) and not preferred(frame))
        choose("language", 257, "deutsch")  # Native name in an English session
        expected_locale = other + "LANG=de_DE.UTF-8\nLC_ALL=de_DE.UTF-8\n"
        submit("language", locale, expected_locale)
        reopen("language-save")
        if prefs.read_text() != base:
            raise RuntimeError("Language save changed keyboard preferences")
        # Only the translated label "Französisch" can satisfy this query.
        choose("layout", 317, "franz")
        desktop.act(key("Escape"))
        desktop.still("layout-cancelled", overview)
        if prefs.read_text() != base:
            raise RuntimeError("Cancelled keyboard edit was saved")
        choose("layout-sample", 317, "azerty")
        submit("layout-sample", prefs, keep + "kb_layout=fr\nkb_variant=\n")
        choose("layout-retry", 317, "turk")  # English lookup still works
        standard = keep + "kb_layout=tr\nkb_variant=\n"
        submit("layout", prefs, standard)
        reopen("layout-save")
        draft = choose("variant", 377, "turk")
        external = standard.replace("\nkb_layout=tr", "\nkb_layout=de")
        prefs.write_text(external)
        # Prove two preference checks have run with the picker open.
        # The layout must still be compared to the one we started on.
        locale.write_text(original)
        desktop.expect(title="Settings", app="finn-settings-native", focused=True)
        locale.write_text(expected_locale)
        desktop.expect(title="Einstellungen", app="finn-settings-native", focused=True)
        conflict("layout-conflict", draft)
        if prefs.read_text() != external:
            raise RuntimeError("A stale variant replaced a newer layout")
        desktop.form_action(click(765, 616))
        desktop.still("layout-refreshed", overview)
        choose("layout-again", 317, "turk")
        submit("layout-again", prefs, standard)
        choose("variant-retry", 377, "turk")
        saved = standard.replace("kb_variant=", "kb_variant=f")
        submit("variant", prefs, saved)
        reopen("variant-save")
        desktop.form_action(click(890, 186))
        before = desktop.still("keyboard-back", lambda data: general(data, long=False))
        prefs.write_text(base)
        desktop.still("keyboard-caption", lambda data: general(data, long=True))
        desktop.act(key("F5"))
        desktop.still("keyboard-reload", lambda data: general(data, long=True))
        if prefs.read_text() != base:
            raise RuntimeError("General changed the external keyboard preference")
        prefs.write_text(saved)
        desktop.act(key("F5"))
        different = changed(before, (808, 300, 992, 326), 1)
        desktop.still("keyboard-restored", lambda data: general(data, long=False) and not different(data))
        if locale.read_text() != expected_locale or prefs.read_text() != saved:
            raise RuntimeError("Unexpected language or keyboard preferences after returning")
        (desktop.destination / "saved-language.txt").write_text(
            locale.read_text() + prefs.read_text())
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings failed during the language review")
        wait_until(lambda: not desktop.windows(), "Language window leaked")
    print("Verified live language, keyboard test, layout, variant, cancel and stale edit rejection")
    print("Verified keyboard reopening after cancel and after saving each preference")
    print("Verified arrow navigation across layout pages, Home, End and cancellation")
    print("Observed all five save confirmations and their dismissal")


def wallpaper_editor(client, desktop, env, root, dark, pause, changed, assets):
    """Review the chooser against the original assets without using a real home."""
    from PIL import Image, ImageStat
    import shutil

    decoder = shutil.which("dwebp", path=env["PATH"])
    if not decoder:
        raise RuntimeError("Wallpaper review needs dwebp on PATH")
    # Count calls to the real decoder. Reusing a preview and decoding it
    # again produce identical frames.
    tools = root / "gallery-tools"
    tools.mkdir()
    calls = tools / "calls"
    wrapper = tools / "dwebp"
    wrapper.write_text(f"#!{sys.executable}\nimport os, sys\n"
                       f"with open({str(calls)!r}, 'ab') as out:\n"
                       "    out.write(b'+')\n"
                       f"os.execv({decoder!r}, [{decoder!r}, *sys.argv[1:]])\n")
    wrapper.chmod(0o700)
    env = dict(env, PATH=str(tools) + os.pathsep + env["PATH"])

    def check_decodes(count, operation):
        actual = calls.stat().st_size if calls.exists() else 0
        if actual != count:
            raise RuntimeError(f"Expected {count} decoder calls after {operation}, got {actual}")

    gallery = root / ".local/share/finn/wallpapers"
    gallery.mkdir(parents=True)
    for name in ["dark", "default", "dunes"]:
        path = gallery / f"{name}.webp"
        shutil.copyfile(assets / path.name, path)
        os.utime(path, (100, 100))
    invalid = gallery / "z-invalid.webp"
    invalid.write_bytes(b"unreadable")
    os.utime(invalid, (100, 100))
    prefs = root / ".config/finn/settings"
    initial = (f"dark={int(dark)}\ncustom=retained\nwallpaper={gallery}/default.webp\n"
               "lock_wallpaper=/previous.webp\ndim_wallpaper_in_dark_mode=1\n")
    prefs.write_text(initial)

    def thumbnails(data):
        # All three tiles must contain the actual previews. A title, a
        # loading indicator or an unavailable placeholder is insufficient.
        with Image.open(io.BytesIO(data)) as frame:
            regions = [ImageStat.Stat(frame.crop((x - 68, 327, x + 68, 396)).convert("RGB"))
                       for x in (587, 765, 943)]
        black, white, dunes = regions
        return (black.mean[0] < 105 and max(black.stddev) > 20 and white.mean[0] > 175
                and max(white.stddev) > 10 and 90 < dunes.mean[0] < 225
                and max(dunes.stddev) > 25)

    def values():
        return dict(line.split("=", 1) for line in prefs.read_text().splitlines() if "=" in line)

    def verify(expected, name):
        wait_until(lambda: values() == expected, "Incorrect wallpaper settings")
        if len(prefs.read_text().splitlines()) != len(expected):
            raise RuntimeError("Duplicate or missing preference keys")
        content = prefs.read_text().replace(str(gallery), "GALLERY").replace(str(root), "HOME")
        (desktop.destination / name).write_text(content)
        wait_until(lambda: not thumbnails(desktop.screenshot()), "Gallery did not close")
        pause(0.3)

    def open_gallery(label):
        desktop.act(click(934, 596))
        return desktop.still(label, thumbnails)

    def keys(*chords):
        desktop.act(*(dict(action="key", chord=chord) for chord in chords))

    original = values()
    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(0.5)
        first = open_gallery("gallery")
        check_switch_descriptions(first, 508)
        check_decodes(3, "opening the gallery")
        gone = changed(first, (854, 323, 1018, 398), 55)

        def unreadable(frame):
            with Image.open(io.BytesIO(frame)) as image:
                ink = ImageStat.Stat(image.crop((506, 540, 690, 566)).convert("L"))
            return ink.stddev[0] > 6 and not thumbnails(frame) and gone(frame)

        # Backward from a fresh gallery reaches Options, Dim and Next.
        # The unavailable photo on page two leaves focus on Refresh,
        # with Previous as the next enabled button.
        keys("Shift+Tab", "Shift+Tab", "Shift+Tab", "Space")
        desktop.still("gallery-key-next", unreadable)
        keys("Tab", "Space")
        desktop.still("gallery-key-previous", thumbnails)
        check_decodes(3, "paging with Space")
        keys("PageDown")
        desktop.still("unreadable", unreadable)
        desktop.act(click(585, 356), click(910, 596))
        pause(0.4)
        if prefs.read_text() != initial:
            raise RuntimeError("An unavailable preview was selectable")
        desktop.act(dict(action="key", chord="PageUp"))
        desktop.still("gallery-return", thumbnails)
        check_decodes(3, "revisiting the unchanged page")

        # Rewrite the first file in place while its page is hidden. Even
        # the path, inode, size and mtime are the same after this edit.
        desktop.act(dict(action="key", chord="PageDown"))
        desktop.still("away", unreadable)
        night = gallery / "dark.webp"
        with night.open("r+b") as out:
            out.write(b"gone")
        os.utime(night, (100, 100))
        desktop.act(dict(action="key", chord="PageUp"))
        replaced = changed(first, (519, 327, 655, 396), 20)
        neighbors = changed(first, (697, 327, 1011, 396), 5)
        desktop.still("stale-tile", lambda data: replaced(data) and not neighbors(data))
        desktop.act(click(585, 356), click(910, 596))
        pause(0.4)
        if prefs.read_text() != initial:
            raise RuntimeError("A changed file was still selectable")
        check_decodes(3, "revisiting a page with an invalid header")
        with night.open("r+b") as out:
            out.write(b"RIFF")
        os.utime(night, (100, 100))
        desktop.act(dict(action="key", chord="F5"))
        desktop.still("after-refresh", thumbnails)
        check_decodes(6, "refreshing the gallery")
        desktop.act(click(943, 360), dict(action="key", chord="Escape"))
        wait_until(lambda: not thumbnails(desktop.screenshot()), "Escape did not close gallery")
        if prefs.read_text() != initial:
            raise RuntimeError("Cancelled wallpaper edit was saved")
        open_gallery("gallery-reopened")
        check_decodes(9, "closing and reopening the editor")
        desktop.act(click(768, 288), click(585, 356), click(997, 506))
        save_area = (790, 582, 1004, 606)
        enabled = changed(first, save_area, 38)
        dim_changed = changed(first, (971, 497, 1016, 519), 25)
        desktop.still("lock-draft", lambda data: enabled(data) and dim_changed(data))
        # Preview the selected lock photo. Back must return to Preview
        # with the draft intact and leave Save one Tab away.
        keys("Tab", "Space")
        desktop.still("gallery-key-preview", lambda d: not thumbnails(d) and gone(d))
        keys("Space")
        desktop.still("gallery-key-back", lambda d: thumbnails(d) and enabled(d) and dim_changed(d))
        if prefs.read_text() != initial:
            raise RuntimeError("Returning from the wallpaper preview saved a draft")
        keys("Tab", "Space")
        separate = dict(original, lock_wallpaper=str(gallery / "dark.webp"),
                        dim_wallpaper_in_dark_mode="0")
        verify(separate, "wallpaper-lock.txt")
        desktop.act(dict(action="key", chord="Enter"))
        desktop.still("gallery-lock-saved", thumbnails)
        desktop.act(click(944, 355))
        desktop.still("desktop-draft", enabled)
        desktop.act(click(912, 596))
        desktop_only = dict(separate, wallpaper=str(gallery / "dunes.webp"))
        verify(desktop_only, "wallpaper-desktop.txt")
        open_gallery("gallery-desktop-saved")
        desktop.act(click(943, 286), click(765, 360))
        desktop.still("both-draft", enabled)
        external = prefs.read_text().replace("dim_wallpaper_in_dark_mode=0",
                                             "dim_wallpaper_in_dark_mode=1")
        prefs.write_text(external)
        desktop.act(click(911, 596), dict(action="pointer", x=755, y=242))
        desktop.still("wallpaper-conflict", lambda data: thumbnails(data) and form_error(data))
        if prefs.read_text() != external:
            raise RuntimeError("Stale wallpaper edit replaced new preferences")
        desktop.act(dict(action="key", chord="F5"))
        desktop.still("gallery-refreshed", lambda data: thumbnails(data) and not form_error(data))
        desktop.act(click(943, 286), click(765, 360))
        desktop.still("gallery-retry", enabled)
        # The refreshed draft reviewed dimming enabled. Check a second
        # conflict without Refresh, then retry the same draft with Enter.
        reviewed = prefs.read_text()
        concurrent = reviewed.replace("dim_wallpaper_in_dark_mode=1",
                                      "dim_wallpaper_in_dark_mode=0")
        if reviewed == concurrent:
            raise RuntimeError("Missing dimming override in wallpaper fixture")
        prefs.write_text(concurrent)
        desktop.act(click(911, 596))
        desktop.still("gallery-retry-error", lambda data: thumbnails(data) and form_error(data))
        if prefs.read_text() != concurrent:
            raise RuntimeError("Retry ignored changed wallpaper preferences")
        prefs.write_text(reviewed)
        desktop.act(dict(action="key", chord="Enter"))
        verify(dict(original, lock_wallpaper=""), "wallpaper-saved.txt")

        # Installed Settings keeps the two active paths even when they
        # are not in a scanned directory. Put them on separate pages.
        extra = gallery / "w-sample.webp"
        shutil.copyfile(assets / "default.webp", extra)
        os.utime(extra, (100, 100))
        folder = root / "active"
        folder.mkdir()
        shore, night = folder / "shore.webp", folder / "night.webp"
        shutil.copyfile(assets / "dunes.webp", shore)
        shutil.copyfile(assets / "dark.webp", night)
        active = dict(original, wallpaper=str(shore), lock_wallpaper=str(night))
        prefs.write_text("".join(f"{k}={v}\n" for k, v in active.items()))

        def current(data, lock=False):
            with Image.open(io.BytesIO(data)) as image:
                preview = ImageStat.Stat(image.crop((519, 327, 655, 396)).convert("RGB"))
                if lock:
                    return preview.mean[0] < 105 and max(preview.stddev) > 20 and not thumbnails(data)
                last = ImageStat.Stat(image.crop((875, 327, 1011, 396)).convert("RGB"))
                return preview.mean[0] > 175 and max(preview.stddev) > 10 and max(last.stddev) > 25

        desktop.act(click(934, 596))
        home = desktop.still("active-desktop", current)
        desktop.act(click(768, 288))
        locked = desktop.still("active-lock", lambda data: current(data, lock=True))
        # Shore and Night are on different pages. The current photo name
        # changes with the target and stays in the heading while paging.
        caption = (502, 245, 616, 262)
        if not changed(home, caption, 3)(locked):
            raise RuntimeError("Switching screens did not change the current photo name")
        desktop.act(dict(action="key", chord="Home"))
        away = desktop.still("first", thumbnails)
        desktop.act(dict(action="key", chord="End"))
        back = desktop.still("last", lambda data: current(data, lock=True))
        if any(changed(locked, caption, 2)(page) for page in (away, back)):
            raise RuntimeError("Paging lost the active lock screen name")
        desktop.act(click(585, 288))
        returned = desktop.still("active-return", current)
        if changed(home, caption, 2)(returned):
            raise RuntimeError("Returning to Desktop lost its wallpaper name")
        desktop.act(click(943, 286), click(943, 360))
        draft = desktop.still("active-draft", lambda data: current(data) and enabled(data))
        # The image is still Shore. Its status changes from Current to
        # Selected because the lock screen is waiting for a change.
        if not changed(home, (502, 245, 546, 262), 3)(draft):
            raise RuntimeError("A pending choice looked like the active wallpaper")
        if values() != active:
            raise RuntimeError("A wallpaper draft changed the active pair")
        # Replace the previewed file, at the same path and byte length.
        newer = folder / "replacement.webp"
        shutil.copyfile(shore, newer)
        newer.replace(shore)
        desktop.act(click(911, 596), dict(action="pointer", x=755, y=242))
        desktop.still("active-replaced", lambda data: current(data) and form_error(data))
        if values() != active:
            raise RuntimeError("Replaced picture was applied without a new preview")
        desktop.act(dict(action="key", chord="F5"))
        desktop.still("active-refreshed", lambda data: current(data) and not form_error(data))
        desktop.act(click(943, 286), click(943, 360))
        desktop.still("active-retry", lambda data: current(data) and enabled(data))
        desktop.act(click(911, 596))
        verify(dict(active, lock_wallpaper=""), "wallpaper-active.txt")
        wait_until(lambda: not current(desktop.screenshot()), "Active gallery remained open")

        # The old width-only resize produced 384x683, too tall for a
        # bounded preview. Check the actual crop before selecting it.
        portrait = folder / "portrait.webp"
        sample = Image.new("RGB", (270, 480), (12, 192, 160))
        sample.paste((241, 77, 66), (100, 0, 151, 480))
        sample.save(portrait, lossless=True)
        source = portrait.read_bytes()
        tall = dict(active, wallpaper=str(portrait), lock_wallpaper="")
        prefs.write_text("".join(f"{k}={v}\n" for k, v in tall.items()))

        def striped(data):
            with Image.open(io.BytesIO(data)) as image:
                rgb = image.convert("RGB")
                r, g, _ = rgb.getpixel((935, 358))
                left, right = [rgb.getpixel((x, 358)) for x in (889, 1000)]
                return r - g > 100 and all(g - r > 120 for r, g, _ in (left, right))

        desktop.act(click(934, 596))
        desktop.still("portrait", striped)
        desktop.act(click(768, 288), click(943, 360))
        desktop.still("portrait-draft", lambda data: striped(data) and enabled(data))
        desktop.act(click(911, 596))
        verify(dict(tall, lock_wallpaper=str(portrait)), "wallpaper-portrait.txt")
        wait_until(lambda: not striped(desktop.screenshot()), "Portrait gallery remained open")
        if portrait.read_bytes() != source:
            raise RuntimeError("Choosing a portrait changed the original file")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Wallpaper editor exited abnormally")
        wait_until(lambda: not desktop.windows(), "Wallpaper window leaked")
    print("Verified portrait and landscape previews, paging, active paths, both targets, cancellation and stale edits")
    print("Verified Space on Next, Previous, Preview, Back and Save in Wallpaper")


def wallpaper_sample(rgb, dim, scheme):
    if not scheme or not dim:
        return rgb
    # The Qt Settings reference uses a 45% shade over the image.
    return tuple(round(0.55 * channel + 0.45 * shade) for channel, shade in zip(rgb, (9, 11, 16)))


def wallpaper_pair(frame, left, right, dim_desktop, scheme, *, bands=False):
    """Check both photo crops, clear of the rounded corners and centre seam."""
    from PIL import Image
    # The Options cards end above the second band of the taller Preview.
    rows = (350, 412) if bands else (350,)
    with Image.open(io.BytesIO(frame)) as image:
        for x, rgb, dim in ((631, left, dim_desktop), (899, right, True)):
            for y in rows:
                color = tuple(255 - c for c in rgb) if bands and y == 412 else rgb
                expected = wallpaper_sample(color, dim, scheme)
                if any(abs(a - b) > 12 for a, b in zip(image.getpixel((x, y)), expected)):
                    return False
    return True


def wallpaper_import(client, desktop, env, root, dark, pause, changed, formats=False, bitmaps=False,
                     folders=False, small_png=False):
    """Drive a private photo picker. No real user folders are consulted."""
    import shutil
    from PIL import Image
    if small_png:
        # Exercise the picker even on hosts with the converters installed.
        empty = root / "no-image-helpers"
        empty.mkdir()
        env = dict(env, PATH=str(empty))
    if not (bitmaps or small_png) and not shutil.which("dwebp", path=env["PATH"]):
        raise RuntimeError("Photo review needs dwebp on PATH")
    if formats and not shutil.which("cwebp", path=env["PATH"]):
        raise RuntimeError("PNG and JPEG review needs cwebp on PATH")
    gallery = root / ".local/share/finn/wallpapers"
    pictures = root / "Meine Bilder"
    downloads = root / "İndirilenler"
    for folder in (gallery, pictures, downloads):
        folder.mkdir(parents=True)
    (root / ".config/user-dirs.dirs").write_text(
        'XDG_PICTURES_DIR="$HOME/Meine Bilder"\nXDG_DOWNLOAD_DIR="$HOME/İndirilenler"\n'
        'XDG_DESKTOP_DIR="$HOME/"\n')
    sea, red, violet, gold, moss = [(20, 188, 168), (226, 75, 55), (170, 75, 225),
                                    (245, 190, 20), (83, 125, 65)]

    def indexed_photo(path, color, bits):
        # The same two bands as the true-colour photos. Short palettes
        # leave the row padding full of indices that must never be read.
        import struct
        width, height = 643, 335
        top_down = bits == 4
        stride = (width * bits + 31) // 32 * 4
        size = 62 + stride * height
        header = struct.pack("<2sI4xI", b"BM", size, 62)
        info = struct.pack("<IiiHHIIiiII", 40, width, -height if top_down else height,
                           1, bits, 0, stride * height, 0, 0, 0 if bits == 1 else 2, 0)
        palette = bytes((*reversed(color), 0, *(255 - c for c in reversed(color)), 0))

        def band(index, rows):
            byte = {1: 255, 4: 17, 8: 1}[bits] * index
            used = (width * bits + 7) // 8
            row = bytes([byte]) * used + bytes([255]) * (stride - used)
            return row * rows

        upper, lower = band(0, 168), band(1, 167)
        path.write_bytes(header + info + palette + (upper + lower if top_down else lower + upper))

    def rgb555_photo(path, color, top_down):
        # Uncompressed RGB555, two nonzero padding bytes per scanline.
        # Set the reserved high bit in just one of the two colour bands.
        import struct
        width, height = 643, 335
        size = (2 * width + 2) * height
        header = struct.pack("<2sI4xI", b"BM", 54 + size, 54)
        info = struct.pack("<IiiHHIIiiII", 40, width, -height if top_down else height,
                           1, 16, 0, size, 0, 0, 0, 0)
        r, g, b = (c >> 3 for c in color)
        pixel = (r << 10) | (g << 5) | b
        upper = (struct.pack("<H", pixel) * width + b"\xff\xff") * 168
        lower = (struct.pack("<H", pixel ^ 0xffff) * width + b"\xff\xff") * 167
        path.write_bytes(header + info + (upper + lower if top_down else lower + upper))

    def sample(path, color):
        suffix = path.suffix.lower()
        if suffix in (".jpg", ".jpeg"):
            Image.new("RGB", (270, 480), color).save(path, "JPEG", quality=95, progressive=True)
        elif suffix == ".png" and small_png:
            if path.stem == "0":
                image = Image.new("P", (241, 103), 0)
                image.putpalette(bytes((*color, 0, 0, 0)))
                image.info["transparency"] = 1
            elif path.stem == "1":
                image = Image.new("RGB", (1, 1), color)
            else:
                image = Image.new("RGBA", (384, 512), (*color, 255))
            image.save(path, "PNG")
        elif suffix == ".png":
            Image.new("RGBA", (640, 340), (*color, 255)).save(path, "PNG")
        elif suffix == ".bmp" and path.parent == pictures and path.stem in ("0", "1", "2"):
            indexed_photo(path, color, (8, 4, 1)[int(path.stem)])
        elif suffix == ".bmp" and path.stem in ("3", "new"):
            rgb555_photo(path, color, top_down=path.parent == pictures)
        elif suffix == ".bmp":
            # Odd-width BGR rows need padding. The alternate BGRX samples
            # are top-down and have arbitrary values in their unused byte.
            top_down = path.parent == downloads
            mode = "RGBA" if top_down else "RGB"
            image = Image.new(mode, (643, 335), (*color, 48))
            image.paste(tuple(255 - c for c in color), (0, 168, 643, 335))
            if top_down:
                image = image.transpose(Image.Transpose.FLIP_TOP_BOTTOM)
            image.save(path, "BMP")
            if top_down:
                with path.open("r+b") as output:
                    output.seek(22)
                    output.write((-image.height).to_bytes(4, "little", signed=True))
        else:
            Image.new("RGB", (270, 480), color).save(path, "WEBP", lossless=True)
        os.utime(path, (100, 100))
        return path.read_bytes()

    if small_png:
        ext, suffixes = "png", ("PNG", "png", "PnG", "png")
    elif bitmaps:
        ext, suffixes = "bmp", ("BMP", "bmp", "BmP", "bmp")
    elif formats:
        ext, suffixes = "jpg", ("PNG", "webp", "JPEG", "png")
    else:
        ext, suffixes = "webp", ("webp",) * 4
    original = gallery / f"Göl.{ext}"
    keep = sample(original, sea)
    occupied = gallery / f"Göl-2.{ext}"
    occupied.symlink_to(original)
    source = downloads / (original.name if ext == "webp" else f"Göl.{ext.upper()}")
    sample(source, gold)
    for idx, color in enumerate((red, sea, gold, violet)):
        sample(pictures / f"{idx}.{suffixes[idx]}", color)
    if formats:
        for name, data in [("4.jpg", (pictures / "0.PNG").read_bytes()), ("5.png", b"bad")]:
            invalid = pictures / name
            invalid.write_bytes(data)
            os.utime(invalid, (100, 100))
    if small_png:
        # A decoded first frame must never make the animation selectable.
        Image.new("RGB", (32, 16), sea).save(
            pictures / "4.png", "PNG", save_all=True, duration=125,
            append_images=[Image.new("RGB", (32, 16), red)])
        (pictures / "5.png").write_bytes(keep[:-12])
        for name in ("4.png", "5.png"):
            os.utime(pictures / name, (100, 100))
    if bitmaps:
        (pictures / "4.bmp").write_bytes(keep[:-1])
        invalid = bytearray((pictures / "0.BMP").read_bytes())
        invalid[62] = 2  # Two colours have indices 0 and 1.
        (pictures / "5.bmp").write_bytes(invalid)
        for name in ("4.bmp", "5.bmp"):
            os.utime(pictures / name, (100, 100))
    sample(pictures / f".private.{ext}", moss)
    (pictures / f"00.{ext}").symlink_to(source)
    prefs = root / ".config/finn/settings"
    initial = (f"dark={int(dark)}\ncustom=retained\nwallpaper={original}\n"
               "lock_wallpaper=/previous.webp\ndim_wallpaper_in_dark_mode=1\n")
    prefs.write_text(initial)

    def tile(data, color, x=585):
        with Image.open(io.BytesIO(data)) as frame:
            rgb = frame.convert("RGB")
            def matches(y, expected):
                return all(abs(a - b) < 12 for a, b in zip(rgb.getpixel((x, y)), expected))
            if bitmaps:
                return matches(342, color) and matches(380, (255 - c for c in color))
            return matches(360, color)

    def unchanged(content):
        if prefs.read_text() != content or set(gallery.iterdir()) != {original, occupied}:
            raise RuntimeError("Import wrote to the library or settings before confirmation")

    def pick(name, color):
        desktop.act(click(863, 244))
        desktop.still(name + "-pictures", lambda d: tile(d, red) and tile(d, sea, 765))
        # Leave the pointer over the title before the asynchronous read
        # replaces the place buttons. The hover animation may start on
        # a later frame when the target under the pointer reappears.
        desktop.act(click(765, 290), dict(action="pointer", x=755, y=242))
        desktop.still(name + "-downloads", lambda d: tile(d, color) and not enabled(d))
        desktop.act(click(585, 360), click(765, 506))
        desktop.still(name + "-selected",
                      lambda d: tile(d, color) and enabled(d) and lock_focus(d))

    def preview_import(content):
        # Same display name, different photos and folders. Both screens
        # are dimmed here. Changing the sample must not change the theme.
        before = source.read_bytes()

        def pair(frame, scheme):
            return wallpaper_pair(frame, sea, moss, True, scheme, bands=bitmaps)

        def check():
            unchanged(content)
            if source.read_bytes() != before or original.read_bytes() != keep:
                raise RuntimeError("Preview changed an original photo")

        desktop.form_action(click(863, 244))
        desktop.still("import-preview", lambda d: pair(d, dark))
        check()
        desktop.form_action(click(617 if dark else 899, 511))
        desktop.still("import-alternate", lambda d: pair(d, not dark))
        desktop.act(*(dict(action="key", chord=key) for key in ("F5", "Delete", "PageDown")))
        desktop.still("import-retained", lambda d: pair(d, not dark))
        check()
        desktop.act(dict(action="key", chord="Escape"))
        desktop.still("import-return", lambda d: tile(d, moss) and enabled(d))
        check()

    def save_conflict(name, content):
        desktop.act(click(915, 596), dict(action="pointer", x=755, y=242))
        desktop.still(name + "-error", form_error)
        unchanged(content)
        desktop.act(dict(action="key", chord="F5"))
        desktop.still(name + "-refreshed", lambda d: tile(d, sea) and not form_error(d))

    def verify(name, content, desktop_path, lock):
        expected = dict(line.split("=", 1) for line in content.splitlines())
        expected.update(wallpaper=str(desktop_path), lock_wallpaper=str(lock))
        def applied():
            lines = prefs.read_text().splitlines()
            return (len(lines) == len(expected)
                    and dict(line.split("=", 1) for line in lines) == expected)
        wait_until(applied, "Wrong target, lost preferences or missing photo")
        (desktop.destination / name).write_text(prefs.read_text().replace(str(gallery), "GALLERY"))
        if original.read_bytes() != keep or not occupied.is_symlink() or occupied.readlink() != original:
            raise RuntimeError("Import replaced an existing image or symlink")

    def browse(settings, enabled, lock_focus):
        """Walk a mixed folder and return to the same page after going up."""
        album = pictures / "Landscapes"
        nested = album / "Ova"
        for name in ("Alps", "Dunes", "Islands", "Ova"):
            (album / name).mkdir(parents=True)
        (pictures / "Winter").mkdir()
        (pictures / "00-link").symlink_to(downloads, target_is_directory=True)
        (pictures / ".hidden").mkdir()
        sample(album / "Coast.webp", violet)
        selected = nested / "Güneş.webp"
        content = sample(selected, moss)
        sample(root / "Home.webp", gold)

        def blue_pixels(data, bounds):
            with Image.open(io.BytesIO(data)) as frame:
                crop = frame.crop(bounds).convert("RGB")
                pixels = (crop.getpixel((x, y)) for y in range(crop.height) for x in range(crop.width))
                return sum(b > r + 58 and b > g + 20 for r, g, b in pixels)

        def folder(data, x):
            return blue_pixels(data, (x - 14, 355, x + 14, 385)) > 24

        def mixed(data):
            return folder(data, 587) and folder(data, 765) and tile(data, red, 940)

        def last(data):
            return folder(data, 587) and tile(data, violet, 765) and not enabled(data)

        def focused_folder(data):
            # Look along the top edge, clear of the folder glyph.
            return last(data) and blue_pixels(data, (515, 332, 659, 339)) > 180

        def visit(name):
            # Keep the pointer off the first tile while End restores
            # keyboard focus. A hover fill can outlast the old page.
            desktop.form_action(click(585, 366))
            desktop.still(name + "-albums", lambda d: all(folder(d, x) for x in (587, 765, 943)))
            desktop.act(dict(action="key", chord="End"))
            desktop.still(name + "-last", focused_folder)
            # Loading may clear all tile targets for one frame. The first
            # available entry should regain keyboard focus after paging.
            desktop.act(dict(action="key", chord="Enter") if name == "draft" else click(585, 366))
            desktop.still(name + "-nested", lambda d: tile(d, moss) and not enabled(d))

        desktop.act(click(993, 506), click(863, 244))
        desktop.still("mixed", mixed)
        visit("draft")
        desktop.act(click(585, 366), click(765, 506))
        desktop.still("selected", lambda d: tile(d, moss) and enabled(d) and lock_focus(d))
        desktop.act(dict(action="key", chord="BackSpace"))
        desktop.still("parent-page", last)
        desktop.act(dict(action="key", chord="Enter"))
        desktop.still("keyboard-return", lambda d: tile(d, moss) and not enabled(d))
        desktop.act(click(943, 312))
        desktop.still("up-page", last)
        desktop.act(click(943, 312))
        desktop.still("up", mixed)
        # A second-column folder must regain focus even if a fresh
        # listing has moved it across a page boundary.
        winter = pictures / "Winter"
        sample(winter / "Snow.webp", violet)

        def focus_edge(data, x):
            return blue_pixels(data, (x - 72, 332, x + 72, 339)) > 180

        def winter_photo(data):
            return tile(data, violet) and not enabled(data)

        def winter_page(data):
            return folder(data, 587) and tile(data, red, 765) and not enabled(data)

        desktop.form_action(click(765, 366))
        desktop.still("winter", winter_photo)
        desktop.form_action(dict(action="key", chord="BackSpace"))
        desktop.still("winter-back", lambda d: mixed(d) and focus_edge(d, 765))
        desktop.form_action(dict(action="key", chord="Enter"))
        desktop.still("winter-return", winter_photo)

        for name in ("Beach", "Lake"):
            (pictures / name).mkdir()
        desktop.form_action(click(943, 312))
        desktop.still("winter-moved", lambda d: winter_page(d) and focus_edge(d, 587))
        desktop.form_action(dict(action="key", chord="Enter"))
        desktop.still("winter-reopen", winter_photo)

        # A different directory at the same path must not inherit the
        # action. Keep the original alive so its inode cannot be reused.
        winter.rename(pictures / ".hidden" / "Winter")
        winter.mkdir()
        desktop.form_action(dict(action="key", chord="BackSpace"))
        desktop.still("winter-replaced", lambda d: winter_page(d) and not focus_edge(d, 587))
        # End can reach the parent's last two photos only if Enter
        # stayed in the parent instead of opening the empty replacement.
        desktop.form_action(dict(action="key", chord="Enter"), dict(action="key", chord="End"))
        desktop.still("winter-stay", lambda d: tile(d, gold) and tile(d, violet, 765) and not enabled(d))
        for name in ("Beach", "Lake"):
            (pictures / name).rename(pictures / ".hidden" / name)
        desktop.act(click(585, 312))
        desktop.still("home", lambda d: folder(d, 587) and folder(d, 765) and tile(d, gold, 940))
        desktop.act(click(943, 312))
        pause(0.3)
        desktop.still("home-boundary", lambda d: tile(d, gold, 940))
        desktop.form_action(click(765, 312))
        desktop.still("mine", lambda d: tile(d, sea) and not enabled(d))
        desktop.act(click(943, 312))
        pause(0.3)
        desktop.still("library-boundary", lambda d: tile(d, sea) and not enabled(d))
        desktop.act(dict(action="key", chord="Escape"))
        desktop.still("restored", lambda d: tile(d, sea) and enabled(d))
        unchanged(initial)

        # Rename an ancestor and link back to it. The photo still has
        # the very same inode, size and timestamp. A path-only test or
        # O_NOFOLLOW on the last component would allow this import.
        desktop.act(click(863, 244))
        desktop.still("reopen", mixed)
        visit("swap")
        desktop.act(click(585, 366))
        desktop.still("swap-selected", lambda d: tile(d, moss) and enabled(d))
        moved = pictures / ".moved"
        album.rename(moved)
        album.symlink_to(moved, target_is_directory=True)
        save_conflict("ancestor", initial)
        album.unlink()
        moved.rename(album)

        desktop.act(click(863, 244))
        desktop.still("clean", mixed)
        visit("import")
        desktop.act(click(585, 366), click(765, 506))
        desktop.still("save-lock", lambda d: tile(d, moss) and enabled(d) and lock_focus(d))
        desktop.act(click(915, 596))
        added = gallery / selected.name
        verify("nested-lock.txt", initial, original, added)
        if (added.read_bytes() != content or added.samefile(selected) or added.is_symlink()
                or added.stat().st_mode & 0o077 or selected.read_bytes() != content):
            raise RuntimeError("Nested import did not create a private copy")
        wait_until(lambda: not tile(desktop.screenshot(), moss), "Nested import did not finish")
        desktop.act(click(934, 596))
        desktop.still("saved", lambda d: tile(d, moss) and tile(d, sea, 765))
        desktop.act(click(863, 244))
        desktop.still("add-again", mixed)
        desktop.act(click(765, 312))
        desktop.still("reuse", lambda d: tile(d, moss) and tile(d, sea, 765) and not enabled(d))
        desktop.act(click(585, 366), click(943, 506))
        desktop.still("apply-both", lambda d: tile(d, moss) and enabled(d) and both_focus(d))
        desktop.act(click(915, 596))
        verify("library-both.txt", initial, added, "")
        if set(gallery.iterdir()) != {original, occupied, added} or added.read_bytes() != content:
            raise RuntimeError("Applying a library photo made a duplicate or modified it")
        wait_until(lambda: not tile(desktop.screenshot(), moss), "Library selection did not finish")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after browsing photo folders")
        wait_until(lambda: not desktop.windows(), "Photo window leaked")
        print("Verified folder order, parent pages, place boundaries, link refusal, import and reuse")

    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(0.5)
        desktop.act(click(934, 596))
        first = desktop.still("library", lambda d: tile(d, sea))
        enabled = changed(first, (790, 582, 1004, 606), 38)
        # The photo enables Import first. A subsequent frame moves focus
        # from Downloads to the Lock Screen target. Check its outer ring.
        lock_focus = changed(first, (695, 494, 835, 496), 40)
        both_focus = changed(first, (880, 494, 1010, 496), 40)
        if folders:
            return browse(settings, enabled, lock_focus)
        desktop.act(click(993, 506), click(863, 244))
        desktop.still("pictures", lambda d: tile(d, red) and tile(d, gold, 940) and not enabled(d))
        desktop.act(dict(action="key", chord="End"))
        desktop.still("pictures-last", lambda d: tile(d, violet))
        if formats or bitmaps or small_png:
            for col in (765, 940):
                desktop.act(click(col, 360), click(915, 596))
                pause(0.4)
                unchanged(initial)
                desktop.still(f"rejected-{col}", lambda d: tile(d, violet) and not enabled(d))
        desktop.act(click(585, 360), click(943, 506))
        desktop.still("cancel-draft", lambda d: tile(d, violet) and enabled(d))
        desktop.act(dict(action="key", chord="Escape"))
        desktop.still("restored", lambda d: tile(d, sea) and enabled(d))
        unchanged(initial)
        desktop.act(click(863, 244))
        desktop.still("pictures-reopened", lambda d: tile(d, red))
        desktop.act(click(943, 290))
        unavailable = changed(first, (870, 276, 1010, 299), 38)
        desktop.still("disabled-folder", lambda d: unavailable(d) and not tile(d, red) and not enabled(d))
        desktop.act(click(585, 360), click(915, 596))
        pause(0.4)
        unchanged(initial)
        desktop.act(dict(action="key", chord="F5"))
        desktop.still("library-reset", lambda d: tile(d, sea) and not enabled(d))
        pick("replace", gold)
        other = downloads / f"new.{ext}"
        data = sample(other, moss)
        other.replace(source)
        save_conflict("replace", initial)
        pick("stale", moss)
        updated = initial.replace("lock_wallpaper=/previous.webp", "lock_wallpaper=/changed.webp")
        prefs.write_text(updated)
        save_conflict("stale", updated)
        pick("import", moss)
        preview_import(updated)
        desktop.act(click(915, 596))
        added = gallery / f"Göl-3.{ext}"
        verify("import-lock.txt", updated, original, added)
        if (added.is_symlink() or added.read_bytes() != data or source.read_bytes() != data
                or added.stat().st_mode & 0o077 or added.samefile(source)):
            raise RuntimeError("Expected a private, independent copy of the chosen photo")
        wait_until(lambda: not tile(desktop.screenshot(), moss), "Photo picker remained open")
        desktop.act(click(934, 596))
        desktop.still("library-after", lambda d: tile(d, moss) and tile(d, sea, 765))
        desktop.act(click(863, 244))
        desktop.still("both-pictures", lambda d: tile(d, red))
        desktop.act(click(585, 360), click(943, 506))
        desktop.still("both-photo", lambda d: tile(d, red) and enabled(d))
        desktop.act(click(915, 596))
        second = gallery / f"0.{suffixes[0].lower()}"
        verify("import-both.txt", updated, second, "")
        picture = pictures / f"0.{suffixes[0]}"
        if (second.read_bytes() != picture.read_bytes() or second.samefile(picture)
                or second.stat().st_mode & 0o077 or second.is_symlink()
                or set(gallery.iterdir()) != {original, occupied, added, second}):
            raise RuntimeError("Unexpected files in the wallpaper library")
        wait_until(lambda: not tile(desktop.screenshot(), red), "Import did not finish")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after importing a photo")
        wait_until(lambda: not desktop.windows(), "Photo window leaked")
    print("Verified user locations, paging, cancel, conflicts, collision handling and private copies")
    if formats:
        print("Verified PNG, progressive JPEG and WebP previews, invalid tiles and original encodings")
    if bitmaps:
        print("Verified indexed, RGB555, BGR and top-down BGRX previews, disabled invalid tiles and original BMPs")
    if small_png:
        print("Verified small PNGs without helpers, disabled animation and truncation, and original imports")


def photo_sources(client, desktop, env, root, dark, pause):
    """Exercise Apply from the combined gallery, separately from Import."""
    import shutil
    from PIL import Image
    if not shutil.which("dwebp", path=env["PATH"]):
        raise RuntimeError("Your Photos review needs dwebp")
    library = root / ".local/share/finn/wallpapers"
    pictures = root / "Meine Bilder"
    downloads = root / "İndirilenler"
    nested = pictures / "Wallpapers"
    for folder in (library, downloads, nested):
        folder.mkdir(parents=True)
    dirs = root / ".config/user-dirs.dirs"
    config = 'XDG_PICTURES_DIR="$HOME/Meine Bilder"\nXDG_DOWNLOAD_DIR="$HOME/İndirilenler"\n'
    dirs.write_text(config)
    ocean, night = library / "Okyanus.webp", downloads / "Night.webp"
    coast, moon = pictures / "Coast.webp", nested / "Moon.webp"
    teal, blue, gold, violet = (22, 169, 154), (58, 85, 175), (237, 179, 30), (153, 76, 174)
    hidden = downloads / ".hidden.webp"
    for path, color in ((ocean, teal), (night, blue), (coast, gold), (moon, violet),
                        (hidden, (221, 65, 35))):
        Image.new("RGB", (223, 128), color).save(path, "WEBP", lossless=True)
    (downloads / "alias.webp").symlink_to(coast)
    originals = {p: p.read_bytes() for p in (ocean, night, coast, moon, hidden)}
    prefs = root / ".config/finn/settings"
    initial = dict(dark=str(int(dark)), custom="retain", wallpaper=str(ocean),
                   lock_wallpaper=str(night), dim_wallpaper_in_dark_mode="0")

    def write(fields):
        prefs.write_text("".join(f"{k}={v}\n" for k, v in fields.items()))

    def read():
        lines = prefs.read_text().splitlines()
        data = dict(line.split("=", 1) for line in lines)
        if len(data) != len(lines):
            raise RuntimeError("Duplicate preference key")
        return data

    def unchanged(expected):
        if read() != expected:
            raise RuntimeError("Incorrect wallpaper preferences")
        if set(library.iterdir()) != {ocean} or any(p.read_bytes() != b for p, b in originals.items()):
            raise RuntimeError("Apply copied or modified a photo")

    def accent(frame, x, y):
        with Image.open(io.BytesIO(frame)) as image:
            r, g, b = image.getpixel((x, y))
            return b - r > 120 and b - g > 65

    def tile(frame, index, color):
        with Image.open(io.BytesIO(frame)) as image:
            sample = image.getpixel(((585, 765, 944)[index], 355))
            return all(abs(a - b) <= 12 for a, b in zip(sample, color))

    def all_photos(frame):
        return accent(frame, 928, 551) and all(tile(frame, i, color)
                                               for i, color in enumerate((teal, blue, gold)))

    def gallery(frame):
        return accent(frame, 508, 286) and accent(frame, 656, 286) and not form_error(frame)

    def enabled(frame):
        return accent(frame, 977, 596)

    def act(*steps):
        desktop.form_action(*steps)

    def key(name):
        return dict(action="key", chord=name)

    def capture(name, ready):
        pause(0.15)
        return desktop.still(name, ready)

    def choose(name, fresh=True):
        if fresh:
            act(click(934, 596))
            capture(name + "-gallery", gallery)
        act(click(863, 244))
        capture(name + "-picker", lambda d: tile(d, 1, gold) and not accent(d, 928, 551))
        act(click(977, 551))
        capture(name, lambda d: all_photos(d) and not enabled(d))

    def preview_choice(name, left, right, saved, dim=False):
        act(click(863, 244))
        capture(name + "-preview", lambda d: wallpaper_pair(d, left, right, dim, dark))
        unchanged(saved)
        act(click(915, 596))
        capture(name + "-return", lambda d: enabled(d) and accent(d, 928, 551))
        unchanged(saved)

    def save(name, expected):
        act(click(915, 596))
        wait_until(lambda: read() == expected, "Wrong wallpaper after " + name)
        capture(name + "-applied", lambda d: accent(d, 539, 389) and not gallery(d))
        unchanged(expected)
        (desktop.destination / (name + ".txt")).write_text(prefs.read_text().replace(str(root), "HOME"))

    write(initial)
    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        capture("appearance", lambda d: accent(d, 539, 389))
        choose("sources")
        act(click(585, 355), click(915, 596))
        capture("current", lambda d: all_photos(d) and not enabled(d))
        act(key("End"))
        capture("wallpapers", lambda d: tile(d, 0, violet))
        act(key("Backspace"), click(944, 309))
        capture("no-parent", lambda d: tile(d, 0, violet))
        act(key("Home"))
        capture("home", all_photos)
        act(click(944, 457))
        capture("next", lambda d: tile(d, 0, violet))
        act(click(585, 355), click(944, 506))
        capture("both-draft", lambda d: tile(d, 0, violet) and enabled(d))
        act(click(765, 280))
        capture("ordinary-import", lambda d: tile(d, 0, blue) and not enabled(d))
        act(key("Escape"))
        capture("cancel", gallery)
        unchanged(initial)

        choose("changed", False)
        act(click(944, 355))
        capture("ready", enabled)
        moved = root / "moved"
        pictures.rename(moved)
        pictures.symlink_to(moved)
        act(click(915, 596))
        capture("redirected", form_error)
        pictures.unlink()
        moved.rename(pictures)
        unchanged(initial)
        act(key("F5"))
        capture("refreshed", gallery)
        choose("conflict", False)
        act(click(944, 355))
        capture("before-conflict", enabled)
        external = dict(initial, lock_wallpaper=str(moon))
        write(external)
        act(click(915, 596))
        capture("stale", form_error)
        unchanged(external)
        write(initial)
        act(key("F5"))
        capture("retry", gallery)

        # Follow the same choices as the full Settings reference.
        choose("desktop", False)
        act(click(944, 355))
        capture("coast", enabled)
        preview_choice("coast", gold, blue, initial)
        desktop_choice = dict(initial, wallpaper=str(coast))
        save("pictures", desktop_choice)
        choose("lock")
        act(click(765, 506), click(585, 355))
        capture("library", lambda d: enabled(d) and accent(d, 689, 506))
        preview_choice("library", gold, teal, desktop_choice)
        locked = dict(desktop_choice, lock_wallpaper=str(ocean))
        save("imported", locked)
        choose("independent")
        act(click(765, 355))
        capture("night", enabled)
        separate = dict(locked, wallpaper=str(night))
        save("downloads", separate)

        act(click(934, 596))
        capture("before-dim", gallery)
        act(click(992, 507))
        capture("dim", lambda d: gallery(d) and enabled(d))
        choose("linked", False)
        act(key("PageDown"))
        capture("page-down", lambda d: tile(d, 0, violet))
        act(click(585, 355), click(944, 506))
        capture("both", lambda d: tile(d, 0, violet) and enabled(d) and accent(d, 879, 506))
        preview_choice("both", violet, violet, separate, dim=True)
        linked = dict(separate, wallpaper=str(moon), lock_wallpaper="", dim_wallpaper_in_dark_mode="1")
        save("wallpapers-folder", linked)
        dirs.write_text('XDG_PICTURES_DIR="$HOME/"\nXDG_DOWNLOAD_DIR="$HOME/missing"\n')
        act(click(934, 596))
        capture("limited", gallery)
        act(click(863, 244))
        capture("missing", lambda d: accent(d, 510, 280))
        act(click(977, 551))
        capture("library-only", lambda d: accent(d, 928, 551) and tile(d, 0, teal)
                and not tile(d, 1, blue) and not tile(d, 2, gold))
        act(click(585, 596))
        capture("back", gallery)
        unchanged(linked)
        if settings.poll() is not None:
            raise RuntimeError("Settings exited during source review")


def return_to_wallpaper(desktop, query, name, ready):
    """Wait for the search result before checking the returned draft."""
    from PIL import Image

    def sidebar(data):
        with Image.open(io.BytesIO(data)) as frame:
            def ink(rect):
                lo, hi = frame.crop(rect).convert("L").getextrema()
                return hi - lo > 85

            # The first caption can wrap. Look for the clear control and
            # the first two badges, outside the text and the moving caret.
            return (ink((455, 238, 472, 251)), ink((257, 285, 287, 316)),
                    ink((257, 338, 287, 396)))

    desktop.form_action(dict(action="key", chord="Ctrl+F"), dict(action="type", text=query))
    wait_until(lambda: sidebar(desktop.screenshot()) == (True, True, False),
               "Wallpaper search did not settle")
    desktop.form_action(dict(action="key", chord="Enter"))
    desktop.still(name, lambda d: sidebar(d) == (False, True, True) and ready(d))


def wallpaper_options(client, desktop, env, root, dark, pause):
    """Check both stored paths, including pinning the same photo independently."""
    import shutil
    from PIL import Image

    if not shutil.which("dwebp", path=env["PATH"]):
        raise RuntimeError("Wallpaper options review needs dwebp")
    folder = root / ".local/share/finn/wallpapers"
    folder.mkdir(parents=True)
    prefs = root / ".config/finn/settings"
    first, other, last = [folder / name for name in ("A Sun.webp", "B Sea.webp", "C Moon.webp")]
    # An active photo outside the library must be visible even when not
    # on the gallery's first page.
    lock = root / "D City.webp"
    sun, sea, moon, city = (224, 76, 44), (22, 169, 154), (58, 85, 175), (153, 76, 174)
    for path, color in ((first, sun), (other, sea), (last, moon), (lock, city)):
        Image.new("RGB", (221, 125), color).save(path, "WEBP", lossless=True)
        os.utime(path, (100, 100))
    originals = {p: p.read_bytes() for p in (first, other, last, lock)}
    initial = dict(dark=str(int(dark)), custom="retained", wallpaper=str(first),
                   lock_wallpaper=str(lock), dim_wallpaper_in_dark_mode="0")

    def write(fields):
        prefs.write_text("".join(f"{k}={v}\n" for k, v in fields.items()))

    def read():
        return dict(line.split("=", 1) for line in prefs.read_text().splitlines() if "=" in line)

    def pixel(frame, x, y, expected):
        with Image.open(io.BytesIO(frame)) as image:
            return all(abs(a - b) <= 12 for a, b in zip(image.getpixel((x, y)), expected))

    def accent(frame, x, y):
        with Image.open(io.BytesIO(frame)) as image:
            r, g, b = image.getpixel((x, y))
            return b - r > 120 and b - g > 65

    def enabled(frame):
        return accent(frame, 977, 596)

    def gallery(frame):
        # Stock wallpapers may precede the private collection. Check
        # the selected Desktop tab, even for a missing active image.
        # Its left edge extends beyond the Light appearance button.
        return accent(frame, 508, 286) and accent(frame, 656, 286)

    def ocean(frame):
        return next((x for x in (585, 765, 944) if pixel(frame, x, 360, sea)), None)

    dim_desktop = False

    def pair(frame, left, right, scheme=dark):
        return wallpaper_pair(frame, left, right, dim_desktop, scheme)

    def act(*steps):
        desktop.form_action(*steps)

    def key(name):
        return dict(action="key", chord=name)

    def capture(name, ready):
        pause(0.15)
        return desktop.still(name, ready)

    def loaded(frame):
        # Both active photos may be on screen before a stock preview
        # finishes on the worker. Refresh uses full ink only when ready.
        with Image.open(io.BytesIO(frame)) as image:
            low, high = image.crop((936, 232, 1018, 251)).convert("L").getextrema()
            return high >= 210 if dark else low <= 50

    def show(name, left, right):
        act(click(977, 551))
        return capture(name, lambda d: pair(d, left, right) and loaded(d) and not enabled(d)
                       and accent(d, 983, 463) == (left == right))

    def preview(name, left, right):
        before = prefs.read_bytes()

        def sample(state, scheme, ring):
            capture(name + "-" + state, lambda d:
                    pair(d, left, right, scheme) and accent(d, 982, 511) == scheme
                    and accent(d, 527, 511) != scheme and accent(d, *ring)
                    and not enabled(d) and not form_error(d))
            if prefs.read_bytes() != before:
                raise RuntimeError("Preview changed the saved wallpaper or appearance")

        act(click(977, 551))
        # The scheme may already match. Wait for the new focus ring too.
        back, light, night = (850, 576), (556, 492), (828, 492)
        sample("open", dark, back)
        act(click(617, 511))
        sample("light", False, light)
        desktop.act(key("Right"))
        # Arrow keys move the SDK focus ring. Space applies the choice.
        sample("focused", False, night)
        desktop.act(key("Space"))
        sample("dark", True, night)
        # Refresh and the link action belong to Options.
        # Neither may replace this draft or commit preferences.
        act(key("F5"), click(977, 242), click(994, 462))
        sample("retained", True, night)
        if name == "dim-only":
            return_to_wallpaper(desktop, "Wallpaper", "preview-search",
                                lambda d: pair(d, left, right, True) and accent(d, 982, 511)
                                and not enabled(d) and not form_error(d))
        desktop.act(key("Escape"))
        capture(name + "-back", lambda d: gallery(d) and enabled(d))
        if prefs.read_bytes() != before:
            raise RuntimeError("Leaving the preview saved a draft")

    def open_gallery(name):
        act(click(934, 596))
        return capture(name, lambda d: gallery(d) and not enabled(d) and not form_error(d))

    def verify(name, expected):
        wait_until(lambda: read() == expected, "Wrong lock or desktop wallpaper after " + name)
        if len(prefs.read_text().splitlines()) != len(expected):
            raise RuntimeError("Unexpected or duplicate wallpaper keys")
        for p, data in originals.items():
            if p.read_bytes() != data:
                raise RuntimeError("Wallpaper options modified a photo")
        if set(folder.iterdir()) != {first, other, last}:
            raise RuntimeError("Unexpected change to the photo library")
        text = prefs.read_text().replace(str(folder), "GALLERY").replace(str(root), "HOME")
        (desktop.destination / (name + ".txt")).write_text(text)
        # A disabled Save can also mean that the preferences worker is
        # still running. Wait for Appearance's Standard motion control.
        capture(name + "-applied", lambda d: accent(d, 539, 389) and not gallery(d))

    write(initial)
    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(0.5)
        capture("appearance", lambda d: accent(d, 539, 389))
        open_gallery("initial-gallery")
        act(click(997, 506))
        capture("dim-draft", lambda d: gallery(d) and enabled(d))
        return_to_wallpaper(desktop, "Dim wallpaper in Dark Mode", "dim-search",
                            lambda d: gallery(d) and enabled(d))
        dim_desktop = True
        preview("dim-only", sun, city)
        act(click(997, 506))
        capture("dim-reverted", lambda d: gallery(d) and not enabled(d))
        dim_desktop = False
        show("separate", sun, city)
        desktop.act(key("Enter"))
        capture("cancelled", gallery)
        show("options", sun, city)
        act(click(994, 462))
        capture("follow", lambda d: pair(d, sun, sun) and enabled(d))
        desktop.act(key("Space"))
        capture("unlinked-space", lambda d: pair(d, sun, city) and not enabled(d))
        desktop.act(key("Enter"))
        capture("follow-enter", lambda d: pair(d, sun, sun) and enabled(d))
        act(click(750, 512))
        capture("reset", lambda d: not pair(d, sun, sun) and enabled(d))
        act(click(750, 512))
        capture("undo", lambda d: pair(d, sun, sun) and enabled(d))
        return_to_wallpaper(desktop, "Wallpaper", "options-search",
                            lambda d: pair(d, sun, sun) and enabled(d))
        desktop.act(key("Escape"))
        capture("escaped", gallery)
        if read() != initial:
            raise RuntimeError("Cancel, Undo or preview wrote wallpaper preferences")

        show("conflict-options", sun, city)
        act(click(994, 462))
        capture("conflict-draft", lambda d: pair(d, sun, sun) and enabled(d))
        external = dict(initial, dim_wallpaper_in_dark_mode="1")
        write(external)
        act(click(915, 596))
        capture("conflict", lambda d: pair(d, sun, sun) and form_error(d))
        if read() != external:
            raise RuntimeError("Stale options replaced another setting")
        desktop.act(key("F5"))
        capture("refreshed", lambda d: gallery(d) and not form_error(d))
        dim_desktop = True
        show("sync", sun, city)
        act(click(994, 462))
        capture("sync-draft", lambda d: pair(d, sun, sun) and enabled(d))
        act(click(915, 596))
        synced = dict(external, lock_wallpaper="")
        verify("synced", synced)

        open_gallery("synced-gallery")
        show("linked", sun, sun)
        act(click(994, 462))
        capture("pin", lambda d: pair(d, sun, sun) and enabled(d))
        replacement = root / "changed.webp"
        replacement.write_bytes(first.read_bytes())
        os.utime(replacement, (100, 100))
        replacement.replace(first)
        act(click(915, 596))
        capture("replaced", lambda d: pair(d, sun, sun) and form_error(d))
        if read() != synced:
            raise RuntimeError("Replaced image was pinned")
        desktop.act(key("F5"))
        capture("updated", lambda d: gallery(d) and not form_error(d))
        show("pin-again", sun, sun)
        act(click(994, 462))
        capture("retry", lambda d: pair(d, sun, sun) and enabled(d))
        act(click(915, 596))
        pinned = dict(synced, lock_wallpaper=str(first))
        verify("pinned", pinned)

        frame = open_gallery("pinned-gallery")
        if ocean(frame) is None:
            desktop.act(key("PageDown"))
            frame = capture("next-page", lambda d: gallery(d) and ocean(d) is not None)
        act(click(ocean(frame), 360))
        capture("desktop-draft", lambda d: gallery(d) and enabled(d))
        # A lock screen pinned to the previous desktop stays on Sun.
        preview("pinned-draft", sea, sun)
        act(click(915, 596))
        changed = dict(pinned, wallpaper=str(other))
        verify("desktop-only", changed)
        open_gallery("independent-gallery")
        show("independent", sea, sun)
        act(click(750, 512))
        capture("reset-again", lambda d: not pair(d, sea, sun) and enabled(d))
        act(click(915, 596))
        defaults = dict(changed, wallpaper="", lock_wallpaper="")
        verify("defaults", defaults)

        # A lost or unsupported photo must not trap the user. Reset only
        # clears the stored paths and does not need either original image.
        missing = dict(initial, wallpaper=str(root / "missing.webp"), lock_wallpaper=str(last))
        write(missing)
        open_gallery("missing-gallery")
        act(click(977, 551))
        shaded_moon = wallpaper_sample(moon, True, dark)
        capture("missing", lambda d: pixel(d, 899, 350, shaded_moon) and loaded(d) and not enabled(d))
        act(click(750, 512))
        capture("missing-reset", lambda d: not pixel(d, 899, 350, shaded_moon) and enabled(d))
        act(click(915, 596))
        verify("recovered", dict(initial, wallpaper="", lock_wallpaper=""))
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after wallpaper options")
        wait_until(lambda: not desktop.windows(), "Wallpaper options leaked a window")
    print("Verified independent lock, sync, stale image and preferences, reset, undo and recovery")


def focus_ring(frame, rect):
    """Look for the default blue accent along a button edge in an isolated profile."""
    from PIL import Image

    with Image.open(io.BytesIO(frame)) as image:
        crop = image.crop(rect).convert("RGB")
        pixels = (crop.getpixel((x, y)) for y in range(crop.height) for x in range(crop.width))
        return sum(b - r > 55 and b - g > 18 for r, g, b in pixels) >= crop.width


def recover_photo(env, root, photo, moved, info, expected):
    """Restore this fixture through GIO, never through the desktop's session bus."""
    import shutil
    from urllib.parse import quote

    daemon = shutil.which("gvfsd", path=env["PATH"])
    if not daemon:
        daemon = next((p for p in (Path("/usr/libexec/gvfsd"), Path("/usr/lib/gvfs/gvfsd"))
                       if p.is_file() and os.access(p, os.X_OK)), None)
    if not daemon:
        raise RuntimeError("Photo recovery requires gvfsd with its Trash backend")
    gio = env["FINN_REVIEW_GIO"]  # Use the actual tool, not the application's test wrapper.
    uri = "trash:///" + quote(moved.name, safe="")
    private = dict(env, GIO_USE_VOLUME_MONITOR="unix", GVFS_DISABLE_FUSE="1")
    private.pop("GIO_USE_VFS", None)
    private.pop("DBUS_SESSION_BUS_ADDRESS", None)
    with process(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                 private, stdout=subprocess.PIPE, text=True) as bus:
        if not select.select([bus.stdout], [], [], 10)[0]:
            raise RuntimeError("The private recovery bus did not start")
        address = bus.stdout.readline().strip()
        if not address.startswith("unix:"):
            raise RuntimeError("Expected a private Unix session bus")
        private["DBUS_SESSION_BUS_ADDRESS"] = address
        with process([daemon, "--no-fuse"], private) as service:
            subprocess.run(["gdbus", "wait", "--session", "--timeout", "10", "org.gtk.vfs.Daemon"],
                           env=private, check=True, timeout=15)
            private["GIO_USE_VFS"] = "gvfs"
            if (service.poll() is not None
                    or subprocess.check_output([gio, "cat", uri], env=private, timeout=15) != expected):
                raise RuntimeError("GIO could not read the expected photo from the private Trash")

            # A second file at the original location must survive a restore.
            conflict = b"keep this file"
            with photo.open("xb") as f:
                f.write(conflict)
            command = [gio, "trash", "--restore", "--", uri]
            metadata = info.read_bytes()
            rejected = subprocess.run(command, env=private, stderr=subprocess.PIPE, timeout=15)
            if (rejected.returncode <= 0 or photo.read_bytes() != conflict
                    or moved.read_bytes() != expected or info.read_bytes() != metadata):
                raise RuntimeError("Recovery failed to preserve a name conflict and its Trash entry")
            other = root / "kept-conflict"
            photo.rename(other)
            subprocess.run(command, env=private, check=True, timeout=15)
            if (photo.is_symlink() or photo.read_bytes() != expected or other.read_bytes() != conflict
                    or os.path.lexists(moved) or os.path.lexists(info)):
                raise RuntimeError("GIO did not restore the original bytes and retire the Trash entry")


def wallpaper_trash(client, desktop, env, root, dark, pause, changed, restore=False):
    """Exercise only files created here, including a real move to a private Trash."""
    import fcntl
    import shutil
    from urllib.parse import unquote
    from PIL import Image

    gio = shutil.which("gio", path=env["PATH"])
    if not os.geteuid() or not gio or not shutil.which("dwebp", path=env["PATH"]):
        raise RuntimeError("Trash review requires a regular user, gio and dwebp")
    data = root / ".local/share"
    folder = data / "finn/wallpapers"
    for item in (root / ".local", data, folder.parent, folder):
        item.mkdir(mode=0o700)
    tools = root / "tools"
    tools.mkdir(mode=0o700)
    source = root / "Pictures"
    source.mkdir()
    original = source / "A Göl.webp"
    candidate = folder / original.name
    current = folder / "B Desktop.webp"
    locked = folder / "C Lock.webp"
    prefs = root / ".config/finn/settings"
    initial = (f"dark={int(dark)}\ncustom=retained\nwallpaper={current}\n"
               f"lock_wallpaper={locked}\ndim_wallpaper_in_dark_mode=1\n")
    prefs.write_text(initial)
    red, sea, blue = (226, 75, 55), (20, 188, 168), (42, 80, 225)
    for path, color in ((original, red), (current, sea), (locked, blue)):
        Image.new("RGB", (301, 201), color).save(path, "WEBP", lossless=True)
        os.utime(path, (100, 100))
    shutil.copy2(original, candidate)
    saved = {p: p.read_bytes() for p in (original, current, locked)}
    mode = root / "mode"
    trace = root / "actions"
    trace.write_text("")
    mode.write_text("missing")
    env = dict(env, XDG_DATA_HOME=str(data), GIO_USE_VFS="local",
               PATH=str(tools) + os.pathsep + env["PATH"], FINN_REVIEW_GIO=str(Path(gio).resolve()),
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/absent",
               DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/no-system")
    # The test wrapper only permits a single original path under this
    # temporary home, with no flags that could empty or force a move.
    tool = tools / "gio"
    tool.write_text("""#!/bin/sh
set -eu
mode=$(cat "$HOME/mode")
if test "$*" = "help trash"; then
    test "$mode" != missing || exit 127
    exec "$FINN_REVIEW_GIO" help trash
fi
echo "$mode" >> "$HOME/actions"
test "$#" = 3 && test "$1" = trash && test "$2" = -- || exit 2
test "$XDG_DATA_HOME" = "$HOME/.local/share" || exit 2
test "$3" = "$XDG_DATA_HOME/finn/wallpapers/A Göl.webp" || exit 2
test -f "$3" && test ! -L "$3" || exit 2
case "$mode" in
    denied) exit 1 ;;
    unconfirmed) exit 0 ;;
    confirmed) exec "$FINN_REVIEW_GIO" "$@" ;;
    *) exit 2 ;;
esac
""")
    tool.chmod(0o700)
    calls = []

    def verify(content=initial):
        for path, expected in saved.items():
            if path.read_bytes() != expected:
                raise RuntimeError("Changed an original or an active wallpaper")
        if prefs.read_text() != content or trace.read_text().splitlines() != calls:
            raise RuntimeError("Unexpected settings change or Trash request")

    def color(frame, x, expected, y=360):
        with Image.open(io.BytesIO(frame)) as image:
            pixel = image.convert("RGB").getpixel((x, y))
            return all(abs(a - b) <= 12 for a, b in zip(pixel, expected))

    def gallery(frame):
        return color(frame, 585, red) and color(frame, 765, sea) and color(frame, 944, blue)

    def reviewing(frame, expected=red):
        return (color(frame, 765, expected) and color(frame, 765, expected, 417)
                and not gallery(frame))

    def cancel_focus(frame):
        return focus_ring(frame, (510, 576, 750, 581))

    def ready(frame):
        return reviewing(frame) and cancel_focus(frame)

    def warning(frame):
        with Image.open(io.BytesIO(frame)) as image:
            crop = image.crop((502, 523, 1010, 570)).convert("RGB")
            pixels = (crop.getpixel((x, y)) for y in range(crop.height) for x in range(crop.width))
            return reviewing(frame) and any(r - max(g, b) > 60 for r, g, b in pixels)

    def park():
        return dict(action="pointer", x=625, y=245)

    def key(name):
        return dict(action="key", chord=name)

    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(0.5)
        desktop.act(click(934, 596))
        first = desktop.still("missing", gallery)
        remove = changed(first, (647, 330, 659, 342), 40)
        hovered = changed(first, (518, 423, 537, 426), 10)
        enabled = changed(first, (795, 585, 1002, 605), 36)
        refresh_ring = (930, 226, 1010, 230)
        # A reset message can contradict the assignments just reloaded.
        # Check the space below the buttons on the first settled gallery.
        old_notice = changed(first, (548, 624, 732, 641), 10)

        def selected(frame):
            return gallery(frame) and enabled(frame) and not focus_ring(frame, refresh_ring)

        def refresh(name):
            desktop.act(key("F5"), park())
            result = desktop.still(name + "-gallery", lambda d: gallery(d) and not remove(d)
                                   and not enabled(d) and focus_ring(d, refresh_ring))
            if old_notice(result):
                raise RuntimeError("Previous wallpaper confirmation survived Refresh")

        def choose(name):
            desktop.act(dict(action="pointer", x=585, y=360))
            # The badge can already be visible from keyboard focus.
            # Check the tile highlight separately from its close button.
            desktop.still(name + "-hover", lambda d: gallery(d) and remove(d) and hovered(d))
            desktop.act(click(653, 336), park())
            desktop.still(name + "-review", ready)

        def blocked(name, content=initial):
            desktop.act(click(915, 596), park())
            desktop.still(name + "-blocked", warning)
            # An ambiguous result must not be submitted a second time.
            desktop.act(click(915, 596), park())
            pause(0.3)
            verify(content)
            desktop.act(key("Escape"))
            desktop.still(name + "-return", lambda d: gallery(d) and not remove(d)
                          and not cancel_focus(d))

        desktop.act(click(585, 360), key("Delete"), park())
        pause(0.4)
        desktop.still("no-provider", lambda d: selected(d) and not remove(d))
        verify()
        mode.write_text("review")
        candidate.chmod(0o660)
        refresh("shared-write")
        desktop.act(click(585, 360), key("Delete"), park())
        pause(0.4)
        desktop.still("unsafe-permissions", lambda d: selected(d) and not remove(d))
        verify()
        candidate.chmod(0o600)
        alias = root / "another-name"
        os.link(candidate, alias)
        refresh("linked")
        desktop.act(click(585, 360), key("Delete"), park())
        pause(0.4)
        desktop.still("more-than-one-name", lambda d: selected(d) and not remove(d))
        verify()
        alias.unlink()
        refresh("installed")
        for name, x, paint in (("desktop", 765, sea), ("lock", 944, blue)):
            desktop.act(click(x, 360), key("Delete"), park())
            desktop.still("review-" + name, lambda d: reviewing(d, paint) and cancel_focus(d))
            desktop.act(key("Enter"))
            desktop.still("protected-" + name, lambda d: gallery(d) and not cancel_focus(d))
            verify()

        choose("cancel")
        desktop.act(key("Enter"))
        desktop.still("cancelled", lambda d: gallery(d) and remove(d) and not cancel_focus(d))
        verify()
        desktop.act(key("Delete"))
        desktop.still("keyboard", ready)
        desktop.act(key("Escape"))
        desktop.still("escaped", lambda d: gallery(d) and remove(d) and not cancel_focus(d))
        verify()

        # Escape returns to the photo. Space must skip removal actions,
        # including the confirmation, while still working on Cancel.
        desktop.act(key("Tab"), key("Space"))
        pause(0.3)
        desktop.still("badge-space", lambda d: gallery(d) and remove(d))
        desktop.act(key("Enter"))
        desktop.still("badge-review", ready)
        desktop.act(key("Tab"))
        confirm_ring = (790, 576, 1000, 581)
        desktop.still("confirm-focus", lambda d: reviewing(d) and focus_ring(d, confirm_ring))
        desktop.act(key("Space"))
        pause(0.3)
        desktop.still("confirm-space", lambda d: reviewing(d) and focus_ring(d, confirm_ring))
        verify()
        desktop.act(key("Shift+Tab"), key("Space"))
        desktop.still("review-space-cancel", lambda d: gallery(d) and remove(d))
        verify()

        # A search can return to the draft, but a removal must be reviewed again.
        desktop.act(click(585, 360), key("Delete"), park())
        desktop.still("search-review", ready)
        return_to_wallpaper(desktop, "Wallpaper", "review-cancelled",
                            lambda d: selected(d) and not remove(d))
        verify()
        refresh("after-search")

        choose("active")
        new_active = initial.replace(str(locked), str(candidate))
        prefs.write_text(new_active)
        blocked("active", new_active)
        prefs.write_text(initial)
        refresh("before-replace")
        choose("replace")
        old = folder / ".moved"
        candidate.rename(old)
        shutil.copy2(original, candidate)
        blocked("replaced")
        if old.read_bytes() != saved[original]:
            raise RuntimeError("Selected file was changed after replacement")

        refresh("before-link")
        choose("link")
        private = folder.with_name("original")
        folder.rename(private)
        folder.symlink_to(private, target_is_directory=True)
        blocked("redirected")
        folder.unlink()
        private.rename(folder)
        refresh("recovered")

        for failure in ("denied", "unconfirmed"):
            mode.write_text(failure)
            choose(failure)
            calls.append(failure)
            blocked(failure)
            if candidate.read_bytes() != saved[original]:
                raise RuntimeError("Failed Trash request lost the photo")
            refresh(failure)

        # Only literal overrides can be reset. Do not offer removal when
        # another active path would resolve to this same photo afterwards.
        alias.symlink_to(candidate)
        linked = initial.replace(str(current), str(candidate)).replace(str(locked), str(alias))
        prefs.write_text(linked)
        refresh("other-alias")
        desktop.act(click(585, 360), key("Delete"), park())
        pause(0.3)
        desktop.still("alias-no-reset", lambda d: gallery(d) and not remove(d)
                      and not focus_ring(d, refresh_ring))
        verify(linked)
        alias.unlink()

        def assignments(left, right):
            return initial.replace(str(current), str(left)).replace(str(locked), str(right))

        for name in ("preferences", "permissions", "busy"):
            prefs.write_text(new_active)
            refresh("reset-" + name)
            choose("reset-" + name)
            if name == "preferences":
                prefs.write_text(initial)
                blocked("reset-" + name)
            elif name == "busy":
                directory = os.open(prefs.parent, os.O_RDONLY | os.O_DIRECTORY)
                try:
                    fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    blocked("reset-" + name, new_active)
                finally:
                    os.close(directory)
            else:
                candidate.chmod(0o664)
                blocked("reset-" + name, new_active)
                candidate.chmod(0o600)

        # Reset the last tile with the keyboard. Focus must return to that
        # exact tile, even when its new assignment is no longer highlighted.
        prefs.write_text(initial)
        refresh("last")
        desktop.act(click(944, 360), key("Delete"), park())
        desktop.still("last-review", lambda d: reviewing(d, blue) and cancel_focus(d))
        desktop.act(key("Tab"))
        desktop.still("last-focused", lambda d: reviewing(d, blue)
                      and focus_ring(d, (790, 576, 1000, 581)))
        desktop.act(key("Enter"))
        desktop.still("last-reset", lambda d: gallery(d) and not enabled(d) and not cancel_focus(d))
        released = "".join(s + "\n" for s in initial.splitlines()
                           if not s.startswith("lock_wallpaper=")) + "lock_wallpaper=\n"
        verify(released)
        desktop.act(key("Delete"))
        desktop.still("last-second", lambda d: reviewing(d, blue) and cancel_focus(d))
        desktop.act(key("Escape"))
        desktop.still("last-cancel", lambda d: gallery(d) and not cancel_focus(d))
        verify(released)

        def reset(name, left, right, changed_keys, draft=False):
            content = assignments(left, right)
            prefs.write_text(content)
            refresh(name)
            if draft:
                desktop.act(click(944, 360), click(993, 506), park())
                desktop.still(name + "-draft", selected)
            choose(name)
            verify(content)
            desktop.act(click(915, 596), park())
            desktop.still(name + "-reset", lambda d: gallery(d) and remove(d)
                          and not cancel_focus(d) and enabled(d) == draft)
            kept = [line for line in content.splitlines() if line.partition("=")[0] not in changed_keys]
            expected = "".join(line + "\n" for line in kept + [k + "=" for k in changed_keys])
            verify(expected)
            if candidate.read_bytes() != saved[original]:
                raise RuntimeError("Reset moved or changed the selected photo")
            (desktop.destination / (name + "-reset.txt")).write_text(expected.replace(str(folder), "GALLERY"))
            desktop.act(key("Delete"))
            desktop.still(name + "-second", ready)
            verify(expected)
            return expected

        for name, left, right, keys in [
                ("desktop", candidate, locked, ["wallpaper"]),
                ("lock", current, candidate, ["lock_wallpaper"]),
                ("following", candidate, "", ["wallpaper"])]:
            content = reset(name, left, right, keys)
            desktop.act(key("Enter"))
            desktop.still(name + "-stay", lambda d: gallery(d) and remove(d) and not cancel_focus(d))
            verify(content)

        # A new assignment between reset and move must still block GIO.
        reset("reassigned", candidate, candidate, ["wallpaper", "lock_wallpaper"])
        prefs.write_text(new_active)
        blocked("reassigned", new_active)

        mode.write_text("confirmed")
        # A separate draft and its dimming change survive both steps.
        cleared = reset("both", candidate, candidate, ["wallpaper", "lock_wallpaper"], draft=True)
        calls.append("confirmed")
        desktop.act(click(915, 596), park())
        desktop.still("moved", lambda d: color(d, 585, sea) and color(d, 765, blue) and enabled(d))
        verify(cleared)
        trash = data / "Trash"
        copy = trash / "files" / candidate.name
        info = trash / "info" / (candidate.name + ".trashinfo")
        if (candidate.exists() or copy.is_symlink() or copy.read_bytes() != saved[original]
                or old.read_bytes() != saved[original] or set(folder.iterdir()) != {old, current, locked}):
            raise RuntimeError("The selected library copy did not reach Trash intact")
        fields = dict(v.split("=", 1) for v in info.read_text().splitlines() if "=" in v)
        if unquote(fields["Path"]) != str(candidate) or not fields["DeletionDate"]:
            raise RuntimeError("Wrong recovery metadata in private Trash")
        (desktop.destination / "requests.txt").write_text(trace.read_text())
        (desktop.destination / "recovery.txt").write_text(unquote(fields["Path"]).replace(str(root), "HOME"))
        desktop.act(click(915, 596))
        expected = dict(line.split("=", 1) for line in cleared.splitlines())
        expected.update(wallpaper=str(locked), dim_wallpaper_in_dark_mode="0")
        wait_until(lambda: dict(line.split("=", 1) for line in prefs.read_text().splitlines()) == expected,
                   "The draft was lost or the wrong image was selected after moving a photo")
        (desktop.destination / "saved.txt").write_text(prefs.read_text().replace(str(folder), "GALLERY"))
        wait_until(lambda: not color(desktop.screenshot(), 585, sea), "Save did not finish")
        if restore:
            before = prefs.read_text()
            # Save closes the gallery. Reopen it while the photo is
            # still in Trash, then refresh only after external recovery.
            desktop.act(click(934, 596), park())
            desktop.still("before-restore", lambda d: color(d, 585, sea) and color(d, 765, blue))
            verify(before)
            recover_photo(env, root, candidate, copy, info, saved[original])
            refresh("restored")
            verify(before)
            if (candidate.read_bytes() != saved[original] or old.read_bytes() != saved[original]
                    or set(folder.iterdir()) != {candidate, old, current, locked}):
                raise RuntimeError("Unexpected library contents after recovery")
            print("Verified conflict refusal, GIO restoration and reappearance in the gallery")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after Trash review")
        wait_until(lambda: not desktop.windows(), "Trash review window leaked")
    print("Verified separate reset and Trash, cancellation, replacement, denial, readback and recovery metadata")
    print("Verified Space on Cancel and no Space activation on the photo badge or confirmation")


def network_sign_in(broker, client, desktop, env, root, pause):
    """Record the session's exact browser arguments without opening a URL."""
    from PIL import Image

    commands = root / "bin"
    commands.mkdir()
    ip = commands / "ip"
    ip.write_text(r"""#!/bin/sh
set -eu
test "$*" = '-brief address show'
echo interfaces >> "$HOME/queries"
echo 'lab0 UP 192.0.2.8/24'
if test -f "$HOME/many"; then
    for n in 1 2 3; do echo "lab$n UP 192.0.2.$n/24"; done
fi
""")
    nmcli = commands / "nmcli"
    nmcli.write_text(r"""#!/bin/sh
set -eu
echo "$*" >> "$HOME/queries"
test "$LC_ALL" = C.UTF-8 && test "$*" = '-t networking connectivity' || exit 2
case "$(cat "$HOME/mode")" in
    missing) exit 1 ;;
    malformed) printf 'portal\nfull\n' ;;
    removed) : > "$HOME/installed"; echo portal ;;
    slow) sleep 1; echo portal ;;
    *) cat "$HOME/mode" ;;
esac
""")
    for tool in (ip, nmcli):
        tool.chmod(0o700)
    private = dict(env, PATH=str(commands) + os.pathsep + env["PATH"],
                   DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/absent")
    mode = root / "mode"
    queries = root / "queries"
    queries.touch()
    registry = root / "registry"
    marker = root / "installed"
    output = root / "received"
    output.touch()
    recorder = root / "record.py"
    recorder.write_text(
        "import json, pathlib, sys\n"
        "with pathlib.Path(__file__).with_name('received').open('a') as log:\n"
        "    print(json.dumps(sys.argv[1:]), file=log)\n"
    )
    registry.write_text(f'elaris|Elaris|elaris.svg|"{sys.executable}" "{recorder}"|Browser\n')
    mode.write_text("portal\n")
    prefs = root / ".config/finn/settings"
    before = prefs.read_bytes()
    # Each overview pairs one interface read with one cached connectivity
    # query. Only a browser request with an installed handler gets a
    # separate connectivity recheck.
    rechecks = 0
    snapshots = 0
    expected = []
    button = click(971, 257)
    park = dict(action="pointer", x=850, y=210)

    def counts():
        lines = queries.read_text().splitlines()
        if set(lines) - {"interfaces", "-t networking connectivity"}:
            raise RuntimeError(f"Unexpected network command: {lines}")
        return lines.count("interfaces"), lines.count("-t networking connectivity")

    def verify():
        if prefs.read_bytes() != before:
            raise RuntimeError("Sign-in changed preferences")

        def paired():
            addresses, cached = counts()
            if cached > addresses + rechecks:
                raise RuntimeError(f"Extra connectivity query: {queries.read_text()}")
            return addresses >= snapshots and cached == addresses + rechecks

        wait_until(paired, "Incomplete or missing network reading")
        if [json.loads(line) for line in output.read_text().splitlines()] != expected:
            raise RuntimeError("Unexpected browser launch")

    def capture(name, portal, active, reads=1, error=False):
        nonlocal snapshots, rechecks
        if reads:
            snapshots += 1
            rechecks += reads - 1
            wait_until(lambda: counts()[1] >= snapshots + rechecks, "Connectivity query missing")

        def visible(data):
            with Image.open(io.BytesIO(data)) as image:
                frame = image.convert("RGB")

            def ink(rect):
                low, high = frame.crop(rect).convert("L").getextrema()
                return high - low > 85

            colors = frame.crop((502, 640, 1028, 664)).getcolors(20000)
            warning = sum(n for n, (r, g, b) in colors if r - max(g, b) > 35) > 30
            # A translated link status can reach into the top edge of
            # the button's column. Only its centered caption is a target.
            return (has_network_overview(frame) == (not portal and reads != 0)
                    and ink((513, 234, 759, 258)) and ink((513, 294, 759, 318)) == portal
                    and ink((949, 253, 997, 265)) == active and warning == error
                    and ink((889, 479, 989, 505)))

        desktop.still(name, visible)
        verify()

    def refresh(name, value, portal=False, active=False):
        nonlocal snapshots
        snapshots = counts()[0]
        mode.write_text(value + "\n")
        action = click(942, 495) if name == "restored" else dict(action="key", chord="F5")
        desktop.act(action, park)
        capture(name, portal, active)

    with process([broker, "--socket", env["FINN_SESSION_SOCK"], "--registry", registry,
                  "--installed", marker], env):
        wait_until(lambda: Path(env["FINN_SESSION_SOCK"]).is_socket(), "No private broker")
        with process([client, "--page=network"], private) as settings:
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            capture("no-browser", True, False)
            desktop.act(button, park)
            pause(.4)
            verify()
            # External changes to the browser and portal appear in place.
            # They must never launch anything or force a connectivity check.
            marker.write_text("elaris\n")
            capture("browser-appeared", True, True)
            mode.write_text("full\n")
            capture("portal-cleared", False, False)
            for value in ("unknown", "none", "limited", "full", "missing", "malformed"):
                refresh(value, value)
                desktop.act(button, park)
                pause(.25)
                verify()
            # An off-page click cannot launch the browser or perform an
            # extra connectivity recheck outside the regular samples.
            many = root / "many"
            many.touch()
            refresh("paged", "portal", True, True)
            desktop.act(dict(action="key", chord="PageDown"), park)
            capture("off-page", False, False, reads=0)
            desktop.act(button, park)
            pause(.3)
            verify()
            many.unlink()
            refresh("available", "portal", True, True)
            mode.write_text("full\n")
            desktop.act(button, park)
            capture("changed", False, False, reads=2, error=True)
            refresh("retry", "portal", True, True)
            marker.write_text("")
            desktop.act(button, park)
            capture("uninstalled", True, False, error=True)
            marker.write_text("elaris\n")
            refresh("restored", "portal", True, True)
            # The session may refuse the request even after APP.LIST.
            mode.write_text("removed\n")
            desktop.act(button, park)
            capture("refused", True, False, reads=2, error=True)
            marker.write_text("elaris\n")
            refresh("installed", "portal", True, True)
            mode.write_text("slow\n")
            desktop.act(button, button, park)
            wait_until(lambda: output.stat().st_size > 0, "Browser argument missing")
            expected.append(["http://neverssl.com/"])
            capture("requested", True, True, reads=2)
            refresh("online", "full")
            desktop.act(click(1020, 186))
            if settings.wait(timeout=30):
                raise RuntimeError("Settings exited abnormally after a sign-in request")
            wait_until(lambda: not desktop.windows(), "Network window leaked")
    verify()
    (desktop.destination / "queries.txt").write_text(queries.read_text())
    (desktop.destination / "requests.txt").write_text(output.read_text())
    print("Verified cached sign-in status and one fixed browser URL through the private broker")


def install_interface_fixture(commands, private, root):
    """Private NetworkManager replies. No command contacts a system service."""
    private["DBUS_SYSTEM_BUS_ADDRESS"] = f"unix:path={root}/absent"
    tool = commands / "interface-service"
    tool.write_text(r"""#!/bin/sh
set -eu
test "$DBUS_SYSTEM_BUS_ADDRESS" = "unix:path=$HOME/absent"
mode=$(cat "$HOME/network-mode")
log="$HOME/network-actions"
service=org.freedesktop.NetworkManager
base=/org/freedesktop/NetworkManager
dev=$base/Devices
active=$base/ActiveConnection/5
id=ce253b94-06d3-48ba-9cac-6714cd596ef4
report() {
    cat <<END
GENERAL.DEVICE:wifi$1
GENERAL.TYPE:wifi
GENERAL.DBUS-PATH:$dev/$2
GENERAL.NM-MANAGED:$3
GENERAL.STATE:$4
GENERAL.CON-UUID:$5
GENERAL.CON-PATH:$6
GENERAL.HWADDR:02:00:00:00:00:0$1

END
}
if test "$1" = inventory; then
    echo interfaces >>"$log"
    if test "$mode" = missing; then exit 1; fi
    if test "$mode" = empty; then exit 0; fi
    if test "$mode" = duplicate; then report 0 8 yes 30 "" ""; fi
    if ! test -f "$HOME/stopped"; then
        path=1
        if test "$mode" = replaced; then path=9; fi
        report 0 "$path" yes 100 "$id" "$active"
    fi
    if test -f "$HOME/managed"; then
        report 1 2 yes 30 "" ""
    else
        report 1 2 no 10 "" ""
    fi
    report 2 3 yes 50 "" ""
    report 3 4 no 10 "" ""
    report 4 5 yes 30 "" ""
    if test -f "$HOME/stopped"; then report 0 1 no 10 "" ""; fi
    exit 0
fi
test "$LC_ALL" = C
test "$1 $2 $3 $4" = "--system --no-pager --allow-interactive-authorization=no --timeout=5s"
shift 4
case "$*" in
    "call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s $service")
        echo owner >>"$log"
        if test "$mode" = restarted; then echo 's ":1.23"'; else echo 's ":1.12"'; fi ;;
    "get-property :1.12 $dev/1 $service.Device DeviceType Interface Managed State ActiveConnection")
        echo inspect0 >>"$log"
        type=2
        if test "$mode" = wrongtype; then type=1; fi
        if test "$mode" = switched; then active=$base/ActiveConnection/6; fi
        printf '%s\n' "u $type" 's "wifi0"' 'b true' 'u 100' "o \"$active\"" ;;
    "get-property :1.12 $dev/2 $service.Device DeviceType Interface Managed State ActiveConnection")
        echo inspect1 >>"$log"
        printf '%s\n' 'u 2' 's "wifi1"' 'b false' 'u 10' 'o "/"' ;;
    "set-property :1.12 $dev/1 $service.Device Managed b false")
        echo stop >>"$log"
        if test "$mode" = denied; then exit 1; fi
        if test "$mode" = stop; then touch "$HOME/stopped"; fi ;;
    "set-property :1.12 $dev/2 $service.Device Managed b true")
        echo manage >>"$log"
        test "$mode" = manage
        touch "$HOME/managed" ;;
    "get-property :1.12 $dev/1 $service.Device DeviceType Interface Managed")
        echo confirm0 >>"$log"
        value=true
        if test -f "$HOME/stopped"; then value=false; fi
        printf '%s\n' 'u 2' 's "wifi0"' "b $value" ;;
    "get-property :1.12 $dev/2 $service.Device DeviceType Interface Managed")
        echo confirm1 >>"$log"
        test -f "$HOME/managed"
        printf '%s\n' 'u 2' 's "wifi1"' 'b true' ;;
    *) echo unexpected >>"$log"; exit 1 ;;
esac
""")
    tool.chmod(0o700)
    (commands / "busctl").symlink_to(tool)


def network_panels(client, desktop, env, root, helper, pause, changed, imports=False, forget=False,
                   interfaces=False):
    """Use finn-vpn list and private nmcli fixtures for all reads and writes."""
    from PIL import Image, ImageStat
    if helper is not None and (not helper.is_file() or not os.access(helper, os.X_OK)):
        raise RuntimeError("Pass the executable FinnOS tools/finn-vpn")
    commands = root / "network-bin"
    commands.mkdir()
    config = root / ".config/finn/settings"
    keep = config.read_bytes()
    mode = root / "network-mode"
    log = root / "network-actions"
    log.touch()
    mode.write_text("normal")
    ip = commands / "ip"
    ip.write_text("#!/bin/sh\n[ \"$*\" = '-brief address show' ] || exit 1\necho 'review0 UP 192.0.2.8/24'\n")
    ip.chmod(0o700)
    vpn = commands / "finn-vpn"
    vpn.write_text("""#!/bin/sh
set -eu
test "$*" = list && test "$NMCLI" = "$HOME/network-bin/nmcli" || exit 1
exec "$FINN_TEST_VPN" list
""")
    vpn.chmod(0o700)
    fixture = commands / "nmcli"
    fixture.write_text(r"""#!/bin/sh
set -eu
test "$LC_ALL" = C.UTF-8
mode=$(cat "$HOME/network-mode")
id=ce253b94-06d3-48ba-9cac-6714cd596ef4
first=e1285c26-4f23-4514-8a01-113d374bef77
second=9bba7f04-7d82-4c21-b606-45f3483b2681
target=b33a78f4-c01a-4ef2-9296-501e21912534
imported=c33a78f4-c01a-4ef2-9296-501e21912539
active=yes
if test -e "$HOME/tunnel-off"; then active=no; fi
case "$*" in
    '-t networking connectivity') echo full ;;
    '-t -e no -m multiline -f GENERAL.DEVICE,GENERAL.TYPE,GENERAL.DBUS-PATH,GENERAL.NM-MANAGED,GENERAL.STATE,GENERAL.CON-UUID,GENERAL.CON-PATH,GENERAL.HWADDR device show')
        exec "$HOME/network-bin/interface-service" inventory ;;
    '-t -f DEVICE device status')
        echo devices >>"$HOME/network-actions"
        echo review0 ;;
    "--wait 15 connection import type wireguard file $HOME/finn-vpn-"*"/wg-test.conf")
        echo import >>"$HOME/network-actions"
        test "$#" = 8 && test -L "$8" && test "$(readlink "$8")" = /proc/self/fd/0 || exit 2
        test "$8" -ef "$HOME/Private files/wg-test.conf" || exit 2
        test "$(stat -c %a "$(dirname "$8")")" = 700 || exit 2
        case "$mode" in
            import-denied) exit 1 ;;
            import-unconfirmed) ;;
            import-save) touch "$HOME/imported" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 2 ;;
        esac
        printf "Connection 'wg-test' (%s) successfully added.\n" "$imported" ;;
    "--wait 15 connection down uuid $target"|"--wait 15 connection up uuid $target")
        echo "$4" >>"$HOME/network-actions"
        test "$#" = 6 || exit 2
        case "$mode" in
            denied) exit 1 ;;
            unchanged) exit 0 ;;
            apply) test "$4" = down && test "$active" = yes && touch "$HOME/tunnel-off" ;;
            restore) test "$4" = up && test "$active" = no && rm "$HOME/tunnel-off" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 2 ;;
        esac ;;
    '-t -f NAME,UUID,TYPE,ACTIVE,STATE connection show')
        echo ids >>"$HOME/network-actions"
        case "$mode" in
            import-*)
                if test "$mode" = import-conflict; then echo "wg-test:$id:ethernet:no:"; fi
                if test -e "$HOME/imported"; then echo "wg-test:$imported:wireguard:no:"; fi
                exit 0 ;;
        esac
        test "$mode" != legacy || exit 1
        if test "$mode" = swapped; then target=$id; fi
        state=activated
        if test "$active" = no; then state=; fi
        if test "$mode" = moving; then state=deactivating; fi
        if test "$mode" = duplicate; then echo "個人:$first:ethernet:no:"; fi
        printf '%s\n' 'Campus\: staff:b33a78f4-c01a-4ef2-9296-501e21912530:vpn:yes:activated' \
            'Studio\\Review:b33a78f4-c01a-4ef2-9296-501e21912531:wireguard:no:' \
            'İstanbul:b33a78f4-c01a-4ef2-9296-501e21912532:vpn:yes:activating' \
            'Büro:b33a78f4-c01a-4ef2-9296-501e21912533:vpn:no:' \
            "個人:$target:wireguard:$active:$state" ;;
    "--wait 8 connection modify uuid $second connection.autoconnect yes connection.autoconnect-priority 10 connection.metered no 802-11-wireless.cloned-mac-address random")
        echo update >>"$HOME/network-actions"
        test "$#" = 14 || exit 2
        case "$mode" in
            denied) exit 1 ;;
            unchanged) exit 0 ;;
            apply) echo saved >"$HOME/wifi-options" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 2 ;;
        esac ;;
    '-t -f DEVICE,TYPE,STATE,CONNECTION dev status')
        echo adapters >>"$HOME/network-actions"
        echo 'review0:wifi:disconnected:' ;;
    '-t -f WIFI-HW,WIFI general')
        echo power >>"$HOME/network-actions"
        echo 'enabled:disabled' ;;
    '-t -f UUID,TYPE,ACTIVE,READONLY,DBUS-PATH connection show')
        echo inventory >>"$HOME/network-actions"
        if test "$mode" = partial && test -e "$HOME/submitted"; then exit 0; fi
        prefix=/org/freedesktop/NetworkManager/Settings
        echo "$first:802-11-wireless:no:no:$prefix/1"
        test ! -e "$HOME/removed" || exit 0
        active=no; readonly=no; number=2
        case "$mode" in
            busy) active=yes ;;
            locked) readonly=yes ;;
            recycled) number=3 ;;
            duplicate) echo "$second:802-11-wireless:no:no:$prefix/3" ;;
            invalid) echo 'bad'; exit 0 ;;
        esac
        echo "$second:802-11-wireless:$active:$readonly:$prefix/$number" ;;
    '-t -f NAME,UUID,TYPE,AUTOCONNECT,ACTIVE connection show')
        echo saved >>"$HOME/network-actions"
        test "$mode" != empty || exit 0
        test "$mode" != missing || exit 1
        printf '%s\n' "Wired:$id:802-3-ethernet:yes:yes" \
            "Üniversite\: Nord\\\\West:$first:802-11-wireless:yes:no" \
            'Settings:9bba7f04-7d82-4c21-b606-45f3483b2680:802-11-wireless:no:no' \
            'İş:9bba7f04-7d82-4c21-b606-45f3483b2682:802-11-wireless:yes:no' \
            '個人:9bba7f04-7d82-4c21-b606-45f3483b2683:802-11-wireless:no:no'
        test ! -e "$HOME/removed" || exit 0
        printf '%s\n' "Üniversite\: Nord\\\\West:$second:802-11-wireless:no:no" ;;
    '-t -e no -m multiline -f connection.id,connection.uuid,connection.type,connection.autoconnect,connection.autoconnect-priority,connection.metered,802-11-wireless.ssid,802-11-wireless.hidden,802-11-wireless.cloned-mac-address,802-11-wireless.mode,802-11-wireless-security.key-mgmt,GENERAL.STATE,GENERAL.DEVICES,GENERAL.UUID connection show uuid '*)
        case "$*" in
            *" uuid $first")
                echo first >>"$HOME/network-actions"
                uuid=$first; ssid='Review café'; auto=yes; rank=20 ;;
            *" uuid $second")
                echo second >>"$HOME/network-actions"
                uuid=$second; ssid='Manual copy'; auto=no; rank=-10 ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 1 ;;
        esac
        test "$mode" != missing || exit 1
        if test "$mode" = changed; then uuid=$id; fi
        if test "$mode" = replaced; then ssid="Different SSID"; fi
        if test "$mode" = reordered; then rank=85; fi
        cost=yes; mac=stable
        if test "$uuid" = "$second" && test -e "$HOME/wifi-options"; then
            auto=yes; rank=10; cost=no; mac=random
        fi
        printf '%s\n' 'connection.id:Üniversite: Nord\West' "connection.uuid:$uuid" \
            "connection.autoconnect:$auto" "connection.autoconnect-priority:$rank" \
            "connection.metered:$cost" "802-11-wireless.cloned-mac-address:$mac" \
            "802-11-wireless.ssid:$ssid"
        cat <<'END'
connection.type:802-11-wireless
802-11-wireless.hidden:yes
802-11-wireless.mode:infrastructure
802-11-wireless-security.key-mgmt:sae
END
        case "$mode" in
            live|joining|unrelated)
                state=activated
                if test "$mode" = joining; then state=activating; fi
                if test "$mode" = unrelated; then uuid=$id; fi
                printf '%s\n' "GENERAL.STATE:$state" "GENERAL.DEVICES:review0" "GENERAL.UUID:$uuid" ;;
        esac
        ;;
    "--wait 8 connection modify uuid $id connection.autoconnect yes 802-3-ethernet.mtu 1489 802-3-ethernet.cloned-mac-address stable")
        echo link-update >>"$HOME/network-actions"
        test "$#" = 12 || exit 2
        case "$mode" in
            denied) exit 1 ;;
            unchanged) exit 0 ;;
            link-apply) touch "$HOME/link-saved" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 2 ;;
        esac ;;
    "--wait 8 connection modify uuid $id ipv4."*)
        test "$mode" = save-address || exit 2
        case "$*" in
            *" ipv4.addresses 192.0.2.91/24")
                test "$7" = ipv4.addresses && test "$#" = 8 || exit 2
                echo manual >"$HOME/ip-mode" ;;
            *" ipv4.dns 192.0.2.54,192.0.2.55 ipv4.dns-search office.example,lab.example")
                test "$7" = ipv4.dns && test "$#" = 10 || exit 2
                echo custom >"$HOME/dns-mode" ;;
            *" ipv4.dns  ipv4.dns-search  ipv4.ignore-auto-dns no")
                test "$#" = 12 && test -z "$8${10}" || exit 2
                echo automatic >"$HOME/dns-mode" ;;
            *" ipv4.method disabled ipv4.addresses  ipv4.gateway ")
                test "$#" = 12 && test -z "${10}${12}" || exit 2
                echo disabled >"$HOME/ip-mode" ;;
            *" ipv4.method auto")
                test "$#" = 8 || exit 2
                echo auto >"$HOME/ip-mode" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 2 ;;
        esac
        echo address-update >>"$HOME/network-actions" ;;
    '-t -e yes -f NAME,DEVICE,TYPE,UUID connection show --active')
        echo active >>"$HOME/network-actions"
        test "$mode" != empty || exit 0
        test "$mode" != missing || exit 1
        printf '%s:%s\n' 'Geschäft\: Nord\\West:review0:802-3-ethernet' "$id" ;;
    '-t -e no -m multiline -f GENERAL.DEVICE,GENERAL.TYPE,GENERAL.CONNECTION,GENERAL.CON-UUID,GENERAL.HWADDR,GENERAL.DRIVER,GENERAL.MTU,CAPABILITIES.SPEED device show review0')
        echo hardware >>"$HOME/network-actions"
        test "$mode" != olddevice || exit 1
        if test "$mode" = hotplug; then id=$first; fi
        printf '%s\n' "GENERAL.CON-UUID:$id" 'GENERAL.CONNECTION:Geschäft: Nord\West'
        cat <<'END'
GENERAL.DEVICE:review0
GENERAL.TYPE:ethernet
GENERAL.DRIVER:Display
GENERAL.HWADDR:02:00:00:00:00:03
GENERAL.MTU:1500
CAPABILITIES.SPEED:2500 Mb/s
END
        ;;
    "-t -e no -m multiline -f connection.id,connection.type,connection.uuid,connection.autoconnect,ipv4.method,ipv4.addresses,ipv4.gateway,ipv4.dns,ipv4.dns-search,ipv4.ignore-auto-dns,ipv6.method,802-3-ethernet.mtu,802-11-wireless.mtu,802-3-ethernet.cloned-mac-address,802-11-wireless.cloned-mac-address,GENERAL.DEVICES,IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,IP4.DOMAIN,IP6.ADDRESS,IP6.GATEWAY,IP6.DNS connection show uuid $id")
        echo details >>"$HOME/network-actions"
        device=review0
        if test "$mode" = changed; then device=other0; fi
        auto=no size=1432 policy=random
        if test "$mode" = link-edited; then size=1510; fi
        if test -f "$HOME/link-saved"; then auto=yes size=1489 policy=stable; fi
        printf '%s\n' "connection.autoconnect:$auto" "802-3-ethernet.mtu:$size" \
            "802-3-ethernet.cloned-mac-address:$policy"
        printf '%s\n' 'connection.id:Geschäft: Nord\West' "connection.uuid:$id" "GENERAL.DEVICES:$device"
        method=manual address=192.0.2.89/24 gateway=192.0.2.1
        servers=192.0.2.53 domains=dept.test,docs.test ignore=yes
        if test -f "$HOME/ip-mode"; then
            method=$(cat "$HOME/ip-mode")
            if test "$method" = manual; then address=192.0.2.91/24; else address= gateway=; fi
        fi
        if test -f "$HOME/dns-mode"; then
            if test "$(cat "$HOME/dns-mode")" = custom; then
                servers=192.0.2.54,192.0.2.55 domains=office.example,lab.example
            else
                servers= domains= ignore=no
            fi
        fi
        if test "$mode" = advanced; then address=192.0.2.89/24,192.0.2.90/24 ignore=no; fi
        printf '%s\n' connection.type:802-3-ethernet "ipv4.method:$method" \
            "ipv4.addresses:$address" "ipv4.gateway:$gateway" "ipv4.dns:$servers" \
            "ipv4.dns-search:$domains" "ipv4.ignore-auto-dns:$ignore" ipv6.method:auto
        if test "$mode" = normal || test "$mode" = scopes; then
            cat <<'END'
IP4.ADDRESS[1]:192.0.2.8/24
IP4.GATEWAY:192.0.2.1
IP4.DNS[1]:192.0.2.54
IP4.DNS[2]:192.0.2.55
IP4.DOMAIN[1]:dept.test
IP6.ADDRESS[1]:2001:db8::89/64
IP6.GATEWAY:fe80::1
IP6.DNS[1]:2001:db8::53
END
        fi
        if test "$mode" = scopes; then
            printf '%s\n' 'IP6.ADDRESS[3]:fd12:3456::42/48' 'IP6.ADDRESS[2]:FE80::1234%review0/64'
        fi ;;
    '-t -f NAME,TYPE,ACTIVE connection show')
        echo profiles >>"$HOME/network-actions"
        case "$mode" in
            import-*)
                if test -e "$HOME/imported"; then echo 'wg-test:wireguard:no'; fi
                exit 0 ;;
        esac
        test "$mode" != empty || exit 0
        test "$mode" != missing || exit 1
        printf '%s\n' 'Other:802-3-ethernet:yes' 'Campus\: staff:vpn:yes' 'Studio\\Review:vpn:no' \
            'İstanbul:vpn:yes' 'Büro:vpn:no' "個人:wireguard:$active" ;;
    *) echo unexpected >>"$HOME/network-actions"; exit 1 ;;
esac
""")
    fixture.chmod(0o700)
    private = dict(env, PATH=str(commands) + os.pathsep + env["PATH"],
                   NMCLI=str(fixture), FINN_TEST_VPN=str(helper.resolve()) if helper else "")
    expected = []

    def key(chord):
        return dict(action="key", chord=chord)

    def presented(pages="", rows=1, overview=False):
        # Refresh is absent while waiting for a helper. A settled loading
        # caption is not a snapshot, even if the helper has already exited.
        def ready(data):
            with Image.open(io.BytesIO(data)) as frame:
                mono = frame.convert("L")

                def text(box):
                    return ImageStat.Stat(mono.crop(box)).stddev[0] > 6

                visible = (text((522, 478, 662, 507)), text((702, 478, 842, 507)),
                           text((875, 478, 1015, 507)))
                # form_action parks the pointer in the header. A slow
                # repaint can still leave one paging button highlighted
                # across several identical captures. Compare their fills
                # inside the focus rings, away from localized captions.
                fills = [mono.getpixel((x, 490)) for x, shown in
                         zip((524, 712, 882), visible) if shown]
                positions = (317, 377) if overview else (233, 293, 353, 413)
                return (visible == ("p" in pages, "n" in pages, True)
                        and (not overview or has_network_overview(mono))
                        and max(fills) - min(fills) <= 4
                        and all(text((505, y, 1027, y + 45)) == (n < rows)
                                for n, y in enumerate(positions)))
        return ready

    def step(name, action, reads="", state="normal", pages="", rows=1, clear_error=False, overview=False):
        nonlocal previous
        mode.write_text(state)
        desktop.form_action(action)
        expected.extend(reads.split())
        wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                   f"No Network response for {name}")
        pause(.35)
        result = presented(pages, rows, overview)
        updated = changed(previous, (505, 225, 1027, 468), .15)
        # A fresh read can return identical rows after an error. Wait for
        # the footer to clear in that case, even if focus has already moved.
        previous = desktop.still(name, lambda data: result(data) and
                                 (not form_error(data) if clear_error else updated(data)))
        if name in ("saved", "wifi-refreshed", "saved-back"):
            snapshot = ["adapters", "power"]
            if name == "saved-back":
                # Escape shows the disabled radio again. Exercise a complete
                # passive refresh even on fast hosts. No scan is expected.
                expected.extend(snapshot)
            wait_until(lambda: wifi_page_trace(log, expected, snapshot),
                       f"Unexpected Wi-Fi page queries on {name}")
        elif expected != log.read_text().splitlines():
            raise RuntimeError(f"Unexpected commands on {name}")
        if keep != config.read_bytes():
            raise RuntimeError(f"Unexpected preference writes on {name}")
        return previous

    def profile_warning(rgb):
        footer = rgb.crop((505, 505, 1027, 552))
        return any(r - max(g, b) > 65 for _, (r, g, b) in
                   footer.getcolors(footer.width * footer.height))

    def manage_interfaces():
        nonlocal previous
        inventory = "owner interfaces owner"
        first_switch = click(991, 258)
        confirm = click(904, 584)

        def review(name, action=first_switch):
            nonlocal previous
            desktop.form_action(action)
            pause(.35)

            def ready(data):
                with Image.open(io.BytesIO(data)) as image:
                    r, g, b = image.convert("RGB").getpixel((808, 581))
                    return b - max(r, g) > 65
            previous = desktop.still(name + "-check", ready)
            if log.read_text().splitlines() != expected:
                raise RuntimeError("Review issued an unexpected command")

        step("interfaces", click(898, 584), inventory, pages="n", rows=4)
        # The third interface is still changing state and has no switch.
        desktop.form_action(click(991, 378))
        desktop.form_action(click(524, 378))
        pause(.35)
        previous = desktop.still("interfaces-read-only", presented("n", 4))
        # The artwork is part of the existing switch target. The glyph
        # on the read-only row above must have remained inert.
        review("initial", click(524, 258))
        step("cancel", key("Enter"), pages="n", rows=4)
        review("keyboard", key("Space"))
        step("escape", key("Escape"), pages="n", rows=4)
        review("refresh", key("Enter"))
        step("refresh", key("F5"), inventory, pages="n", rows=4)
        for case, calls in [
                ("replaced", inventory), ("restarted", inventory),
                ("wrongtype", inventory + " inspect0"), ("switched", inventory + " inspect0"),
                ("denied", inventory + " inspect0 owner stop"),
                ("stale", inventory + " inspect0 owner stop confirm0")]:
            review(case)
            result = step(case, confirm, calls + " " + inventory, case, "n", 4)
            if not form_error(result) or (root / "stopped").exists():
                raise RuntimeError("Unexpected Wi-Fi management result for " + case)
            step(case + "-refresh", key("F5"), inventory, pages="n", rows=4, clear_error=True)

        review("stop")
        desktop.form_action(key("Tab"))
        result = step("stopped", key("Enter"),
                      inventory + " inspect0 owner stop confirm0 owner " + inventory, "stop", "p", 1)
        if form_error(result) or not (root / "stopped").exists():
            raise RuntimeError("Could not confirm the selected interface was released")
        step("updated", key("PageUp"), pages="n", rows=4)
        review("manage")
        result = step("managed", confirm,
                      inventory + " inspect1 owner manage confirm1 owner " + inventory, "manage", "n", 4)
        if form_error(result) or not (root / "managed").exists():
            raise RuntimeError("Could not confirm the second interface is managed")
        step("interfaces-invalid", key("F5"), inventory, "duplicate")
        step("interfaces-empty", key("F5"), inventory, "empty")
        step("interfaces-missing", key("F5"), "owner interfaces", "missing")
        step("interfaces-back", key("Escape"), reads, pages="n", rows=4)
        step("interfaces-overview", key("Escape"), overview=True)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("Wi-Fi interface review did not close normally")
        wait_until(lambda: not desktop.windows(), "Wi-Fi interface review still mapped")
        (desktop.destination / "interface-commands.txt").write_text(log.read_text())

    def edit_addresses():
        nonlocal previous
        ip_button, dns_button = click(975, 317), click(975, 437)
        save = click(890, 578)
        left, middle, right = click(585, 308), click(762, 308), click(939, 308)

        def replace(y, text):
            return click(824, y), key("Ctrl+A"), dict(action="type", text=text)

        def edit(name, mode_x, *actions, enabled=False, warning=False, focus_x=None):
            nonlocal previous
            desktop.form_action(*actions)
            # A prefix of a pasted name or typed address may itself be
            # valid. Honor --settle here too, before the stability check.
            pause(.35)

            def visible(data):
                with Image.open(io.BytesIO(data)) as frame:
                    rgb = frame.convert("RGB")

                    def selected(x, y):
                        r, g, b = rgb.getpixel((x, y))
                        return b - max(r, g) > 65
                    # The segment can repaint before the focus ring.
                    return (selected(mode_x, 308) and selected(818, 573) == enabled
                            and (focus_x is None or selected(focus_x, 310))
                            and profile_warning(rgb) == warning)
            previous = desktop.still(name, visible)
            if expected != log.read_text().splitlines() or keep != config.read_bytes():
                raise RuntimeError(f"Unexpected profile write on {name}")

        def apply(name):
            actions = f"{reads} address-update {reads} {reads}"
            if form_error(step(name, save, actions, "save-address", "n", 4)):
                raise RuntimeError(f"Could not confirm {name}")

        edit("ipv4", 702, ip_button)
        # Re-enter the equivalent prefix and dotted mask. Neither should
        # enable Save. Await the error state between these two valid forms
        # so a delayed frame cannot satisfy the next check.
        changed_mask = changed(previous, (665, 405, 850, 431), .5)
        edit("ipv4-zero", 702, *replace(418, "0"), warning=True)
        edit("ipv4-prefix", 702, *replace(418, "24"), click(824, 469))
        if not changed_mask(previous):
            raise RuntimeError("Manual profile did not open with a dotted mask")
        edit("ipv4-range", 702, *replace(418, "33"), warning=True)
        edit("ipv4-dotted", 702, *replace(418, "255.255.255.0"), click(824, 469))
        if changed_mask(previous):
            raise RuntimeError("Saved and re-entered subnet masks differ")
        edit("ipv4-dns-conflict", 878, right, warning=True, focus_x=855)
        edit("ipv4-manual", 702, middle, focus_x=678)
        edit("ipv4-mask", 702, *replace(418, "255.0.255.0"), warning=True)
        edit("ipv4-invalid-save", 702, save, warning=True)
        edit("ipv4-new", 702, *replace(418, "255.255.255.0"),
             *replace(367, "192.0.2.91"), enabled=True)
        step("ipv4-cancel", key("Escape"), pages="n", rows=4)
        edit("ipv4-return", 702, key("Enter"))
        edit("ipv4-ready", 702, *replace(367, "192.0.2.91"), enabled=True)
        if not form_error(step("advanced", save, f"{reads} {reads}", "advanced", "n", 4)):
            raise RuntimeError("Concurrent address changes must prevent saving")
        desktop.form_action(ip_button, dns_button)
        previous = desktop.still("read-only", presented("n", 4))
        step("ipv4-refresh", key("F5"), reads, pages="n", rows=4)
        edit("ipv4-edit", 702, ip_button)
        edit("ipv4-draft", 702, *replace(367, "192.0.2.91"), enabled=True)
        apply("ipv4-saved")
        edit("dns", 790, dns_button)
        edit("dns-invalid", 790, *replace(383, "192.0.2.257"), warning=True)
        # The DNS and domain errors share a footer. Verify a valid draft
        # between them to avoid accepting the previous warning twice.
        edit("dns-servers", 790, *replace(383, "192.0.2.54, 192.0.2.55"), enabled=True)
        edit("domains-invalid", 790, *replace(460, "lab..example"), warning=True)
        edit("dns-draft", 790, *replace(460, "office.example, lab.example"), enabled=True)
        apply("dns-saved")
        edit("dns-custom", 790, dns_button)
        edit("dns-clearing", 525, left, enabled=True, focus_x=500)
        apply("dns-auto")
        edit("ipv4-static", 702, ip_button)
        edit("ipv4-disabling", 878, middle, key("Right"), key("Space"),
             enabled=True, focus_x=855)
        apply("ipv4-off")
        desktop.form_action(dns_button)
        previous = desktop.still("dns-disabled", presented("n", 4))
        edit("ipv4-disabled", 878, ip_button)
        edit("ipv4-automatic", 525, left, enabled=True, focus_x=500)
        apply("ipv4-dhcp")
        step("ipv4-back", key("Escape"), overview=True)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("Network Details did not close normally")
        wait_until(lambda: not desktop.windows(), "Network Details still mapped")
        (desktop.destination / "network-commands.txt").write_text(log.read_text())

    def import_profiles():
        # Use a deterministic path inside the client's temporary working
        # directory, even under qemu-user. This file has no peers or keys.
        folder = root / "Private files"
        folder.mkdir(mode=0o700)
        source = folder / "wg-test.conf"
        original = b"[Interface]\nAddress=192.0.2.23/32\n"
        source.write_bytes(original)
        source.chmod(0o600)
        (folder / "review0.conf").write_bytes(original)
        (folder / "link.conf").symlink_to(source)
        path = "/proc/self/cwd/Private files/"
        draft = path + source.name
        review, confirm = click(948, 577), click(627, 577)

        def form(name, *actions, reads="", state="import-open", stage="draft", warning=False):
            nonlocal previous
            mode.write_text(state)
            desktop.form_action(*actions)
            expected.extend(reads.split())
            wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                       f"Missing import query on {name}")

            def visible(data):
                with Image.open(io.BytesIO(data)) as frame:
                    rgb = frame.convert("RGB")

                    def blue(x):
                        r, _, b = rgb.getpixel((x, 576))
                        return b - r > 100

                    # Trust and routing notices are present throughout.
                    if any(ImageStat.Stat(rgb.crop((516, y, 1002, y + 30)).convert("L")).stddev[0] < 5
                           for y in (376, 409, 446)):
                        return False
                    text = rgb.crop((503, 501, 1024, 541))
                    danger = any(r - max(g, b) > 70 for y in range(text.height)
                                 for r, g, b in (text.getpixel((x, y)) for x in range(text.width)))
                    return (blue(516) == (stage == "review")
                            and blue(901) == (stage == "draft")
                            and danger == warning)

            previous = desktop.still("import-" + name, visible)
            if (expected != log.read_text().splitlines() or keep != config.read_bytes()
                    or source.read_bytes() != original or list(root.glob("finn-vpn-*"))):
                raise RuntimeError(f"Unexpected VPN import side effects on {name}")

        def enter(name, value=draft):
            # The first edit enables Review on the next presented frame.
            # A single MCP batch could otherwise click a disabled target.
            form("draft-" + name, click(763, 329), key("Ctrl+A"), dict(action="type", text=value))

        def back(label):
            after = step("vpn-" + label, key("Escape"), state="import-open")
            with Image.open(io.BytesIO(after)) as frame:
                r, _, b = frame.convert("RGB").getpixel((890, 533))
                if b - r < 100:
                    raise RuntimeError(f"Import lost keyboard focus on {label}")
            return after

        opened = click(963, 539)
        initial = step("vpn-empty", click(946, 584), "profiles", "import-open")
        form("empty", opened, stage="empty")
        enter("invalid", "wg-test.conf")
        form("invalid", review, warning=True)
        enter("link", path + "link.conf")
        form("link", review, warning=True)
        enter("device", path + "review0.conf")
        form("device", review, reads="ids devices", warning=True)
        enter("duplicate")
        form("duplicate", review, reads="ids", state="import-conflict", warning=True)
        form("check", review, reads="ids devices", stage="review")
        # A repeated click at Review cannot confirm the request.
        form("edit", review)
        form("keyboard", key("Enter"), reads="ids devices", stage="review")
        first = back("cancel")
        if changed(initial, (505, 236, 1026, 281), .1)(first):
            raise RuntimeError("Cancel changed the VPN list")
        for case, reads in [
                ("replaced", "ids devices profiles"),
                ("conflict", "ids profiles"),
                ("denied", "ids devices import ids profiles"),
                ("unconfirmed", "ids devices import ids profiles"),
                ("save", "ids devices import ids profiles ids")]:
            form("start-" + case, opened, stage="empty")
            enter(case)
            form("review-" + case, review, reads="ids devices", stage="review")
            if case == "replaced":
                swap = folder / "new"
                swap.write_bytes(original)
                swap.chmod(0o600)
                swap.replace(source)
            saved = case == "save"
            form(case, confirm, reads=reads, state="import-" + case, stage="result", warning=not saved)
            # A second click cannot repeat a completed or uncertain request.
            desktop.form_action(confirm)
            after = back("after-" + case)
            if changed(initial, (505, 236, 1026, 281), .3)(after) != saved:
                raise RuntimeError(f"Incorrect VPN list after {case}")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("VPN import did not close normally")
        wait_until(lambda: not desktop.windows(), "VPN import still mapped")
        (desktop.destination / "import-commands.txt").write_text(log.read_text())
        print("Verified WireGuard review, cancellation, replacement, denial and UUID readback")

    def forget_profiles():
        nonlocal previous
        expected.extend(["adapters", "power"])
        previous = desktop.still("wifi", presented(rows=2))
        step("saved", click(757, 584), "saved", pages="n", rows=4)
        step("same-name", key("PageDown"), pages="p")
        options, review, confirm = click(956, 539), click(963, 252), click(901, 584)

        def edit(name, action, reads="", state="normal", reviewing=False):
            nonlocal previous
            mode.write_text(state)
            desktop.form_action(action)
            expected.extend(reads.split())
            wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                       f"Missing review requests for {name}")
            pause(.35)

            def ready(data):
                with Image.open(io.BytesIO(data)) as image:
                    pixels = image.convert("RGB")
                    mono = pixels.convert("L")
                    if reviewing:
                        # The UUID and review message must both be present.
                        return all(ImageStat.Stat(mono.crop(box)).stddev[0] > 8
                                   for box in [(515, 471, 717, 488), (505, 520, 935, 553)])
                    r, g, b = pixels.getpixel((889, 519))
                    return b - max(r, g) > 65

            previous = desktop.still(name, ready)
            if expected != log.read_text().splitlines() or config.read_bytes() != keep:
                raise RuntimeError("Unexpected action during " + name)

        def select(label):
            step(label + "-details", click(974, 256), "second", pages="n", rows=4)
            edit(label + "-options", options)

        inspect = "owner second inventory owner"
        request = inspect + " forget inventory owner"
        select("initial")
        edit("review", review, inspect, reviewing=True)
        edit("cancel-default", key("Enter"))
        edit("repeat", key("Enter"), inspect, reviewing=True)
        edit("cancel-escape", key("Escape"))
        edit("dirty", click(973, 289))
        edit("dirty-no-review", review)
        edit("undo", click(973, 289))
        for state in ("busy", "locked", "invalid", "duplicate"):
            edit(state, review, "owner second inventory", state, True)
            edit(state + "-disabled", confirm, state=state, reviewing=True)
            edit(state + "-cancel", key("Escape"))
        edit("before-refresh", review, inspect, reviewing=True)
        step("refresh", key("F5"), "second", "live", "n", 4)
        edit("active", options)
        edit("active-no-review", review)
        step("reload", key("F5"), "second", pages="n", rows=4)
        edit("fresh", options)

        for state, reads in [("replaced", "owner second"), ("joining", "owner second"),
                             ("recycled", inspect), ("restarted", inspect),
                             ("busy", "owner second inventory"), ("denied", request),
                             ("unconfirmed", request), ("partial", request), ("remove", request)]:
            edit(state + "-check", review, inspect, reviewing=True)
            removed = state == "remove"
            if removed:
                edit("keyboard-confirm", key("Tab"), reviewing=True)
            result = step(state + "-result", key("Enter") if removed else confirm,
                          reads + " saved", state, "" if removed else "p", 4 if removed else 1)
            if form_error(result) == removed or (root / "removed").exists() != removed:
                raise RuntimeError("Incorrect removal result for " + state)
            if not removed:
                select(state + "-retry")
        # A different SSID has the exact same display name and must survive.
        step("retained", click(974, 256), "first", pages="n", rows=4)
        step("back", key("Escape"), rows=4)
        step("wifi-refreshed", key("Escape"), "adapters power", rows=2)
        if (root / "removed").read_text().strip() != "9bba7f04-7d82-4c21-b606-45f3483b2681":
            raise RuntimeError("Incorrect UUID removed")
        (desktop.destination / "actions.txt").write_text(log.read_text())
        print("Verified Forget, cancellation, identity checks, authority failures and readback")

    if interfaces:
        install_interface_fixture(commands, private, root)

    if forget:
        private["DBUS_SYSTEM_BUS_ADDRESS"] = f"unix:path={root}/no-system-bus"
        bus = commands / "busctl"
        bus.write_text(r"""#!/bin/sh
set -eu
test "$DBUS_SYSTEM_BUS_ADDRESS" = "unix:path=$HOME/no-system-bus"
test "$1 $2 $3 $4" = "--system --no-pager --allow-interactive-authorization=no --timeout=5s"
shift 4
mode=$(cat "$HOME/network-mode")
case "$*" in
    "call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s org.freedesktop.NetworkManager")
        test "$#" = 7
        echo owner >>"$HOME/network-actions"
        if test "$mode" = restarted; then echo 's ":1.95"'; else echo 's ":1.87"'; fi ;;
    "call :1.87 /org/freedesktop/NetworkManager/Settings/2 org.freedesktop.NetworkManager.Settings.Connection Delete")
        test "$#" = 5
        echo forget >>"$HOME/network-actions"
        case "$mode" in
            denied) exit 4 ;;
            unconfirmed) exit 0 ;;
            partial) echo ambiguous >"$HOME/submitted" ;;
            remove) echo 9bba7f04-7d82-4c21-b606-45f3483b2681 >"$HOME/removed" ;;
            *) echo unexpected >>"$HOME/network-actions"; exit 1 ;;
        esac ;;
    *) echo unexpected >>"$HOME/network-actions"; exit 1 ;;
esac
""")
        bus.chmod(0o700)
        with process([client, "--page=wifi"], private, cwd=root):
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            pause(.6)
            return forget_profiles()

    if imports:
        private["DBUS_SYSTEM_BUS_ADDRESS"] = f"unix:path={root}/no-system-bus"
        with process([client, "--page=network"], private, cwd=root) as settings:
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            previous = desktop.still("network", presented(overview=True))
            return import_profiles()

    with process([client, "--page=network"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(.6)
        previous = desktop.still("network", presented(overview=True))
        reads = "active details hardware"
        if helper is not None and not interfaces:
            # Search never selects a device, connects a profile or opens
            # Import. Escape returns to the same Network overview.
            for title, label, queries in [("Network Details", "details", reads),
                                          ("VPN", "vpn", "profiles ids")]:
                desktop.act(key("Ctrl+F"), dict(action="type", text=title))
                step(label + "-search", key("Enter"), queries, pages="n", rows=4)
                returned = step(label + "-search-back", key("Escape"), overview=True)
                # Search returns focus to the same footer button. Use it
                # without first clicking the destination.
                desktop.form_action(key("Ctrl+Space"), key("Shift+Space"))
                desktop.still(label + "-guarded", lambda data: data == returned)
                step(label + "-space", key("Space"), queries, pages="n", rows=4)
                if label == "vpn":
                    desktop.form_action(key("Shift+Tab"))
                    desktop.still("vpn-back-focus", lambda data: focus_ring(data, (528, 563, 997, 570)))
                    step("vpn-space-back", key("Space"), overview=True)
                else:
                    step("details-space-back", key("Escape"), overview=True)
        first = step("details", click(577, 584), reads, pages="n", rows=4)
        if interfaces:
            return manage_interfaces()
        if helper is None:
            return edit_addresses()
        step("details-dns", key("PageDown"), pages="pn", rows=4)
        step("details-mtu", click(762, 493), pages="pn", rows=4)
        step("details-link", key("PageDown"), pages="p", rows=3)
        step("details-previous", key("PageUp"), pages="pn", rows=4)
        step("details-scopes", key("F5"), reads, "scopes", "n", 4)
        step("details-scopes-link", key("PageDown"), pages="pn", rows=4)
        step("details-scopes-local", key("PageDown"), pages="pn", rows=4)
        step("details-configured", key("F5"), reads, "configured", "n", 4)
        step("details-hotplug", key("F5"), reads, "hotplug")
        step("details-fallback", key("F5"), reads, "olddevice", "n", 4)
        step("details-fallback-middle", key("PageDown"), pages="pn", rows=4)
        step("details-fallback-end", key("PageDown"), pages="p", rows=3)
        step("details-changed", click(943, 493), "active details", "changed")
        step("details-empty", key("F5"), "active", "empty")
        step("details-missing", key("F5"), "active", "missing")
        restored = step("details-restored", key("F5"), reads, pages="n", rows=4)
        if changed(first, (505, 235, 1027, 468), .1)(restored):
            raise RuntimeError("Connection details did not recover")

        def link(name, *actions, stable=False, dirty=False, warning=False):
            nonlocal previous
            desktop.form_action(*actions)

            def visible(data):
                with Image.open(io.BytesIO(data)) as frame:
                    pixels = frame.convert("RGB")

                    def selected(x, y):
                        r, g, b = pixels.getpixel((x, y))
                        return b - max(r, g) > 65
                    # Right and Space move focus after the preset changes.
                    # Wait for the keyboard ring on the final draft as well
                    # as its fill. The previous preset can still own focus.
                    return (selected(875 if stable else 704, 473)
                            and (not (stable and dirty) or selected(875, 455))
                            and profile_warning(pixels) == warning
                            and selected(818, 573) == dirty)
            previous = desktop.still("link-" + name, visible)
            if expected != log.read_text().splitlines() or keep != config.read_bytes():
                raise RuntimeError(f"Unexpected write while editing {name}")

        options = click(956, 539)
        save = click(883, 578)
        size = click(616, 360)
        link("open", options)
        link("invalid", size, key("Ctrl+A"), dict(action="type", text="9001"), warning=True)
        link("invalid-save", save, warning=True)
        link("clear", click(995, 360), dirty=True)
        step("link-cancel", key("Escape"), pages="n", rows=4)
        link("return", key("Enter"))
        step("link-discard", key("F5"), reads, pages="n", rows=4)
        for case in ("hotplug", "link-edited", "denied", "unchanged", "link-apply"):
            link(case, options)
            link(case + "-draft", click(973, 289), size, key("Ctrl+A"),
                 dict(action="type", text="1489"), click(738, 473),
                 key("Right"), key("Space"), stable=True, dirty=True)
            sent = case not in ("hotplug", "link-edited")
            actions = f"{reads} link-update {reads} {reads}" if sent else f"{reads} {reads}"
            missing = case == "hotplug"
            result = step("link-result-" + case, save, actions, case,
                          "" if missing else "n", 1 if missing else 4)
            if form_error(result) != (case != "link-apply"):
                raise RuntimeError(f"Wrong link save result for {case}")
            step("link-refresh-" + case, key("F5"), reads, pages="n", rows=4)
        link("saved", options, stable=True)
        if not (root / "link-saved").exists():
            raise RuntimeError("Link update did not reach the selected UUID")
        step("link-exit", key("Escape"), pages="n", rows=4)
        step("details-back", key("Escape"), overview=True)
        first = step("vpn", click(946, 584), "profiles ids", pages="n", rows=4)
        desktop.form_action(click(969, 437))
        pause(.3)
        if log.read_text().splitlines() != expected:
            raise RuntimeError("An activating VPN exposed an action")
        step("vpn-next", key("PageDown"), pages="p")
        step("vpn-missing", key("F5"), "profiles", "missing")
        step("vpn-empty", key("F5"), "profiles", "empty")
        restored = step("vpn-restored", key("F5"), "profiles ids", pages="n", rows=4)
        if changed(first, (505, 235, 1027, 468), .1)(restored):
            raise RuntimeError("VPN profiles did not recover")

        def tunnel(name, action, commands, page="p", error=False):
            nonlocal previous
            mode.write_text(name)
            desktop.form_action(action)
            expected.extend(commands.split())
            wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                       f"No VPN response for {name}")
            visible = presented(page, 1 if page == "p" else 4)
            previous = desktop.still("tunnel-" + name, lambda data:
                                     visible(data) and form_error(data) == error)
            if expected != log.read_text().splitlines() or keep != config.read_bytes():
                raise RuntimeError(f"Unexpected VPN command in {name}")

        # Re-read both helpers before and after a request and repaint
        # the page with an independent read. No write on a stale target.
        snapshot = "profiles ids"
        button = click(968, 258)
        for case in ("legacy", "moving", "duplicate", "swapped", "denied", "unchanged"):
            tunnel(case + "-last", key("PageDown"), "")
            sent = case in ("denied", "unchanged")
            reads = f"{snapshot} down {snapshot} {snapshot}" if sent else f"{snapshot} {snapshot}"
            tunnel(case, button, reads, "p" if sent else "n", True)
            tunnel(case + "-retry", key("F5"), snapshot, "n")
        tunnel("last", key("PageDown"), "")
        tunnel("apply", button, f"{snapshot} down {snapshot} {snapshot}")
        off = previous
        tunnel("restore", key("Space"), f"{snapshot} up {snapshot} {snapshot}")
        if not changed(off, (757, 229, 1024, 286), .15)(previous):
            raise RuntimeError("VPN action did not follow the observed state")
        print("Verified VPN identity checks, denial, readback and keyboard requests")
        step("vpn-back", click(733, 584), overview=True)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("Settings did not close normally")
        wait_until(lambda: not desktop.windows(), "Settings still mapped")

    # A disabled radio should still expose saved profiles without
    # searching for an access point or asking for a credential.
    with process([client, "--page=wifi"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        expected.extend(["adapters", "power"])
        pause(.6)
        previous = desktop.still("wifi-off", presented(rows=2))
        if desktop.scale == 1:
            desktop.form_action(key("Shift+Tab"))
            desktop.still("saved-focus", lambda data: focus_ring(data, (528, 563, 997, 570)))
            step("saved", key("Space"), "saved", pages="n", rows=4)
        else:
            step("saved", click(757, 584), "saved", pages="n", rows=4)
        first = step("profile", click(974, 256), "first", pages="n", rows=4)
        step("profile-joining", key("F5"), "first", "joining", pages="n", rows=4)
        live = step("profile-live", key("F5"), "first", "live", pages="n", rows=4)
        if not changed(first, (777, 292, 1025, 344), .15)(live):
            raise RuntimeError("Missing live Wi-Fi device")
        step("profile-unrelated", key("F5"), "first", "unrelated")
        step("profile-inactive", key("F5"), "first", pages="n", rows=4)
        step("options", key("PageDown"), pages="p", rows=4)
        step("profile-changed", key("F5"), "first", "changed")
        step("profile-missing", key("F5"), "first", "missing")
        restored = step("profile-restored", key("F5"), "first", pages="n", rows=4)
        if changed(first, (505, 235, 1027, 468), .1)(restored):
            raise RuntimeError("Saved profile did not recover")
        step("saved-return", key("Escape"), pages="n", rows=4)
        step("profile-keyboard", key("Enter"), "first", pages="n", rows=4)
        step("saved-keyboard-return", key("Escape"), pages="n", rows=4)
        original_row = step("saved-other", key("PageDown"), pages="p")
        # The second page starts with the same name but a different UUID.
        second = step("profile-other", click(974, 256), "second", pages="n", rows=4)
        if not changed(first, (507, 292, 850, 344), .2)(second):
            raise RuntimeError("Saved profiles with the same name showed the same SSID")
        before = step("options-other", key("PageDown"), pages="p", rows=4)

        def edit(name, action, dirty=False):
            nonlocal previous
            desktop.form_action(action)
            # No accent on Save for an unchanged profile. Check the
            # left side of the button away from the caption and ring.
            def shown(data):
                with Image.open(io.BytesIO(data)) as frame:
                    pixels = frame.convert("RGB")

                    def selected(x, y):
                        r, g, b = pixels.getpixel((x, y))
                        return b - max(r, g) > 65
                    if name.endswith("-draft"):
                        # All four edits must be visible. On a busy host
                        # a held frame may still show the old switch hover
                        # and only a partial focus ring around Random.
                        idle = pixels.getpixel((805, 252))
                        row = pixels.getpixel((805, 281))
                        if (not all(selected(*xy) for xy in [(977, 288), (881, 443),
                                                            (695, 521), (699, 502)])
                                or min(pixels.getpixel((699, 504))) < 220
                                or max(abs(a - b) for a, b in zip(idle, row)) > 4):
                            return False
                    return (selected(551 if not dirty else 885, 357)
                            and selected(818, 573) == dirty)
            previous = desktop.still("edit-" + name, shown)
            if expected != log.read_text().splitlines() or keep != config.read_bytes():
                raise RuntimeError(f"Unexpected write while editing {name}")

        options = click(956, 539)
        save = click(883, 578)
        edit("opened", options)
        edit("disabled", save)
        # Arrow keys move within one group. Space selects the focused
        # priority. Escape returns without a call to NetworkManager.
        desktop.form_action(click(591, 362), key("Left"))
        edit("keyboard", key("Space"), True)
        step("options-cancelled", key("Escape"), pages="p", rows=4)
        edit("return", key("Enter"))
        step("options-refresh", key("F5"), "second", pages="n", rows=4)
        for case in ("changed", "replaced", "reordered", "denied", "unchanged", "apply"):
            edit(case, options)
            desktop.form_action(click(973, 289), click(932, 365), click(932, 441))
            edit(case + "-draft", click(761, 518), True)
            stale = case in ("changed", "replaced", "reordered")
            reads = "second second" if stale else "second update second second"
            missing = case == "changed"
            result = step("options-" + case, save, reads, case,
                          "" if missing else "n", 1 if missing else 4)
            if form_error(result) != (case != "apply"):
                raise RuntimeError(f"Wrong profile result after {case}")
            if case != "apply":
                mode.write_text("normal")
                desktop.form_action(key("F5"))
                expected.append("second")
                wait_until(lambda: log.read_text().splitlines() == expected,
                           "Missing saved profile refresh")
                previous = desktop.still("retry-" + case, lambda data:
                                         presented("n", 4)(data) and not form_error(data))
        updated = step("options-confirmed", key("PageDown"), pages="p", rows=4)
        for y in (233, 293, 353, 413):
            if not changed(before, (507, y, 850, y + 45), .15)(updated):
                raise RuntimeError("Saved option missing from readback")
        returned = step("saved-other-return", click(754, 584), pages="p")
        if not changed(original_row, (507, 260, 813, 281), .3)(returned):
            raise RuntimeError("The saved list retained the old automatic connection policy")
        if not (root / "wifi-options").exists():
            raise RuntimeError("Expected one saved Wi-Fi update")
        print("Verified saved Wi-Fi cancellation, stale profiles, refusals and readback")
        step("saved-empty", key("F5"), "saved", "empty")
        step("saved-missing", key("F5"), "saved", "missing")
        step("saved-restored", key("F5"), "saved", pages="n", rows=4)
        step("saved-back", key("Escape"), rows=2)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("Wi-Fi did not close normally")
        wait_until(lambda: not desktop.windows(), "Wi-Fi still mapped")
        if not wifi_page_trace(log, expected, ["adapters", "power"]) or keep != config.read_bytes():
            raise RuntimeError("Unexpected request or settings write after leaving Saved")
    (desktop.destination / "network-commands.txt").write_text(log.read_text())


def shortcut_clients(broker, client, desktop, env, root, sharing_ready, overview):
    """Compare GTK page IDs from a private catalogue with direct native launches."""
    from PIL import Image

    endpoint = env["FINN_SESSION_SOCK"]
    clients = dict(env, FINN_SESSION_SOCK=str(root / "unused.sock"))
    catalogue = root / "registry"
    catalogue.write_text("settings|Settings|settings-app.svg|./finn-settings-native|Settings\n")
    marker = root / "installed"
    marker.write_text("settings\n")

    def identity(data):
        # Live device values can change between launches. Check the
        # sidebar selection and heading. Handshake also needs a reply.
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("RGB")
        return (frame.crop((248, 218, 482, 656)).tobytes(),
                frame.crop((500, 192, 746, 227)).tobytes())

    def capture(key, name, reference=None):
        desktop.expect(app="finn-settings-native", focused=True, x=240, y=166, width=800, height=500)
        desktop.act(dict(action="pointer", x=168, y=130))

        def visible(frame):
            return ((key != "handshake" or sharing_ready(frame)) and
                    (reference is None or identity(frame) == reference))

        result = identity(desktop.still(name + "-" + key, visible))
        if key == "handshake":
            desktop.act(dict(action="key", chord="Escape"))
            desktop.still(name + "-back", overview)
        desktop.act(click(1020, 186))
        wait_until(lambda: not desktop.windows(), f"Surface leaked after {name} {key}")
        return result

    seen = set()
    with process([broker, "--socket", endpoint, "--registry", catalogue, "--installed", marker],
                 clients, cwd=client.parent):
        wait_until(lambda: Path(endpoint).is_socket(), "No private shortcut broker")
        for key in ("wifi", "bluetooth", "network", "handshake", "general",
                    "appearance", "display", "sound", "about"):
            canonical = "displays" if key == "display" else key
            with process([client, "--page=" + canonical], clients) as child:
                reference = capture(key, "page")
                if child.wait(timeout=30):
                    raise RuntimeError(f"Direct launch failed for {key}")
            if reference in seen:
                raise RuntimeError(f"Duplicate Settings destination for {key}")
            seen.add(reference)
            with socket.socket(socket.AF_UNIX) as conn:
                conn.settimeout(10)
                conn.connect(endpoint)
                conn.sendall(f"APP.LAUNCH settings\t{key}\n".encode())
                with conn.makefile("rb") as reply:
                    if reply.readline(4096) != b"OK launched\n":
                        raise RuntimeError(f"Broker refused Settings shortcut {key}")
            capture(key, "shortcut", reference)
    print("Verified nine Settings shortcuts against their direct pages")


def nearby_sharing(client, desktop, env, root, changed, shortcuts=None):
    """Read and review changes to a private Handshake CLI fixture."""
    from PIL import Image

    folder = root / "share-bin"
    folder.mkdir()
    prefs = root / ".config/finn/settings"
    original = prefs.read_bytes(), prefs.stat().st_mtime_ns
    mode = root / "share-mode"
    log = root / "share-requests"
    mode.write_text("first\n")
    log.touch()
    ip = folder / "ip"
    ip.write_text("#!/bin/sh\necho 'example0 UP 192.0.2.8/24'\n")
    ip.chmod(0o700)
    cli = folder / "finnshare"
    cli.write_text(r"""#!/bin/sh
set -eu
IFS= read -r mode < "$HOME/share-mode"
printf '%s %s\n' "$mode" "$*" >> "$HOME/share-requests"
test "$1" = settings || exit 1
lock=off
accept=ask
paired=off
local=on
quick=off
air=on
case "$mode" in
    first) alias='İzmir: Lab'; enabled=on ;;
    second) alias='Studio'; enabled=off ;;
    unavailable) exit 1 ;;
    invalid) echo 'Unreadable summary'; exit 0 ;;
    normal|locked|refuse|ignore|incomplete|paired|all|missing)
        alias='İzmir: Lab'
        read -r enabled quick air local < "$HOME/share-flags"
        case "$mode" in
            locked) lock=on ;;
            paired) lock=on; paired=on ;;
            all) accept=all ;;
        esac
        if test "$#" = 3; then
            test "$mode" != refuse || exit 1
            case "$3" in on|off) ;; *) exit 1 ;; esac
            case "$2" in
                --enabled) enabled=$3 ;;
                --quickshare) quick=$3 ;;
                --airdrop) air=$3 ;;
                --localsend) local=$3 ;;
                *) exit 1 ;;
            esac
            if test "$mode" != ignore; then
                echo "$enabled $quick $air $local" > "$HOME/share-flags"
            fi
            if test "$mode" = incomplete; then echo 'Truncated'; exit 0; fi
            set -- settings
        fi
        ;;
    *) exit 2 ;;
esac
test "$#" = 1
echo 'finnshare 0.1.0'
echo "enabled:      $enabled, visible at lock screen=$lock"
echo "alias:        $alias"
echo 'download dir: /home/user/My Downloads'
echo 'prefer:       quickshare > localsend'
echo "protocols:    localsend=$local quickshare=$quick airdrop=$air"
if test "$mode" != missing; then
    echo "accept:       $accept, notifications=on, history=on"
    echo "internet-p2p: off, relay=never, auto_accept_paired=$paired"
fi
""")
    cli.chmod(0o700)
    private = dict(env, PATH=str(folder), DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/absent")
    expected = []

    def key(name):
        return dict(action="key", chord=name)

    def overview(data):
        with Image.open(io.BytesIO(data)) as frame:
            return has_network_overview(frame)

    def ink(data, box):
        with Image.open(io.BytesIO(data)) as frame:
            low, high = frame.crop(box).convert("L").getextrema()
        return high - low > 70

    def ready(data):
        return not overview(data) and ink(data, (525, 531, 590, 548))

    def check():
        if log.read_text().splitlines() != expected:
            raise RuntimeError("Unexpected Handshake query")
        if original != (prefs.read_bytes(), prefs.stat().st_mtime_ns):
            raise RuntimeError("Reading Handshake preferences changed Settings")

    if shortcuts:
        shortcut_clients(shortcuts, client, desktop, private, root, ready, overview)
        expected.extend(["first settings", "first settings"])
        check()
        (desktop.destination / "share-requests.txt").write_text(log.read_text())
        return

    def read(tag, state, *actions, shown=ready):
        mode.write_text(state + "\n")
        expected.append(state + " settings")
        desktop.form_action(*actions)
        wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                   "No Handshake query for " + tag)
        frame = desktop.still("share-" + tag, shown)
        check()
        return frame

    with process([client, "--page=network"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.still("share-network", overview)
        check()
        first = read("first", "first", click(970, 214))
        alias = changed(first, (512, 282, 833, 310), .5)
        status = changed(first, (925, 311, 1019, 335), .5)
        read("second", "second", click(969, 241),
             shown=lambda d: ready(d) and alias(d) and status(d))
        read("again", "first", key("F5"),
             shown=lambda d: ready(d) and not alias(d) and not status(d))

        def problem(data):
            # The review card also has a title here until the reply
            # is painted. Wait for its detail text to disappear.
            return (not ready(data) and ink(data, (650, 298, 678, 322)) and
                    not ink(data, (514, 367, 799, 393)))

        bad = read("invalid", "invalid", key("F5"), shown=problem)
        other = changed(bad, (510, 296, 905, 322), .5)
        read("unavailable", "unavailable", key("F5"), shown=lambda d: problem(d) and other(d))
        read("recovered", "first", key("F5"))
        desktop.act(key("Escape"))
        back = desktop.still("share-return", overview)
        desktop.act(key("Shift+Space"), key("Ctrl+Space"))
        desktop.still("share-guarded", lambda d: d == back)
        check()
        read("keyboard", "first", key("Space"))
        desktop.form_action(click(738, 592))
        desktop.still("share-back", overview)
        for term in ("Handshake", "Nearby sharing", "Quick Share", "AirDrop", "LocalSend"):
            tag = term.lower().replace(" ", "-")
            read("search-" + tag, "first", key("Ctrl+F"), dict(action="type", text=term), key("Enter"))
            desktop.act(key("Escape"))
            desktop.still("share-back-" + tag, overview)

        missing = read("missing-app", "first", click(970, 214))
        desktop.form_action(click(951, 294), click(965, 429))
        desktop.still("share-disabled", lambda d: d == missing)
        check()

        app = folder / "finn-share-ui"
        app.write_text(r"""#!/bin/sh
set -eu
printf 'ui %s %s\n' "$#" "$*" >> "$HOME/share-requests"
test "$#" = 1 && test ! -e "$HOME/refuse-share"
""")
        app.chmod(0o700)
        enabled = changed(missing, (888, 280, 1014, 308), 1.)
        installed = read("installed", "first", key("F5"),
                         shown=lambda d: ready(d) and enabled(d))

        def dispatch(tag, expected_arg, action, shown):
            expected.append("ui 1 --" + expected_arg)
            desktop.form_action(action)
            wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                       "No Handshake launch for " + tag)
            desktop.still("share-" + tag, shown)
            check()

        dispatch("files", "share", click(951, 294), lambda d: ready(d) and enabled(d))
        desktop.form_action(click(965, 429))

        def actions(data):
            return enabled(data) and all(ink(data, (691, y - 10, 852, y + 11))
                                         for y in (465, 505, 545))

        desktop.still("share-actions", actions)
        check()
        dispatch("show", "pair-show", click(759, 465), actions)
        desktop.form_action(key("Tab"))
        focused = desktop.still("share-enter-focus", lambda d: actions(d) and
                                focus_ring(d, (530, 484, 1004, 493)))
        desktop.form_action(key("Ctrl+Space"), key("Shift+Space"))
        desktop.still("share-enter-guard", lambda d: d == focused)
        check()
        desktop.form_action(key("Ctrl+Enter"), key("Shift+Enter"))
        desktop.still("share-enter-modified", lambda d: d == focused)
        check()
        dispatch("enter", "pair-enter", key("Space"), actions)
        dispatch("airplay", "airplay", click(759, 545), actions)
        desktop.form_action(click(965, 429))
        desktop.still("share-methods", lambda d: ready(d) and enabled(d))

        failed = changed(installed, (505, 418, 820, 442), .5)
        refuse = root / "refuse-share"
        refuse.touch()
        dispatch("refused", "share", click(951, 294), lambda d: ready(d) and enabled(d) and failed(d))
        refuse.unlink()
        dispatch("retry", "share", key("Space"),
                 lambda d: ready(d) and not failed(d) and enabled(d))
        app.unlink()
        desktop.form_action(key("Space"))
        desktop.still("share-removed", lambda d: ready(d) and enabled(d) and failed(d))
        check()
        read("gone", "first", key("F5"), shown=lambda d: ready(d) and not enabled(d))
        desktop.act(key("Escape"))
        desktop.still("share-finish", overview)

        flags = root / "share-flags"
        flags.write_text("on off on on\n")
        read("preferences", "normal", click(970, 214))
        centers = dict(enabled=329, quickshare=467, airdrop=505, localsend=543)

        def review(tag, field, action=None):
            desktop.form_action(action or click(989, centers[field]))
            frame = desktop.still("share-review-" + tag, lambda d:
                                  ink(d, (514, 284, 785, 311)) and
                                  ink(d, (514, 367, 799, 393)) and
                                  focus_ring(d, (535, 509, 735, 520)) and
                                  not ready(d))
            check()
            return frame

        def submit(tag, state, field, value, after, shown=ready, action=None):
            mode.write_text(state + "\n")
            expected.append(state + " settings")
            if value:
                expected.extend([f"{state} settings --{field} {value}", state + " settings"])
            desktop.form_action(action or click(890, 530))
            wait_until(lambda: len(log.read_text().splitlines()) >= len(expected),
                       "No Handshake response for " + tag)
            frame = desktop.still("share-" + tag, shown)
            check()
            if flags.read_text().strip() != after:
                raise RuntimeError("Unexpected sharing options after " + tag)
            return frame

        first_review = review("cancel", "enabled")
        desktop.form_action(key("Ctrl+Space"), key("Shift+Space"))
        desktop.still("share-protected", lambda d: d == first_review)
        check()
        desktop.form_action(key("Shift+F5"), key("Ctrl+F5"))
        desktop.still("share-review-modified", lambda d: d == first_review)
        check()
        desktop.form_action(key("Space"))
        desktop.still("share-cancelled", ready)
        check()
        review("reload", "enabled", key("Space"))
        read("reloaded", "normal", key("F5"))
        review("off", "enabled")
        submit("off", "normal", "enabled", "off", "off off on on")
        review("quick", "quickshare")
        desktop.form_action(key("Tab"))
        apply_focus = desktop.still("share-apply-focus", lambda d: not ready(d) and
                                    not focus_ring(d, (535, 509, 735, 520)) and ink(d, (514, 367, 799, 393)))
        check()
        desktop.form_action(key("Shift+Enter"), key("Ctrl+Enter"))
        desktop.still("share-apply-modified", lambda d: d == apply_focus)
        check()
        submit("quick", "normal", "quickshare", "on", "off on on on",
               action=key("Space"))
        review("air", "airdrop")
        submit("air", "normal", "airdrop", "off", "off on off on")
        review("local", "localsend")
        submit("local", "normal", "localsend", "off", "off on off off")
        review("stale", "enabled")
        stale = submit("stale", "locked", "enabled", None, "off on off off", shown=problem)
        desktop.form_action(click(989, 329), click(890, 530))
        desktop.still("share-still-stale", lambda d: d == stale)
        check()
        read("locked", "locked", key("F5"))
        review("locked", "enabled")
        submit("rules-changed", "paired", "enabled", None, "off on off off",
               shown=lambda d: d == stale)
        read("paired", "paired", key("F5"))
        review("paired", "enabled")
        submit("on", "paired", "enabled", "on", "on on off off")
        read("unlocked", "normal", key("F5"))
        review("refusal", "quickshare")
        refused = submit("refusal", "refuse", "quickshare", "off", "on on off off", shown=problem)
        read("retrying", "normal", key("F5"))
        review("ignored", "quickshare")
        submit("ignored", "ignore", "quickshare", "off", "on on off off",
               shown=lambda d: d == refused)
        read("returned", "normal", key("F5"))
        review("partial", "quickshare")
        submit("partial", "incomplete", "quickshare", "off", "on off off off",
               shown=lambda d: d == refused)
        read("confirmed", "normal", key("F5"))
        for policy in ("all", "missing"):
            read(policy, policy, key("F5"))
            review(policy, "airdrop")
            desktop.form_action(key("Space"))
            desktop.still("share-cancelled-" + policy, ready)
            check()
        desktop.act(key("Escape"))
        desktop.still("share-done", overview)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings did not close after Handshake review")
        wait_until(lambda: not desktop.windows(), "Handshake panel leaked")
        check()
    (desktop.destination / "share-requests.txt").write_text(log.read_text())
    print("Verified the Handshake panel, recovery and five search terms")
    print("Verified four Handshake actions, early refusal, retry and removal")
    print("Verified Handshake review, four switches, stale state and unconfirmed writes")


def system_info(client, desktop, env, root, changed):
    """Read General's system snapshot without modifying the machine."""
    prefs = root / ".config/finn/settings"
    before = prefs.read_bytes(), prefs.stat().st_mtime_ns

    def key(name):
        return dict(action="key", chord=name)

    def in_general(data):
        return focus_ring(data, (929, 199, 1016, 205))

    def refresh(data):
        return focus_ring(data, (929, 224, 1016, 230))

    private = dict(env, DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/absent")
    with process([client, "--page=general"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.form_action()
        general = desktop.still("system-general", lambda frame: True)
        summary = changed(general, (517, 322, 790, 425), 2)
        desktop.form_action(click(970, 214))
        desktop.still("system-readings", summary)
        desktop.act(key("Escape"))
        desktop.still("system-return", lambda d: in_general(d) and not summary(d))
        desktop.act(key("Ctrl+Space"), key("Shift+Space"))
        desktop.still("system-modified", lambda d: in_general(d) and not summary(d))
        desktop.act(key("Space"))
        desktop.still("system-space", summary)
        desktop.form_action(click(977, 241))
        desktop.still("system-refresh", lambda d: refresh(d) and summary(d))
        desktop.act(key("Space"), key("F5"))
        desktop.still("system-reread", lambda d: refresh(d) and summary(d))
        desktop.act(key("Tab"))
        desktop.still("system-back-focus", lambda d: focus_ring(d, (514, 571, 1015, 578)))
        desktop.act(key("Space"))
        desktop.still("system-back", in_general)
        desktop.act(key("Space"))
        desktop.still("system-reopen", summary)
        desktop.act(key("Ctrl+F"), key("Shift+Tab"))
        desktop.still("system-reverse-tab", lambda d: focus_ring(d, (514, 571, 1015, 578)))
        desktop.act(key("Space"))
        desktop.still("system-return-from-search", in_general)
        for term in ("Kernel", "Uptime", "Load average", "Operating system"):
            tag = term.lower().replace(" ", "-")
            desktop.form_action(key("Ctrl+F"), dict(action="type", text=term), key("Enter"))
            desktop.still("system-search-" + tag, summary)
            desktop.act(key("Ctrl+["))
            desktop.still("system-close-" + tag, in_general)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings failed to close after reading system information")
        wait_until(lambda: not desktop.windows(), "System information window leaked")
    if (prefs.read_bytes(), prefs.stat().st_mtime_ns) != before:
        raise RuntimeError("Reading system information changed preferences")
    print("Verified system information, search links, refresh and unchanged preferences")


def hostname_editor(client, desktop, env, root):
    """Use a private busctl fixture. Never forward a request to the system."""
    from PIL import Image

    folder = root / "hostname-bin"
    folder.mkdir()
    fixture = folder / "busctl"
    fixture.write_text(r'''#!/bin/sh
set -eu
cd "$HOME"
service=org.freedesktop.hostname1
object=/org/freedesktop/hostname1
write() { printf '%s\n' "$1" >>hostname-commands; }
test "$DBUS_SYSTEM_BUS_ADDRESS" = "unix:path=$HOME/absent" && test "$LC_ALL" = C || exit 1
if test "$1 $2 $3 $4" != "--system --no-pager --allow-interactive-authorization=no --timeout=5s" ||
   test "$6 $7 $8" != "$service $object $service"; then
    write unexpected
    exit 1
fi
read -r mode <hostname-mode
if test "$#" = 9 && test "$5 $9" = "get-property StaticHostname"; then
    write read
    case "$mode" in
        missing) exit 1 ;;
        malformed) printf 's "a"\ns "b"\n'; exit ;;
    esac
    read -r value <hostname-saved
    printf 's "%s"\n' "$value"
elif test "$#" = 12 && test "$5 $9" = "call SetStaticHostname" &&
     test "${10} ${11} ${12}" = "sb review-11 false"; then
    write set
    case "$mode" in
        denied) exit 1 ;;
        unchanged) exit 0 ;;
        ok|partial) printf '%s\n' "${11}" >hostname-saved ;;
        *) write unexpected; exit 1 ;;
    esac
    test "$mode" = ok
else
    write unexpected
    exit 1
fi
''')
    fixture.chmod(0o700)
    absent = f"unix:path={root}/absent"
    private = dict(env, PATH=str(folder) + os.pathsep + env["PATH"],
                   DBUS_SYSTEM_BUS_ADDRESS=absent, DBUS_SESSION_BUS_ADDRESS=absent)
    log, mode, saved = (root / f"hostname-{name}" for name in ("commands", "mode", "saved"))
    log.touch()
    mode.write_text("ok\n")
    saved.write_text("review-10\n")
    prefs = root / ".config/finn/settings"
    keep = prefs.read_bytes()
    expected = []
    details, apply = click(970, 257), click(890, 578)

    def key(name):
        return dict(action="key", chord=name)

    def replace(value):
        return click(642, 402), key("Ctrl+A"), dict(action="type", text=value)

    def editing_hint(rgb):
        # Ctrl+Z after a save keeps Apply disabled and the field nonempty.
        # Wait for the focused border and the usual hint, since the earlier
        # success message can still be on screen while the keys are queued.
        return (rgb.crop((656, 380, 960, 392)).tobytes(),
                rgb.crop((505, 446, 1025, 497)).tobytes())

    def step(label, *actions, calls="", field=True, enabled=False, error=False, general=False,
             restored=None, editing=None):
        expected.extend(calls.split())
        desktop.form_action(*actions)

        def visible(data):
            if len(log.read_text().splitlines()) < len(expected):
                return False
            with Image.open(io.BytesIO(data)) as frame:
                rgb = frame.convert("RGB")

                def ink(box):
                    lo, hi = rgb.crop(box).convert("L").getextrema()
                    return hi - lo > 85

                # At 2× the command can finish before the first editor
                # frame. The General list has a chevron at the same x
                # position as Clear, but text below the field as well.
                overview = ink((514, 418, 690, 436))
                if overview or general:
                    # Back sits over another button on General. Wait
                    # for its hover to clear and focus to return, just
                    # as it did when leaving with Escape.
                    return overview == general and (restored is None or restored == data)
                if editing is not None and editing_hint(rgb) != editing:
                    return False
                r, g, b = rgb.getpixel((818, 573))
                feedback = rgb.crop((505, 446, 1025, 497))
                warning = any(r - max(g, b) > 65 for _, (r, g, b) in
                              feedback.getcolors(feedback.width * feedback.height))
                lo, hi = feedback.convert("L").getextrema()
                return (hi - lo > 40 and ink((512, 354, 790, 380))
                        and ink((982, 390, 1011, 414)) == field
                        and warning == error and (b - max(r, g) > 65) == enabled)
        frame = desktop.still(label, visible)
        if log.read_text().splitlines() != expected or prefs.read_bytes() != keep:
            raise RuntimeError(f"Unexpected request or preferences change on {label}")
        return frame

    with process([client, "--page=general"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        step("general", general=True)
        step("hostname", details, calls="read")
        step("invalid", *replace("oops."), error=True)
        undone = step("undo-invalid", key("Ctrl+Z"))
        with Image.open(io.BytesIO(undone)) as frame:
            editing = editing_hint(frame.convert("RGB"))
        step("redo-invalid", key("Ctrl+Y"), error=True)
        step("blocked", apply, error=True)
        step("valid", *replace("review-11"), enabled=True)
        step("undo-valid", key("Ctrl+Z"), error=True)
        step("redo-valid", key("Ctrl+Shift+Z"), enabled=True)
        # Follow the actual focus order. Even with Apply enabled,
        # modified Space must not clear, discard or send the draft.
        step("name-clear-shortcut", key("Tab"), key("Ctrl+Space"), enabled=True)
        desktop.form_action(key("Tab"))
        desktop.still("name-back-focus", lambda d: focus_ring(d, (530, 556, 731, 561)))
        step("name-back-shortcut", key("Ctrl+Space"), enabled=True)
        desktop.form_action(key("Tab"))
        desktop.still("name-apply-focus", lambda d: focus_ring(d, (794, 556, 993, 561)))
        step("name-apply-shortcut", key("Ctrl+Space"), enabled=True)
        step("name-apply-shift", key("Shift+Space"), enabled=True)
        if saved.read_text().strip() != "review-10":
            raise RuntimeError("A modified shortcut changed the saved name")
        step("name-key-back", key("Shift+Tab"), key("Space"), general=True)
        step("name-key-reopen", key("Enter"), calls="read")
        step("name-key-ready", *replace("review-11"), enabled=True)
        cancelled = step("cancel", key("Escape"), general=True)
        step("reopen", key("Enter"), calls="read")
        # A new editor starts from the stored value. Recalling the
        # cancelled draft or deleting the initial value would fail here.
        step("undo-reopened", click(642, 402), key("Ctrl+Z"), editing=editing)
        step("redo-reopened", key("Ctrl+Y"), editing=editing)
        step("new", *replace("review-11"), enabled=True)
        saved.write_text("review-12\n")
        step("stale", apply, calls="read", field=False, error=True)
        for case in ["missing", "malformed"]:
            # First observe a valid field so the previous error cannot
            # be mistaken for the response to this refresh.
            mode.write_text("ok\n")
            step(case + "-recover", key("F5"), calls="read")
            mode.write_text(case + "\n")
            step(case, key("F5"), calls="read", field=False, error=True)
            step(case + "-blocked", *replace("review-11"), apply, field=False, error=True)
        for case in ["denied", "unchanged", "partial", "ok"]:
            mode.write_text(case + "\n")
            saved.write_text("review-10\n" if case != "ok" else "\n")
            step(case + "-open", key("F5"), calls="read", field=case != "ok")
            step(case + "-ready", *replace("review-11"), enabled=True)
            if case == "ok":
                desktop.form_action(key("Tab"), key("Tab"), key("Tab"))
                desktop.still("name-ok-focus", lambda d: focus_ring(d, (794, 556, 993, 561)))
                step(case, key("Space"), calls="read set read")
            else:
                step(case, apply, calls="read set read", field=False, error=True)
            value = "review-11" if case in ("ok", "partial") else "review-10"
            if saved.read_text().strip() != value:
                raise RuntimeError(f"Wrong fixture state after {case}")
        step("undo-saved", click(642, 402), key("Ctrl+Z"), editing=editing)
        step("unchanged-blocked", apply)
        step("back", click(600, 578), general=True, restored=cancelled)
        if settings.poll() is not None:
            raise RuntimeError("Settings exited during hostname review")
        (desktop.destination / "hostname-commands.txt").write_bytes(log.read_bytes())


def proxy_editor(client, desktop, env, root, helper, pause, changed):
    """Exercise a local user helper without configuring the running session."""
    from PIL import Image
    if not helper.is_file() or not os.access(helper, os.X_OK):
        raise RuntimeError("Pass the executable FinnOS tools/finn-proxy")
    commands = root / "proxy-bin"
    commands.mkdir()
    directory = root / "proxy-config"
    config = directory / "90-finn-proxy.conf"
    log = root / "proxy-actions"
    log.touch()
    # Log verbs only. Never forward commands outside the fixture directory.
    fixture = commands / "finn-proxy"
    fixture.write_text("""#!/bin/sh
set -eu
test "$FINN_PROXY_DIR" = "$HOME/proxy-config"
case "$1" in get|set|clear) ;; *) exit 1 ;; esac
echo "$1" >>"$HOME/proxy-actions"
case "$1" in
    get) if test -e "$HOME/no-helper"; then exit 1; fi ;;
    *) if test -e "$HOME/no-write"; then exit 0; fi ;;
esac
exec "$FINN_TEST_PROXY" "$@"
""")
    fixture.chmod(0o700)
    ip = commands / "ip"
    ip.write_text("#!/bin/sh\necho 'review0 UP 192.0.2.20/24'\n")
    ip.chmod(0o700)
    connectivity = commands / "nmcli"
    connectivity.write_text("#!/bin/sh\n[ \"$*\" = '-t networking connectivity' ] || exit 1\necho unknown\n")
    connectivity.chmod(0o700)
    private = dict(env, PATH=str(commands) + os.pathsep + env["PATH"],
                   FINN_PROXY_DIR=str(directory), FINN_TEST_PROXY=str(helper.resolve()))
    prefs = root / ".config/finn/settings"
    keep = prefs.read_bytes()

    def writes():
        return [line for line in log.read_text().splitlines() if line != "get"]

    def key(name):
        return dict(action="key", chord=name)

    def enter(text):
        return dict(action="type", text=text)

    def blue(rgb, x, y):
        r, _, b = rgb.getpixel((x, y))
        return b - r > 90

    def page(manual, enabled):
        def visible(data):
            with Image.open(io.BytesIO(data)) as frame:
                rgb = frame.convert("RGB")
                return (blue(rgb, 958, 292) == manual and blue(rgb, 862, 292) != manual
                        and blue(rgb, 792, 589) == enabled)
        return visible

    def error(data, manual=False):
        y = 515 if manual else 377
        with Image.open(io.BytesIO(data)) as frame:
            rgb = frame.crop((502, y - 14, 1016, y + 28)).convert("RGB")
            return any(r - max(g, b) > 72 for r, g, b in
                       (rgb.getpixel((x, y)) for y in range(rgb.height) for x in range(rgb.width)))

    http = "http://gateway.invalid:8080"
    https = "https://secure.invalid:8443"
    bypass = "localhost,.local,192.0.2.0/24"

    def saved(url, no=""):
        lines = (f"http_proxy={http}\nhttps_proxy={url}\n"
                 f"HTTP_PROXY={http}\nHTTPS_PROXY={url}\n")
        if no:
            lines += f"no_proxy={no}\nNO_PROXY={no}\n"
        return lines

    def check(content, expected):
        if prefs.read_bytes() != keep or writes() != expected:
            raise RuntimeError("Unexpected settings or proxy helper calls")
        if content is None:
            if config.exists() or directory.exists() and any(directory.iterdir()):
                raise RuntimeError("Unexpected proxy files")
        elif (config.is_symlink() or config.read_text() != content
              or config.stat().st_mode & 0o777 != 0o600):
            raise RuntimeError("Wrong proxy configuration or permissions")

    with process([client, "--page=network"], private) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(.6)

        def overview_ready(data):
            with Image.open(io.BytesIO(data)) as frame:
                return has_network_overview(frame)

        network = desktop.still("network", overview_ready)
        overview = changed(network, (512, 235, 902, 573), 4)
        desktop.form_action(key("Ctrl+F"), enter("Proxy"), key("Enter"))
        desktop.still("proxy-search", page(False, False))
        desktop.act(key("Escape"))
        desktop.still("proxy-search-back", lambda d: overview_ready(d) and not overview(d))
        check(None, [])
        if log.read_text().splitlines() != ["get"]:
            raise RuntimeError("Opening Proxy from search should only read the current mode once")
        desktop.form_action(key("Space"))
        desktop.still("proxy-off", page(False, False))
        desktop.form_action(click(969, 298))
        desktop.still("proxy-empty", page(True, False))
        desktop.act(enter("bad"))
        desktop.still("proxy-invalid", lambda d: page(True, False)(d) and error(d, True))
        desktop.form_action(click(897, 594), key("Ctrl+A"), enter(http))
        desktop.still("proxy-draft", page(True, True))
        desktop.act(key("Escape"))
        desktop.still("proxy-cancel", lambda d: not overview(d))
        check(None, [])
        desktop.form_action(click(755, 584))
        desktop.still("proxy-reopen", page(False, False))
        desktop.form_action(click(969, 298), enter(http))
        desktop.still("proxy-http", page(True, True))
        # Tab from the empty bypass list through Back to Apply.
        # Modified Space must leave the manual settings in draft.
        desktop.form_action(click(800, 458), key("Tab"), key("Tab"))

        def applying(data):
            return page(True, True)(data) and focus_ring(data, (794, 571, 993, 576))

        before = desktop.still("proxy-apply-focus", applying)
        desktop.act(key("Ctrl+Space"), key("Shift+Space"))
        desktop.still("proxy-apply-modified", lambda d: d == before)
        check(None, [])
        desktop.act(key("Space"))
        wait_until(lambda: config.is_file(), "Missing manual proxy")
        desktop.still("proxy-fallback", page(True, False))
        check(saved(http), ["set"])
        desktop.form_action(click(800, 411), key("Ctrl+A"), enter(https),
                            click(800, 458), enter(bypass))
        desktop.still("proxy-https", page(True, True))
        # Never overwrite a concurrent change. Refresh must read it.
        config.write_text(saved(https))
        desktop.form_action(click(897, 594))
        desktop.still("proxy-stale", error)
        check(saved(https), ["set"])
        desktop.act(key("F5"))
        desktop.still("proxy-refreshed", page(True, False))
        desktop.form_action(click(800, 458), enter(bypass))
        desktop.still("proxy-bypass", page(True, True))
        desktop.form_action(click(897, 594))
        wait_until(lambda: config.read_text() == saved(https, bypass), "Missing bypass list")
        desktop.still("proxy-saved", page(True, False))
        check(saved(https, bypass), ["set", "set"])
        # Simulate a helper that reports success without changing the file.
        failure = root / "no-write"
        failure.touch()
        desktop.form_action(click(890, 298))
        desktop.still("proxy-clear-draft", page(False, True))
        desktop.form_action(click(897, 594))
        desktop.still("proxy-unconfirmed", error)
        check(saved(https, bypass), ["set", "set", "clear"])
        failure.unlink()
        desktop.act(key("F5"))
        desktop.still("proxy-retry", page(True, False))
        desktop.form_action(click(890, 298))
        desktop.still("proxy-disable", page(False, True))
        desktop.form_action(click(897, 594))
        wait_until(lambda: not config.exists(), "Proxy was not cleared")
        desktop.still("proxy-cleared", page(False, False))
        expected = ["set", "set", "clear", "clear"]
        check(None, expected)
        custom = saved(http) + "EXTRA=preserve\n"
        config.write_text(custom)
        config.chmod(0o600)
        desktop.act(key("F5"))
        custom_frame = desktop.still("proxy-custom", error)
        desktop.form_action(click(890, 298), click(897, 594))
        pause(.2)
        check(custom, expected)
        (root / "no-helper").touch()
        desktop.act(key("F5"))
        pause(.3)
        new_error = changed(custom_frame, (502, 362, 1016, 400), 1)
        desktop.still("proxy-unavailable", lambda d: error(d) and new_error(d))
        desktop.act(key("Ctrl+["))
        desktop.still("proxy-back", lambda d: not overview(d))
        check(custom, expected)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after testing the proxy")
        wait_until(lambda: not desktop.windows(), "Proxy window leaked")
    print("Verified proxy drafts, URL validation, HTTP fallback, bypass, conflicts, readback and clear")


def security_editor(client, desktop, env, root, dark, pause):
    """Use a private preferences file. The headless session has no idle timer."""
    from PIL import Image, ImageChops, ImageStat

    prefs = root / ".config/finn/settings"
    keep = (f"dark={int(dark)}\n# keep\ntext_scale=1.15\nlock_wallpaper=/pictures/Lake.webp\n"
            "lock_on_sleep=1\ncustom=retained\n")

    def content(minutes):
        return keep + f"auto_lock_minutes={minutes}\n"

    prefs.write_text(content(7))
    # Empty galleries disable target selection. Give the private user
    # one image that the built-in decoder can read without extra tools.
    gallery = root / ".local/share/finn/wallpapers"
    gallery.mkdir(parents=True)
    Image.new("RGB", (160, 80), (60, 135, 109)).save(gallery / "Sample.bmp")
    centers = {n: 574 + 127 * i for i, n in enumerate((0, 2, 5, 15))}

    def blue(rgb, x, y):
        r, _, b = rgb.getpixel((x, y))
        return b - r > 90

    def overview(data):
        # The FinnIntelligence link is between cards in the editor.
        # Both pages have a footer button and text around the wallpaper row.
        with Image.open(io.BytesIO(data)) as frame:
            lo, hi = frame.crop((514, 418, 690, 436)).convert("L").getextrema()
            return hi - lo > 85

    def selected(minutes, draft=False):
        def ready(data):
            with Image.open(io.BytesIO(data)) as frame:
                rgb = frame.convert("RGB")
                active = [n for n, x in centers.items() if blue(rgb, x - 40, 357)]
                # Check the wallpaper row as well so a blank or loading
                # panel cannot count as an unlisted interval.
                lo, hi = rgb.crop((514, 441, 812, 468)).convert("L").getextrema()
                return (hi - lo > 85 and not overview(data) and blue(rgb, 798, 593) == draft
                        and active == ([minutes] if minutes in centers else []))
        return ready

    def conflict(data):
        with Image.open(io.BytesIO(data)) as frame:
            rgb = frame.crop((514, 315, 1010, 365)).convert("RGB")
            return any(r - max(g, b) > 75 for r, g, b in
                       (rgb.getpixel((x, y)) for y in range(rgb.height) for x in range(rgb.width)))

    def unchanged(minutes, before):
        if prefs.read_text() != content(minutes) or prefs.stat().st_mtime_ns != before:
            raise RuntimeError("Unexpected write to the inactivity preference")

    def enter(minutes, label):
        desktop.act(click(977, 590))
        desktop.still(label, selected(minutes))

    def keys(*chords):
        desktop.act(*(dict(action="key", chord=chord) for chord in chords))

    def draft(minutes, name):
        desktop.act(click(centers[minutes], 357))
        return desktop.still(name, selected(minutes, True))

    def focus_change(before, after, x):
        # Two logical pixels immediately above the button, away from
        # the caption and from the pointer over the selected timeout.
        box = (x - 84, 574, x + 84, 576)
        with Image.open(io.BytesIO(before)) as a, Image.open(io.BytesIO(after)) as b:
            difference = ImageChops.difference(a.crop(box), b.crop(box)).convert("L")
            return [ImageStat.Stat(difference.crop((0, y, difference.width, y + 1))).mean[0]
                    for y in range(difference.height)]

    with process([client, "--page=general"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        desktop.still("general", overview)
        start = prefs.stat().st_mtime_ns
        enter(7, "custom")
        keys("Shift+Tab", "Space")
        desktop.still("key-cancel", overview)
        unchanged(7, start)
        keys("Space")
        desktop.still("key-return", selected(7))
        desktop.act(click(909, 594))  # disabled
        original = draft(0, "cancel-draft")
        desktop.act(dict(action="key", chord="Shift+Tab"))
        # An unchanged frame can still be the previous focus when a
        # large buffer or an emulated client takes longer to repaint.
        ready = selected(0, True)
        desktop.still("focus-save", lambda data: ready(data) and
                      min(focus_change(original, data, 900)) >= 18)
        desktop.act(dict(action="key", chord="Shift+Tab"))
        desktop.still("focus-cancel", lambda data: ready(data) and
                      min(focus_change(original, data, 630)) >= 18 and
                      max(focus_change(original, data, 900)) <= 6)
        # Skip the disabled draft. Home should focus 2, without saving.
        keys("Shift+Tab", "Home", "Space")
        desktop.still("key-first", selected(2, True))
        unchanged(7, start)
        draft(0, "never-again")
        desktop.act(click(965, 492))  # wallpaper navigation disabled during a draft
        pause(0.3)
        desktop.still("no-navigation", selected(0, True))
        desktop.act(dict(action="key", chord="Escape"))
        desktop.still("cancel", overview)
        unchanged(7, start)
        enter(7, "custom-again")
        draft(15, "stale-draft")
        prefs.write_text(content(2))
        newer = prefs.stat().st_mtime_ns
        desktop.act(click(909, 594))
        desktop.still("conflict", conflict)
        desktop.act(click(centers[0], 357), click(909, 594))
        pause(0.3)
        unchanged(2, newer)
        desktop.act(dict(action="key", chord="F5"))
        desktop.still("refreshed", selected(2))
        draft(15, "key-start")
        keys("Shift+Tab", "Shift+Tab", "Shift+Tab", "Home", "Right", "Space")
        desktop.still("key-middle", selected(2))
        unchanged(2, newer)
        draft(15, "key-unsaved")
        # From Save and Cancel, move to the start of the preset row.
        # One more reverse step reaches Refresh.
        keys("Shift+Tab", "Shift+Tab", "Shift+Tab", "Home", "Shift+Tab", "Space")
        desktop.still("key-refresh", selected(2))
        unchanged(2, newer)
        # Read a second external change with the same focused button.
        prefs.write_text(content(7))
        second = prefs.stat().st_mtime_ns
        keys("Space")
        desktop.still("key-again", selected(7))
        unchanged(7, second)
        prefs.write_text(content(2))
        third = prefs.stat().st_mtime_ns
        keys("Enter")
        desktop.still("key-enter", selected(2))
        unchanged(2, third)
        previous = 2
        for minutes in (15, 0, 2, 5):
            before = prefs.stat().st_mtime_ns
            draft(minutes, f"draft-{minutes}")
            unchanged(previous, before)
            if minutes == 15:
                keys("Shift+Tab", "Space")
            else:
                desktop.act(click(909, 594))
            wait_until(lambda: prefs.read_text() == content(minutes), "Incorrect lock interval")
            desktop.still(f"general-{minutes}", overview)
            if prefs.stat().st_mode & 0o077:
                raise RuntimeError("The saved user file is not private")
            (desktop.destination / f"saved-{minutes}.txt").write_text(prefs.read_text())
            if minutes == 15:
                # The Save button disappears while writing. On success
                # the button that opened Security takes focus again.
                keys("Space")
                desktop.still("readback-15", selected(15))
            else:
                enter(minutes, f"readback-{minutes}")
            previous = minutes
        desktop.act(dict(action="key", chord="Ctrl+["))
        desktop.still("back", overview)
        before = prefs.stat().st_mtime_ns
        enter(5, "key-unchanged")
        # With no draft, Change opens Wallpaper on the Lock Screen target.
        keys("Shift+Tab", "Shift+Tab", "Space")

        def lock_target(data):
            with Image.open(io.BytesIO(data)) as frame:
                rgb = frame.convert("RGB")
                return blue(rgb, 704, 287) and not blue(rgb, 525, 287)

        desktop.still("key-wallpaper", lock_target)
        unchanged(5, before)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after the auto-lock review")
    print("Verified four inactivity presets, cancellation, conflicts, readback and Back")
    print("Verified Space on Cancel, Refresh, Save and Change in Security, including focus after Save")
    print("Verified consecutive auto-lock reads with Space and Enter")


def scale_editor(client, desktop, env, root, dark, pause, changed):
    """Check the saved scale independently of the virtual output density."""
    from PIL import Image

    prefs = root / ".config/finn/settings"
    keep = f"dark={int(dark)}\n# keep\ntext_scale=1.15\nresolution=1280x720\ncustom=retained\n"
    prefs.write_text(keep + "scale=1.00\n")
    centers = {75 + i * 25: (round(562 + (i % 5) * 101.6), 381 + (i // 5) * 40)
               for i in range(10)}

    # Require both current output values as well as the editor link.
    # The link can arrive in the first frame before wl_output is ready.
    def output_values(data):
        with Image.open(io.BytesIO(data)) as frame:
            return [frame.crop(box).convert("L") for box in
                    ((511, 265, 625, 287), (780, 265, 880, 287))]

    def overview(data):
        with Image.open(io.BytesIO(data)) as frame:
            lo, hi = frame.crop((664, 575, 865, 598)).convert("L").getextrema()
        return hi - lo > 85 and all(maximum - minimum > 85 for minimum, maximum in
                                      (crop.getextrema() for crop in output_values(data)))

    def selected(data, percent):
        with Image.open(io.BytesIO(data)) as frame:
            rgb = frame.convert("RGB")
            active = []
            for value, (x, y) in centers.items():
                r, _, b = rgb.getpixel((x - 32, y))
                if b - r > 90:
                    active.append(value)
            return active == ([percent] if percent else [])

    def conflict(data):
        with Image.open(io.BytesIO(data)) as image:
            region = image.crop((502, 459, 798, 482)).convert("RGB")
            return any(r - max(g, b) > 75 for r, g, b in
                       (region.getpixel((x, y)) for y in range(region.height)
                        for x in range(region.width)))

    def choose(percent, name):
        desktop.form_action(click(*centers[percent]))
        expected = keep + f"scale={percent / 100:.2f}\n"
        wait_until(lambda: prefs.read_text() == expected, f"Incorrect preferences at {percent}%")
        desktop.still(name, lambda data: selected(data, percent))
        (desktop.destination / (name + ".txt")).write_text(prefs.read_text())

    with process([client, "--page=displays"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        before_mode = output_values(desktop.still("scale-display", overview))
        desktop.act(click(742, 586))
        first = desktop.still("scale-presets", lambda data: selected(data, 100))
        before = prefs.stat()
        desktop.act(click(*centers[100]))
        pause(0.3)
        if prefs.stat().st_ino != before.st_ino or prefs.stat().st_mtime_ns != before.st_mtime_ns:
            raise RuntimeError("Current preset rewrote the file")
        for percent in (125, 150, 175, 200, 225, 250, 275, 300, 75, 100):
            choose(percent, f"scale-{percent}")
        # A change in the scale preference affects both the miniature
        # window and the workspace estimate, even on a fixed output.
        initial = (desktop.destination / "scale-100.jpg").read_bytes()
        smaller = (desktop.destination / "scale-75.jpg").read_bytes()
        miniature = changed(initial, (514, 276, 626, 352), 1)
        workspace = changed(initial, (641, 319, 856, 340), 1)
        if miniature(first) or workspace(first) or not miniature(smaller) or not workspace(smaller):
            raise RuntimeError("The scale preview did not change and return with the preset")
        # Require a visible caption so a transient reading message
        # cannot be mistaken for a non-preset value.
        def custom_preview(data):
            with Image.open(io.BytesIO(data)) as frame:
                lo, hi = frame.crop((641, 319, 856, 340)).convert("L").getextrema()
            return hi - lo > 50 and workspace(data) and miniature(data)
        custom = keep + "scale=1.30\n"
        prefs.write_text(custom)
        desktop.act(click(*centers[200]))
        desktop.capture("scale-conflict", conflict)
        desktop.act(click(*centers[250]))
        pause(0.3)
        if prefs.read_text() != custom:
            raise RuntimeError("A stale or disabled preset overwrote a custom scale")
        # The pointer was over a disabled preset. Keep its hover fade
        # out of the first frame after F5 makes the presets available.
        desktop.form_action(dict(action="key", chord="F5"))
        desktop.still("scale-custom", lambda data: custom_preview(data)
                      and selected(data, None) and not conflict(data))
        choose(125, "scale-retry")

        # The shortcut switch changes neither scale nor the measured
        # workspace. Distinguish the bright thumb from the accent track.
        base = prefs.read_text()

        def zoom(on):
            def presented(data):
                if not selected(data, 125) or conflict(data):
                    return False
                with Image.open(io.BytesIO(data)) as frame:
                    rgb = frame.convert("RGB")
                    left = rgb.getpixel((984, 567))
                    right = rgb.getpixel((1004, 567))
                thumb, track = (right, left) if on else (left, right)
                return min(thumb) > 210 and thumb[0]-track[0] > 35
            return presented

        def toggle(action, on, label):
            desktop.form_action(action)
            expected = base + f"screen_zoom_enabled={int(on)}\n"
            wait_until(lambda: prefs.read_text() == expected, f"Incorrect screen zoom at {label}")
            desktop.still(label, zoom(on))
            (desktop.destination / (label + ".txt")).write_text(prefs.read_text())

        switch = click(994, 567)
        desktop.still("zoom-default", zoom(False))
        toggle(switch, True, "zoom-on")
        toggle(dict(action="key", chord="Space"), False, "zoom-space")
        toggle(dict(action="key", chord="Enter"), True, "zoom-enter")
        other = base + "screen_zoom_enabled=0\n# external\n"
        prefs.write_text(other)
        desktop.form_action(switch)
        desktop.still("zoom-conflict", conflict)
        desktop.form_action(switch)
        pause(.3)
        if prefs.read_text() != other:
            raise RuntimeError("A stale screen zoom control overwrote a newer choice")
        desktop.form_action(dict(action="key", chord="F5"))
        ready = desktop.still("zoom-refresh", zoom(False))

        def key(chord):
            return dict(action="key", chord=chord)

        def focus(label, percent, *chords, current=125):
            # Look just outside the button, away from the translated label.
            x, y = centers[percent]
            ring = changed(ready, (x - 28, y - 19, x + 28, y - 17), 18)
            desktop.form_action(*(key(chord) for chord in chords))
            desktop.still("scale-focus-" + label, lambda data: selected(data, current) and ring(data))

        # F5 cleared focus. Traverse back over the switch, Done and
        # Refresh to enter the last row. Skip the active 125% preset.
        enter_grid = ["Shift+Tab"] * 4
        stamp = prefs.stat()
        focus("last", 300, *enter_grid)
        focus("up", 175, "Up")
        focus("home", 75, "Home")
        focus("right", 100, "Right")
        focus("skip", 150, "Right")
        focus("down", 275, "Down")
        focus("left", 250, "Left")
        focus("end", 300, "End")
        now = prefs.stat()
        if (stamp.st_ino, stamp.st_mtime_ns) != (now.st_ino, now.st_mtime_ns) or prefs.read_text() != other:
            raise RuntimeError("Moving focus rewrote the display preference")

        preserved = other.replace("scale=1.25\n", "")

        def apply_scale(move, commit, percent):
            desktop.form_action(key(move), key(commit))
            expected = preserved + f"scale={percent / 100:.2f}\n"
            wait_until(lambda: prefs.read_text() == expected, f"Wrong scale after {commit}")
            name = "scale-" + commit.lower()
            frame = desktop.still(name, lambda data: selected(data, percent))
            (desktop.destination / (name + ".txt")).write_text(prefs.read_text())
            return frame

        apply_scale("Up", "Space", 175)
        desktop.form_action(key("F5"))
        desktop.still("scale-reloaded", lambda data: selected(data, 175))
        focus("retry", 300, *enter_grid, current=175)
        saved = apply_scale("Home", "Enter", 75)

        # Qt rounds positive half percentages up. The workspace still
        # uses the precise value, so each caption must change on reload.
        def custom_scale(name, value, previous):
            prefs.write_text(preserved + f"scale={value}\n")
            desktop.form_action(key("F5"))
            fresh = changed(previous, (641, 319, 856, 340), 1)
            return desktop.still("scale-" + name, lambda d: custom_preview(d) and fresh(d)
                                 and selected(d, None))

        upper = custom_scale("upper", "1.13", saved)
        half = custom_scale("half", "1.125", upper)
        lower = custom_scale("lower", "1.12", half)
        different = changed(upper, (641, 289, 760, 317), 1)
        if different(half) or not different(lower):
            raise RuntimeError("112.5% should show the same percentage as 113%")
        desktop.act(dict(action="key", chord="Ctrl+["))
        after_mode = output_values(desktop.still("scale-return", overview))
        if any(a.tobytes() != b.tobytes() for a, b in zip(before_mode, after_mode)):
            raise RuntimeError("Saved scale changed the reported output mode")
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Scale editor exited abnormally")
    print("Verified ten display presets, screen zoom, concurrent edit protection, refresh and Back")
    print("Verified scale grid focus, Space, Enter and custom scale rounding")


def display_helper(root):
    """Simulate the signed-in helper inside a dedicated PATH, with no host fallbacks."""
    directory = root / "display-helper"
    directory.mkdir()
    calls = directory / "calls"
    calls.touch()
    operation = directory / "operation"
    operation.write_text("normal")
    helper = directory / "finn-display"
    helper.write_text(f"#!{sys.executable}\n" + r"""
import os, pathlib, sys
root = pathlib.Path(__file__).parent
assert root.parent == pathlib.Path(os.environ["HOME"])
prefs = root.parent / ".config/finn/settings"
operation = (root / "operation").read_text()
args = sys.argv[1:]
with (root / "calls").open("a") as f:
    print(" ".join(args), file=f)
connector = "Virtual-1" if operation == "virtual" else "eDP-1"
if args == ["--list"]:
    if operation == "removed":
        print("connector\tnone\ndevice\tnone\nmodes\tno DRM modes reported by the graphics device")
    elif operation == "malformed":
        print("connector\teDP-1\ndevice\t/dev/dri/card0\nmode\t1280x720@60 extra\treported")
    else:
        print("connector\t" + connector)
        print("device\t/dev/dri/card" + ("1" if operation == "swapped" else "0"))
        print("native\t3840x2160@60")
        for size in ("3840x2160", "2560x1440", "1920x1080", "1600x900", "1366x768", "1280x720"):
            for hz in ((144, 120, 75, 60, 50) if size == "1920x1080" else (60,)):
                print(f"mode\t{size}@{hz}\treported")
        print("mode\t1024x768\tauto")
    sys.exit(0)
if args not in (["--set", "1920x1080@120"], ["--set", "1366x768"]):
    sys.exit(2)
if operation == "denied":
    sys.exit(77)
if operation != "unconfirmed":
    keys = ("resolution=", "refresh_rate=")
    data = "".join(line for line in prefs.read_text().splitlines(True) if not line.startswith(keys))
    size, _, rate = args[1].partition("@")
    data += f"resolution={size}\n"
    if rate:
        data += f"refresh_rate={rate}\n"
    temp = prefs.with_suffix(".next")
    temp.write_text(data)
    temp.replace(prefs)
if operation == "virtual":
    print(f"Requested {args[1]} on {connector}.")
else:
    print(f"Saved {args[1]} on {connector}. Restart FinnOS to apply it.")
""")
    helper.chmod(0o700)
    return directory, calls, operation


def display_modes(client, desktop, env, root, dark, pause, changed):
    from PIL import Image

    directory, calls, operation = display_helper(root)
    prefs = root / ".config/finn/settings"
    keep = f"dark={int(dark)}\nscale=1.25\n# preserve\nother=unchanged\n"
    expected = keep + "resolution=1280x720\nrefresh_rate=60\n"
    prefs.write_text(expected)
    requests = []
    save = click(756, 586)
    first = click(760, 310)
    third = click(760, 394)
    refresh = dict(action="key", chord="F5")
    down = dict(action="key", chord="PageDown")

    def verify():
        lines = calls.read_text().splitlines()
        if [line for line in lines if line != "--list"] != requests or prefs.read_text() != expected:
            raise RuntimeError(f"Unexpected display operation or lost settings: {lines}")

    def ink(data, box):
        with Image.open(io.BytesIO(data)) as frame:
            lo, hi = frame.crop(box).convert("L").getextrema()
            return hi - lo > 65

    def result(data, failed):
        with Image.open(io.BytesIO(data)) as frame:
            area = frame.crop((512, 283, 1016, 340)).convert("RGB")
            warning = any(r - max(g, b) > 60 for r, g, b in area.getdata())
        return warning == failed and ink(data, (512, 283, 1016, 340)) and ink(data, (565, 571, 704, 600))

    def step(name, action, reads=0, ready=None):
        nonlocal last
        previous = calls.read_text().count("--list")
        desktop.form_action(action)
        if reads:
            wait_until(lambda: calls.read_text().count("--list") >= previous + reads,
                       f"Missing display queries during {name}")
        if ready is None:
            ready = changed(last, (502, 233, 1028, 608), 0.5)
        last = desktop.still("modes-" + name, ready)
        verify()

    def pick(name, start=refresh, automatic=False):
        step(name + "-sizes", start, 1, lambda data: ink(data, (660, 383, 880, 405)))
        if automatic:
            step(name + "-page", down)
            step(name + "-rates", first)
        else:
            step(name + "-rates", third)
            step(name + "-page", down)
        # Both the selected rate and the enabled Save button must arrive.
        # A focus ring or a partially presented page is insufficient.
        marked = changed(last, (522, 300, 1008, 320), 20)
        enabled = changed(last, (688, 575, 843, 599), 20)
        step(name + "-selected", first, ready=lambda data: marked(data) and enabled(data))

    with process([client, "--page=displays"], dict(env, PATH=str(directory))) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        wait_until(lambda: "--list" in calls.read_text(), "Private display helper unavailable")
        last = desktop.still("modes-overview", lambda data: ink(data, (895, 526, 1024, 553)))
        link = click(960, 539)
        # The resolution and rate lists own keyboard focus on entry.
        # Crossing a page must not send an operation to the helper.
        def press(chord):
            return dict(action="key", chord=chord)

        def previous_page(data):
            return ink(data, (535, 473, 647, 493))

        step("key-sizes", link, 1, lambda data: ink(data, (660, 383, 880, 405)))
        desktop.form_action(*(press("Down") for _ in range(5)))
        last = desktop.still("modes-key-fifth", previous_page)
        verify()
        step("key-home", press("Home"),
             ready=lambda d: not previous_page(d) and ink(d, (660, 383, 880, 405)))
        # Stay on the same size. A modified shortcut must not open
        # the rate picker or operate a newly available button.
        moved = changed(last, (502, 251, 1028, 535), 0.5)
        desktop.form_action(press("Ctrl+Space"), press("Shift+Space"))
        last = desktop.still("modes-key-modified", lambda data: not moved(data))
        verify()
        desktop.form_action(press("Down"), press("Down"))
        # A concrete rate is available on the second page of 1920×1080.
        was_size = changed(last, (503, 261, 650, 281), 15)
        step("key-rates", press("Space"), ready=was_size)
        step("key-end", press("End"), ready=previous_page)
        step("key-rates-home", press("Home"),
             ready=lambda d: not previous_page(d) and was_size(d))
        step("key-back", press("Escape"), ready=lambda d: not was_size(d))
        step("key-closed", press("Escape"), 1,
             lambda d: ink(d, (895, 526, 1024, 553)))
        pick("cancel", link)
        # Keep the draft on a different page, but never let an invisible
        # rate submit a display change. The helper log must stay read-only.
        rate = changed(last, (522, 300, 1008, 320), 20)
        button = changed(last, (688, 575, 843, 599), 20)
        step("rate-hidden", dict(action="key", chord="PageUp"),
             ready=lambda data: rate(data) and button(data))
        desktop.form_action(save)
        step("rate-visible", down, ready=lambda data: not rate(data) and not button(data))
        step("back", dict(action="key", chord="Ctrl+["))
        step("closed", dict(action="key", chord="Escape"), 1,
             lambda data: ink(data, (895, 526, 1024, 553)))
        pick("physical", link)
        requests.append("--set 1920x1080@120")
        expected = keep + "resolution=1920x1080\nrefresh_rate=120\n"
        step("saved", save, 2, lambda data: result(data, False))
        for case in ("swapped", "removed", "concurrent", "denied", "unconfirmed"):
            operation.write_text("normal")
            pick(case, automatic=True)
            if case == "concurrent":
                expected += "custom=retained\n"
                prefs.write_text(expected)
            operation.write_text(case)
            if case in ("denied", "unconfirmed"):
                requests.append("--set 1366x768")
            step(case, save, 2 if case == "unconfirmed" else 1, lambda data: result(data, True))
        operation.write_text("malformed")
        step("invalid", refresh, 1, lambda data: result(data, True))
        operation.write_text("virtual")
        pick("virtual", automatic=True)
        requests.append("--set 1366x768")
        expected = keep + "custom=retained\nresolution=1366x768\n"
        step("requested", save, 2, lambda data: result(data, False))
        step("return", click(908, 586), 1, lambda data: ink(data, (895, 526, 1024, 553)))
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after display requests")
        verify()
        (desktop.destination / "modes-commands.txt").write_text(calls.read_text())
        (desktop.destination / "modes-settings.txt").write_text(prefs.read_text())
    print("Verified private display requests, paging, cancellation, removal, stale data and readback")


def brightness_fixture(client, desktop, env, root, pause, keyboard=False):
    """Exercise a multi-panel inventory with a private helper and no host devices."""
    from PIL import Image

    directory = root / "lights"
    directory.mkdir()
    state = directory / "levels.json"
    mode = directory / "mode"
    log = directory / "calls"
    expected = {f"panel-{n}": [n * 120, 1200] for n in range(1, 6)}
    group = "leds" if keyboard else "backlight"
    (directory / "class").write_text(group)
    if keyboard:
        expected = {"apple::kbd_backlight": [1, 1], "kbd_backlight": [1, 3],
                    "usb::kbd_backlight": [10, 100], "input4::capslock": [1, 1],
                    "input4::numlock": [0, 1], "wlan0": [2, 255], "notkbd_backlight": [0, 1]}
    state.write_text(json.dumps(expected))
    mode.write_text("normal")
    log.touch()
    helper = directory / "brightnessctl"
    helper.write_text(f"#!{sys.executable}\n" + r"""
import json, pathlib, sys
root = pathlib.Path(__file__).parent
state = root / "levels.json"
levels = json.loads(state.read_text())
mode = (root / "mode").read_text()
args = sys.argv[1:]
with (root / "calls").open("a") as f:
    print(" ".join(args), file=f)
group = (root / "class").read_text()
selector = "--class=" + group
if args == [selector, "--machine-readable", "--list"]:
    for name, (value, limit) in reversed(list(levels.items())):
        print(f"{name},{group},{value},{round(value * 100 / limit)}%,{limit}")
elif len(args) == 5 and args[0] == selector and args[2:4] == ["--quiet", "set"]:
    name = args[1].removeprefix("--device=")
    minimum = 0 if group == "leds" else 1
    if mode == "denied" or name not in levels or not minimum <= int(args[4]) <= levels[name][1]:
        sys.exit(1)
    if mode != "ignored":
        levels[name][0] = int(args[4])
        if mode == "attach":
            levels["panel-0"] = [60, 1200]
        temp = state.with_suffix(".write")
        temp.write_text(json.dumps(levels))
        temp.replace(state)
else:
    sys.exit(2)
""")
    helper.chmod(0o700)
    away = dict(action="pointer", x=150, y=120)
    commands = []

    def visible(data, count):
        with Image.open(io.BytesIO(data)) as image:
            frame = image.convert("L")
            warning = image.crop((502, 259, 910, 283)).convert("RGB")

        def ink(x, y):
            low, high = frame.crop((x, y, x + 92, y + 22)).getextrema()
            return high - low > 80

        if keyboard and count < 0:
            return ink(899, 482) and ink(623, 482) == (count == -1)
        if count == -1:
            return ink(922, 575)
        rows = [ink(512, 293 + n * 65) for n in range(4)]
        red = any(r - max(g, b) > 60 for r, g, b in
                  (warning.getpixel((x, y)) for y in range(warning.height)
                   for x in range(warning.width)))
        return rows == [i < count for i in range(4)] and red == (count == 0) and ink(924, 570)

    def key(chord):
        return dict(action="key", chord=chord)

    def publish(levels):
        # A read can race with publication of a hardware change.
        temp = state.with_suffix(".tmp")
        temp.write_text(json.dumps(levels))
        temp.replace(state)

    def external_updates(count):
        device = "kbd_backlight" if keyboard else "panel-1"
        initial, maximum = expected[device]
        full = dict(expected)
        full[device] = [maximum, maximum]
        absent = {k: v for k, v in expected.items()
                  if keyboard and k not in ("kbd_backlight", "apple::kbd_backlight", "usb::kbd_backlight")}

        def observed(data):
            if not visible(data, rows):
                return False
            if not rows:
                return True
            # The knob obscures the final nine pixels of the colored track.
            with Image.open(io.BytesIO(data)) as image:
                line = image.crop((520, 329, 1011, 330)).convert("RGB")
                blue = sum(n for n, (r, _, b) in line.getcolors(491) if b - r > 50)
                return abs(blue - (491 * value / maximum - 9)) < 6

        for name, devices, rows, value in (("observed", full, count, maximum),
                                           ("removed", absent, 0, None),
                                           ("restored", expected, count, initial)):
            previous = log.read_text().count("--list")
            publish(devices)
            wait_until(lambda: log.read_text().count("--list") > previous,
                       f"No passive brightness check during {name}")
            desktop.still("brightness-" + name, observed)
            if json.loads(state.read_text()) != devices or any(
                    not s.endswith("--list") for s in log.read_text().splitlines()):
                raise RuntimeError("Background sampling changed a backlight")

    def step(name, action, count, target=None, operation="normal", reads=1):
        mode.write_text(operation)
        previous = len(log.read_text().splitlines())
        desktop.act(action, away)
        if target:
            device, raw = target
            commands.append(f"--class={group} --device={device} --quiet set {raw}")
            if operation in ("normal", "attach"):
                expected[device][0] = raw
                if operation == "attach":
                    expected["panel-0"] = [60, 1200]
                reads = 2
        def complete():
            # A passive --list cannot stand in for an edit or its readback.
            calls = log.read_text().splitlines()[previous:]
            if target:
                if commands[-1] not in calls:
                    return False
                if reads > 1:
                    return any(s.endswith("--list") for s in calls[calls.index(commands[-1]) + 1:])
            return sum(s.endswith("--list") for s in calls) >= reads

        wait_until(complete, lambda: f"Missing brightness result for {name}: {log.read_text()}")
        pause(0.5)
        desktop.still("brightness-" + name, lambda data: visible(data, count))
        actual = [line for line in log.read_text().splitlines() if not line.endswith("--list")]
        if actual != commands or json.loads(state.read_text()) != expected:
            raise RuntimeError(f"Unexpected brightness command or state after {name}: {actual}")

    if keyboard:
        prefs = root / ".config/finn/settings"
        original = prefs.read_bytes()
        with process([client, "--page=language"], dict(env, PATH=str(directory))) as settings:
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            desktop.still("language", lambda data: visible(data, -1))
            step("keys", click(630, 493), 3)
            external_updates(3)
            step("half", click(765, 330), 3, ("kbd_backlight", 2))
            step("shifted", key("Shift+Right"), 3, reads=0)
            step("shortcut", key("Ctrl+Home"), 3, reads=0)
            step("off", key("Home"), 3, ("kbd_backlight", 0))
            step("low", key("Right"), 3, ("kbd_backlight", 1))
            step("full", key("End"), 3, ("kbd_backlight", 3))
            step("binary", click(516, 395), 3, ("apple::kbd_backlight", 0))
            step("external", click(765, 460), 3, ("usb::kbd_backlight", 50))
            expected["usb::kbd_backlight"][0] = 42
            publish(expected)
            step("stale", key("End"), 0)
            step("reload", key("F5"), 3)
            step("denied", click(765, 330), 0, ("kbd_backlight", 2), "denied")
            step("retry", click(961, 580), 3)
            step("ignored", click(765, 460), 0, ("usb::kbd_backlight", 50), "ignored", 2)
            step("recovery", key("F5"), 3)
            del expected["usb::kbd_backlight"]
            publish(expected)
            step("unplugged", click(765, 460), 0)
            step("remaining", key("F5"), 2)
            step("back", key("Ctrl+["), -1, reads=0)
            del expected["kbd_backlight"], expected["apple::kbd_backlight"]
            publish(expected)
            step("indicators", key("F5"), -2)
            step("unavailable", click(630, 493), -2, reads=0)
            if prefs.read_bytes() != original or settings.poll() is not None:
                raise RuntimeError("Keyboard light review changed preferences or closed Settings")
            (desktop.destination / "keyboard-commands.txt").write_bytes(log.read_bytes())
        return

    with process([client, "--page=displays"], dict(env, PATH=str(directory))) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        wait_until(lambda: "--list" in log.read_text(), "Private brightness helper unavailable")
        pause(0.7)
        desktop.capture("brightness-overview", lambda data: visible(data, -1))
        step("initial", click(965, 586), 4)
        external_updates(4)
        step("half", click(765, 330), 4, ("panel-1", 600))
        step("shifted", key("Shift+Right"), 4, reads=0)
        step("shortcut", key("Ctrl+Home"), 4, reads=0)
        step("more", key("Right"), 4, ("panel-1", 660))
        step("minimum", key("Home"), 4, ("panel-1", 12))
        step("maximum", key("End"), 4, ("panel-1", 1200))
        step("second", key("PageDown"), 1, reads=0)
        step("last", click(642, 330), 1, ("panel-5", 300))
        expected["panel-5"][0] = 333
        publish(expected)
        step("changed", click(765, 330), 0)
        step("reload", key("F5"), 4)
        step("denied", click(765, 395), 0, ("panel-2", 600), "denied")
        step("retry", click(961, 580), 4)
        step("ignored", click(765, 460), 0, ("panel-3", 600), "ignored", 2)
        step("recovery", key("F5"), 4)
        del expected["panel-4"]
        publish(expected)
        step("unplugged", click(765, 525), 0)
        step("reconnected", key("F5"), 4)
        # A newly attached device sorts first during the write. Follow the
        # original panel to its new page for the next keyboard adjustment.
        step("attached", click(765, 525), 1, ("panel-5", 600), "attach")
        step("same-light", key("Right"), 1, ("panel-5", 660))
        step("return", key("Ctrl+["), -1, reads=0)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Brightness review exited abnormally")
    (desktop.destination / "brightness-commands.txt").write_text(log.read_text())
    print("Verified backlight selection, steps, paging, hotplug, stale state, refusal and readback")


def avatar_fixture(client, desktop, env, root, source, dark, pause, changed):
    """Only sample the avatar and palette. Never retain an account list."""
    from PIL import Image

    theme = (source / "src/ui/finn/theme.cpp").read_text(encoding="utf-8")
    body = theme.split("static const QVector<AvatarPreset> kPresets = {", 1)[1].split("};", 1)[0]
    colors = []
    for line in body.strip().splitlines():
        name = re.search(r'QStringLiteral\("([a-z]+)"\)', line)[1]
        rgb = [int(c, 16) for c in re.findall(r"0x([A-Fa-f0-9]{2})", line)]
        if len(rgb) != 6:
            raise RuntimeError("Review the avatar gradient format")
        colors.append((name, rgb[:3], rgb[3:]))
    if len(colors) != 8 or len({c[0] for c in colors}) != 8:
        raise RuntimeError("Review changed avatar choices")
    centers = [776 + 32 * n for n in range(8)]
    prefs = root / ".config/finn/settings"
    keep = (f"dark={int(dark)}\nreduced_motion=1\ndark_schedule=0\n"
            "accent=#314159\n# keep\nunrelated=retained\n")
    prefs.write_text("avatar_color=pink\n" + keep + "avatar_color=indigo\n")
    results = []

    def key(chord):
        return dict(action="key", chord=chord)

    def observe(n, label, extra=None):
        name, top, bottom = colors[n]
        # Check exposed gradient above the silhouette. Average over adjacent
        # pixels to tolerate the compositor's JPEG and 2x downsampling.
        expected = [round(a * .9 + b * .1) for a, b in zip(top, bottom)]
        data = None

        def presented():
            nonlocal data
            data = desktop.screenshot()
            if extra and not extra(data):
                return False
            with Image.open(io.BytesIO(data)) as image:
                rgb = image.convert("RGB")
                sample = rgb.crop((527, 240, 533, 243)).resize((1, 1)).getpixel((0, 0))
                if max(abs(a-b) for a, b in zip(expected, sample)) > 14:
                    return False
                for x, (_, hi, lo) in zip(centers, colors):
                    actual = rgb.getpixel((x, 314))
                    if max(abs((a+b)/2 - c) for a, b, c in zip(hi, lo, actual)) > 19:
                        return False
                results.append([label, name, list(sample)])
                return True

        wait_until(presented, f"Missing {name} avatar at {label}. Use a unique visible login account.")
        return data

    def save(n, action, label):
        desktop.form_action(action)
        expected = keep + f"avatar_color={colors[n][0]}\n"
        wait_until(lambda: prefs.read_text() == expected, f"Incorrect avatar save at {label}")
        if prefs.stat().st_mode & 0o777 != 0o600:
            raise RuntimeError("Saved avatar preferences are not private")
        pause(.25)
        return observe(n, label)

    with process([client, "--page=users"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(.6)
        observe(1, "existing")
        for n, x in enumerate(centers):
            previous = save(n, click(x, 314), f"click-{n}")
        active = len(centers) - 1
        before = prefs.read_bytes(), prefs.stat().st_mtime_ns
        moved = changed(previous, (centers[active] - 15, 299, centers[active] + 15, 329), 2)
        desktop.form_action(key("Shift+Home"))
        pause(.4)
        observe(active, "shift-home", lambda d: not moved(d))
        desktop.form_action(key("Ctrl+Space"), key("Shift+Space"))
        pause(.4)
        observe(active, "modified-space", lambda d: not moved(d))
        if (prefs.read_bytes(), prefs.stat().st_mtime_ns) != before:
            raise RuntimeError("Modified keys changed an avatar preference")

        for move, n, confirm in [("Home", 0, "Space"), ("End", 7, "Enter"),
                                 ("Left", 6, "Space"), ("Right", 7, "Enter")]:
            before = prefs.read_bytes()
            desktop.form_action(key(move))
            pause(.25)
            x = centers[n]
            observe(active, f"focus-{move}", changed(previous, (x-15, 299, x+15, 329), 2))
            if prefs.read_bytes() != before:
                raise RuntimeError("Moving avatar focus changed a preference")
            previous = save(n, key(confirm), f"key-{move}")
            active = n
        prefs.write_text(keep + "avatar_color=mint\n")
        observe(2, "external")
        desktop.form_action(key("F5"))
        pause(.5)
        observe(2, "refresh")

        # An existing symlink must fail without touching the target.
        target = root / "original-settings"
        prefs.rename(target)
        prefs.symlink_to(target)
        desktop.form_action(click(centers[4], 314))
        observe(2, "refusal", form_error)
        if not prefs.is_symlink() or target.read_text() != keep + "avatar_color=mint\n":
            raise RuntimeError("Avatar save followed or overwrote a link")
        if settings.poll() is not None:
            raise RuntimeError("Settings closed during the avatar review")
    (desktop.destination / "avatar-samples.json").write_text(json.dumps(results, indent=2))
    print("Verified eight avatars, focus, live changes, private file mode and refusal")


def accent_fixture(client, desktop, env, root, source, dark, pause, changed):
    """Check the installed model and FinnUI colors against actual preference saves."""
    from PIL import Image

    ui = (source / "apps/settings/ui/SettingsApp.qml").read_text(encoding="utf-8")
    tokens = (source / "ui/_tokens.fui").read_text(encoding="utf-8")
    model = ui.split("readonly property var accentPresets:", 1)[1].split("]", 1)[0]
    colors = [re.search(rf"color:\s+{key}_light\s+(#[a-fA-F0-9]{{6}})", tokens).group(1)
              for key in ("accent", "success", "warning", "danger")]
    colors += re.findall(r'hex:\s*"(#[0-9a-fA-F]{6})"', model)
    colors = [value.upper() for value in colors]
    if len(set(colors)) != 12 or len(colors) != 12:
        raise RuntimeError("Review changed accent options")
    centers = [533 + 46 * n for n in range(4)] + [776 + 32 * n for n in range(8)]
    prefs = root / ".config/finn/settings"
    keep = (f"dark={int(dark)}\nreduced_motion=1\ndark_schedule=0\n"
            "high_contrast=0\n# keep\nunrelated=retained\n")
    original = "#314159"
    prefs.write_text(keep + f"accent={original}\n")

    def key(chord):
        return dict(action="key", chord=chord)

    def ready(value):
        expected = bytes.fromhex(value[1:])

        def presented(data):
            with Image.open(io.BytesIO(data)) as image:
                # The selected Reduced button is outside the color row.
                # Wait for the theme reload after each preference write.
                rgb = image.convert("RGB").getpixel((800, 388))
                return max(abs(a - b) for a, b in zip(rgb, expected)) < 12
        return presented

    saved = []

    def save(n, action, label):
        value = colors[n]
        desktop.form_action(action)
        wait_until(lambda: prefs.read_text() == keep + f"accent={value}\n",
                   f"Incorrect accent or unrelated preferences changed at {label}")
        if prefs.stat().st_mode & 0o777 != 0o600:
            raise RuntimeError("Saved accent preferences are not private")
        saved.append(value)
        pause(.25)
        return desktop.still(label, ready(value))

    def protected(previous, label, arrow, box):
        before = prefs.read_bytes(), prefs.stat().st_mtime_ns
        desktop.form_action(key("Shift+" + arrow), key("Ctrl+Space"), key("Shift+Space"))
        pause(.4)
        frame = desktop.still("guard-" + label, lambda data: True)
        if changed(previous, box, .5)(frame):
            raise RuntimeError(f"Modified keys moved focus on {label}")
        if (prefs.read_bytes(), prefs.stat().st_mtime_ns) != before:
            raise RuntimeError(f"Modified keys saved a preference on {label}")

    with process([client, "--page=appearance"], env) as settings:
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        pause(.6)
        desktop.still("custom", ready(original))
        for n, x in enumerate(centers):
            previous = save(n, click(x, 488), f"color-{n:02d}")
        protected(previous, "accent", "Home", (518, 470, 1016, 506))
        for label, direction, target, confirm in (
                ("home", "Home", 0, "Space"), ("end", "End", 11, "Enter"),
                ("left", "Left", 10, "Space"), ("right", "Right", 11, "Enter")):
            before = prefs.read_bytes()
            desktop.form_action(key(direction))
            pause(.25)
            x = centers[target]
            desktop.still(f"focus-{label}", changed(previous, (x - 15, 471, x + 15, 505), 2))
            if prefs.read_bytes() != before:
                raise RuntimeError("Navigating a swatch changed the current accent")
            previous = save(target, key(confirm), f"choose-{label}")

        # Check the previews and the surrounding buttons independently of
        # the file. Navigation alone must leave the active choices intact.
        def choices(label, action, night, reduced):
            desktop.form_action(action)
            lines = [f"dark={int(night)}", f"reduced_motion={int(reduced)}", "dark_schedule=0",
                     "high_contrast=0", "# keep", "unrelated=retained", f"accent={colors[-1]}"]
            wait_until(lambda: sorted(prefs.read_text().splitlines()) == sorted(lines),
                       f"Unexpected preferences after {label}")
            pause(.25)

            def presented(data):
                with Image.open(io.BytesIO(data)) as image:
                    # Both illustrated windows retain their own scheme.
                    gray = image.convert("L")
                    if gray.getpixel((622, 295)) < 180 or gray.getpixel((882, 295)) > 90:
                        return False
                    # Sample the two active fills away from labels and rings.
                    expected = bytes.fromhex(colors[-1][1:])
                    rgb = image.convert("RGB")
                    for point in [(792 if night else 540, 290), (800 if reduced else 540, 388)]:
                        if max(abs(a - b) for a, b in zip(rgb.getpixel(point), expected)) > 15:
                            return False
                    return True
            return desktop.still(label, presented)

        for label, pointer, arrow, confirm, before_dark, before_reduced, y in [
                ("scheme", click(612 if dark else 868, 290), "Right" if dark else "Left",
                 "Space", not dark, True, 290),
                ("motion", click(600, 388), "End", "Enter", dark, False, 388)]:
            previous = choices(label, pointer, before_dark, before_reduced)
            protected(previous, label, arrow, (510, y - 26, 1020, y + 26))
            before = prefs.read_bytes()
            desktop.form_action(key(arrow))
            desktop.still(f"focus-{label}", changed(previous, (510, y - 26, 1020, y + 26), 1))
            if prefs.read_bytes() != before:
                raise RuntimeError(f"Navigating {label} changed settings")
            choices(f"restore-{label}", key(confirm), dark, True)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=10):
            raise RuntimeError("Appearance did not close normally")
        wait_until(lambda: not desktop.windows(), "Appearance still mapped")
    (desktop.destination / "accent-values.txt").write_text("\n".join(saved) + "\n")
    print("Verified twelve accents, theme previews, motion, keyboard focus and live readback")


def contrast_fixture(bin_dir, desktop, env, root, dark, pause, changed):
    """Toggle the shared appearance preference with both native clients running."""
    from PIL import Image

    prefs = root / ".config/finn/settings"
    swatch = "#010101" if dark else "#FEFEFE"
    keep = (f"dark={int(dark)}\naccent={swatch}\nreduced_motion=1\n"
            "dark_schedule=0\n# keep\nunrelated=retained\n")
    prefs.write_text(keep)
    # Calculator is in front. Keep the switch and keyboard focus feedback
    # out of both sampled areas so the control alone cannot pass the test.
    regions = [(845, 268, 1023, 425), (471, 360, 808, 661)]

    def ready(data):
        with Image.open(io.BytesIO(data)) as frame:
            for box in regions:
                lo, hi = frame.crop(box).convert("L").getextrema()
                if hi - lo < 100:
                    return False
        return True

    with contextlib.ExitStack() as stack:
        settings = stack.enter_context(process([bin_dir / "finn-settings-native", "--page=appearance"], env))
        desktop.expect(x=240, y=166, width=800, height=500, focused=True)
        calc = stack.enter_context(process([bin_dir / "finn-calculator-native"], env))
        wait_until(lambda: len(desktop.windows()) == 2, "Expected a pair of clients")
        calc_id = next(w["id"] for w in desktop.windows() if w["width"] == 380 * desktop.scale)
        desktop.act(dict(action="pointer", x=150, y=120))
        pause(0.8)
        # A scaled copy of the first Calculator buffer can already have
        # legible keys. Wait for the native-size redraw before comparing.
        original = desktop.still("contrast-before", ready)
        presented = {}
        for active, label in ((True, "contrast-on"), (False, "contrast-off")):
            desktop.act(click(993, 250))
            expected = keep + f"high_contrast={int(active)}\n"
            wait_until(lambda: prefs.read_text() == expected, "Unexpected contrast preferences")
            (desktop.destination / (label + ".txt")).write_text(prefs.read_text())
            desktop.act(dict(action="focus", id=calc_id), dict(action="pointer", x=150, y=120))
            wait_until(lambda: any(w["id"] == calc_id and w["focused"]
                                   for w in desktop.windows()), "Calculator did not regain focus")
            pause(1.5)
            checks = [changed(original, box, 3 if active else 1) for box in regions]
            presented[active] = desktop.still(
                label, lambda data: ready(data) and all(test(data) == active for test in checks)
            )
        desktop.act(click(810, 166))
        if calc.wait(timeout=30):
            raise RuntimeError("Calculator exited abnormally after contrast changes")
        desktop.expect(focused=True)
        # Focus starts on the switch. Visit both themes and return
        # without saving a manual override or changing contrast.
        saved = prefs.read_bytes()
        stamp = prefs.stat().st_mtime_ns
        desktop.form_action()
        base = desktop.still("contrast-keyboard", lambda _: True)
        themes = (510, 260, 1022, 318)
        left_switch = changed(base, themes, 0.1)

        def unchanged(data, moved):
            if prefs.read_bytes() != saved or prefs.stat().st_mtime_ns != stamp:
                raise RuntimeError("Shift+Space changed appearance settings")
            return left_switch(data) == moved

        def keys(*chords):
            desktop.form_action(*(dict(action="key", chord=k) for k in chords))

        keys("Shift+Space", "Tab")
        light = desktop.still("contrast-light-focus", lambda d: unchanged(d, True))
        left_light = changed(light, themes, 0.1)
        keys("Shift+Space", "Tab")
        desktop.still("contrast-dark-focus", lambda d: unchanged(d, True) and left_light(d))
        keys("Shift+Space", "Shift+Tab", "Shift+Tab")
        desktop.still("contrast-switch-focus", lambda d: unchanged(d, False))

        # The switch's hit target disappears during each asynchronous save.
        # Focus should return to the switch without another pointer action.
        for chord, value in (("Space", 1), ("Enter", 0)):
            desktop.act(dict(action="key", chord=chord))
            expected = keep + f"high_contrast={value}\n"
            wait_until(lambda: prefs.read_text() == expected, f"Lost focus before {chord}")
            # Saving can precede the new frame, especially at 2×. Match
            # the switch and the unobscured palette from the pointer run.
            reference = presented[bool(value)]
            switch = changed(reference, (974, 242, 1014, 258), 2)
            palette = changed(reference, regions[0], 1)
            desktop.still(f"contrast-{chord.lower()}", lambda data: not switch(data) and not palette(data))
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally after contrast changes")
        wait_until(lambda: not desktop.windows(), "A contrast test window leaked")
    print("Verified live high contrast, palette restoration, preserved accent and keyboard focus")


def review(bin_dir, destination, dark, root, scale, settle, broker=None, audio=False,
           schedule=False, editor=False, language=False, wallpapers=None, scaling=False, contrast=False,
           radios=False, brightness=False, translations=False, photos=False, formats=False,
           security=False, bitmaps=False, proxy=None, network=None, accents=None, modes=False,
           addresses=False, hostname=False, keyboard=False, scan=False, devices=False, avatars=None,
           imports=None, folders=False, trash=False, wallpaper_controls=False, sources=False,
           forget=False, interfaces=False, sign_in=None, wired=False, small_png=False,
           restore=False, launch_broker=None, information=False, sharing=False, shortcuts=None):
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
        if avatars:
            return avatar_fixture(bin_dir / "finn-settings-native", desktop, env, root,
                                  avatars, dark, pause, changed)
        if accents:
            return accent_fixture(bin_dir / "finn-settings-native", desktop, env, root,
                                  accents, dark, pause, changed)
        if sharing or shortcuts:
            return nearby_sharing(bin_dir / "finn-settings-native", desktop, env, root, changed, shortcuts)
        if information:
            return system_info(bin_dir / "finn-settings-native", desktop, env, root, changed)
        if hostname:
            return hostname_editor(bin_dir / "finn-settings-native", desktop, env, root)
        if sign_in:
            return network_sign_in(sign_in, bin_dir / "finn-settings-native", desktop, env, root, pause)
        if network or addresses or imports or forget or interfaces:
            return network_panels(bin_dir / "finn-settings-native", desktop, env, root,
                                  imports or network, pause, changed, bool(imports), forget, interfaces)
        if proxy:
            return proxy_editor(bin_dir / "finn-settings-native", desktop, env, root,
                                proxy, pause, changed)
        if security:
            return security_editor(bin_dir / "finn-settings-native", desktop, env, root, dark, pause)
        if translations:
            return translation_fixture(bin_dir / "finn-settings-native", desktop, env, root, pause, changed)
        if modes:
            return display_modes(bin_dir / "finn-settings-native", desktop, env, root, dark, pause, changed)
        if brightness or keyboard:
            return brightness_fixture(bin_dir / "finn-settings-native", desktop, env, root, pause, keyboard)
        if scan:
            return wifi_scan(bin_dir / "finn-settings-native", desktop, env, root)
        if devices:
            return wifi_devices(bin_dir / "finn-settings-native", desktop, env, root)
        if wired:
            return wired_only(bin_dir / "finn-settings-native", desktop, env, root)
        if radios:
            return radio_power(bin_dir / "finn-settings-native", desktop, env, root, pause)
        if contrast:
            return contrast_fixture(bin_dir, desktop, env, root, dark, pause, changed)
        if scaling:
            return scale_editor(bin_dir / "finn-settings-native", desktop, env, root, dark, pause, changed)
        if sources:
            return photo_sources(bin_dir / "finn-settings-native", desktop, env, root, dark, pause)
        if wallpaper_controls:
            return wallpaper_options(bin_dir / "finn-settings-native", desktop, env,
                                     root, dark, pause)
        if trash:
            return wallpaper_trash(bin_dir / "finn-settings-native", desktop, env,
                                   root, dark, pause, changed, restore)
        if photos or formats or bitmaps or folders or small_png:
            return wallpaper_import(bin_dir / "finn-settings-native", desktop, env,
                                    root, dark, pause, changed, formats, bitmaps, folders, small_png)
        if wallpapers:
            return wallpaper_editor(bin_dir / "finn-settings-native", desktop, env, root,
                                    dark, pause, changed, wallpapers)
        if language:
            return language_editor(bin_dir / "finn-settings-native", desktop, env,
                                   root, dark, changed)
        if schedule:
            return schedule_fixture(bin_dir, desktop, env, root, dark, settle)
        if editor:
            return schedule_editor(bin_dir / "finn-settings-native", desktop, env,
                                   root, dark, pause, changed)
        if audio:
            return sound_fixture(bin_dir / "finn-settings-native", desktop, env, root, pause)
        if launch_broker:
            return launch_clients(launch_broker, bin_dir, desktop, env, root, pause)
        if broker:
            return settings_routes(broker, bin_dir / "finn-settings-native", desktop, env,
                                   root, pause, changed)

        def title_round_trip(client, name, normal, before, region):
            """The same SDK title gesture must work in both native clients."""
            x, y = normal["x"], normal["y"]
            # Pause just our child so two isolated presses reach the client
            # in the same dispatch. The compositor timestamps them separately.
            client.send_signal(signal.SIGSTOP)
            try:
                wait_until(lambda: os.waitpid(client.pid, os.WUNTRACED | os.WNOHANG)[0],
                           "Native client did not stop")
                desktop.act(click(x + 120, y + 17))
                time.sleep(0.64)
                desktop.act(click(x + 120, y + 17))
            finally:
                client.send_signal(signal.SIGCONT)
            pause(0.8)
            desktop.expect(**normal, focused=True)
            desktop.act(click(x + 120, y + 17), click(x + 150, y + 17))
            pause(0.8)
            desktop.expect(**normal, focused=True)
            desktop.act(click(x + 120, y + 17), click(x + 122, y + 18))
            desktop.expect(x=0, y=0, width=1280, height=832, maximized=True, focused=True)
            pause(0.8)
            desktop.capture(name + "-title-maximized")
            desktop.act(click(315, 18), click(316, 19))
            desktop.expect(**normal, focused=True)
            pause(0.8)
            differs = changed(before, region, 1)
            # At (316, 19) the pointer is now outside both windows. Reusing
            # that position as local coordinates lights up Calculator's
            # Minimize button despite the pointer being above the window.
            right = x + normal["width"]
            highlighted = changed(before, (right - 100, y + 4, right - 5, y + 36), 1)
            desktop.capture(name + "-title-restored",
                            lambda frame: not differs(frame) and not highlighted(frame))

        rest = desktop.capture("wallpaper")
        settings = stack.enter_context(process([bin_dir / "finn-settings-native"], env))
        normal = dict(x=240, y=166, width=800, height=500, maximized=False, minimized=False)
        desktop.expect(**normal, focused=True)
        wid = desktop.windows()[0]["id"]
        pause(0.8)
        page = (502, 195, 756, 390)
        about = desktop.still("about", changed(rest, page, 4))
        desktop.act(dict(action="pointer", x=320, y=558))
        pause(0.4)
        hover = desktop.still("hover", changed(about, (352, 546, 470, 570), 4))
        desktop.act(click(320, 558))
        pause(1.3)
        detail = (502, 230, 1028, 390)
        # On a slow 2x output the initial About buffer can be resampled
        # before the hover arrives. A pressed sidebar row then looks
        # different from the first frame while still showing About.
        # Require both the heading and rows to replace the hovered page.
        heading_changed = changed(hover, (502, 194, 755, 224), 4)
        rows_changed = changed(hover, detail, 2)

        def sound_ready(frame):
            # Figma 71:54 contains five interface rows. Wait for the
            # saved switches and reject a visible device toolbar.
            return (heading_changed(frame) and rows_changed(frame)
                    and refresh_enabled(frame, (508, 299, 681, 383))
                    and not sound_output_ready(frame))

        desktop.act(dict(action="pointer", x=1100, y=714))
        sound = desktop.still("sound", sound_ready)
        # The title and left column identify the page. About refreshes
        # available RAM and disk space on the right every time it opens.
        # The content can return before the Sound row loses its highlight.
        # Compare it with the initial About page, before the hover.
        sound_highlight = changed(about, (252, 540, 478, 578), 1)
        for chord, label, reference in (("Ctrl+[", "back", hover), ("Ctrl+]", "forward", sound)):
            differs = changed(reference, page, 1)
            desktop.act(dict(action="key", chord=chord))
            pause(1.3)
            desktop.still(label, lambda frame: not differs(frame)
                          and (not sound_highlight(frame) if label == "back" else sound_ready(frame)))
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
        desktop.still("maximized", settings_restore_ready)
        desktop.act(click(1200, 20))
        desktop.expect(**normal)
        pause(0.8)
        # Restore can commit before the old Maximize highlight fades.
        # Use the unhighlighted title buttons as the reference for the
        # next round trip, without moving the pointer to clear them.
        highlighted = changed(hover, (940, 170, 1035, 202), 1)
        restored = desktop.still("restored", lambda frame: not highlighted(frame))
        # Compare the sidebar and heading, excluding changing free memory.
        title_round_trip(settings, "settings", normal, restored, (254, 226, 486, 642))
        desktop.act(click(320, 380))
        pause(1.5)
        network_rows = changed(restored, detail, 2)

        def network_ready(frame):
            return network_rows(frame) and refresh_enabled(frame, (905, 481, 977, 506))

        desktop.still("network", network_ready)
        desktop.act(click(950, 493))
        pause(1.5)
        # An unchanged list can be the frame before the click. Check
        # that Refresh has returned with focus after the read.
        desktop.still("network-refresh", lambda frame: network_ready(frame)
                      and focus_ring(frame, (873, 472, 1008, 478)))
        desktop.act(click(320, 478))
        pause(1.5)
        original = desktop.capture("appearance")
        prefs = root / ".config/finn/settings"
        prefs.write_text(prefs.read_text() + "dark_schedule=1\ndark_start=1200\ndark_end=420\n"
                         "eye_schedule=1\n# keep this line\nunrelated=keep\n")

        def change_theme(to_dark):
            desktop.act(click(900 if to_dark else 600, 285))
            wait_until(lambda: f"dark={int(to_dark)}" in prefs.read_text().splitlines(),
                       "Appearance did not persist the requested scheme")
            lines = prefs.read_text().splitlines()
            if ([line for line in lines if line.startswith("dark_schedule=")] != ["dark_schedule=0"]
                    or not {"dark_start=1200", "dark_end=420", "eye_schedule=1",
                            "# keep this line", "unrelated=keep"}.issubset(lines)):
                raise RuntimeError("Manual theme did not override only the dark schedule")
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
        keypad = dict(x=450, y=146, width=380, height=540, maximized=False, minimized=False)
        desktop.expect(**keypad, focused=True)
        pause(0.8)
        desktop.act(dict(action="type", text="2+3*4"), dict(action="key", chord="Enter"))
        pause(0.8)

        result = desktop.capture("calculator", calculation_ready)
        title_round_trip(calc, "calculator", keypad, result, (462, 224, 818, 308))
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
    parser.add_argument("--shortcut-broker", type=Path,
                        help="compare GTK Settings page IDs via a private finn-session-rs")
    parser.add_argument("--launch-broker", type=Path,
                        help="launch both native clients from a private finn-session-rs catalogue")
    parser.add_argument("--session-broker", type=Path,
                        help="check Settings routes with a private finn-session-rs and test registry")
    parser.add_argument("--sound-fixture", action="store_true",
                        help="exercise output switching with simulated WirePlumber devices")
    parser.add_argument("--radio-fixture", action="store_true",
                        help="exercise power controls with simulated Wi-Fi and Bluetooth adapters")
    parser.add_argument("--wired-only", action="store_true",
                        help="check the wired shortcut and kernel fallback without radio switches")
    parser.add_argument("--brightness-fixture", action="store_true",
                        help="exercise brightness controls with simulated backlights")
    parser.add_argument("--display-modes", action="store_true",
                        help="exercise resolution and rate requests using only a private display helper")
    parser.add_argument("--schedule-fixture", action="store_true",
                        help="check a live local midnight transition in both clients")
    parser.add_argument("--schedule-editor", action="store_true",
                        help="exercise the integrated Appearance editor with private settings")
    parser.add_argument("--language-editor", action="store_true",
                        help="exercise user locale and XKB preferences in a temporary home")
    parser.add_argument("--translation-fixture", action="store_true",
                        help="exercise live German, Turkish and English Settings in a temporary home")
    parser.add_argument("--scale-editor", action="store_true",
                        help="exercise desktop scale preferences in a temporary home")
    parser.add_argument("--contrast-fixture", action="store_true",
                        help="toggle high contrast in Settings and check both native clients")
    parser.add_argument("--wallpaper-editor", type=Path, metavar="DIR",
                        help="review a private gallery using the three FinnOS WebP files from DIR")
    parser.add_argument("--wallpaper-import", action="store_true",
                        help="check private WebP imports from temporary XDG photo folders")
    parser.add_argument("--photo-folders", action="store_true",
                        help="check photo folder navigation, boundaries, import and library reuse")
    parser.add_argument("--photo-sources", action="store_true",
                        help="check Your Photos sources and direct application without importing")
    parser.add_argument("--photo-trash", action="store_true",
                        help="check reversible library removal with a real, isolated GIO Trash")
    parser.add_argument("--restore-photo", action="store_true",
                        help="also restore the --photo-trash fixture using a private GVfs session")
    parser.add_argument("--wallpaper-options", action="store_true",
                        help="review lock screen sync, independent images and default reset")
    parser.add_argument("--photo-formats", action="store_true",
                        help="check PNG, progressive JPEG, WebP and invalid photo imports")
    parser.add_argument("--bitmap-formats", action="store_true",
                        help="check indexed, 16-bit, 24-bit and 32-bit BMP thumbnails and private imports")
    parser.add_argument("--small-png", action="store_true",
                        help="check static PNG previews and imports without external converters")
    parser.add_argument("--security-editor", action="store_true",
                        help="check auto-lock preferences and conflicts in a temporary home")
    parser.add_argument("--proxy-editor", type=Path, metavar="HELPER",
                        help="exercise tools/finn-proxy in a temporary home without using a network")
    parser.add_argument("--vpn-import", type=Path, metavar="HELPER",
                        help="review synthetic WireGuard imports with the finn-vpn list helper")
    parser.add_argument("--network-panels", type=Path, metavar="HELPER",
                        help="check active connections, saved Wi-Fi profiles and tools/finn-vpn list with synthetic data")
    parser.add_argument("--address-editor", action="store_true",
                        help="check IPv4 and DNS profile editing on synthetic connections")
    parser.add_argument("--nearby-sharing", action="store_true",
                        help="check Handshake settings against a private CLI fixture")
    parser.add_argument("--system-info", action="store_true",
                        help="check the read-only System panel in General")
    parser.add_argument("--hostname-editor", action="store_true",
                        help="check static hostname requests using a private busctl fixture")
    parser.add_argument("--keyboard-brightness", action="store_true",
                        help="check keyboard lighting with a private LED inventory")
    parser.add_argument("--wifi-scan", action="store_true",
                        help="test explicit Wi-Fi requests against a private command fixture")
    parser.add_argument("--wifi-interfaces", action="store_true",
                        help="review per-interface Wi-Fi management on a private command fixture")
    parser.add_argument("--network-sign-in", type=Path, metavar="BROKER",
                        help="verify a cached sign-in prompt with a private finn-session-rs browser recorder")
    parser.add_argument("--forget-profile", action="store_true",
                        help="review Forget for an inactive Wi-Fi profile with a private nmcli fixture")
    parser.add_argument("--wifi-devices", action="store_true",
                        help="test saved Wi-Fi connections with isolated nmcli and busctl fixtures")
    parser.add_argument("--avatar-fixture", type=Path, metavar="FINNOS",
                        help="check Users colors against a FinnOS checkout without saving account images")
    parser.add_argument("--accent-fixture", type=Path, metavar="FINNOS",
                        help="check the Settings and FinnUI swatches in a temporary home using a source checkout")
    parser.add_argument("--cycles", type=int, help="number of Qt disconnect cycles (default 10)")
    parser.add_argument("--qt-pairs", type=int, choices=range(1, 7),
                        help="concurrent Settings and Calculator pairs per Qt cycle (default 1)")
    parser.add_argument("--live-scale", action="store_true",
                        help="require live fractional preferences and callbacks on offscreen Qt")
    parser.add_argument("--settle", type=int, choices=range(0, 31), default=0,
                        help="minimum seconds between input and capture on slow emulators, "
                             "or extra startup seconds before midnight for --schedule-fixture")
    args = parser.parse_args()
    if not os.getuid():
        parser.error("Use an unprivileged Linux review account")
    if args.restore_photo and not args.photo_trash:
        parser.error("--restore-photo requires --photo-trash")
    if args.cycles is not None and (not args.qt_compositor or args.cycles < 1):
        parser.error("--cycles requires --qt-compositor and a positive count")
    if args.qt_pairs is not None and not args.qt_compositor:
        parser.error("--qt-pairs requires --qt-compositor")
    if args.live_scale and not args.qt_compositor:
        parser.error("--live-scale requires --qt-compositor")
    if sum(map(bool, (args.sound_fixture, args.schedule_fixture, args.schedule_editor, args.qt_compositor,
                     args.language_editor, args.wallpaper_editor, args.scale_editor, args.contrast_fixture,
                     args.session_broker, args.launch_broker, args.radio_fixture, args.wired_only,
                     args.brightness_fixture, args.system_info, args.nearby_sharing, args.shortcut_broker,
                     args.translation_fixture, args.wallpaper_import, args.photo_formats, args.small_png,
                     args.security_editor, args.bitmap_formats, args.proxy_editor, args.network_panels,
                     args.accent_fixture, args.display_modes, args.address_editor, args.hostname_editor,
                     args.keyboard_brightness, args.wifi_scan, args.wifi_devices, args.avatar_fixture,
                     args.vpn_import, args.photo_folders, args.photo_trash, args.wallpaper_options,
                     args.photo_sources, args.forget_profile, args.wifi_interfaces, args.network_sign_in))) > 1:
        parser.error("Run each review mode separately")
    with tempfile.TemporaryDirectory() as runtime:
        if args.qt_compositor:
            if args.output or args.dark or args.scale != 1 or args.settle or args.session_broker:
                parser.error("Capture options cannot be combined with --qt-compositor")
            qt_disconnects(args.qt_compositor.resolve(), args.bin_dir.resolve(),
                           Path(runtime), args.cycles or 10, args.live_scale, args.qt_pairs or 1)
        else:
            if not args.output:
                parser.error("Specify a capture directory or --qt-compositor")
            args.output.mkdir(parents=True, exist_ok=True)
            review(args.bin_dir.resolve(), args.output, args.dark, Path(runtime), args.scale, args.settle,
                   args.session_broker.resolve() if args.session_broker else None,
                   args.sound_fixture, args.schedule_fixture, args.schedule_editor, args.language_editor,
                   args.wallpaper_editor, args.scale_editor, args.contrast_fixture, args.radio_fixture,
                   args.brightness_fixture, args.translation_fixture, args.wallpaper_import,
                   args.photo_formats, args.security_editor, args.bitmap_formats, args.proxy_editor,
                   args.network_panels, args.accent_fixture, args.display_modes, args.address_editor,
                   args.hostname_editor, args.keyboard_brightness, args.wifi_scan, args.wifi_devices,
                   args.avatar_fixture, args.vpn_import, args.photo_folders, args.photo_trash,
                   args.wallpaper_options, args.photo_sources, args.forget_profile, args.wifi_interfaces,
                   args.network_sign_in.resolve() if args.network_sign_in else None, wired=args.wired_only,
                   small_png=args.small_png, restore=args.restore_photo, information=args.system_info,
                   sharing=args.nearby_sharing,
                   shortcuts=args.shortcut_broker.resolve() if args.shortcut_broker else None,
                   launch_broker=args.launch_broker.resolve() if args.launch_broker else None)
