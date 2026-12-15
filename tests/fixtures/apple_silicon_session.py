"""Extra lock-screen checks for the offline, disposable QEMU guest only."""

import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time

EVENTS = Path("/run/finn-qa-sensor")
READER = Path("/dev/sep-bio")
HELPER = Path("/usr/local/libexec/finn-touch-id")


def require_guest():
    if (os.getuid() != 0 or subprocess.getoutput("systemd-detect-virt --vm") not in ("qemu", "kvm")
            or "systemd.wants=qa.service" not in Path("/proc/cmdline").read_text().split()
            or Path(__file__).resolve() != Path("/run/qa/session.py")
            or not Path("/usr/lib/firmware/vendor/apple/finn-qa.bin").is_file()):
        raise RuntimeError("This test requires the offline FinnOS QEMU snapshot")


def sensor():
    # The helper keeps the production bus policy. The guest's test double
    # responds on the same bus as the installed fprintd service would.
    require_guest()
    if Path("/sys/module/apple_sep").exists() or READER.resolve() != Path("/dev/null"):
        raise RuntimeError("The reader must be simulated")
    from test_touch_id import serve
    attempts = 0

    def on_call(sender, method):
        nonlocal attempts
        if method == "ListEnrolledFingers":
            status = []
            for op in ("verify", "enroll", "setusername"):
                query = ["pkcheck", "--action-id", "net.reactivated.fprint.device." + op,
                         "--system-bus-name", sender]
                status.append(subprocess.run(query, capture_output=True, timeout=3).returncode)
            if status != [0, 1, 1]:
                raise RuntimeError("Unexpected account permissions")
            (EVENTS / "policy").touch()
        if method == "VerifyStart":
            attempts += 1
            (EVENTS / f"start-{attempts}").touch()
            return "verify-no-match" if attempts == 1 else "verify-match"
        if method == "Release":
            (EVENTS / f"end-{attempts}").touch()
        return None

    serve("simulated", helper=HELPER, on_call=on_call, delay_ms=1900)


def state(workspace=False):
    # A missing desktop is a test failure. Require an explicit refusal from
    # the running compositor while the lock screen is visible.
    messages = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                                                     "clientInfo": {"name": "FinnOS QA", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/call", "params": {"name": "desktop_state", "arguments": {}}},
    ]
    stdin = "".join(json.dumps({"jsonrpc": "2.0", **msg}) + "\n" for msg in messages)
    output = subprocess.check_output(
        ["runuser", "-u", "finn", "--", "env", "HOME=/home/finn", "XDG_RUNTIME_DIR=/run/user/1000",
         "WAYLAND_DISPLAY=/run/finn/wayland-0", "/usr/local/bin/finn-mcp"],
        input=stdin, text=True, timeout=6)
    result = json.loads(output.splitlines()[-1])["result"]
    content = result["content"][0]["text"]
    if result.get("isError"):
        return "locked" if "Requires your unlocked FinnOS desktop" in content else "unavailable"
    if workspace:
        return json.loads(content)["desktop"]
    return "desktop" if json.loads(content).get("width", 0) > 0 else "unavailable"


def trackpad(check, eventually, bus, name):
    # Match the Linux event shape of internal Apple pads, including the
    # bus and the J314 fallback geometry used by hid-magicmouse. This begins
    # after firmware decoding. The kernel protocol tests cover earlier steps.
    import fcntl
    import struct

    with open("/dev/uinput", "wb", buffering=0) as device:
        for event in (0, 1, 3):
            fcntl.ioctl(device, 0x40045564, event)  # UI_SET_EVBIT
        for key in (272, 325, 330, 333, 334, 335):
            fcntl.ioctl(device, 0x40045565, key)  # BTN_LEFT, BTN_TOOL_*, BTN_TOUCH
        for prop in (0, 2):
            fcntl.ioctl(device, 0x4004556E, prop)  # INPUT_PROP_POINTER, BUTTONPAD
        config = struct.pack("HHHH80sI", bus, 0x05ac, 0x0342, 1, name.encode(), 0)
        fcntl.ioctl(device, 0x405C5503, config)  # UI_DEV_SETUP
        for code, lo, hi, res in ((0, -5900, 6500, 95), (1, -7400, 200, 93), (47, 0, 15, 0),
                                  (48, 0, 65534, 0), (49, 0, 65534, 0), (53, -5900, 6500, 95),
                                  (54, -7400, 200, 93), (57, 0, 65535, 0)):
            fcntl.ioctl(device, 0x40045567, code)
            fcntl.ioctl(device, 0x401C5504, struct.pack("H2xiiiiii", code, 0, lo, hi, 0, 0, res))
        fcntl.ioctl(device, 0x5501)  # UI_DEV_CREATE
        time.sleep(2)
        nodes = [p.parent for p in Path("/sys/class/input").glob("event*/device/name")
                 if p.read_text().strip() == name]
        check(len(nodes) == 1, f"{name} event device enumerated")
        info = subprocess.check_output(["udevadm", "info", "--query=property", str(nodes[0])], text=True)
        check("ID_INPUT_TOUCHPAD=1" in info and "ID_SEAT=seat99" in info,
              "udev handed the internal trackpad to FinnOS")

        def send(event, code, value):
            device.write(struct.pack("llHHi", 0, 0, event, code, value))

        def swipe(direction, base):
            for frame in range(37):
                x = direction * (frame * 102 - 1836)
                if not frame:
                    send(1, 330, 1)
                    send(1, 334, 1)
                for slot in range(3):
                    send(3, 47, slot)
                    if not frame:
                        send(3, 57, base + slot)
                        send(3, 48, 540)
                        send(3, 49, 400)
                    send(3, 53, x + (slot - 1) * 1300)
                    send(3, 54, -3500)
                send(3, 0, x - 1300)
                send(3, 1, -3500)
                send(0, 0, 0)
                time.sleep(.011)
            send(1, 330, 0)
            send(1, 334, 0)
            for slot in range(3):
                send(3, 47, slot)
                send(3, 57, -1)
            send(0, 0, 0)

        before = state(workspace=True)
        check(type(before) is int, "current workspace available")
        swipe(-1, 1)
        eventually(lambda: state(workspace=True) == before + 1, f"{name} three-finger swipe advanced one workspace")
        time.sleep(.4)
        swipe(1, 4)
        eventually(lambda: state(workspace=True) == before, "reverse swipe returned to the original workspace")
        fcntl.ioctl(device, 0x5502)


