#!/usr/bin/env python3
"""Validate assets/app-alternatives.tsv without third-party dependencies."""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

CLASSES = {"native", "alternative", "finn", "web", "skip"}
FLATHUB_ID = re.compile(r"^[A-Za-z0-9_]+(\.[A-Za-z0-9_-]+){2,}$")


def read_tsv(path: Path) -> list[list[str]]:
    rows: list[list[str]] = []
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        fields = raw.split("\t")
        if lineno == 1 and fields and fields[0].strip() == "pattern":
            continue
        if len(fields) != 7:
            raise ValueError(f"{path}:{lineno}: expected 7 columns, got {len(fields)}")
        rows.append(fields)
    return rows


def registry_ids(path: Path) -> set[str]:
    ids: set[str] = set()
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        ids.add(line.split("|", 1)[0].strip())
    return ids


def top200_names(path: Path) -> list[str]:
    names: list[str] = []
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not raw.strip():
            continue
        fields = raw.split("\t")
        if lineno == 1 and fields[0].strip().lower() == "rang":
            continue
        if len(fields) < 2:
            continue
        names.append(fields[1].strip())
    return names


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser()
    parser.add_argument("list", nargs="?", default=str(root / "assets/app-alternatives.tsv"))
    parser.add_argument("--registry", default=str(root / "assets/apps.registry"))
    parser.add_argument("--top200", default=str(root / "research/top200.tsv"))
    args = parser.parse_args()

    listing = Path(args.list)
    registry = Path(args.registry)
    top200 = Path(args.top200)

    errors: list[str] = []
    try:
        rows = read_tsv(listing)
    except (OSError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    known_apps = registry_ids(registry)
    seen_patterns: dict[str, str] = {}
    by_name: dict[str, str] = {}

    for index, (pattern, cls, target, windows_name, replacement, note, source) in enumerate(rows, 2):
        where = f"{listing}:{index}"
        if cls not in CLASSES:
            errors.append(f"{where}: unknown class {cls!r}")
            continue
        try:
            compiled = re.compile(pattern)
        except re.error as exc:
            errors.append(f"{where}: pattern does not compile: {exc}")
            compiled = None

        if compiled is not None:
            for generic in ("setup.exe", "install.exe"):
                if compiled.fullmatch(generic):
                    errors.append(f"{where}: pattern matches generic {generic!r}")

        if cls in {"native", "alternative"}:
            if not FLATHUB_ID.match(target):
                errors.append(f"{where}: invalid Flathub id {target!r}")
        elif cls == "finn":
            if target not in known_apps:
                errors.append(f"{where}: finn target {target!r} is not in apps.registry")
        elif cls == "web":
            if not target.startswith("https://"):
                errors.append(f"{where}: web target must start with https://")
        elif cls == "skip":
            if not note.strip():
                errors.append(f"{where}: skip rows need a note")

        if not windows_name.strip():
            errors.append(f"{where}: windows_name is empty")
        if not replacement.strip():
            errors.append(f"{where}: replacement_name is empty")
        if not source.startswith(("https://", "http://")):
            errors.append(f"{where}: source must be an http(s) URL")

        if pattern in seen_patterns and seen_patterns[pattern] != replacement:
            errors.append(
                f"{where}: duplicate pattern {pattern!r} with different replacement_name "
                f"({seen_patterns[pattern]!r} vs {replacement!r})"
            )
        seen_patterns.setdefault(pattern, replacement)
        by_name[windows_name] = cls

    if top200.exists():
        missing = [name for name in top200_names(top200) if name not in by_name]
        for name in missing:
            errors.append(f"top200 row {name!r} has no entry in {listing.name}")
    else:
        print(f"warning: {top200} not found; skipping top-200 coverage check")

    if errors:
        for error in errors:
            print(error, file=sys.stderr)
        print(f"{len(errors)} error(s)", file=sys.stderr)
        return 1

    counts = {cls: sum(1 for row in rows if row[1] == cls) for cls in sorted(CLASSES)}
    print(f"ok: {len(rows)} rows; " + ", ".join(f"{k}={v}" for k, v in counts.items()))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
