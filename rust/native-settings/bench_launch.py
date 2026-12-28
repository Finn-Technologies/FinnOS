#!/usr/bin/env python3
"""Compare two builds of Settings or Calculator on a private Wayland output.

Run from the source root so Qt can load the project fonts. The map time
ends when Sway announces the new window. Check the later screenshots for
content. Each launch uses a fresh process with warm caches and software
rendering. Use --calculator for two Calculator executables.
"""

import argparse
from contextlib import contextmanager
import hashlib
import io
import json
import math
import os
from pathlib import Path
import platform
import socket
import statistics
import struct
import subprocess
import tempfile
import time

from PIL import Image


@contextmanager
def running(args, env, log):
    proc = subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL,
                            stdout=log, stderr=subprocess.STDOUT)
    try:
        yield proc
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


# Subscribe before starting a client. A repeated get_tree call can easily
# cost more than the difference between two warm launches.
HEADER = struct.Struct("=6sII")
MAGIC = b"i3-ipc"


def receive(sock):
    def take(n):
        data = bytearray()
        while len(data) < n:
            chunk = sock.recv(n - len(data))
            if not chunk:
                raise RuntimeError("Private Sway connection closed")
            data.extend(chunk)
        return data

    magic, length, code = HEADER.unpack(take(HEADER.size))
    if magic != MAGIC or length > 8 * 1024 * 1024:
        raise RuntimeError("Unexpected IPC header")
    body = take(length)
    return time.perf_counter_ns(), code, json.loads(body)


def window(sock, change, pid):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        stamp, code, event = receive(sock)
        if code == 0x80000003 and event["change"] == change:
            container = event["container"]
            if container["pid"] != pid:
                raise RuntimeError("Unexpected client on the benchmark display")
            return stamp, container["id"]
    raise TimeoutError(f"No window {change} event")


def sample(pid):
    proc = Path("/proc") / str(pid)
    # The command name can contain spaces and parentheses.
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    mem = {}
    for line in (proc / "smaps_rollup").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("Rss", "Pss", "Private_Clean", "Private_Dirty"):
            mem[key] = int(value.split()[0])
    return dict(rss_kib=mem["Rss"], pss_kib=mem["Pss"],
                private_kib=mem["Private_Clean"] + mem["Private_Dirty"],
                ticks=int(fields[11]) + int(fields[12]),
                descriptors=len(list((proc / "fd").iterdir())))


def sway(env, *args):
    return json.loads(subprocess.check_output(["swaymsg", "-r", *args],
                                              env=env, timeout=10))


def nodes(node):
    yield node
    for child in node["nodes"] + node["floating_nodes"]:
        yield from nodes(child)


@contextmanager
def seat(root, log, scale):
    env = dict(os.environ, HOME=str(root), XDG_RUNTIME_DIR=str(root),
               XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"),
               XDG_DATA_HOME=str(root / "data"), XDG_STATE_HOME=str(root / "state"),
               WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="1", WLR_RENDERER="pixman",
               WLR_LIBINPUT_NO_DEVICES="1", FINN_SESSION_SOCK=str(root / "absent"),
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/absent",
               DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={root}/absent",
               QT_QPA_PLATFORM="wayland", QT_QUICK_BACKEND="software",
               QT_WAYLAND_DISABLE_WINDOWDECORATION="1", NO_AT_BRIDGE="1",
               GSETTINGS_BACKEND="memory", LANG="en_US.UTF-8", LC_ALL="en_US.UTF-8")
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "I3SOCK",
                "NOTIFY_SOCKET", "FINN_SETTINGS_PATH", "FINN_WAYLAND_SOCK", "WAYLAND_DEBUG",
                "QT_SCALE_FACTOR", "QT_SCREEN_SCALE_FACTORS", "QT_QPA_PLATFORMTHEME",
                "QT_WAYLAND_FORCE_DPI", "PULSE_SERVER"):
        env.pop(key, None)
    config = root / "sway.conf"
    config.write_text("xwayland disable\nswaybg_command -\ndefault_border none\n"
                      f"output * resolution {800*scale}x{540*scale} scale {scale}\n")
    with running(["sway", "-c", config], env, log) as server:
        for key, pattern in (("WAYLAND_DISPLAY", "wayland-*"), ("SWAYSOCK", "sway-ipc*.sock")):
            deadline = time.monotonic() + 10
            while True:
                path = next((p for p in root.glob(pattern) if p.is_socket()), None)
                if path:
                    env[key] = str(path)
                    break
                if server.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f"Private Sway did not create {key}")
                time.sleep(.02)
        outputs = sway(env, "-t", "get_outputs")
        if len(outputs) != 1 or not outputs[0]["name"].startswith("HEADLESS-"):
            raise RuntimeError("Expected a single private headless output")
        if outputs[0]["scale"] != scale:
            raise RuntimeError("Private output did not apply the requested scale")
        with socket.socket(socket.AF_UNIX) as sock:
            sock.settimeout(30)
            sock.connect(env["SWAYSOCK"])
            payload = b'["window"]'
            sock.sendall(HEADER.pack(MAGIC, len(payload), 2) + payload)
            _, code, result = receive(sock)
            if code != 2 or not result["success"]:
                raise RuntimeError("Could not subscribe to window events")
            yield env, sock, server


