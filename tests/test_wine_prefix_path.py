"""The default Wine prefix is one fact shared by C++ and the Python runner.

src/common/paths.hpp is the source of truth. tools/finn-win is a standalone
script installed as /usr/local/bin/finn-win, so it cannot include a C++ header;
this test is the guard that stops the two literals drifting apart again.
"""

import fcntl
import importlib.machinery
import importlib.util
import os
import re
import struct
import subprocess
import tempfile
import unittest
from unittest import mock
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def canonical_prefix_rel() -> str:
    header = (ROOT / "src" / "common" / "paths.hpp").read_text(encoding="utf-8")
    match = re.search(r'kWinePrefixRel\s*=\s*"([^"]+)"', header)
    if not match:
        raise AssertionError("kWinePrefixRel missing from src/common/paths.hpp")
    return match.group(1)


def load_finn_win():
    path = ROOT / "tools" / "finn-win"
    loader = importlib.machinery.SourceFileLoader("finn_win_under_test", str(path))
    spec = importlib.util.spec_from_loader(loader.name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


class WinePrefixPathTest(unittest.TestCase):
    def test_canonical_prefix_is_the_initialised_one(self):
        # The VM (and every installed machine) initialises drive_c directly in
        # this directory. A "default" child is not created by finn-win init.
        self.assertEqual(canonical_prefix_rel(), ".local/share/finn/wine")

    def test_finn_win_uses_the_same_prefix(self):
        rel = canonical_prefix_rel()
        expected = os.path.join(os.path.expanduser("~"), *rel.split("/"))
        self.assertEqual(load_finn_win().DEFAULT_PREFIX, expected)


class WineWindowSettingsTest(unittest.TestCase):
    def setUp(self):
        self.runner = load_finn_win()
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.prefix = Path(directory.name)
        self.stamp = self.prefix / ".finn-dpi-theme"
        self.rt = dict(host_arch="x86_64", prefix=directory.name,
                       selected_bin=str(self.prefix / "wine"))
        self.imports = []

    def registry(self, cmd, **kwargs):
        self.assertTrue(kwargs["check"])
        if "regedit" in cmd:
            self.imports.append(Path(cmd[-1]).read_text())

    def sync(self, scale, dark, initial=False):
        with mock.patch.object(self.runner, "_read_finn_display_settings", return_value=(scale, dark)):
            self.runner._sync_wine_dpi_and_theme(self.rt, {}, initial=initial)

    def test_user_can_override_system_scale_with_one(self):
        settings = (ROOT / "src/common/paths.hpp").read_text()
        system_path = re.search(r'kSettingsPath\s*=\s*"([^"]+)"', settings).group(1)
        user_path = os.path.expanduser("~/.config/finn/settings")
        files = {system_path: "dark=1\nscale=1.5\n", user_path: "scale=1.0\n"}
        with mock.patch.object(os.path, "isfile", side_effect=files.__contains__), \
             mock.patch.object(Path, "read_text", autospec=True, side_effect=lambda path, **kw: files[str(path)]):
            self.assertEqual(self.runner._read_finn_display_settings(), (1.0, True))

    def test_setup_dialog_inherits_display_before_wineboot(self):
        self.rt["ready"] = True
        server = self.prefix / "wineserver"
        server.touch(mode=0o700)
        fresh = self.prefix / "fresh"
        self.rt["prefix"] = str(fresh)
        hive = fresh / "user.reg"

        def inspect(cmd, **kwargs):
            if "wineboot" in cmd:
                seed = hive.read_text()
                self.assertTrue(seed.startswith("WINE REGISTRY Version 2\n\n#arch=win64\n"))
                self.assertIn("[Control Panel\\\\Colors]", seed)
                self.assertIn('"ActiveTitle"="28 33 45"', seed)
                self.assertIn('"LogPixels"=dword:00000090', seed)
                self.assertIn('"CaptionFont"=hex:', seed)
                self.assertNotIn("HKEY_", seed)
                self.assertNotIn("ProductName", seed)
                self.assertNotIn('"Version"="win11"', seed)
                (fresh / "system.reg").touch()
            if "-w" in cmd:
                self.assertEqual(kwargs["timeout"], 50)
            self.registry(cmd, **kwargs)

        with mock.patch.object(subprocess, "run", side_effect=inspect), \
             mock.patch.object(self.runner, "_sync_wine_user_dirs"), \
             mock.patch.object(self.runner, "_read_finn_display_settings", return_value=(1.5, True)):
            self.assertEqual(self.runner.init_prefix(self.rt), 0)
        reg, = self.imports
        self.assertIn('"Version"="win11"', reg)
        self.assertIn('"ActiveTitle"="28 33 45"', reg)

    def test_existing_prefix_and_racing_wine_hive_are_preserved(self):
        hive = self.prefix / "user.reg"
        marker = self.prefix / "drive_c"
        marker.mkdir()
        self.runner._seed_wine_display(self.prefix, "win64")
        self.assertFalse(hive.exists())
        marker.rmdir()

        def competing_writer(_, destination):
            Path(destination).write_text("wine data")
            raise FileExistsError

        with mock.patch.object(os, "link", side_effect=competing_writer):
            self.runner._seed_wine_display(self.prefix, "win64")
        self.assertEqual(list(self.prefix.iterdir()), [hive])
        self.runner._seed_wine_display(self.prefix, "win64")
        self.assertEqual(hive.read_text(), "wine data")

    def test_first_launch_can_precede_registry_flush(self):
        server = self.prefix / "wineserver"
        server.touch(mode=0o700)
        with mock.patch.object(subprocess, "run", side_effect=self.registry) as run:
            self.sync(1.5, False, initial=True)
            self.assertFalse((self.prefix / "system.reg").exists())
            self.assertEqual(run.call_args.args[0], [str(server), "-w"])
            self.assertEqual(run.call_args.kwargs["timeout"], 10)
            self.sync(1.5, False)
            self.assertEqual(run.call_count, 2)
        reg, = self.imports
        self.assertEqual(reg.count("Windows Registry Editor"), 1)
        self.assertIn('"Version"="win11"', reg)
        self.assertIn('"LogPixels"=dword:00000090', reg)
        self.assertIn('"ThemeActive"="1"', reg)
        self.assertEqual(reg.count('"Decorated"="N"'), 2)
        font = bytes.fromhex(reg.split('"CaptionFont"=hex:')[1].splitlines()[0].replace(",", " "))
        self.assertEqual(len(font), 92)
        self.assertLess(struct.unpack_from("<i", font)[0], 0)
        self.assertEqual(font[28:].decode("utf-16-le").rstrip("\0"), "Fixel Display")
        self.assertTrue(self.stamp.is_file())
        self.assertFalse(list(self.prefix.glob(".finn-dpi-*.reg")))

    def test_setup_holds_only_its_prefix_through_import(self):
        self.rt["ready"] = True
        prior = self.prefix / ".finn-dpi-theme.reg"
        prior.write_text("previous data")
        fd = os.open(self.prefix, os.O_RDONLY | os.O_DIRECTORY)
        self.addCleanup(os.close, fd)

        def check_locked(cmd, **kwargs):
            with self.assertRaises(BlockingIOError):
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if "wineboot" in cmd:
                (self.prefix / "system.reg").touch()
            self.registry(cmd, **kwargs)

        with mock.patch.object(subprocess, "run", side_effect=check_locked) as run, \
             mock.patch.object(self.runner, "_sync_wine_user_dirs"), \
             mock.patch.object(self.runner, "_read_finn_display_settings", return_value=(1, False)):
            self.assertEqual(self.runner.init_prefix(self.rt), 0)
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            fcntl.flock(fd, fcntl.LOCK_UN)
            self.assertEqual(self.runner.init_prefix(self.rt), 0)
        self.assertEqual(run.call_count, 2)
        self.assertEqual(len(self.imports), 1)
        self.assertEqual(prior.read_text(), "previous data")
        self.assertEqual(list(self.prefix.glob(".finn-dpi-*.reg")), [prior])

    def test_failed_wineboot_stops_before_import_and_retries(self):
        self.rt["ready"] = True
        ready = self.prefix / ".finn-win11-ready"
        failures = [subprocess.TimeoutExpired("wineboot", 180),
                    subprocess.CalledProcessError(1, "wineboot")]
        with mock.patch.object(self.runner, "_sync_wine_user_dirs"), \
             mock.patch.object(subprocess, "run", side_effect=failures) as run, \
             mock.patch("sys.stderr") as err:
            for attempt in (1, 2):
                self.assertEqual(self.runner.init_prefix(self.rt), 1)
                self.assertEqual(run.call_count, attempt)
                self.assertEqual(run.call_args.args[0][-2:], ["wineboot", "-i"])
                self.assertTrue(run.call_args.kwargs["check"])
                self.assertFalse(ready.exists())
                self.assertFalse(self.stamp.exists())
            self.assertIn(str(self.prefix), str(err.write.call_args_list))
            run.side_effect = self.registry
            with mock.patch.object(self.runner, "_read_finn_display_settings", return_value=(1, False)):
                self.assertEqual(self.runner.init_prefix(self.rt), 0)
            self.assertEqual(len(self.imports), 1)
            self.assertTrue(ready.exists())
            self.assertTrue(self.stamp.exists())
            run.reset_mock()
            self.assertEqual(self.runner.init_prefix(self.rt, force=True), 0)
            self.assertEqual(run.call_args_list[0].args[0][-2:], ["wineboot", "-u"])

    def test_upgrade_preserves_prefix_and_resyncs_on_theme_change(self):
        self.stamp.write_text("dpi=96;light=1;decorated=0\n")
        with mock.patch.object(subprocess, "run", side_effect=self.registry):
            self.sync(1, False)
            self.sync(1, False)
            self.sync(1, True)
        light, dark = self.imports
        self.assertNotIn('"Version"="win11"', light)
        self.assertIn('"ThemeActive"="0"', dark)
        for reg in (light, dark):
            colors = dict(re.findall(r'^"([^"]+)"="([^"]+)"', reg, re.MULTILINE))
            self.assertEqual(colors["ActiveTitle"], colors["GradientActiveTitle"])
            self.assertNotEqual(colors["TitleText"], colors["ActiveTitle"])
        self.assertNotEqual(light, dark)

    def symbol_paths(self):
        fonts = self.prefix / "drive_c/windows/Fonts"
        fonts.mkdir(parents=True)
        self.rt["selected_bin"] = str(self.prefix / "runtime/bin/wine")
        source = self.prefix / "runtime/share/wine/fonts/marlett.ttf"
        source.parent.mkdir(parents=True)
        source.write_bytes(b"engine-owned")
        return source, fonts / "FinnWindowSymbols.ttf"

    def test_symbol_copy_install_is_independent_of_the_registry_stamp(self):
        source, target = self.symbol_paths()
        def generate(path, stream):
            self.assertEqual(path, source.resolve())
            self.assertFalse(target.exists())
            stream.write(b"complete")

        self.stamp.write_text("dpi=96;light=1;frame=client-v2\n")
        with mock.patch.object(self.runner, "_write_window_symbols", side_effect=generate) as write, \
             mock.patch.object(subprocess, "run") as run:
            self.sync(1, False)
            self.sync(1, False)
            write.assert_called_once()
            run.assert_not_called()
        self.assertEqual(target.read_bytes(), b"complete")
        self.assertEqual(source.read_bytes(), b"engine-owned")

    def test_preserve_user_supplied_symbol_face(self):
        _, target = self.symbol_paths()
        custom = target.with_name("MarLETT.TTF")
        custom.write_bytes(b"custom")
        with mock.patch.object(self.runner, "_write_window_symbols") as write:
            self.runner._install_window_symbols(self.rt)
            write.assert_not_called()
        self.assertEqual(custom.read_bytes(), b"custom")
        self.assertFalse(target.exists())

    def test_symbol_failure_preserves_wine_launch_and_leaves_no_partial_font(self):
        _, target = self.symbol_paths()
        with mock.patch.object(self.runner, "_write_window_symbols", side_effect=ImportError("fontTools")), \
             mock.patch.object(subprocess, "run", side_effect=self.registry), mock.patch("sys.stderr") as err:
            self.sync(1, False)
        self.assertIn("fontTools", str(err.write.call_args_list))
        self.assertEqual(len(self.imports), 1)
        self.assertEqual(list(target.parent.iterdir()), [])

    def test_symbol_generation_is_in_both_images(self):
        for arch in ("x86_64", "aarch64"):
            self.assertIn("python-fonttools", (ROOT / "base" / ("packages." + arch)).read_text().splitlines())

    def test_failed_registry_import_retries_next_launch(self):
        failure = subprocess.CalledProcessError(1, "regedit")
        with mock.patch.object(subprocess, "run", side_effect=failure), mock.patch("sys.stderr"):
            self.sync(1, False)
            self.assertFalse(self.stamp.exists())
            with self.assertRaises(subprocess.CalledProcessError):
                self.sync(1, True, initial=True)
        self.assertFalse(self.stamp.exists())
        self.assertFalse(list(self.prefix.glob(".finn-dpi-*.reg")))


if __name__ == "__main__":
    unittest.main()
