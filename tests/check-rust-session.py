"""Run on a disposable X display. Always use a new session bus."""
import contextlib
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time


@contextlib.contextmanager
def running(*args):
    child = subprocess.Popen(args)
    try:
        yield child
    finally:
        child.terminate()
        try:
            child.wait(timeout=4)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def wait(check):
    end = time.monotonic() + 6
    while time.monotonic() < end:
        if check():
            return
        time.sleep(.05)
    raise AssertionError(f"timeout: {check}")


def check(bins, root):
    from PIL import Image, ImageChops

    def frame():
        subprocess.run(["import", "-window", "root", root / "screen.png"], check=True, timeout=5)
        with Image.open(root / "screen.png") as im:
            return im.convert("RGB").crop((900, 0, 1280, 200))

    def notify(*args):
        return subprocess.check_output(["notify-send", "-p", "-t", "0", *args],
                                       text=True, timeout=5).strip()

    service = bins / "finn-notifications-rs"
    snapshot = root / "finn/notifications.tsv"
    endpoint = root / "finn/session.sock"
    registry = Path(__file__).resolve().parents[1] / "assets/apps.registry"
    with running(bins / "finn-session-rs", "--registry", registry, "--installed", root / "installed"):
        wait(endpoint.is_socket)
        assert endpoint.stat().st_mode & 0o777 == 0o600
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(3)
            client.connect(str(endpoint))
            client.sendall(b"APP.LIST\n")
            assert client.recv(256).startswith(b"OK count=")
        print("Private broker catalogue passed", flush=True)
        with running(service), running(bins / "finn-shell-rs", "desktop") as shell:
            wait(snapshot.exists)
            assert snapshot.stat().st_mode & 0o777 == 0o600
            time.sleep(2)
            assert shell.poll() is None
            before = frame()
            first = notify("-a", "../bad", "Build\tcomplete", "One\nline")
            assert snapshot.read_text() == f"{first}\t\tBuild complete\tOne line\tnow\n"
            assert subprocess.run([service], timeout=4).returncode != 0
            assert notify("-r", first, "Finished", "Saved") == first
            assert snapshot.read_text().count("\n") == 1
            wait(lambda: ImageChops.difference(before, frame()).getbbox())
            print("Visible Rust shell toast and replacement passed", flush=True)
            subprocess.run(["gdbus", "call", "--session", "-d", "org.freedesktop.Notifications",
                            "-o", "/org/freedesktop/Notifications", "-m",
                            "org.freedesktop.Notifications.CloseNotification", first], check=True)
            assert not snapshot.read_bytes()
            wait(lambda: not ImageChops.difference(before, frame()).getbbox())
            subprocess.run(["notify-send", "-t", "400", "Temporary"], check=True)
            assert "Temporary" in snapshot.read_text()
            wait(lambda: not snapshot.read_bytes())
            notify("Shutdown")
        assert not snapshot.read_bytes()
    assert not endpoint.exists()
    print("Close, expiry and shutdown cleanup passed")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        with tempfile.TemporaryDirectory() as work:
            env = dict(os.environ, XDG_RUNTIME_DIR=work, HOME=work, GDK_BACKEND="x11",
                       XDG_CONFIG_HOME=work + "/config", XDG_CACHE_HOME=work + "/cache")
            for key in ("FINN_SESSION_SOCK", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
                env.pop(key, None)
            subprocess.run(["dbus-run-session", "--", sys.executable, __file__,
                            sys.argv[1], work], env=env, check=True, timeout=40)
    else:
        check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
