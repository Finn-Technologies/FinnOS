"""Opt-in production shell check on an isolated X server and session bus."""
import os
import contextlib
import runpy
from pathlib import Path
import socketserver
import subprocess
import tempfile
import threading
import time
import unittest


@unittest.skipUnless(os.environ.get("FINN_TEST_COMP") and os.environ.get("FINN_TEST_BIN"),
                     "requires the Qt compositor and staged Linux clients")
class ClientTeardown(unittest.TestCase):
    def test_concurrent_resize_and_disconnect(self):
        helpers = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
        process, wait = helpers["process"], helpers["wait_until"]
        bins = Path(os.environ["FINN_TEST_BIN"]).resolve()
        comp = Path(os.environ["FINN_TEST_COMP"]).resolve()
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "wayland"
            env = dict(HOME=work, XDG_RUNTIME_DIR=work, PATH="/usr/bin:/bin", LANG="C.UTF-8",
                       FINN_DISABLE_XWAYLAND="1", QT_QPA_PLATFORM="offscreen",
                       QT_QUICK_BACKEND="software", FINN_SESSION_SOCK=work + "/session.sock")
            clients = dict(env, WAYLAND_DISPLAY=str(path), WAYLAND_DEBUG="client", SHELL="/bin/sh")
            mixed = ("files terminal monitor notes settings store calculator archive "
                     "capture viewer deepsystem calculator").split()
            with process([comp, "--socket", path], env) as server:
                wait(path.is_socket, "No private Wayland socket")
                for names in (["deepsystem"] * 12, mixed, mixed, ["settings"]):
                    with contextlib.ExitStack() as stack:
                        running = []
                        for i, name in enumerate(names):
                            trace = Path(work) / f"{i}.log"
                            log = stack.enter_context(trace.open("w"))
                            app = stack.enter_context(process([bins / f"finn-{name}"], clients,
                                                              cwd=work, stderr=log))
                            running.append((app, trace, name))

                        def committed():
                            self.assertIsNone(server.poll(), "Qt compositor exited")
                            for app, trace, name in running:
                                text = trace.read_text(errors="replace")
                                self.assertIsNone(app.poll(), f"{name}: {text[-400:]}")
                                self.assertNotIn(".error(", text[-1000:])
                                if ".attach(wl_buffer" not in text or ".commit(" not in text:
                                    return False
                            return True

                        wait(committed, "Some clients did not attach buffers")
                        # The second draw follows the initial configure and may
                        # resize while Qt is still reading the first buffer.
                        time.sleep(.8)
                        self.assertTrue(committed())


@unittest.skipUnless(os.environ.get("FINN_TEST_SHELL"), "requires a built shell and Xvfb")
class DesktopMotion(unittest.TestCase):
    def test_panels_history_and_notifications(self):
        from PIL import Image, ImageChops

        calls = []

        class Broker(socketserver.StreamRequestHandler):
            def handle(self):
                request = self.rfile.readline(4096).strip()
                if request.startswith(b"APP.LAUNCH "):
                    calls.append(request)
                    self.wfile.write(b"OK launched\n")
                else:
                    self.wfile.write(b"ERR unsupported\n")

        with tempfile.TemporaryDirectory() as work:
            path = Path(work)
            endpoint = str(path / "session.sock")
            with socketserver.ThreadingUnixStreamServer(endpoint, Broker) as broker:
                threading.Thread(target=broker.serve_forever, daemon=True).start()
                try:
                    self.exercise(path, endpoint, calls, Image, ImageChops)
                finally:
                    broker.shutdown()

    def exercise(self, path, endpoint, calls, Image, ImageChops):
        env = dict(os.environ, HOME=str(path), XDG_CONFIG_HOME=str(path / "config"),
                   XDG_RUNTIME_DIR=str(path), XDG_CACHE_HOME=str(path / "cache"),
                   FINN_SESSION_SOCK=endpoint, QT_QPA_PLATFORM="xcb", QT_QUICK_BACKEND="software")
        for key in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "FINN_DEMO_NOTIFICATIONS", "FINN_SHELL_OPEN"):
            env.pop(key, None)

        def run(*cmd):
            subprocess.run(cmd, check=True, timeout=8, env=env, stdout=subprocess.DEVNULL)

        def click(x, y):
            run("xdotool", "mousemove", str(x), str(y), "click", "1", "mousemove", "30", "30")
            time.sleep(.35)

        def frame():
            run("import", "-window", "root", str(path / "frame.png"))
            with Image.open(path / "frame.png") as image:
                return image.convert("RGB")

        with (path / "log").open("w") as log:
            shell = subprocess.Popen([env["FINN_TEST_SHELL"], "--light", "--width", "1280",
                                      "--height", "832"], env=env, stderr=log)
            try:
                run("xdotool", "search", "--sync", "--onlyvisible", "--pid", str(shell.pid))
                time.sleep(.8)
                initial = frame()
                for x in (640, 683, 785, 930, 597):
                    click(x, 795)
                    changed = ImageChops.difference(initial, frame()).crop((100, 100, 1100, 750))
                    self.assertIsNotNone(changed.getbbox(), f"Panel at {x} did not open")
                    if x != 597:
                        run("xdotool", "key", "Escape")
                        time.sleep(.25)
                click(555, 365)
                self.assertEqual(len(calls), 1)
                click(597, 795)
                click(510, 464)
                self.assertEqual(calls, [calls[0], calls[0]])
                for index in range(3):
                    run("notify-send", "-t", "8000", f"Notification {index}", "Stack test")
                time.sleep(.4)
                collapsed = frame()
                run("xdotool", "mousemove", "1100", "54")
                time.sleep(.4)
                change = ImageChops.difference(collapsed, frame()).crop((930, 140, 1240, 275))
                self.assertIsNotNone(change.getbbox(), "Notification stack did not expand")
                self.assertIsNone(shell.poll())
            finally:
                shell.terminate()
                try:
                    shell.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    shell.kill()
                    shell.wait()
        self.assertNotRegex((path / "log").read_text(), "ReferenceError|TypeError|Binding loop")


if __name__ == "__main__":
    unittest.main()