def session_tests(keyboard, press, click, eventually, check):
    require_guest()
    check(not os.path.lexists(READER) and HELPER.is_file(), "no physical reader in the test guest")
    # The guest account and the writable overlay disappear together when
    # QEMU exits. Type the randomly generated password via virtual input.
    keys = dict(zip("qwertyuiop", range(16, 26))) | dict(zip("123456789", range(2, 11)))
    password = "q7" + "".join(secrets.choice(tuple(keys)) for _ in range(11))
    subprocess.run(["/usr/local/libexec/finn-oobe-apply"], check=True, timeout=30, text=True,
                   input=f"username=finn\nfull_name=FinnOS QA\npassword={password}\n"
                         "locale=en_US.UTF-8\ntimezone=UTC\nkb_layout=us\n")
    subprocess.run(["systemctl", "daemon-reload"], check=True)
    subprocess.run(["systemctl", "restart", "finn-session", "finn-shell", "finn-wallpaper"], check=True)
    time.sleep(4)
    eventually(lambda: state() == "desktop", "disposable desktop session started", 20)
    process = ["systemctl", "show", "--property=MainPID", "--value", "finn-shell"]
    pid = subprocess.check_output(process)
    check(int(pid) > 1, "shell running as a session service")

    trackpad(check, eventually, 0x19, "Apple MTP multi-touch")
    time.sleep(.7)
    trackpad(check, eventually, 0x1c, "Apple SPI Trackpad")
    simulated = Path("/run/qa/test_touch_id.py").is_file()

    def lock():
        press(keyboard, 125, 1)  # Command-L
        click(keyboard, 38)
        press(keyboard, 125, 0)
        eventually(lambda: state() == "locked", "compositor denies desktop access when locked")
        if READER.is_symlink():
            eventually((EVENTS / "policy").is_file, "shell can verify only its own account", 8)
        time.sleep(0.8)

    def scan(number):
        click(keyboard, 15)  # Tab to Use Touch ID
        click(keyboard, 28)
        eventually((EVENTS / f"start-{number}").is_file, f"simulated scan {number} started")
        check(state() == "locked", "scan in progress leaves session locked")

    def password_fallback():
        for letter in password:
            click(keyboard, keys[letter])
        click(keyboard, 28)
        eventually(lambda: state() == "desktop", "password fallback restored the session", 10)
        check(pid == subprocess.check_output(process), "original shell process retained")

    lock()
    password_fallback()
    if not simulated:
        return
    check(not Path("/sys/module/apple_sep").exists(), "no SEP module before simulated scans")
    EVENTS.mkdir(mode=0o700)
    subprocess.run(["systemctl", "mask", "--runtime", "--now", "fprintd.service"], check=True)
    READER.symlink_to("/dev/null")
    Path("/run/finn-touch-id").mkdir(mode=0o755)
    Path("/run/finn-touch-id/attached").touch()
    with subprocess.Popen([sys.executable, __file__, "sensor"], stdout=subprocess.PIPE, text=True,
                          env={**os.environ, "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/dbus/system_bus_socket"}) as sim:
        try:
            check(sim.stdout.readline().strip() == "ready", "simulated guest reader ready")
            lock()
            scan(1)
            eventually((EVENTS / "end-1").is_file, "rejected scan released the reader", 8)
            time.sleep(0.6)
            check(state() == "locked", "rejected fingerprint leaves session locked")
            scan(2)
            eventually(lambda: state() == "desktop", "simulated match restored the session", 8)
            (EVENTS / "policy").unlink()
            lock()
            scan(3)
            click(keyboard, 45)  # An incorrect password cancels the outstanding scan.
            click(keyboard, 28)
            time.sleep(3)
            check(state() == "locked", "late match after password submission ignored")
            password_fallback()
            check(not Path("/sys/module/apple_sep").exists(), "session tests left SEP inactive")
        finally:
            sim.terminate()
            READER.unlink()


if __name__ == "__main__" and sys.argv[1:] == ["sensor"]:
    sensor()
