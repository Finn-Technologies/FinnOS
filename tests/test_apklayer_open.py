"""Both openers must delegate APK handling to the real session protocol."""
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import unittest


def supported_rustc():
    try:
        version = subprocess.check_output(["rustc", "--version"], text=True, timeout=10)
    except (OSError, subprocess.SubprocessError):
        return False
    match = re.match(r"rustc ([0-9]+)[.]([0-9]+)[.]([0-9]+)", version)
    return bool(match and tuple(map(int, match.groups())) >= (1, 74, 0))


@unittest.skipUnless(sys.platform == "linux" and supported_rustc(), "needs Linux rustc 1.74+")
class OpenParity(unittest.TestCase):
    def test_openers(self):
        with tempfile.TemporaryDirectory() as tmp, socket.socket(socket.AF_UNIX) as server:
            path = str(Path(tmp) / "session.sock")
            server.bind(path)
            server.listen()
            server.settimeout(5)
            for compiler in (["rustc", "--edition", "2021", "rust/tools/src/bin/finn-open.rs"],
                             ["c++", "-std=c++20", "-Isrc", "tools/finn_open.cpp", "src/session/client.cpp"]):
                exe = str(Path(tmp) / "open")
                subprocess.run([*compiler, "-o", exe], cwd=Path(__file__).resolve().parents[1], check=True)
                targets = ["/tmp/My App.apk", "/tmp/My\tApp.apk", "https://example.org", "notes"]
                with subprocess.Popen([exe, *targets], env=dict(os.environ, FINN_SESSION_SOCK=path)) as proc:
                    if compiler[0] == "c++":
                        server.accept()[0].close()
                    for target in targets:
                        conn, _ = server.accept()
                        with conn, conn.makefile("rb") as reader:
                            conn.settimeout(5)
                            self.assertEqual(reader.readline(), f"APP.OPEN {target}\n".encode())
                            conn.sendall(b"OK opened\n")
                    self.assertEqual(proc.wait(timeout=5), 0)
