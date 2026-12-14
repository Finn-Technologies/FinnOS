"""Exercise the actual stdio server on a Linux build, without a display."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SERVER = Path(os.environ.get("FINN_MCP_BINARY", ROOT / "build/tools/finn-mcp"))


def request(method, **params):
    return {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}


def call(name, **args):
    return request("tools/call", name=name, arguments=args)


INIT = request("initialize", protocolVersion="2025-11-25", capabilities={},
               clientInfo={"name": "test", "version": "1"})


@unittest.skipUnless(SERVER.is_file(), "build finn-mcp on Linux to test its stdio interface")
class DesktopServerTest(unittest.TestCase):
    def exchange(self, *messages):
        lines = [m if isinstance(m, str) else json.dumps(m) for m in messages]
        result = subprocess.run([SERVER], text=True, input="\n".join(lines) + "\n",
                                capture_output=True, check=True, timeout=5)
        return [json.loads(line) for line in result.stdout.splitlines()]

    def test_stdio_lifecycle(self):
        replies = self.exchange(
            "{", request("tools/list"), INIT,
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            request("tools/list"), call("shell"), dict(request("ping"), id="last"))
        self.assertEqual(len(replies), 6)
        self.assertEqual(replies[0]["error"]["code"], -32700)
        self.assertIn("error", replies[1])
        self.assertEqual(replies[2]["result"]["protocolVersion"], "2025-11-25")
        tools = replies[3]["result"]["tools"]
        self.assertEqual({t["name"] for t in tools}, {
            "system_snapshot", "desktop_state", "screenshot", "list_apps", "launch_app", "desktop_actions"})
        self.assertEqual(replies[4]["error"]["code"], -32602)
        self.assertEqual(replies[5]["id"], "last")

    def test_workspace_snapshot_rejects_screenshots(self):
        replies = self.exchange(INIT, call("system_snapshot", screenshot=True))
        self.assertEqual(len(replies), 2)
        result = replies[1]["result"]
        self.assertTrue(result["isError"])
        self.assertEqual(result["content"][0]["text"], "Unexpected argument screenshot")

    def test_reject_before_display_access(self):
        cases = [
            call("screenshot", maxWidth=12),
            call("launch_app", id="a\nAPP.LIST"),
            call("desktop_actions", steps=[]),
            call("desktop_actions", steps=[{"action": "pointer", "x": True, "y": 2}]),
            call("desktop_actions", steps=[{"action": "pointer", "x": 1, "y": 2, "button": "bad"}]),
            call("desktop_actions", steps=[{"action": "wait", "ms": 2000}] * 3),
            call("desktop_actions", steps=[{"action": "wait", "ms": 1},
                                           {"action": "key", "chord": "Ctrl+Unknown"}]),
            call("desktop_actions", steps=[{"action": "type", "text": "invalid\x00"}]),
        ]
        replies = self.exchange(INIT, *cases)
        self.assertEqual(len(replies), len(cases) + 1)
        for reply in replies[1:]:
            self.assertTrue(reply["result"]["isError"])
            self.assertRegex(reply["result"]["content"][0]["text"],
                             "Invalid|Unknown key|Batch exceeds|Unsupported character")


class KeyboardTest(unittest.TestCase):
    def test_layout_changes_and_unavailable_characters(self):
        if not shutil.which("pkg-config") or subprocess.run(
                ["pkg-config", "--exists", "xkbcommon"]).returncode:
            self.skipTest("requires xkbcommon")
        flags = subprocess.check_output(
            ["pkg-config", "--cflags", "--libs", "xkbcommon"], text=True).split()
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "keymap"
            subprocess.run(["c++", "-std=c++20", "-I", ROOT / "tools",
                            ROOT / "tests/unit/test_mcp_keymap.cpp", *flags,
                            "-o", binary], check=True)
            subprocess.run([binary], check=True)


if __name__ == "__main__":
    unittest.main()
