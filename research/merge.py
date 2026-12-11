#!/usr/bin/env python3
"""Merge R1..R10 research TSVs into the seven-column Store list.

Research files carry two extra columns (verifiziert, beleg).  The final asset
uses only the first seven.  Duplicate Windows names keep the best-evidenced
row; additional patterns for the same replacement are retained so more real
installer filenames match.
"""

from __future__ import annotations

import csv
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOP200 = os.path.join(ROOT, "research", "top200.tsv")
OUT = os.path.join(ROOT, "assets", "app-alternatives.tsv")

ALIASES = {
    "adobe acrobat reader dc": "Adobe Acrobat Reader",
    "acrobat reader dc": "Adobe Acrobat Reader",
    "acrobat reader": "Adobe Acrobat Reader",
    "google chrome": "Google Chrome",
    "mozilla firefox": "Mozilla Firefox",
    "microsoft edge": "Microsoft Edge",
    "zoom": "Zoom Workplace",
    "teams": "Microsoft Teams",
    "microsoft teams classic": "Microsoft Teams",
    "onedrive": "Microsoft OneDrive",
    "microsoft onedrive": "Microsoft OneDrive",
    "onenote": "Microsoft OneNote",
    "microsoft onenote": "Microsoft OneNote",
    "microsoft office": "Microsoft 365",
    "office": "Microsoft 365",
    "office 365": "Microsoft 365",
    "microsoft 365 apps": "Microsoft 365",
    "foxit reader": "Foxit PDF Reader",
    "vlc": "VLC media player",
    "vlc media player": "VLC media player",
    "visual studio": "Microsoft Visual Studio",
    "microsoft visual studio": "Microsoft Visual Studio",
    "vs code": "Visual Studio Code",
    "visual studio code": "Visual Studio Code",
    "intellij idea": "IntelliJ IDEA",
    "jetbrains intellij idea": "IntelliJ IDEA",
    "pycharm": "PyCharm",
    "jetbrains pycharm": "PyCharm",
    "amazon kindle": "Amazon Kindle",
    "kindle": "Amazon Kindle",
    "kindle for pc": "Amazon Kindle",
    "calibre": "Calibre",
    "musescore studio": "MuseScore",
    "musescore": "MuseScore",
    "mendeley reference manager": "Mendeley",
    "rstudio desktop": "RStudio",
    "rstudio": "RStudio",
    "jupyterlab desktop": "Jupyter Notebook",
    "jupyter notebook": "Jupyter Notebook",
    "pgadmin 4": "pgAdmin",
    "pgadmin": "pgAdmin",
    "eclipse ide": "Eclipse",
    "eclipse": "Eclipse",
    "jellyfin media player": "Jellyfin",
    "mozilla thunderbird": "Thunderbird",
    "goto meeting": "GoTo",
    "mcafee total protection": "McAfee",
    "git for windows": "Git",
    "amd software: adrenalin edition": "AMD Adrenalin",
    "amd software adrenalin edition": "AMD Adrenalin",
    "amd adrenalin": "AMD Adrenalin",
    "corsair icue 5": "Corsair iCUE",
    "corsair icue": "Corsair iCUE",
    "logitech g hub": "Logitech G HUB",
    "g hub": "Logitech G HUB",
    "realtek audio console": "Realtek Audio Console",
    "nvidia app": "NVIDIA App",
    "ea app": "EA app",
    "electronic arts app": "EA app",
    "ubisoft connect": "Ubisoft Connect",
    "battle.net": "Battle.net",
    "minecraft launcher": "Minecraft Launcher",
    "microsoft pc manager": "Microsoft PC Manager",
    "advanced ip scanner": "Advanced IP Scanner",
    "google drive": "Google Drive",
    "google drive for desktop": "Google Drive",
    "microsoft edge": "Microsoft Edge",
    "whatsapp": "WhatsApp",
    "telegram": "Telegram",
    "signal": "Signal",
    "slack": "Slack",
    "discord": "Discord",
}

TOP_NAMES = []
with open(TOP200, newline="", encoding="utf-8") as f:
    for row in csv.DictReader(f, delimiter="\t"):
        TOP_NAMES.append(row["name"])
TOP_BY_LOWER = {n.lower(): n for n in TOP_NAMES}


def canonical(name: str) -> str:
    n = name.strip()
    low = n.lower()
    if low in ALIASES:
        return ALIASES[low]
    if low in TOP_BY_LOWER:
        return TOP_BY_LOWER[low]
    # Strip a vendor prefix only when the remainder is an exact top-200 name.
    for prefix in ("microsoft ", "jetbrains ", "adobe ", "logitech "):
        if low.startswith(prefix) and low[len(prefix):] in TOP_BY_LOWER:
            return TOP_BY_LOWER[low[len(prefix):]]
    return n


NOTE_REWRITES = {
    "Offizieller Linux-Client (Flatpak)": "Official Linux client",
    "Direkt für Linux verfügbar (Flatpak)": "Available for Linux",
    "Kein Linux-Client; offizielle Web-App": "No Linux client; official web app",
    "Offizieller Chrome-Build für Linux (Flatpak)": "Official Chrome build for Linux",
    "Offizieller Edge-Build für Linux (Flatpak)": "Official Edge build for Linux",
    "Offizieller Linux-Build, gleiche Oberflaeche.": "Official Linux build with the same interface.",
    "Offizieller Linux-Build mit identischer Oberflaeche.": "Official Linux build with the same interface.",
    "Offizieller Linux-Build (Flatpak), gleiche Java-Oberflaeche.": "Official Linux build with the same Java interface.",
    "Offizieller Linux-Build der Desktop-App.": "Official Linux build of the desktop app.",
    "Offizieller Linux-Build, gleiche Lernspiele.": "Official Linux build with the same learning activities.",
    "Offizieller Linux-Build.": "Official Linux build.",
    "Offizieller Linux-Build, gleiche Oberfläche.": "Official Linux build with the same interface.",
    "Klassischer Client; neues Teams ist der Nachfolger": "Classic client; the new Teams is its successor",
    "Inoffizieller Teams-Client; offizielle Web-App: teams.microsoft.com": "Unofficial Teams client; official web app: teams.microsoft.com",
}


