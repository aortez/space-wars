"""Check the boundaries between Scorched live telemetry and qualification."""
from pathlib import Path
import runpy
import unittest


summary = runpy.run_path(str(Path(__file__).parents[1] / "scorched-grass-summary.py"))
window = summary["summarize_window"]


def sample(second, planted=True):
    tick = second * 60
    # The first manual shot and the menu restart are outside both timed windows.
    spans = {
        name: {"total_ms": 700 + tick / 2, "calls": tick + 180}
        for name in ("update", "world_step")
    }
    grass = {}
    if planted:
        for name in ("grass_motion", "grass_damage"):
            spans[name] = {"total_ms": 10 + tick / 10, "calls": tick + 180}
        for name in ("grass_light", "grass_biology"):
            spans[name] = {"total_ms": 10 + second, "calls": 3 + second}
        grass = {"tissues": [None] * 64, "hits": {"blast": 7},
                 "damage": {"crush_work": 0.24, "failures": 12}}
    profile = {"tick": tick, "spans": spans, "impacts": 9, "bodies": 35, "colliders": 48,
               "fragments": 0, "loose": 28, "deposited": 213, "rejected": 0}
    status = {"scorched_t1_hp": "55", "scorched_t2_hp": "0", "fps": "60", "ups": "60",
              "kms_flip_completions_window": "119", "kms_window_wall_ms": "2000",
              "kms_flip_read_errors_total": "0", "kms_renderer": "femtovg", "scenario_revision": "2"}
    return profile, grass, status


