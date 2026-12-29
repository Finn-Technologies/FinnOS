"""Check launch accounting with deliberately different paired and group medians."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

from bench_launch import summary
from verify_launch import verify


def samples():
    rows = []
    for i, (a, b) in enumerate([(1000, 2000), (1, 70), (2, 1), (100, 99), (105, 104)]):
        pair = [dict(pair=i, client=client, pixels=client if i else "warm",
                     map_ms=t, pss_kib=10, rss_kib=20, private_kib=9,
                     cpu_ms=10, idle_cpu_ms=0)
                for client, t in (("baseline", a), ("candidate", b))]
        rows.extend(pair if i % 2 else reversed(pair))
    return rows


class LaunchSummary(unittest.TestCase):
    def test_exclude_warmups_preserve_pairs_and_count_ties(self):
        report = summary(samples(), 4)
        self.assertEqual(report["captures"], {"baseline": ["baseline"], "candidate": ["candidate"]})
        window = report["metrics"]["map_ms"]
        self.assertEqual(window["baseline"], dict(median=51, p95=105, maximum=105))
        self.assertEqual(window["candidate"], dict(median=84.5, p95=104, maximum=104))
        self.assertEqual(window["paired"], dict(median_change=-1, candidate_lower=3,
                                                candidate_higher=1, equal=0))
        self.assertEqual(report["metrics"]["idle_cpu_ms"]["paired"]["equal"], 4)

    def test_only_complete_alternating_pairs_are_comparable(self):
        rows = samples()
        swapped = rows.copy()
        swapped[4:6] = swapped[4:6][::-1]
        for data in (rows[:-1], rows + rows[-1:], swapped, rows[:2] + rows[4:]):
            with self.assertRaises(ValueError):
                summary(data, 4)
        with self.assertRaises(ValueError):
            summary(rows[:-2], 3)


class SavedLaunch(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.rows = samples()
        self.binaries = [self.root / name for name in ("baseline", "candidate")]
        hashes = {}
        for binary in self.binaries:
            binary.write_text(binary.name)
            hashes[binary.name] = hashlib.sha256(binary.read_bytes()).hexdigest()
        (self.root / "client.log").touch()
        self.meta = dict(app="calculator", page="standard", scale=1, pairs=4, warmups=1,
                         settle=1, idle=2, hz=100, binaries=hashes, cpus=4,
                         sway="sway version 1.10", machine="x86_64", kernel="6", python="3.12")
        self.save_meta()
        for row in self.rows:
            color = "red" if row["pair"] == 0 else "green"
            image = Image.new("RGB", (800, 540), color)
            pixels = hashlib.sha256(image.tobytes()).hexdigest()
            image.save(self.root / f"{row['client']}-{pixels}.png")
            row.update(pixels=pixels, idle_seconds=2, idle_pss_change_kib=-1, descriptors=3,
                       server_after_close=dict(rss_kib=12, pss_kib=11, private_kib=10,
                                               descriptors=5, ticks=2))
        self.write(self.rows)
        self.report = summary(self.rows, 4)
        (self.root / "summary.json").write_text(json.dumps(self.report))

    def save_meta(self):
        (self.root / "run.json").write_text(json.dumps(self.meta))

    def write(self, rows):
        (self.root / "samples.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))

    def test_recheck_with_and_without_binaries(self):
        self.assertEqual(verify(self.root), self.report)
        self.assertEqual(verify(self.root, self.binaries), self.report)
        self.meta.update(app="settings", page="general")
        self.save_meta()
        self.assertEqual(verify(self.root, self.binaries), self.report)
        with self.assertRaisesRegex(ValueError, "executable"):
            verify(self.root, self.binaries[::-1])
        self.binaries[1].write_text("changed")
        with self.assertRaisesRegex(ValueError, "candidate"):
            verify(self.root, self.binaries)

    def test_reject_incomplete_reordered_or_invalid_launches_including_warmups(self):
        for rows in (self.rows[2:], self.rows + self.rows[-1:],
                     self.rows[1::-1] + self.rows[2:], self.rows[:-2] + self.rows[-2:][::-1]):
            self.write(rows)
            with self.assertRaises(ValueError):
                verify(self.root)
        for key, value in (("pair", False), ("pixels", "bad"), ("idle_seconds", 1),
                           ("map_ms", float("nan")), ("cpu_ms", float("inf")),
                           ("idle_cpu_ms", -1), ("cpu_ms", 1), ("private_kib", 11), ("rss_kib", 9),
                           ("idle_pss_change_kib", -12), ("descriptors", -1)):
            with self.subTest(key=key):
                self.write([{**self.rows[0], key: value}] + self.rows[1:])
                with self.assertRaises(ValueError):
                    verify(self.root)

    def test_reject_wrong_size_changed_or_missing_image_even_for_warmup(self):
        row = self.rows[0]
        png = self.root / f"{row['client']}-{row['pixels']}.png"
        Image.new("RGB", (1600, 1080), "red").save(png)
        with self.assertRaisesRegex(ValueError, "size"):
            verify(self.root)
        Image.new("RGB", (800, 540), "blue").save(png)
        with self.assertRaisesRegex(ValueError, "RGB"):
            verify(self.root)
        png.unlink()
        with self.assertRaises(FileNotFoundError):
            verify(self.root)

    def test_check_full_run_including_server_clock_and_log(self):
        log = self.root / "client.log"
        log.write_text("Check this warning")
        self.assertEqual(verify(self.root), self.report)
        self.rows[0]["server_after_close"]["ticks"] = 20
        self.write(self.rows)
        with self.assertRaisesRegex(ValueError, "server ticks"):
            verify(self.root)
        log.unlink()
        with self.assertRaisesRegex(ValueError, "Missing client log"):
            verify(self.root)

    def test_reject_damaged_or_extra_capture(self):
        row = self.rows[0]
        extra = self.root / "extra.png"
        png = self.root / f"{row['client']}-{row['pixels']}.png"
        extra.write_bytes(png.read_bytes())
        with self.assertRaisesRegex(ValueError, "Unexpected captures"):
            verify(self.root)
        extra.unlink()
        png.write_bytes(png.read_bytes()[:-12])
        with self.assertRaises((OSError, SyntaxError, ValueError)):
            verify(self.root)

    def test_reject_stale_summary(self):
        self.report["metrics"]["map_ms"]["paired"]["candidate_higher"] = True
        (self.root / "summary.json").write_text(json.dumps(self.report))
        with self.assertRaisesRegex(ValueError, "summary"):
            verify(self.root)
        self.report["metrics"]["map_ms"]["paired"]["candidate_higher"] = 2
        (self.root / "summary.json").write_text(json.dumps(self.report))
        with self.assertRaisesRegex(ValueError, "summary"):
            verify(self.root)

    def test_reject_invalid_run_metadata(self):
        for key, value in (("page", "general"), ("scale", True), ("hz", 0),
                           ("sway", "  "), ("python", 3), ("cpus", -1), ("machine", None),
                           ("warmups", 0), ("pairs", 2), ("idle", 0),
                           ("settle", float("inf")), ("binaries", {}),
                           ("binaries", ["baseline", "candidate"])):
            with self.subTest(key=key):
                (self.root / "run.json").write_text(json.dumps({**self.meta, key: value}))
                with self.assertRaises(ValueError):
                    verify(self.root)


if __name__ == "__main__":
    unittest.main()
