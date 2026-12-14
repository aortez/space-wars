"""Synthetic clocks and packets for analyze-nes.py. No device data is required."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location(
    "analyze_nes", Path(__file__).resolve().parents[1] / "analyze-nes.py"
)
nes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(nes)
MS = 1_000_000


def traffic(offset=0, transit=MS):
    """A and B start at different times and the link is symmetric."""
    a, b = [], []
    for seq in nes.slots(0, 620):
        now = nes.deadline(seq) + 1
        gap = offset + (now * 5 // 1_000_000)  # B gains three ms in ten minutes.
        a.append(nes.Slot(now, now + 2 * transit, now - gap + transit, now - gap + transit))
        b.append(nes.Slot(now, now + 2 * transit, now + gap + transit, now + gap + transit))
    return a, b


class TimingTests(unittest.TestCase):
    def test_drift_includes_real_rate_difference_and_excludes_start_offset(self):
        a, b = traffic(offset=400 * MS)
        summary = nes.pair(a, b)
        self.assertEqual(summary["trial_delay"], 1)
        self.assertEqual(summary["rtt_ms"][99], 2)
        self.assertEqual(summary["request_loss"], 0)
        lo, hi = summary["drift_interval_ms"]
        self.assertGreater(lo, 0)
        self.assertLess(lo, 3)
        self.assertGreater(hi, 3)
        self.assertLess(hi, 6)

    def test_reordering_and_loss_use_the_first_delivered_copy(self):
        blank = nes.Slot(0, 0, 0, 0)
        src = [nes.Slot(nes.deadline(i) + 1, 0, 0, 0) for i in range(6)]
        dst = [blank] * 6
        dst[1] = nes.Slot(0, 0, 80 * MS, 80 * MS)
        dst[2] = nes.Slot(0, 0, 40 * MS, 40 * MS)
        _, delays, skipped, lost = nes.direction(src, dst, range(3), 0)
        self.assertEqual((skipped, lost), (0, 1))
        self.assertEqual(delays[0], 40 * MS)
        self.assertEqual(delays[1], 40 * MS - nes.deadline(1))

    def test_missed_slot_is_distinct_from_loss_and_unrecoverable_gap_rejects(self):
        a, b = traffic()
        for i in range(1000, 1004):
            a[i] = a[i]._replace(echo=0)
            b[i] = b[i]._replace(incoming=0, reply=0)
        a[1000] = a[1000]._replace(sent=0)
        summary = nes.pair(a, b)
        self.assertEqual(summary["skipped"], 1)
        self.assertEqual(summary["request_loss"], 3)
        self.assertEqual(summary["missing_after_repeats"], 1)
        self.assertIsNone(summary["trial_delay"])

    def test_decline_if_even_three_frames_are_too_short(self):
        summary = nes.pair(*traffic(transit=30 * MS))
        self.assertGreater(summary["late_by_delay"][3], 10)
        self.assertIsNone(summary["trial_delay"])

    def test_smallest_delay_that_covers_the_conservative_arrival_times(self):
        for one_way_ms, expected in [(10, 2), (20, 3)]:
            with self.subTest(one_way_ms=one_way_ms):
                summary = nes.pair(*traffic(transit=one_way_ms * MS))
                self.assertEqual(summary["trial_delay"], expected)
                self.assertEqual(summary["late_by_delay"][expected], 0)

    def test_report_the_first_divergent_frame_even_when_final_hash_matches(self):
        with tempfile.TemporaryDirectory() as temp:
            original, changed = (Path(temp) / name for name in ("a.csv", "b.csv"))
            rows = ["frame,state,bytes,warmup,hash_ns,checkpoint_ns,restore_ns,save_ns,load_ns"]
            rows.extend(f"{i},v3:{i:016x},78100,{str(i <= 120).lower()},1,2,3,4,5"
                        for i in range(1, 721))
            original.write_text("\n".join(rows))
            rows[123] = rows[123].replace("007b,", "007c,")
            changed.write_text("\n".join(rows))
            with self.assertRaisesRegex(ValueError, "differs .* at frame 123"):
                nes.replay([original, changed])

    def test_reject_mismatched_and_truncated_measurements(self):
        a, b = traffic()
        b[1200] = b[1200]._replace(incoming=0, reply=0)
        with self.assertRaisesRegex(ValueError, "unmatched"):
            nes.pair(a, b)
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "probe.csv"
            path.write_text("seq,deadline_ns,sent_ns,echo_ns,peer_request_ns,reply_sent_ns\n")
            with self.assertRaisesRegex(ValueError, "620 seconds"):
                nes.read_capture(path)
            with self.assertRaisesRegex(ValueError, "720 frames"):
                nes.replay([path])


if __name__ == "__main__":
    unittest.main()
