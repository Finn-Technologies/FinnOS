#!/usr/bin/env python3
"""Measure time to observed map and sample Linux resources across window cycles."""
import argparse
import contextlib
import os
from pathlib import Path
import runpy
import statistics
import subprocess
import tempfile
import time

harness = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
process = harness["process"]
wait_until = harness["wait_until"]
click = harness["click"]


def usage(pid):
    path = Path(f"/proc/{pid}")
    stat = (path / "stat").read_text().rsplit(")", 1)[1].split()
    rss = int((path / "status").read_text().split("VmRSS:")[1].split()[0])
    descriptors = len(list((path / "fd").iterdir()))
    cpu = (int(stat[11]) + int(stat[12])) / os.sysconf("SC_CLK_TCK")
    return dict(rss_kib=rss, descriptors=descriptors, cpu_seconds=cpu)


def benchmark(binaries, root, cycles):
    marker = root / "login-user"
    marker.write_text(f"review\n{os.getuid()}\n")
    path = root / "wayland"
    env = dict(os.environ, HOME=str(root), XDG_RUNTIME_DIR=str(root),
               WAYLAND_DISPLAY=str(path), FINN_WAYLAND_SOCK=str(path))
    compositor = [binaries / "finn-comp-rs", "--headless", "--socket", path,
                  "--state-dir", root, "--login-marker", marker,
                  "--width", "1280", "--height", "832", "--light"]
    with contextlib.ExitStack() as stack:
        server = stack.enter_context(process(compositor, env))
        wait_until(lambda: harness["connected"](path), "No compositor listener")
        mcp = stack.enter_context(process([binaries / "finn-mcp"], env, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE, text=True))
        desk = harness["Desktop"](mcp, root, 1)
        base = desk.capture("base")
        samples = []
        for n in range(cycles + 1):
            start = time.monotonic()
            with process([binaries / "finn-settings-native"], env) as client:
                desk.expect(x=240, y=166, width=800, height=500, focused=True)
                samples.append((time.monotonic() - start) * 1000)
                wid = desk.windows()[0]["id"]
                time.sleep(0.65)
                desk.act(click(960, 186))
                desk.expect(maximized=True, width=1280, height=832)
                time.sleep(0.65)
                desk.act(click(1200, 20))
                desk.expect(maximized=False, width=800, height=500)
                time.sleep(0.65)
                desk.act(click(990, 186))
                desk.expect(minimized=True)
                desk.act(dict(action="focus", id=wid))
                desk.expect(minimized=False, focused=True)
                time.sleep(0.65)
                if n == 0:
                    print("Before idle", usage(server.pid), usage(client.pid), flush=True)
                    time.sleep(20)
                    print("After idle", usage(server.pid), usage(client.pid), flush=True)
                sample = n % 5 == 0 or n == cycles
                if sample:
                    desk.capture("active")
                desk.act(click(1020, 186))
                if client.wait(timeout=15):
                    raise RuntimeError("Client failed to close normally")
                wait_until(lambda: not desk.windows(), "Stale window")
                if sample:
                    if desk.capture("rest") != base:
                        raise RuntimeError("Unexpected pixels after close")
                    print("Cycle", n, "server", server.pid, usage(server.pid), flush=True)
        measured = samples[1:]
        print("Observed map via MCP in ms, excluding warm-up",
              dict(median=statistics.median(measured), maximum=max(measured), cycles=cycles))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin_dir", type=Path)
    parser.add_argument("--cycles", type=int, default=30)
    args = parser.parse_args()
    if not os.getuid() or args.cycles < 1:
        parser.error("Use a non-root Linux account and a positive cycle count")
    with tempfile.TemporaryDirectory() as runtime:
        benchmark(args.bin_dir.resolve(), Path(runtime), args.cycles)
