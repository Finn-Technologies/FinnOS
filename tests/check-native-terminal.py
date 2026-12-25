#!/usr/bin/env python3
"""Smoke-test GTK Wayland seat binding and real shell keyboard input via finn-comp-rs and MCP."""
import argparse
import contextlib
import os
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

harness = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
process = harness["process"]
wait_until = harness["wait_until"]
connected = harness["connected"]
Desktop = harness["Desktop"]
click = harness["click"]

SENTINEL_NAME = "sentinel.txt"
SENTINEL_VALUE = "finn-seat-ok"
TRACE_PATTERNS = (
    ("wl_data_device_manager bind", re.compile(r'wl_registry#\d+\.bind\(\d+, "wl_data_device_manager",')),
    ("wl_seat bind", re.compile(r'wl_registry#\d+\.bind\(\d+, "wl_seat",')),
    ("wl_data_device creation", re.compile(r"wl_data_device_manager#\d+\.get_data_device\(")),
    ("wl_keyboard bind", re.compile(r"wl_seat#\d+\.get_keyboard\(")),
    ("wl_keyboard keymap", re.compile(r"wl_keyboard#\d+\.keymap\(")),
)
FORBIDDEN_PATTERNS = ("Gdk-CRITICAL", "Gtk-CRITICAL", "gdk_seat_get_keyboard")


def verify_trace(trace):
    for marker in FORBIDDEN_PATTERNS:
        if marker in trace:
            raise RuntimeError(f"Unexpected GTK diagnostic '{marker}' in client trace\n{trace}")
    missing = [label for label, pat in TRACE_PATTERNS if not pat.search(trace)]
    if missing:
        raise RuntimeError(f"Missing Wayland seat trace entries: {', '.join(missing)}\n{trace}")


