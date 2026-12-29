#!/usr/bin/env python3
"""Check a saved bench_launch.py run without starting a compositor or either app."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import re

from PIL import Image

from bench_launch import summary


CLIENTS = ("baseline", "candidate")
PAGES = {"calculator": ("standard",), "settings": ("appearance", "general", "sound")}


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def digest(value):
    return isinstance(value, str) and re.fullmatch("[a-f0-9]{64}", value) is not None


def number(value):
    return type(value) in (int, float) and math.isfinite(value)


def memory(reading, where):
    for name in ("rss_kib", "pss_kib", "private_kib", "descriptors"):
        require(type(reading[name]) is int and reading[name] >= 0, f"{where} {name}")
    require(reading["rss_kib"] >= reading["pss_kib"] >= reading["private_kib"],
            f"{where} inconsistent memory")


def verify(folder, binaries=None):
    meta = json.loads((folder / "run.json").read_text())
    require(meta["page"] in PAGES.get(meta["app"], ()), "Unexpected app or page")
    require((folder / "client.log").is_file(), "Missing client log")
    for name in ("sway", "kernel", "machine", "python"):
        require(isinstance(meta[name], str) and meta[name].strip(), f"Invalid {name}")
    for name in ("pairs", "warmups", "scale", "hz", "cpus"):
        require(type(meta[name]) is int and meta[name] >= 1, f"Invalid {name}")
    for name in ("settle", "idle"):
        require(number(meta[name]) and meta[name] > 0, f"Invalid {name}")
    scale = meta["scale"]
    require(scale in (1, 2), "Unexpected scale")
    require(isinstance(meta["binaries"], dict) and set(meta["binaries"]) == set(CLIENTS),
            "Expected both builds")
    for name, expected in meta["binaries"].items():
        require(digest(expected), f"Invalid {name} binary hash")
    if binaries is not None:
        for name, binary in zip(CLIENTS, binaries, strict=True):
            actual = hashlib.sha256(binary.read_bytes()).hexdigest()
            require(actual == meta["binaries"][name], f"Wrong {name} executable")

    with (folder / "samples.jsonl").open() as stream:
        rows = [json.loads(line) for line in stream]
    require(len(rows) == 2 * (meta["pairs"] + meta["warmups"]), "Wrong number of launches")
    images = set()
    server_ticks = 0
    for index, row in enumerate(rows):
        pair = index // 2 + 1 - meta["warmups"]
        order = CLIENTS if pair % 2 else CLIENTS[::-1]
        where = f"Launch {index + 1}"
        require(type(row["pair"]) is int and row["pair"] == pair
                and row["client"] == order[index % 2], f"{where} out of order")
        memory(row, where)
        server = row["server_after_close"]
        memory(server, where + " server")
        # The same Sway process serves every launch, including warmups.
        require(type(server["ticks"]) is int and server["ticks"] >= server_ticks,
                f"{where} server ticks")
        server_ticks = server["ticks"]
        require(number(row["map_ms"]) and row["map_ms"] > 0, f"{where} map time")
        require(number(row["idle_seconds"]) and row["idle_seconds"] >= meta["idle"],
                f"{where} idle duration")
        for key in ("cpu_ms", "idle_cpu_ms"):
            value = row[key]
            require(number(value) and value >= 0, f"{where} {key}")
            ticks = value * meta["hz"] / 1000
            require(math.isclose(ticks, round(ticks), rel_tol=0, abs_tol=1e-6),
                    f"{where} {key} does not match clock ticks")
        change = row["idle_pss_change_kib"]
        require(type(change) is int and row["pss_kib"] + change >= 0, f"{where} idle memory")
        pixels = row["pixels"]
        require(digest(pixels), f"{where} RGB hash")
        png = folder / f"{row['client']}-{pixels}.png"
        if png not in images:
            with Image.open(png) as picture:
                require(picture.format == "PNG" and not picture.is_animated,
                        f"{where} expected a single PNG")
                picture.verify()
            with Image.open(png) as picture:
                require(picture.size == (800 * scale, 540 * scale),
                        f"{where} wrong capture size")
                actual = hashlib.sha256(picture.convert("RGB").tobytes()).hexdigest()
                require(actual == pixels, f"{where} RGB mismatch")
            images.add(png)
    require(images == set(folder.glob("*.png")), "Unexpected captures")
    report = summary(rows, meta["pairs"])
    recorded = json.loads((folder / "summary.json").read_text())
    # A Boolean compares equal to 0 or 1 in Python. Keep the JSON types.
    require(json.dumps(recorded, sort_keys=True) == json.dumps(report, sort_keys=True),
            "Saved summary does not match the launches")
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--binaries", type=Path, nargs=2, metavar=("BASELINE", "CANDIDATE"),
                        help="Also check both executable hashes without running them")
    args = parser.parse_args()
    try:
        report = verify(args.folder, args.binaries)
    except (OSError, SyntaxError, TypeError, ValueError, KeyError, OverflowError) as exc:
        parser.error(str(exc))
    print(f"Verified {report['pairs']} measured pairs, warmups and captures.")
    for name, captures in report["captures"].items():
        print(f"{name} distinct measured captures={len(captures)}")
    print(f"Client log size={(args.folder / 'client.log').stat().st_size} bytes")
    print("Inspect every capture and the client log before interpreting the numbers.")


if __name__ == "__main__":
    main()