def cycle(opts, seat_data, client, index, log):
    env, sock, server = seat_data
    label, binary = client
    cmd = [binary] if opts.calculator else [binary, "--page=" + opts.page]
    # Include spawning the process. The event timestamp is recorded as
    # soon as the complete message arrives, before decoding its JSON.
    start = time.perf_counter_ns()
    with running(cmd, env, log) as proc:
        mapped, node = window(sock, "new", proc.pid)
        time.sleep(opts.settle)
        memory = sample(proc.pid)
        idle_start = time.monotonic()
        time.sleep(opts.idle)
        after = sample(proc.pid)
        elapsed = time.monotonic() - idle_start
        views = [v for v in nodes(sway(env, "-t", "get_tree")) if v.get("pid")]
        if len(views) != 1 or views[0]["id"] != node or views[0]["pid"] != proc.pid:
            raise RuntimeError("Expected one mapped window belonging to the launched client")
        rect = views[0]["rect"]
        if (rect["width"], rect["height"]) != (800, 540):
            raise RuntimeError(f"Unexpected window size {rect}")
        # Keep screenshots out of all timed sections.
        capture = subprocess.check_output(["grim", "-t", "png", "-"], env=env, timeout=15)
        with Image.open(io.BytesIO(capture)) as frame:
            if frame.size != (800 * opts.scale, 540 * opts.scale):
                raise RuntimeError(f"Unexpected capture size {frame.size}")
            pixels = hashlib.sha256(frame.convert("RGB").tobytes()).hexdigest()
        png = opts.output / f"{label}-{pixels}.png"
        if not png.exists():
            png.write_bytes(capture)
        if not sway(env, f"[con_id={node}] kill")[0]["success"]:
            raise RuntimeError("Could not close the test window")
        _, closed = window(sock, "close", proc.pid)
        if closed != node or proc.wait(timeout=10) != 0:
            raise RuntimeError("Client did not close normally")
    freq = os.sysconf("SC_CLK_TCK")
    ticks = memory.pop("ticks")
    return dict(client=label, pair=index, pixels=pixels, map_ms=(mapped - start) / 1e6,
                cpu_ms=1000 * ticks / freq, idle_seconds=elapsed,
                idle_cpu_ms=1000 * (after["ticks"] - ticks) / freq,
                idle_pss_change_kib=after["pss_kib"] - memory["pss_kib"],
                server_after_close=sample(server.pid), **memory)


