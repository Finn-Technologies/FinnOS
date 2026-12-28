"""Check launch accounting with deliberately different paired and group medians."""

import unittest

from bench_launch import summary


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


if __name__ == "__main__":
    unittest.main()