TRANSLATIONS: dict[str, str] = {}
_notes_en = os.path.join(ROOT, "research", "notes-en.tsv")
if os.path.exists(_notes_en):
    with open(_notes_en, newline="", encoding="utf-8") as f:
        for row in csv.DictReader(f, delimiter="\t"):
            de = (row.get("de") or "").strip()
            en = (row.get("en") or "").strip()
            if de and en:
                TRANSLATIONS[de] = en


def clean_note(row: dict[str, str]) -> str:
    """Keep the user-facing sentence, drop the filename evidence."""
    note = row.get("note", "").strip()
    note = re.sub(r"(?i)\b(?:beispiel|example):\s*.*?\.(?:exe|msi|msix|zip|7z)\.\s*", "", note)
    note = re.sub(r"(?i)\s*Vendor file:.*$", "", note)
    note = note.strip()
    note = NOTE_REWRITES.get(note, note)
    note = TRANSLATIONS.get(note, note)
    # Translations were produced before the evidence strip, so run it again.
    note = re.sub(r"(?i)\s*Vendor file:.*$", "", note)
    note = re.sub(r"(?i)\b(?:beispiel|example):\s*.*$", "", note)
    note = note.strip()
    if note:
        return note
    fallback = {
        "native": f"Available for Linux as {row.get('replacement_name', 'a Flatpak app')}",
        "alternative": f"Alternative to {row.get('windows_name', 'the Windows app')}",
        "finn": f"Built into FinnOS as {row.get('replacement_name', 'a native app')}",
        "web": "Official web version",
        "skip": "Not needed on Linux",
    }
    return fallback.get(row.get("class", ""), "")


def score(row: dict[str, str]) -> tuple[int, int, int]:
    verified = 2 if row.get("verifiziert", "").strip().lower() == "ja" else 0
    useful = 1 if row.get("class") in ("native", "alternative", "finn", "web") else 0
    return (verified, useful, 1 if row.get("target") else 0)


def main() -> int:
    chosen: dict[str, dict[str, str]] = {}
    patterns: dict[str, set[str]] = {}
    order: list[str] = []

    for path in sorted(glob.glob(os.path.join(ROOT, "research", "R*.tsv"))):
        if os.path.basename(path) == "review.md":
            continue
        with open(path, newline="", encoding="utf-8") as f:
            reader = csv.DictReader(f, delimiter="\t")
            if not reader.fieldnames or "pattern" not in reader.fieldnames:
                print(f"skip {path}: no header", file=sys.stderr)
                continue
            for raw in reader:
                row = {k: (v or "").strip() for k, v in raw.items() if k}
                if not row.get("pattern") or not row.get("windows_name"):
                    continue
                name = canonical(row["windows_name"])
                row["windows_name"] = name
                if name == "Microsoft OneNote" and row.get("replacement_name") == "Microsoft 365":
                    row["replacement_name"] = "OneNote"
                if row.get("class") == "skip" and not row.get("replacement_name"):
                    row["replacement_name"] = "Not needed"
                pat = row["pattern"]
                patterns.setdefault(name, set()).add(pat)
                if name not in chosen:
                    chosen[name] = row
                    order.append(name)
                elif score(row) > score(chosen[name]):
                    chosen[name] = row

    # Same replacement, more patterns: keep all of them.  A second row with a
    # different replacement is dropped; one canonical replacement per app.
    extra: list[dict[str, str]] = []
    for name, pats in patterns.items():
        base = chosen[name]
        for pat in sorted(pats):
            if pat == base["pattern"]:
                continue
            clone = dict(base)
            clone["pattern"] = pat
            extra.append(clone)

    out_rows = [chosen[n] for n in order] + extra
    # First matching row wins at runtime, so one pattern may only have one
    # owner. Keep the first app's row and drop a later conflicting pattern.
    pattern_owner: dict[str, str] = {}
    unique_rows: list[dict[str, str]] = []
    for row in out_rows:
        pat = row["pattern"]
        owner = pattern_owner.get(pat)
        if owner is not None and owner != row["windows_name"]:
            continue
        pattern_owner.setdefault(pat, row["windows_name"])
        unique_rows.append(row)
    out_rows = unique_rows
    cols = ["pattern", "class", "target", "windows_name", "replacement_name", "note", "source"]
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", newline="", encoding="utf-8") as f:
        f.write("\t".join(cols) + "\n")
        for row in out_rows:
            row["note"] = clean_note(row)
            f.write("\t".join(row.get(c, "").replace("\t", " ") for c in cols) + "\n")

    present = {r["windows_name"] for r in out_rows}
    missing = [n for n in TOP_NAMES if n not in present]
    print(f"wrote {len(out_rows)} rows to {OUT}")
    print(f"top-200 covered: {len(TOP_NAMES) - len(missing)}/{len(TOP_NAMES)}")
    if missing:
        print("MISSING:")
        for n in missing:
            print(" -", n)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
