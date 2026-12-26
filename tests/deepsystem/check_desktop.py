"""Run with the private, unprivileged FinnOS Rust compositor and an actual client."""
import argparse
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

spec = importlib.util.spec_from_file_location("native", Path(__file__).parents[1] / "check-native-wayland.py")
native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native)


def review(args, root):
    root = Path(root)
    marker = root / "login-user"
    marker.write_text(f"review\n{os.getuid()}\n")
    sock = root / "wayland"
    env = dict(os.environ, HOME=str(root), XDG_CONFIG_HOME=str(root / ".config"),
               XDG_RUNTIME_DIR=str(root), WAYLAND_DISPLAY=str(sock), FINN_WAYLAND_SOCK=str(sock))
    args.output.mkdir(parents=True, exist_ok=True)
    with contextlib.ExitStack() as stack:
        stack.enter_context(native.process([
            args.bin / "finn-comp-rs", "--headless", "--socket", sock, "--state-dir", root,
            "--login-marker", marker, "--width", "1280", "--height", "832", "--light"], env))
        native.wait_until(lambda: native.connected(sock), "Compositor missing")
        mcp = stack.enter_context(native.process([args.bin / "finn-mcp"], env,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))
        desk = native.Desktop(mcp, args.output, 1)

        def events(**kw):
            result = desk.rpc("tools/call", name="desktop_events", arguments=kw)
            assert result.get("isError") is not True, result
            data = result["structuredContent"]
            assert data == json.loads(result["content"][0]["text"])
            assert all(p["type"] == "text" for p in result["content"])
            return data

        before = events()
        assert before["events"][0]["state"]["windows"] == []
        start = time.monotonic()
        idle = events(since=before["cursor"], timeoutMs=100)
        assert time.monotonic() - start >= .09
        assert idle["events"] == [] and idle["timedOut"] and idle["cursor"] == before["cursor"]
        # Drive the same reserved desktop intents a session receives. The
        # registry contains only test-owned programs in this private session.
        broker = root / "session.sock"
        registry = root / "apps.registry"
        installed = root / "installed"
        ids = ["files", "terminal", "settings", "notes", "calculator"]
        launcher = root / "open-app"
        launcher.write_text('#!/bin/sh\nprintf %s "$1" > "$HOME/launched"\n')
        launcher.chmod(0o700)
        registry.write_text("".join(f"{i} | {i.title()} | {i}.svg | {launcher} {i} | Test app\n"
                                    for i in ids) +
                            f"deepsystem | DeepSystem | deepsystem.svg | {args.app.resolve()} | Assistant\n")
        installed.write_text("\n".join(ids + ["deepsystem"]) + "\n")
        env.update(FINN_SESSION_SOCK=str(broker), FINN_REGISTRY=str(registry), FINN_INSTALLED=str(installed))
        stack.enter_context(native.process([args.bin / "finn-session-rs"], env))
        native.wait_until(lambda: broker.exists(), "Session unavailable")
        time.sleep(.2)
        if args.shell:
            # Exercise the dock via its real Search control. The desktop
            # beneath the gap must get the click, not the transparent client.
            shell_env = dict(env, GDK_BACKEND="wayland", NO_AT_BRIDGE="1",
                             GDK_SCALE="1", GDK_DPI_SCALE="1")
            with native.process([args.shell, "desktop"], shell_env):
                desk.expect(width=1280, height=832)
                time.sleep(.8)
                desk.act(native.click(575, 790))
                time.sleep(.55)
                desk.capture("search-button")
                desk.act(dict(action="type", text="deep"))
                time.sleep(.45)
                desk.capture("search-match")
                desk.act(dict(action="key", chord="Enter"))
                native.wait_until(lambda: any(w["app"] == "finn-deepsystem" and w["focused"]
                                              for w in desk.windows()), "Rust Search did not launch DeepSystem")
                time.sleep(.55)
                desk.capture("from-search")
                assistant = next(w for w in desk.windows() if w["app"] == "finn-deepsystem")
                cx, y = assistant["x"] + assistant["width"] // 2, assistant["y"]
                desk.act(native.click(cx, y + 51))
                time.sleep(.25)
                assert any(w["app"] == "finn-shell-rs" and w["focused"] for w in desk.windows())
                desk.act(dict(action="key", chord="Ctrl+Shift+Space"))
                time.sleep(.25)
                targets = [w for w in desk.windows() if w["app"] == "finn-deepsystem"]
                assert len(targets) == 1 and targets[0]["id"] == assistant["id"] and targets[0]["focused"], targets
                desk.act(dict(action="key", chord="Escape"))
                desk.expect(width=1280, height=832)
            native.wait_until(lambda: not desk.windows(), "Desktop did not close")
            idle = events(since=idle["cursor"], timeoutMs=1500)
        start = time.monotonic()
        desk.act(dict(action="key", chord="Ctrl+Shift+Space"))
        opened = events(since=idle["cursor"], timeoutMs=5000)
        assert opened["events"][0]["kind"] == "opened", opened
        print("Window launch and event delivery in ms", round((time.monotonic()-start)*1000))
        w = opened["events"][0]["window"]
        assert w["app"] == "finn-deepsystem", w
        assert desk.rpc("tools/call", name="desktop_events",
                        arguments={"since": idle["cursor"]})["isError"]
        time.sleep(.4)
        first = desk.capture("assistant")
        assert (w["width"], w["height"]) == (388, 287), w
        desk.act(native.click(w["x"]+66, w["y"]+22))
        desk.expect(height=384)
        time.sleep(.2)
        desk.capture("tools")
        desk.act(dict(action="key", chord="Escape"))
        desk.expect(height=287)
        time.sleep(.2)
        desk.act(native.click(w["x"]+326, w["y"]+80))
        desk.expect(height=236)
        time.sleep(.2)
        desk.act(dict(action="key", chord="Escape"))
        desk.expect(height=287)
        time.sleep(.2)
        desk.act(dict(action="key", chord="Ctrl+D"))
        desk.expect(height=374)
        time.sleep(.2)
        desk.act(dict(action="key", chord="Escape"))
        desk.expect(height=287)
        time.sleep(.2)
        desk.act(dict(action="type", text="A short message"))
        time.sleep(.2)
        assert desk.windows()[0]["height"] == 287
        desk.act(dict(action="type", text=" with enough additional words to wrap the prompt."))
        desk.expect(height=331)
        desk.act(dict(action="key", chord="Ctrl+A"), dict(action="key", chord="Backspace"))
        desk.expect(height=287)
        desk.act(dict(action="type", text="24*7"))
        desk.expect(height=287)
        time.sleep(.2)
        desk.capture("input")
        desk.act(dict(action="key", chord="Enter"))
        desk.expect(height=460)
        time.sleep(.4)
        assert first != desk.capture("arithmetic")
        desk.act(dict(action="type", text="15% of 240"), dict(action="key", chord="Enter"))
        time.sleep(.5)
        desk.expect(height=460)
        desk.capture("conversation")
        desk.act(dict(action="key", chord="Ctrl+Alt+Space"))
        desk.expect(height=374)
        assert [v["id"] for v in desk.windows()] == [w["id"]]
        desk.act(dict(action="key", chord="Escape"))
        desk.expect(height=460)
        setting = root / ".config/finn/settings"
        setting.parent.mkdir(parents=True, exist_ok=True)
        setting.write_text("dark=1\nreduced_motion=1\n")
        time.sleep(1.3)
        dark_chat = desk.capture("dark")
        setting.write_text("dark=0\nreduced_motion=1\n")
        time.sleep(1.3)
        assert desk.capture("light-again") != dark_chat
        assert [v["id"] for v in desk.windows()] == [w["id"]]
        setting.write_text("dark=1\nreduced_motion=1\n")
        time.sleep(1.3)
        expanded = events(since=opened["cursor"], timeoutMs=2000)
        w = desk.windows()[0]
        desk.act(native.click(w["x"]+w["width"]-80, w["y"]+20))
        updated = events(since=expanded["cursor"], timeoutMs=2000)
        assert any(e.get("window", {}).get("maximized") for e in updated["events"]), updated
        desk.expect(width=1280, height=832, maximized=True)
        time.sleep(.4)  # Wait for the resized client hit targets to be painted.
        desk.capture("maximized")
        desk.act(dict(action="key", chord="Ctrl+F"), dict(action="type", text="168"))
        time.sleep(.25)
        desk.capture("filtered")
        desk.act(native.click(75, 141))
        time.sleep(.25)
        desk.capture("jump")
        desk.act(native.click(225, 43))
        time.sleep(.25)
        desk.capture("hidden")
        desk.act(native.click(1200, 20))
        desk.expect(width=388, height=460, maximized=False)
        time.sleep(.35)
        assert [v["id"] for v in desk.windows()] == [w["id"]]
        desk.capture("restored")
        restored = desk.windows()[0]
        desk.act(native.click(restored["x"] + restored["width"] - 50, restored["y"] + 20))
        desk.expect(minimized=True, focused=False)
        desk.act(dict(action="key", chord="Ctrl+Shift+Space"))
        desk.expect(minimized=False, focused=True)
        assert [v["id"] for v in desk.windows()] == [w["id"]]
        time.sleep(.35)
        desk.act(dict(action="key", chord="Ctrl+E"))
        desk.expect(width=1280, height=832, maximized=True)
        time.sleep(.25)
        desk.act(native.click(1260, 20))
        closed = events(since=updated["cursor"], timeoutMs=2000)
        assert {"kind": "closed", "id": w["id"]} in closed["events"], closed
        desk.act(dict(action="key", chord="Ctrl+Alt+Space"))
        desk.expect(height=374)
        time.sleep(.25)
        desk.capture("voice-setup")
        desk.act(dict(action="key", chord="Escape"))
        desk.expect(height=287)
        time.sleep(.25)
        desk.capture("dark-search")
        w = desk.windows()[0]
        desk.act(native.click(w["x"] + 128, w["y"] + 122))
        native.wait_until(lambda: (root / "launched").is_file(), "No session launch")
        assert (root / "launched").read_text() == "terminal"
        desk.act(dict(action="key", chord="Escape"))
        native.wait_until(lambda: not desk.windows(), "Search did not dismiss")
        closed = events(since=closed["cursor"], timeoutMs=2000)
        # No microphone, weights or network. Exercise the real child process pipes,
        # WAV encoding, review UI, dictionary and explicit Insert action.
        for filename, code in {
            "pw-record": """import sys, time
assert "--rate=16000" in sys.argv and "--channels=1" in sys.argv
for _ in range(500):
    sys.stdout.buffer.write(bytes([0, 40, 0, 216])*400)
    sys.stdout.buffer.flush()
    time.sleep(.05)
""",
            "whisper-cli": """import sys
audio = sys.stdin.buffer.read()
assert audio.startswith(b'RIFF') and audio[8:12] == b'WAVE'
assert int.from_bytes(audio[24:28], 'little') == 16000
assert int.from_bytes(audio[40:44], 'little') == len(audio)-44 >= 6400
print("Welcome to Finn OS.")
""",
        }.items():
            exe = root / filename
            exe.write_text("#!/usr/bin/python3\n" + code)
            exe.chmod(0o700)
        voice = root / ".config/FinnOS/DeepSystem.conf"
        voice.parent.mkdir(exist_ok=True)
        voice.write_text(f"[General]\nspeechModel={root}/whisper-cli\nvocabulary=finn os=FinnOS\n")
        env["PATH"] = str(root)
        with native.process([args.app, "--dictate"], env, stdout=subprocess.PIPE, text=True) as child:
            started = events(since=closed["cursor"], timeoutMs=3000)
            voice_window = started["events"][0]["window"]
            x = voice_window["x"] + voice_window["width"] - 31
            y = voice_window["y"] + 32
            time.sleep(.75)
            desk.act(native.click(x, y))
            time.sleep(.65)
            desk.capture("voice-review")
            assert child.poll() is None
            desk.act(native.click(x, y))
            assert child.wait(timeout=4) == 0
            assert child.stdout.read() == "Welcome to FinnOS."
            closed = events(since=started["cursor"], timeoutMs=2000)
            assert closed["events"][0]["kind"] == "closed"
        with native.process([args.app, "--voice"], env, stdout=subprocess.PIPE, text=True) as child:
            opened = events(since=closed["cursor"], timeoutMs=3000)
            assert opened["events"][0]["kind"] == "opened"
            time.sleep(.7)
            desk.capture("voice-prompt")
            desk.act(dict(action="key", chord="Ctrl+D"))
            time.sleep(.6)
            desk.expect(height=287)
            desk.capture("voice-draft")
            desk.act(dict(action="key", chord="Escape"))
            assert child.wait(timeout=4) == 0 and child.stdout.read() == ""
            closed = events(since=opened["cursor"], timeoutMs=2000)
            assert closed["events"][0]["kind"] == "closed"
        marker.unlink()
        rejected = desk.rpc("tools/call", name="desktop_actions", arguments={"steps": [
            dict(action="key", chord="Ctrl+Alt+Space")
        ]})
        assert rejected["isError"]
        denied = desk.rpc("tools/call", name="desktop_events", arguments={"since": closed["cursor"]})
        assert denied["isError"] and "structuredContent" not in denied


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--shell", type=Path, help="Also test the Rust desktop Search button")
    parser.add_argument("bin", type=Path)
    parser.add_argument("app", type=Path)
    parser.add_argument("output", type=Path)
    if os.getuid() == 0:
        parser.error("Use an unprivileged account")
    with tempfile.TemporaryDirectory() as tmp:
        review(parser.parse_args(), tmp)
