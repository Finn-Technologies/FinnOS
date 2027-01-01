#!/usr/bin/env python3
"""Use only on an empty, disposable signed-in desktop. Leaves apps open."""
import argparse
import json
import os
from pathlib import Path
import runpy
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--extra", action="append", default=[], help="Additional installed app ID")
    parser.add_argument("--capture", type=Path)
    parser.add_argument("command", nargs=argparse.REMAINDER, help="-- ssh ... finn-mcp")
    args = parser.parse_args()
    helpers = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    with helpers["process"](command or ["finn-mcp"], dict(os.environ),
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as proc:
        ui = helpers["Desktop"](proc, None, 1)
        if ui.windows():
            raise RuntimeError("Start with an empty desktop")
        installed = {item["id"] for item in json.loads(ui.call("list_apps")[0]["text"])}
        names = ("settings files terminal deepsystem notes store viewer monitor "
                 "calculator archive capture elaris").split()
        expected = {"finn-" + name for name in names[:-1]} | {"org.elarisbrowser.Elaris"}
        missing = set(names + args.extra) - installed
        if missing:
            raise RuntimeError(f"Missing applications: {missing}")
        for app in names + args.extra:
            if ui.call("launch_app", id=app)[0]["text"] != "Launch accepted":
                raise RuntimeError(f"Launch refused: {app}")
            time.sleep(.45)

        def mapped():
            windows = ui.windows()
            return (len(windows) >= len(names) + len(args.extra)
                    and expected.issubset({window["app"] for window in windows}))

        helpers["wait_until"](mapped, lambda: f"Missing windows: {ui.windows()}")
        # Vulkan clients replace their startup windows while choosing an adapter.
        def settled():
            first = ui.windows()
            time.sleep(1.5)
            return mapped() and [w["id"] for w in first] == [w["id"] for w in ui.windows()]

        helpers["wait_until"](settled, "Window identities did not stabilize")
        windows = ui.windows()
        for window in windows:
            wid = window["id"]
            ui.act(dict(action="focus", id=wid))
            helpers["wait_until"](
                lambda: any(w["id"] == wid and w["focused"] for w in ui.windows()),
                f"Focus did not reach {wid}",
            )
        ui.act(dict(action="focus", id=windows[0]["id"]))
        time.sleep(.5)
        frame = ui.screenshot()
        if not mapped():
            raise RuntimeError("Lost clients during focus transfer")
        if args.capture:
            args.capture.write_bytes(frame)
        print(f"Verified {len(windows)} focus transfers, 12 registry applications and a fresh frame")


if __name__ == "__main__":
    main()
