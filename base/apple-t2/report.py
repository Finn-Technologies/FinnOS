# SPDX-License-Identifier: MIT
"""Print only defined device classes, hardware IDs, counters and states."""

from pathlib import Path
import re
import subprocess


def read(path):
    try:
        return path.read_text(errors="replace").strip()
    except OSError:
        return None


def probe(*args):
    try:
        return subprocess.check_output(args, text=True, errors="replace", timeout=8,
                                       stderr=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError):
        return None


def input_devices(root):
    devices = read(root / "proc/bus/input/devices")
    if devices is None:
        print("Apple input list: unavailable")
        return
    found = False
    for block in devices.split("\n\n"):
        ids = re.search(r"^I: Bus=([0-9a-f]{4}) Vendor=05ac Product=([0-9a-f]{4})\b",
                        block, re.MULTILINE | re.IGNORECASE)
        if not ids:
            continue
        found = True
        bus, product = ids.groups()
        event = re.search(r"^H: Handlers=.*?\b(event[0-9]+)\b", block, re.MULTILINE)
        tags = []
        if event:
            number = read(root / "sys/class/input" / event[1] / "dev")
            if number and re.fullmatch("[0-9]+:[0-9]+", number):
                tags = (read(root / "run/udev/data" / ("c" + number)) or "").splitlines()
        kind = "unclassified"
        if "E:ID_INPUT_TOUCHPAD=1" in tags:
            kind = "touchpad"
        elif "E:ID_INPUT_KEYBOARD=1" in tags:
            kind = "keyboard"
        print(f"Apple input: bus {bus}, ID 05ac:{product}, {kind}")
        if kind == "touchpad" and bus == "0003":
            print("Matches the Apple USB touchpad rule selectors")
    if not found:
        print("Apple input devices: none listed")


def suspend_status(root, run):
    for field in ("success", "fail"):
        count = read(root / "sys/power/suspend_stats" / field)
        if not count or not re.fullmatch("[0-9]+", count):
            count = "unavailable"
        print(f"Kernel suspend {field} count: {count}")
    details = run("systemctl", "show", "systemd-suspend.service",
                  "--property=Result,ExecMainStartTimestampMonotonic,ExecMainExitTimestampMonotonic")
    fields = dict(line.split("=", 1) for line in (details or "").splitlines() if "=" in line)
    # An inactive service reports success before its first run.
    start = fields.get("ExecMainStartTimestampMonotonic", "")
    end = fields.get("ExecMainExitTimestampMonotonic", "")
    result = "unavailable"
    if (re.fullmatch("[0-9]{1,20}", start) and re.fullmatch("[0-9]{1,20}", end)
            and 0 < int(start) <= int(end)):
        if fields.get("Result") in {"success", "exit-code", "timeout", "signal", "core-dump", "oom-kill"}:
            result = fields["Result"]
    print(f"Last completed systemd suspend job: {result}")


def report(root, run=probe):
    release = read(root / "proc/sys/kernel/osrelease") or ""
    version = re.match(r"[0-9]+\.[0-9]+(?:\.[0-9]+)?", release)
    print("Kernel version:", version[0] if version else "unavailable")
    flags = read(root / "proc/cmdline")
    if flags is not None:
        for option in ("pci=noaer", "pcie_ports=native", "pcie_ports=compat"):
            if option in flags.split():
                print("PCI option:", option)
    input_devices(root)
    cards = read(root / "proc/asound/cards")
    matches = sorted(set(re.findall(r"\bAppleT2x[0-9]{1,2}\b", cards or "")))
    print("T2 audio profile:", ", ".join(matches) or ("unavailable" if cards is None else "none listed"))
    suspend_status(root, run)
    # Raw kernel messages can include serial numbers, radio addresses and
    # filesystem labels. Only aggregate counts leave this process.
    errors = run("dmesg", "--level=emerg,alert,crit,err", "--notime", "--color=never")
    if errors is None:
        print("Kernel error log: unavailable")
        return
    lines = errors.lower().splitlines()
    print(f"Kernel error lines in current buffer: {len(lines)}")
    for family in ("t2bce", "hid-apple", "hid-magicmouse", "brcmfmac", "hci_bcm4377", "pcie", "acpi"):
        count = sum(family in line for line in lines)
        if count:
            print(f"  {family}: {count}")


if __name__ == "__main__":
    report(Path("/"))
