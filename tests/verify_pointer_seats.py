"""Exercise the real udev rules against an input event in a disposable Linux VM."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def check(device):
    rules = Path(__file__).resolve().parents[1] / "base/airootfs/etc/udev/rules.d"
    modes = {"quiet": True, "finn.recovery": False, "finn.install": False,
             "finn.secure=live finn.install": False, "finn.installer": True}
    devices = {"TOUCHPAD": True, "MOUSE": True, "POINTINGSTICK": True,
               "MOUSE TOUCHSCREEN": False, "MOUSE TABLET": False, "KEYBOARD": False}
    kinds = {kind for keys in devices for kind in keys.split()}
    with tempfile.TemporaryDirectory() as directory:
        shutil.copy2(rules / "99-finn-pointer.rules", directory)
        fixture = Path(directory, "98-finn-input-test.rules")
        for keys, pointer in devices.items():
            # Supply the classification normally produced by input_id. No events
            # are triggered or written to the running system's rules directory.
            fixture.write_text('SUBSYSTEM=="input", ENV{ID_SEAT}="seat0", ' + ", ".join(
                f'ENV{{ID_INPUT_{kind}}}="{int(kind in keys.split())}"' for kind in sorted(kinds)
            ) + "\n")
            for mode, desktop in modes.items():
                result = subprocess.run(
                    ["udevadm", "test", "--json=short", "--extra-rules-dir", directory, device],
                    check=True, text=True, stdout=subprocess.PIPE,
                    env=dict(os.environ, SYSTEMD_PROC_CMDLINE=mode, SYSTEMD_LOG_LEVEL="err"))
                properties = json.loads(result.stdout)["properties"]
                seat = "seat99" if desktop and pointer else "seat0"
                if f"ID_SEAT={seat}" not in properties:
                    raise SystemExit(f"{keys} with {mode!r} expected {seat}, got {properties}")
                print(f"{mode}: {keys} -> {seat}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 tests/verify_pointer_seats.py /sys/class/input/eventN")
    check(sys.argv[1])
