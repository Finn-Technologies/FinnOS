#!/usr/bin/env python3
"""Verify every Flathub target in assets/app-alternatives.tsv.

Writes research/flathub-check.json with one entry per distinct native or
alternative target. Network failures are reported as status 0, never as a
successful check.
"""

from __future__ import annotations

import csv
import json
import os
import sys
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIST = os.path.join(ROOT, "assets", "app-alternatives.tsv")
OUT = os.path.join(ROOT, "research", "flathub-check.json")
API = "https://flathub.org/api/v2/appstream/"


def check(target: str) -> tuple[int, str]:
    req = urllib.request.Request(API + target, headers={"User-Agent": "finnos-store-check/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            return resp.status, ""
    except urllib.error.HTTPError as exc:
        return exc.code, str(exc)
    except Exception as exc:  # noqa: BLE001 - report any network failure honestly
        return 0, str(exc)


def main() -> int:
    targets: dict[str, set[str]] = {}
    with open(LIST, newline="", encoding="utf-8") as f:
        for row in csv.DictReader(f, delimiter="\t"):
            if row.get("class") in ("native", "alternative") and row.get("target"):
                targets.setdefault(row["target"], set()).add(row.get("windows_name", ""))

    with ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(check, sorted(targets)))

    apps = []
    for target, (status, error) in zip(sorted(targets), results):
        apps.append({
            "target": target,
            "windows_names": sorted(targets[target]),
            "status": status,
            "ok": status == 200,
            "error": error,
        })

    ok = sum(1 for a in apps if a["ok"])
    payload = {
        "api": API,
        "checked": len(apps),
        "ok": ok,
        "failed": len(apps) - ok,
        "apps": apps,
    }
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=2, ensure_ascii=False)
        f.write("\n")

    print(f"checked {len(apps)} Flathub IDs: {ok} ok, {len(apps) - ok} failed")
    for a in apps:
        if not a["ok"]:
            print(f"FAIL {a['status']} {a['target']} ({', '.join(a['windows_names'])}) {a['error']}", file=sys.stderr)
    return 0 if ok == len(apps) else 1


if __name__ == "__main__":
    raise SystemExit(main())