def summary(rows, pairs):
    """Compare adjacent launches after warmup without sorting away their pairing."""
    names = ("baseline", "candidate")
    measured = [r for r in rows if r["pair"] > 0]
    expected = [(i, key) for i in range(1, pairs + 1)
                for key in (names if i % 2 else names[::-1])]
    if pairs < 2 or pairs % 2 or [(r["pair"], r["client"]) for r in measured] != expected:
        raise ValueError("Expected complete alternating pairs")
    by_client = {name: [r for r in measured if r["client"] == name] for name in names}
    images = {k: sorted({r["pixels"] for r in batch}) for k, batch in by_client.items()}
    report = dict(pairs=pairs, captures=images, metrics={})
    for key in ("map_ms", "pss_kib", "private_kib", "rss_kib", "cpu_ms", "idle_cpu_ms"):
        metric = {}
        for name, batch in by_client.items():
            series = sorted(r[key] for r in batch)
            metric[name] = dict(median=statistics.median(series),
                                p95=series[math.ceil(.95 * pairs) - 1], maximum=series[-1])
        # A difference of independent medians can have a different sign.
        delta = [b[key] - a[key] for a, b in zip(by_client["baseline"], by_client["candidate"])]
        metric["paired"] = dict(median_change=statistics.median(delta),
                                candidate_lower=sum(d < 0 for d in delta),
                                candidate_higher=sum(d > 0 for d in delta),
                                equal=delta.count(0))
        report["metrics"][key] = metric
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    target = parser.add_mutually_exclusive_group()
    target.add_argument("--page", choices=["appearance", "general", "sound"],
                        help="Settings page (defaults to appearance)")
    target.add_argument("--calculator", action="store_true",
                        help="Open Calculator in its standard mode")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--pairs", type=int, default=30)
    parser.add_argument("--warmups", type=int, default=2)
    parser.add_argument("--settle", type=float, default=1.5)
    parser.add_argument("--idle", type=float, default=1.5)
    args = parser.parse_args()
    if args.pairs < 2 or args.pairs % 2 or args.warmups < 1 or not all(
            math.isfinite(t) and t > 0 for t in (args.settle, args.idle)):
        parser.error("Use an even number of pairs, at least one warmup and positive durations")
    app = "calculator" if args.calculator else "settings"
    args.page = "standard" if args.calculator else args.page or "appearance"
    clients = [("baseline", args.baseline.resolve(strict=True)),
               ("candidate", args.candidate.resolve(strict=True))]
    # The private output contains app screenshots and local diagnostic logs.
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    meta = dict(app=app, page=args.page, scale=args.scale, pairs=args.pairs, warmups=args.warmups,
                settle=args.settle, idle=args.idle, hz=os.sysconf("SC_CLK_TCK"),
                sway=subprocess.check_output(["sway", "--version"], text=True).strip(),
                kernel=platform.release(), machine=platform.machine(),
                cpus=len(os.sched_getaffinity(0)), python=platform.python_version(),
                binaries={k: hashlib.sha256(p.read_bytes()).hexdigest() for k, p in clients})
    (args.output / "run.json").write_text(json.dumps(meta, indent=2) + "\n")
    rows = []
    with tempfile.TemporaryDirectory(prefix=app + "-") as temp, \
            (args.output / "client.log").open("wb") as log, \
            (args.output / "samples.jsonl").open("w") as stream, \
            seat(Path(temp), log, args.scale) as display:
        for i in range(1 - args.warmups, args.pairs + 1):
            for client in (clients if i % 2 else reversed(clients)):
                row = cycle(args, display, client, i, log)
                print(json.dumps(row), file=stream, flush=True)
                rows.append(row)
    report = summary(rows, args.pairs)
    for name, path in clients:
        if hashlib.sha256(path.read_bytes()).hexdigest() != meta["binaries"][name]:
            raise RuntimeError(f"{name} executable changed during the run")
        unique = report["captures"][name]
        print(f"{name} distinct captures={len(unique)}")
        if len(unique) > 1:
            print(f"Review every {name} capture before interpreting these numbers")
        for key, metric in report["metrics"].items():
            stats = metric[name]
            print(f"{name} {key} n={args.pairs} median={stats['median']:.3f}"
                  f" p95={stats['p95']:.3f} max={stats['maximum']:.3f}")
    (args.output / "summary.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
