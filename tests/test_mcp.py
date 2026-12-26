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
            "system_snapshot", "desktop_state", "desktop_events", "screenshot", "list_apps", "launch_app", "desktop_actions",
            "terminal_config_read", "terminal_config_update"})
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
            call("desktop_events", since=0),
            call("desktop_events", timeoutMs=5001),
            call("desktop_events", timeoutMs=True),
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


    def test_terminal_config_read_and_update_preserve_comments(self):
        with tempfile.TemporaryDirectory() as tmp:
            conf = Path(tmp) / "finn" / "finn-terminal.conf"
            conf.parent.mkdir(parents=True)
            conf.write_text("# user comment\nfontSize=13\nbackground=black\n", encoding="utf-8")
            env = os.environ.copy()
            env["XDG_CONFIG_HOME"] = tmp
            messages = [
                INIT,
                call("terminal_config_read"),
                call("terminal_config_update", changes={
                    "fontSize": 18,
                    "transparency": 0,
                    "background": "blurred",
                    "tabPosition": "vertical",
                }),
                call("terminal_config_read"),
            ]
            result = subprocess.run(
                [SERVER], text=True, input="\n".join(json.dumps(m) for m in messages) + "\n",
                capture_output=True, check=True, timeout=5, env=env,
            )
            replies = [json.loads(line) for line in result.stdout.splitlines()]
            self.assertEqual(len(replies), 4)
            read_initial = json.loads(replies[1]["result"]["content"][0]["text"])
            self.assertEqual(read_initial["config"]["fontSize"], 13)
            self.assertFalse(replies[2]["result"].get("isError", False))
            updated = conf.read_text(encoding="utf-8")
            self.assertIn("# user comment", updated)
            self.assertIn("fontSize=18", updated)
            self.assertIn("transparency=0", updated)
            self.assertIn("background=blurred", updated)
            self.assertIn("tabPosition=vertical", updated)
            read_final = json.loads(replies[3]["result"]["content"][0]["text"])
            self.assertEqual(read_final["config"]["fontSize"], 18)
            self.assertEqual(read_final["config"]["transparency"], 0)

    def test_terminal_config_update_keeps_indent_with_trailing_space(self):
        with tempfile.TemporaryDirectory() as tmp:
            conf = Path(tmp) / "finn" / "finn-terminal.conf"
            conf.parent.mkdir(parents=True)
            conf.write_text("  fontSize=13  \n\tbackground=black\t\n", encoding="utf-8")
            env = os.environ.copy()
            env["XDG_CONFIG_HOME"] = tmp
            result = subprocess.run(
                [SERVER], text=True,
                input="\n".join(json.dumps(m) for m in (
                    INIT,
                    call("terminal_config_update", changes={"fontSize": 16, "background": "blurred"}),
                )) + "\n",
                capture_output=True, check=True, timeout=5, env=env,
            )
            replies = [json.loads(line) for line in result.stdout.splitlines()]
            self.assertFalse(replies[1]["result"].get("isError", False))
            self.assertEqual(conf.read_text(encoding="utf-8").splitlines(),
                             ["  fontSize=16", "\tbackground=blurred"])

    def test_terminal_config_rejects_unknown_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            env = os.environ.copy()
            env["XDG_CONFIG_HOME"] = tmp
            result = subprocess.run(
                [SERVER], text=True,
                input=json.dumps(INIT) + "\n" + json.dumps(call("terminal_config_update", changes={"bogus": 1})) + "\n",
                capture_output=True, check=True, timeout=5, env=env,
            )
            replies = [json.loads(line) for line in result.stdout.splitlines()]
            self.assertTrue(replies[1]["result"]["isError"])
            self.assertIn("Unknown terminal config key", replies[1]["result"]["content"][0]["text"])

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
