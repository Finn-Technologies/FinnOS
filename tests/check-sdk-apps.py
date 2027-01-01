#!/usr/bin/env python3
"""Launch the staged FinnOS SDK apps on a private software Wayland seat."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import runpy
import socket
import subprocess
import tempfile
import time
import zipfile

from PIL import Image

review = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
process, wait_until, click = (review[k] for k in ("process", "wait_until", "click"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tools", type=Path, help="directory with finn-comp-rs, finn-session-rs and finn-mcp")
    parser.add_argument("image", type=Path, help="install-native DESTDIR")
    parser.add_argument("output", type=Path, help="new capture directory")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--shell", action="store_true", help="Test the live Wayland shell overlay")
    mode.add_argument("--with-shell", action="store_true", help="Keep the shell open during the app tests")
    parser.add_argument("--scale", type=int, default=1, choices=[1, 2])
    args = parser.parse_args()
    tools, image, out = (p.resolve() for p in (args.tools, args.image, args.output))
    out.mkdir(mode=0o700, parents=True)
    with tempfile.TemporaryDirectory() as d, contextlib.ExitStack() as stack:
        root = Path(d)
        path, endpoint = root / "wayland", root / "session.sock"
        marker, registry, installed = root / "login-user", root / "registry", root / "installed"
        marker.write_text(f"review\n{os.getuid()}\n")
        apps, rows = [], []
        for line in (image / "usr/share/finn/apps.registry").read_text().splitlines():
            if not line.strip() or line.startswith("#"):
                continue
            fields = list(map(str.strip, line.split("|")))
            if fields[0] == "elaris":
                continue
            exe = image / fields[3].lstrip("/")
            links = subprocess.check_output(["ldd", exe], text=True)
            if any(s in links for s in ("libgtk-", "libQt", "not found")):
                raise RuntimeError(f"Unexpected dependencies: {exe}\n{links}")
            apps.append(fields[0])
            fields[3] = str(exe)
            rows.append("|".join(fields))
        if len(apps) != 11:
            raise RuntimeError(f"Unexpected SDK app catalogue: {apps}")
        registry.write_text("\n".join(rows) + "\n")
        installed.write_text("\n".join(apps) + "\n")
        env = dict(HOME=d, XDG_RUNTIME_DIR=d, XDG_CONFIG_HOME=str(root / ".config"),
                   XDG_DATA_HOME=str(root / "data"), XDG_CACHE_HOME=str(root / "cache"),
                   WAYLAND_DISPLAY=str(path), FINN_WAYLAND_SOCK=str(path),
                   FINN_SESSION_SOCK=str(endpoint), SHELL="/bin/sh", PATH="/usr/bin:/bin",
                   LANG="C.UTF-8", FINN_REDUCED_MOTION="1")
        scale = args.scale
        server = [tools / "finn-comp-rs", "--headless", "--socket", path, "--state-dir", root,
                  "--login-marker", marker, "--width", str(1280 * scale), "--height", str(832 * scale),
                  "--scale", str(scale), "--light"]
        stack.enter_context(process(server, env))
        wait_until(lambda: review["connected"](path), "No compositor")
        stack.enter_context(process([tools / "finn-session-rs", "--socket", endpoint,
                                     "--registry", registry, "--installed", installed], env, cwd=root))
        wait_until(endpoint.is_socket, "No session broker")
        mcp = stack.enter_context(process([tools / "finn-mcp"], env, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE, text=True))
        desktop = review["Desktop"](mcp, out, scale)
        catalog = json.loads(desktop.call("list_apps")[0]["text"])
        if sorted(item["id"] for item in catalog) != sorted(apps):
            raise RuntimeError(f"MCP catalogue mismatch: {catalog}")
        if args.shell or args.with_shell:
            shell_env = dict(env, GDK_BACKEND="wayland", FINN_SHELL_STATE_DIR=d)
            # Use the image's fonts even on a host without Fixel installed.
            fonts = image / "usr/share/fonts/OTF"
            if not (fonts / "FixelDisplay-Regular.otf").is_file():
                raise RuntimeError("The staged image lacks Fixel Display Regular")
            (root / ".local/share").mkdir(parents=True, exist_ok=True)
            (root / ".local/share/fonts").symlink_to(fonts, target_is_directory=True)
            shell_env["XDG_DATA_HOME"] = str(root / ".local/share")
            family = subprocess.check_output(["fc-match", "-f", "%{family}", "Fixel Display"],
                                             env=shell_env, text=True)
            if "Fixel Display" not in family.split(","):
                raise RuntimeError(f"Shell font resolved to {family}")
            shell = stack.enter_context(process([image / "usr/local/bin/finn-shell-rs"], shell_env))
            blur = root / "blur-rects.tsv"

            def geometry():
                if shell.poll() is not None:
                    raise RuntimeError(f"Shell exited: {shell.returncode}")
                return ([list(map(int, row.split()[:5])) for row in blur.read_text().splitlines()]
                        if blur.exists() else [])

            dock = [[306, 773, 254, 44, 12], [575, 773, 130, 44, 12],
                    [720, 773, 130, 44, 12], [865, 773, 154, 44, 12]]
            wait_until(lambda: geometry() == dock, lambda: f"Unexpected dock: {geometry()}")
            desktop.expect(x=0, y=0, width=1280, height=832, focused=False)
            desktop.capture("desktop")
        if args.shell:
            for name, x, rect in [("search", 597, [490, 250, 300, 44, 22]),
                                  ("control", 785, [575, 458, 444, 300, 12]),
                                  ("home2", 640, [0, 0, 1280, 832, 0])]:
                desktop.act(click(x, 795), dict(action="pointer", x=38, y=40))
                wait_until(lambda: rect in geometry(), lambda: f"Unexpected {name}: {geometry()}")
                time.sleep(.6)
                desktop.capture(name)
                desktop.act(dict(action="key", chord="Escape"))
                wait_until(lambda: geometry() == dock, lambda: f"Did not dismiss {name}: {geometry()}")
            # Use the actual pinned tile, then edit through the overlay's mask.
            def focus(app):
                return any(w["app"] == app and w["focused"] for w in desktop.windows())

            desktop.act(click(496, 795))
            wait_until(lambda: focus("finn-notes"), lambda: f"Dock launch failed: {desktop.windows()}")
            time.sleep(.5)
            desktop.act(click(275, 273), dict(action="type", text="before"))
            desktop.act(click(597, 795))
            wait_until(lambda: focus("finn-shell") and len(geometry()) > 4, "No overlay focus")
            desktop.act(dict(action="key", chord="Escape"))
            wait_until(lambda: focus("finn-notes") and geometry() == dock, "No focus restoration")
            desktop.act(dict(action="type", text=" after"), click(1020, 186))
            # A close request on an edited note must let the user save.
            time.sleep(.4)
            if not focus("finn-notes"):
                raise RuntimeError("Closing discarded an unsaved note")
            desktop.capture("protected-note")
            note_id = next(w["id"] for w in desktop.windows() if w["app"] == "finn-notes")
            command = root / "window-cmd"
            command.write_text(f"close {note_id}\n")
            wait_until(lambda: not command.exists(), "Shell close was not consumed")
            time.sleep(.2)
            if not focus("finn-notes"):
                raise RuntimeError("Shell close discarded an unsaved note")
            desktop.act(dict(action="key", chord="Ctrl+s"))
            wait_until(lambda: any(p.is_file() and p.read_text() == "before after"
                                   for p in (root / "data/finn/notes").glob("*")), "Incorrect saved text")
            desktop.act(dict(action="key", chord="Alt+F4"))
            wait_until(lambda: len(desktop.windows()) == 1, "Saved note failed to close")
            desktop.act(click(597, 795))
            wait_until(lambda: focus("finn-shell") and len(geometry()) > 4, "No Search focus")
            desktop.act(dict(action="type", text="files"), dict(action="key", chord="Enter"))
            wait_until(lambda: focus("finn-files") and geometry() == dock, "Search launch failed")
            desktop.act(click(597, 795))
            wait_until(lambda: focus("finn-shell") and len(geometry()) > 4, "No Search history")
            time.sleep(.5)
            desktop.capture("history")
            desktop.act(click(513, 464))
            wait_until(lambda: focus("finn-files") and geometry() == dock, "Recent launch failed")
            desktop.act(click(640, 795))
            wait_until(lambda: focus("finn-shell") and [0, 0, 1280, 832, 0] in geometry(), "No launcher focus")
            # In the filtered list, Calculator and Terminal are adjacent.
            desktop.act(dict(action="type", text="al"), dict(action="key", chord="Right"))
            time.sleep(.3)
            desktop.act(dict(action="pointer", x=244, y=232), dict(action="key", chord="Enter"))
            wait_until(lambda: focus("finn-terminal") and geometry() == dock, "Wrong filtered tile")
            print("Passed: live shell, click-through, focus restoration and unsaved note protection")
            return
        archive = root / "example.zip"
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr("note.txt", "Example")
        picture = root / "example.png"
        Image.new("RGB", (160, 90), "#1576ff").save(picture)
        arguments = {"archive": archive, "viewer": picture, "files": root}
        launched = ["finn-shell"] if args.with_shell else []
        for app in apps:
            if app in arguments:
                # MCP accepts an ID only. Send document paths through the broker.
                with socket.socket(socket.AF_UNIX) as conn:
                    conn.settimeout(10)
                    conn.connect(str(endpoint))
                    conn.sendall(f"APP.LAUNCH {app}\t{arguments[app]}\n".encode())
                    if conn.makefile("rb").readline(4096) != b"OK launched\n":
                        raise RuntimeError(f"Launch rejected: {app}")
            elif desktop.call("launch_app", id=app)[0]["text"] != "Launch accepted":
                raise RuntimeError(f"MCP launch rejected: {app}")
            launched.append("finn-" + app)

            def mapped():
                windows = desktop.windows()
                return (sorted(w["app"] for w in windows) == sorted(launched)
                        and any(w["app"] == launched[-1] and w["focused"] for w in windows))

            wait_until(mapped, lambda: f"Missing or unfocused {app}: {desktop.windows()}")
            time.sleep(.5)
            desktop.capture(app)
            if app == "files":
                desktop.act(click(640, 226), dict(action="type", text="examples"),
                            dict(action="key", chord="Enter"))
                wait_until((root / "examples").is_dir, "New folder failed")
            elif app == "notes":
                desktop.act(dict(action="type", text="FinnOS review"), dict(action="key", chord="Ctrl+a"),
                            dict(action="key", chord="Ctrl+c"), dict(action="key", chord="End"))
                time.sleep(.2)
                desktop.act(dict(action="key", chord="Enter"), dict(action="key", chord="Ctrl+v"))
                time.sleep(.5)
                desktop.act(dict(action="key", chord="Ctrl+s"))
                wait_until(lambda: any(p.is_file() and p.read_text() == "FinnOS review\nFinnOS review"
                                       for p in (root / "data/finn/notes").glob("*")), "Save failed")
            elif app == "archive":
                desktop.act(click(962, 226))
                extracted = root / "example/note.txt"
                wait_until(lambda: extracted.is_file() and extracted.read_text() == "Example",
                           "Extract failed")
            elif app == "terminal":
                desktop.act(dict(action="type", text="touch sdk-terminal-test"),
                            dict(action="key", chord="Enter"))
                wait_until((root / "sdk-terminal-test").is_file, "PTY input failed")
            elif app == "viewer":
                with Image.open(out / "viewer.jpg") as shot:
                    red, green, blue = shot.convert("RGB").getpixel((640, 420))
                    if not (red < 45 and green < 150 and blue > 225):
                        raise RuntimeError("The test image was not presented")
            elif app == "capture":
                desktop.act(dict(action="key", chord="Enter"))
                wait_until(lambda: any((root / "Pictures/Screenshots").glob("*.png")), "Capture failed")
            print("Passed:", app, flush=True)
        wait_until(mapped, "A previously opened SDK app disappeared")
        key = lambda chord: desktop.act(dict(action="key", chord=chord))
        key("Alt+Tab")
        wait_until(lambda: not mapped(), "Window cycling did not move focus")
        key("Alt+Shift+Tab")
        wait_until(mapped, "Reverse window cycling did not restore focus")
        key("Ctrl+Alt+Right")
        wait_until(lambda: not any(w["focused"] for w in desktop.windows()), "Workspace not empty")
        key("Ctrl+Alt+Left")
        wait_until(mapped, "Workspace did not restore focus")
        lock, unlock = root / "session-lock", root / "unlock"
        lock.touch()
        wait_until(lambda: not lock.exists(), "Lock marker was not consumed")
        for operation in (desktop.windows, desktop.screenshot):
            try:
                operation()
            except RuntimeError as err:
                if "unlock" not in str(err).lower():
                    raise
            else:
                raise RuntimeError("Desktop access remained available while locked")
        unlock.touch()
        wait_until(lambda: not unlock.exists(), "Unlock marker was not consumed")
        wait_until(mapped, "Unlock lost the active window")
        if args.with_shell:
            if any("\tfinn-shell\t" in row for row in (root / "windows.tsv").read_text().splitlines()):
                raise RuntimeError("The overlay appeared in the app switcher")
            desktop.act(click(640, 795))
            wait_until(lambda: [0, 0, 1280, 832, 0] in geometry(), "Launcher failed over apps")
            time.sleep(.6)
            desktop.capture("launcher-over-apps")
            desktop.act(dict(action="key", chord="Escape"))
            wait_until(mapped, "Launcher failed to return focus to the last app")
        (out / "windows.json").write_text(json.dumps(desktop.windows(), indent=2))


if __name__ == "__main__":
    main()