def smoke(bin_dir, root, test_bin, vte_lib_dir, settle, layout):
    os.chmod(root, 0o700)
    marker = root / "login-user"
    marker.write_text(f"review\n{os.getuid()}\n")
    path = root / "wayland"
    sentinel = root / SENTINEL_NAME
    env = dict(
        os.environ,
        HOME=str(root),
        XDG_RUNTIME_DIR=str(root),
        WAYLAND_DISPLAY=str(path),
        FINN_WAYLAND_SOCK=str(path),
    )
    client_env = dict(
        env,
        GDK_BACKEND="wayland",
        G_DEBUG="fatal-criticals",
        WAYLAND_DEBUG="client",
        FINN_TERMINAL_SENTINEL=str(sentinel),
    )
    if vte_lib_dir is not None:
        prior = client_env.get("LD_LIBRARY_PATH", "")
        client_env["LD_LIBRARY_PATH"] = f"{vte_lib_dir}:{prior}" if prior else str(vte_lib_dir)

    server_cmd = [
        bin_dir / "finn-comp-rs",
        "--headless",
        "--layout", layout,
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
    client_cmd = (
        [test_bin, "--ignored", "--exact", "terminal::launch_shell"]
        if test_bin is not None
        else [bin_dir / "finn-desktop-rs", "terminal"]
    )
    comp_log = root / "compositor.log"
    client_out = root / "client.out"
    client_err = root / "client.err"

    def diag():
        parts = []
        for label, log in (("client.err", client_err), ("client.out", client_out), ("compositor.log", comp_log)):
            if log.exists():
                body = log.read_text(errors="replace").strip()
                if body:
                    parts.append(f"--- {label} ---\n{body}")
        return "\n".join(parts)

    with contextlib.ExitStack() as stack:
        comp_fh = stack.enter_context(comp_log.open("w"))
        stack.enter_context(process(server_cmd, env, stdout=comp_fh, stderr=subprocess.STDOUT))
        wait_until(lambda: connected(path), "No compositor listener")
        mcp = stack.enter_context(
            process([bin_dir / "finn-mcp"], env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        )
        desktop = Desktop(mcp, root, 1)
        if test_bin is not None:
            # Exercise ownership across two independent event loops and a change of focus.
            trace = root / "calculator.log"
            log = stack.enter_context(trace.open("w"))
            calc = stack.enter_context(process([bin_dir / "finn-calculator-native"],
                                               dict(env, WAYLAND_DEBUG="client"), stderr=log))
            desktop.expect(title="Calculator", focused=True)
            time.sleep(max(0.8, settle))
            desktop.act(dict(action="type", text="2+3*4"), dict(action="key", chord="Enter"),
                        dict(action="key", chord="Ctrl+C"))
            wait_until(lambda: ".set_selection(" in trace.read_text(errors="replace"),
                       "Calculator did not offer the result")
            client_env["FINN_TERMINAL_EXPECT_COPY"] = "14"
        out_fh = stack.enter_context(client_out.open("w"))
        err_fh = stack.enter_context(client_err.open("w"))
        client = stack.enter_context(
            process(client_cmd, client_env, cwd=root, stdout=out_fh, stderr=err_fh)
        )

        def mapped():
            if client.poll() is not None:
                raise RuntimeError(f"Terminal client exited early with {client.returncode}\n{diag()}")
            wins = desktop.windows()
            return any(w["title"] == "Terminal" and w["focused"] for w in wins)

        try:
            wait_until(mapped, "Terminal window did not map and gain focus")
        except RuntimeError as exc:
            raise RuntimeError(f"{exc}\n{diag()}") from None
        time.sleep(max(0.8, settle))
        if client.poll() is not None:
            raise RuntimeError(f"Terminal client exited before input with {client.returncode}\n{diag()}")

        win = next(w for w in desktop.windows() if w["focused"])
        cx = win["x"] + win["width"] // 2
        cy = win["y"] + (win["height"] * 2) // 3
        desktop.act(
            click(cx, cy),
            dict(action="wait", ms=200),
            dict(action="type", text=f"printf {SENTINEL_VALUE} > {SENTINEL_NAME}"),
            dict(action="key", chord="Enter"),
        )

        def sentinel_ready():
            if client.poll() is not None and test_bin is None:
                raise RuntimeError(f"Terminal client exited after input with {client.returncode}\n{diag()}")
            return sentinel.is_file() and sentinel.read_text(errors="replace").strip() == SENTINEL_VALUE

        try:
            wait_until(sentinel_ready, "Typed shell sentinel did not arrive")
        except RuntimeError as exc:
            raise RuntimeError(f"{exc}\n{diag()}") from None

        if test_bin is not None:
            rc = client.wait(timeout=15)
            if rc != 0:
                raise RuntimeError(f"terminal::launch_shell exited with {rc}\n{diag()}")
        else:
            if client.poll() is not None:
                raise RuntimeError(f"Terminal client exited unexpectedly with {client.returncode}\n{diag()}")
            client.terminate()
            client.wait(timeout=10)

        if test_bin is not None:
            desktop.expect(title="Calculator", focused=True)
            calc.terminate()
            calc.wait(timeout=10)
        wait_until(lambda: not desktop.windows(), "Client surface leaked after close")
        err_fh.flush()
        verify_trace(client_err.read_text(errors="replace"))
    print(f"Verified GTK Wayland seat, {layout} keyboard keymap, and real shell input sentinel")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin_dir", type=Path, help="directory containing finn-comp-rs, finn-mcp, and finn-desktop-rs")
    parser.add_argument("--test-bin", type=Path, default=None, help="optional finn-desktop-rs test binary to run terminal::launch_shell")
    parser.add_argument("--vte-lib-dir", type=Path, default=None, help="optional directory containing libvte-2.91.so.0")
    parser.add_argument("--layout", default="us")
    parser.add_argument("--settle", type=int, choices=range(0, 31), default=0,
                        help="minimum seconds before typing on slow emulators")
    args = parser.parse_args()
    if not os.getuid():
        parser.error("Use an unprivileged Linux review account")
    with tempfile.TemporaryDirectory() as runtime:
        smoke(
            args.bin_dir.resolve(),
            Path(runtime),
            args.test_bin.resolve() if args.test_bin else None,
            args.vte_lib_dir.resolve() if args.vte_lib_dir else None,
            args.settle,
            args.layout,
        )
