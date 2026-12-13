"""finn-proxy: the user-level proxy file for new desktop sessions."""

import os
import pathlib
import stat
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
HELPER = ROOT / "tools/finn-proxy"


def read(path):
    return path.read_text(encoding="utf-8")


class ProxyHelperTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = pathlib.Path(self.tmp.name) / "environment.d"
        self.file = self.dir / "90-finn-proxy.conf"

    def run_proxy(self, *args):
        env = dict(os.environ)
        env["FINN_PROXY_DIR"] = str(self.dir)
        return subprocess.run([str(HELPER), *args], text=True, capture_output=True,
                              check=False, env=env)

    def assert_failed(self, run):
        self.assertEqual(run.returncode, 2, run.stderr)
        self.assertIn("finn-proxy: error:", run.stderr)

    def test_helper_is_executable_and_valid_bash(self):
        self.assertTrue(os.access(HELPER, os.X_OK))
        run = subprocess.run(["bash", "-n", str(HELPER)], text=True,
                             capture_output=True, check=False)
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_get_on_an_empty_directory(self):
        run = self.run_proxy("get")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stdout, "mode=none\nhttp=\nhttps=\nno_proxy=\n")
        self.assertFalse(self.dir.exists(), "get must not create the directory")

    def test_set_writes_both_cases_and_mode_600(self):
        run = self.run_proxy("set", "--http", "http://proxy.lan:3128")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stdout.strip(), "saved %s" % self.file)
        self.assertEqual(stat.S_IMODE(self.file.stat().st_mode), 0o600)
        self.assertEqual(stat.S_IMODE(self.dir.stat().st_mode), 0o700)
        content = read(self.file)
        self.assertIn("http_proxy=http://proxy.lan:3128\n", content)
        self.assertIn("https_proxy=http://proxy.lan:3128\n", content)
        self.assertIn("HTTP_PROXY=http://proxy.lan:3128\n", content)
        self.assertIn("HTTPS_PROXY=http://proxy.lan:3128\n", content)
        self.assertNotIn("no_proxy", content)

    def test_get_round_trips_and_https_falls_back_to_http(self):
        self.run_proxy("set", "--http", "socks5://127.0.0.1:1080")
        run = self.run_proxy("get")
        self.assertEqual(run.stdout,
                         "mode=manual\n"
                         "http=socks5://127.0.0.1:1080\n"
                         "https=socks5://127.0.0.1:1080\n"
                         "no_proxy=\n")

    def test_https_can_differ_and_no_proxy_is_written(self):
        run = self.run_proxy("set", "--http", "http://proxy.lan:3128",
                             "--https", "https://proxy.lan:8443",
                             "--no-proxy", "localhost,.lan,10.0.0.0/8")
        self.assertEqual(run.returncode, 0, run.stderr)
        content = read(self.file)
        self.assertIn("https_proxy=https://proxy.lan:8443\n", content)
        self.assertIn("no_proxy=localhost,.lan,10.0.0.0/8\n", content)
        self.assertIn("NO_PROXY=localhost,.lan,10.0.0.0/8\n", content)
        run = self.run_proxy("get")
        self.assertIn("no_proxy=localhost,.lan,10.0.0.0/8\n", run.stdout)

    def test_clear_removes_the_file_and_is_idempotent(self):
        self.run_proxy("set", "--http", "http://proxy.lan:3128")
        run = self.run_proxy("clear")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stdout.strip(), "cleared %s" % self.file)
        self.assertFalse(self.file.exists())
        again = self.run_proxy("clear")
        self.assertEqual(again.returncode, 0, again.stderr)

    def test_dry_run_changes_nothing(self):
        run = self.run_proxy("set", "--http", "http://proxy.lan:3128", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("path=%s" % self.file, run.stdout)
        self.assertIn("http_proxy=http://proxy.lan:3128", run.stdout)
        self.assertFalse(self.dir.exists())
        self.assertFalse(self.file.exists())

        self.run_proxy("set", "--http", "http://proxy.lan:3128")
        before = read(self.file)
        run = self.run_proxy("clear", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(read(self.file), before)

    def test_bad_input_is_rejected(self):
        self.assert_failed(self.run_proxy("set"))
        self.assert_failed(self.run_proxy("set", "--http"))
        self.assert_failed(self.run_proxy("set", "--http", "ftp://proxy.lan"))
        self.assert_failed(self.run_proxy("set", "--http", "http://"))
        self.assert_failed(self.run_proxy("set", "--http", "http://proxy.lan",
                                          "--no-proxy", "a, b"))
        self.assert_failed(self.run_proxy("set", "--http", "http://proxy.lan",
                                          "--bogus"))
        self.assert_failed(self.run_proxy("wat"))
        run = subprocess.run([str(HELPER), "--help"], text=True,
                             capture_output=True, check=False)
        self.assertEqual(run.returncode, 0)
        self.assertIn("finn-proxy get", run.stdout)

    def test_error_text_masks_credentials(self):
        run = self.run_proxy("set", "--http", "https://user:secret@/nohost")
        self.assertEqual(run.returncode, 2)
        self.assertIn("***", run.stderr)
        self.assertNotIn("secret", run.stderr)

    def test_default_directory_follows_xdg(self):
        env = dict(os.environ)
        env.pop("FINN_PROXY_DIR", None)
        env["XDG_CONFIG_HOME"] = str(pathlib.Path(self.tmp.name) / "xdg")
        run = subprocess.run([str(HELPER), "get"], text=True, capture_output=True,
                             check=False, env=env)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stdout, "mode=none\nhttp=\nhttps=\nno_proxy=\n")


if __name__ == "__main__":
    unittest.main()