class ScorchedSummary(unittest.TestCase):
    def test_inclusive_spans_are_differenced_on_the_same_ticks(self):
        rows = [sample(t) for t in range(55)]
        result = window(rows, "aftermath", True)
        self.assertEqual(result["ticks"], [1920, 3000])
        self.assertEqual(result["timings"]["update"]["ms_per_tick"], 0.5)
        self.assertEqual(result["timings"]["grass_light"]["calls"], 18)
        self.assertEqual(result["timings"]["grass_light"]["ms_per_call"], 1)
        self.assertEqual(result["windows"]["completed_flips_per_second"]["p50"], 59.5)
        self.assertEqual(result["windows"]["fps"]["p50"], 60)

    def test_bare_and_damaged_runs_cannot_be_interchanged(self):
        bare = [sample(t, False) for t in range(55)]
        self.assertEqual(window(bare, "combat", False)["tissues"], [0, 0])
        with self.assertRaises(ValueError):
            window(bare, "aftermath", True)
        rows = [sample(t) for t in range(55)]
        rows[40][1]["tissues"].pop()
        with self.assertRaises(ValueError):
            window(rows, "aftermath", True)
        bare[40][0]["deposited"] += 1
        with self.assertRaises(ValueError):
            window(bare, "aftermath", False)

    def test_truncation_or_an_extra_solve_cannot_pass(self):
        rows = [sample(t) for t in range(55)]
        with self.assertRaises(ValueError):
            window(rows[:39], "aftermath", True)
        rows[20][0]["spans"]["world_step"]["calls"] += 1
        with self.assertRaises(ValueError):
            window(rows, "combat", True)

    def test_check_device_labels_and_continuity_between_windows(self):
        check = summary["check_capture"]
        mode = {"preset": "scorched-grass", "backend": "linuxkms-femtovg"}
        rows = [sample(t) for t in range(55)]
        check(mode, rows)
        for changed in ({"preset": "scorched-bare"}, {"preset": "scorched-round"},
                        {"backend": "linuxkms-software"}):
            with self.assertRaises(ValueError):
                check({**mode, **changed}, rows)
        with self.assertRaises(ValueError):
            check(mode, rows[:27] + rows[25:])
        rows[27][2]["kms_flip_read_errors_total"] = "1"
        with self.assertRaises(ValueError):
            check(mode, rows)

    def test_rooting_comparison_requires_the_same_runner_on_the_expected_dirt(self):
        check = summary["check_capture"]
        control = [sample(t) for t in range(61)]
        for p, g, s in control:
            sec = p["tick"] // 60
            p.update(impacts=17, loose=20, deposited=446)
            s["scorched_t1_hp"] = "0"
            g["hits"]["blast"] = 26
            g["damage"].update(failures=27, projectile_work=0.03, crush_work=0)
            g["tissues"][0] = {"id": 35, "role": "Runner", "organism": 2,
                               "support": None, "landed": sec >= 19}
        mode = {"preset": "scorched-established", "backend": "linuxkms-femtovg"}
        check(mode, control, 455)
        self.assertNotIn("grass_rooting", window(control, "rooting", True, 455)["timings"])
        for p, g, _ in control:
            paid = p["tick"] >= 21 * 60
            site = {"second": 21, "parent": 35, "support": [1, 0],
                    "cell": [123, 46], "root": [123, 45]}
            g["recovery"] = {"committed": int(paid), "last": site if paid else None}
            if paid:
                g["tissues"][0].update(support=[1, 0], cell=[123, 46], landed=False)
            p["spans"]["grass_rooting"] = {"calls": p["tick"], "total_ms": p["tick"] / 1000}
        with self.assertRaises(ValueError):
            check(mode, control, 455)
        mode["preset"] = "scorched-recover"
        check(mode, control, 455)
        window(control, "aftermath", True, 455)
        self.assertEqual(window(control, "rooting", True, 455)["timings"]["grass_rooting"]["calls"], 600)
        control[26][0]["spans"]["grass_rooting"]["calls"] -= 1
        with self.assertRaises(ValueError):
            window(control, "rooting", True, 455)
        control[21][1]["recovery"]["last"]["parent"] = 59
        with self.assertRaises(ValueError):
            check(mode, control, 455)

    def test_mixed_duel_requires_the_survivor_before_and_after_spread(self):
        check = summary["check_capture"]
        mode = {"preset": "scorched-grass-only", "backend": "linuxkms-femtovg"}
        rows = [sample(t) for t in range(54)]
        for second, (p, g, _) in enumerate(rows):
            g.update(recovery={}, seeds={"sprouted": int(second >= 10)})
            g["tissues"] = [{"role": "Shoot"}] * 64
            p["spans"]["grass_rooting"] = {"calls": p["tick"], "total_ms": second}
        check(mode, rows)
        window(rows, "aftermath", True)
        for second, (_, g, _) in enumerate(rows):
            g["moss"] = {"target": 3, "skipped": 0}
            g["hits"]["blast"] = 9
            g["damage"]["failures"] = 17
            for i in range(3 + int(second >= 25)):
                g["tissues"][i] = {"role": "Moss", "health": 100, "organism": 6,
                                    "cell": [185 + i, 46], "support": [1, 0]}
        with self.assertRaises(ValueError):
            check(mode, rows)
        mode["preset"] = "scorched-mixed"
        check(mode, rows)
        window(rows, "aftermath", True)
        with self.assertRaises(ValueError):
            check(mode, rows[:23] + rows[25:])
        rows[25][1]["tissues"][3]["support"] = None
        with self.assertRaises(ValueError):
            check(mode, rows)
        rows[25][1]["tissues"][3]["support"] = [1, 0]
        rows[10][1]["seeds"]["sprouted"] = 0
        with self.assertRaises(ValueError):
            check(mode, rows)

    def test_pine_pair_checks_played_trees_and_the_later_aftermath(self):
        mode = {"preset": "scorched-pines", "backend": "linuxkms-femtovg"}
        rows = [sample(t) for t in range(55)]
        for second, (p, g, s) in enumerate(rows):
            p.update(rejected_batches=0, joints=125, contact_pairs=48, contacts=85)
            p["spans"]["grass_rooting"] = {"calls": p["tick"], "total_ms": second}
            if second >= 38:
                p.update(impacts=13, loose=26, deposited=280)
                s.update(scorched_t1_hp="0", scorched_t2_hp="57")
            s["scorched_pine_duel"] = "true"
            g.update(moss={}, seeds={}, recovery={}, tissues=[None] * 58)
            g["hits"]["blast"] = g["damage"]["failures"] = 2
            g["evergreen"] = {"wood_hits": 2, "trees": [
                {"tick": second, "origin": [-16, -10], "wood": 54, "breaks": 20, "anchors": 28},
                {"tick": second, "origin": [13, -3], "wood": 54, "breaks": 23, "anchors": 24},
            ]}

        check = summary["check_capture"]
        check(mode, rows, pine_pair=True)
        result = window(rows, "aftermath", True, pine_pair=True)
        self.assertEqual(result["ticks"], [38 * 60, 50 * 60])
        self.assertEqual(result["peak"]["contacts"], 85)
        with self.assertRaises(ValueError):
            check({"preset": "scorched-mixed"}, rows, pine_pair=True)
        with self.assertRaises(ValueError):
            check(mode, rows)
        rows[47][1]["evergreen"]["trees"][1]["wood"] -= 1
        with self.assertRaises(ValueError):
            check(mode, rows, pine_pair=True)
