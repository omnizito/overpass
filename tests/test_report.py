import unittest

from report import summarize


def present(second, frame, draws):
    return f"2026-12-28T00:00:{second:02d}Z d3d12x PresentX frame={frame} planes=2 presented=true draws={draws}"


def paced(second, count):
    return f"2026-12-28T00:00:{second:02d}Z last 5 s of paced presents: x presents={count}"


class Report(unittest.TestCase):
    def test_headroom_skips_unrelated_free_memory(self):
        run = summarize(
            [
                "host: free_mb=1288",
                "card memory order: waiting free_mb=343 headroom_mb=127",
                "card memory order: waiting free_mb=0 headroom_mb=127",
                "RTX8 texture limit changed",
            ]
        )
        self.assertEqual(run.headroom, [343, 0])
        self.assertEqual(run.texture_changes, 1)

    def test_base_skips_menus_and_counter_resets(self):
        run = summarize([present(1, 500, 30000), present(21, 1000, 900000), present(31, 1600, 900100), present(32, 1, 1)])
        self.assertEqual(run.fps, [25.0])
        self.assertEqual(run.base[0][0] - run.start, 20)
        self.assertEqual(run.end - run.start, 31)

    def test_shown_skips_long_gaps(self):
        run = summarize([paced(0, 300), paced(5, 325), paced(30, 100)])
        self.assertEqual([value for _, value in run.shown], [65.0])

    def test_no_samples(self):
        run = summarize(["truncated log", ""])
        self.assertEqual((run.fps, run.shown, run.headroom, run.start), ([], [], [], None))
