"""Paired presets and cumulative diagnostics for plant and wind runs."""
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import tomllib
import unittest


TOOLS = Path(__file__).parents[1]
settings = runpy.run_path(str(TOOLS / 'atmosphere-presets.py'))['settings']
profile = runpy.run_path(str(TOOLS / 'match-live-summary.py'))['plant_profile']


class PlantQualification(unittest.TestCase):
    def test_only_the_plant_setting_changes_in_each_pair(self):
        for name, seed, seconds in [('match', 7, 600), ('cut', 42, 60)]:
            base = tomllib.loads(settings(name, True))
            self.assertEqual(base['launch']['seed'], seed)
            self.assertEqual(base['spacewars_match']['time_limit_seconds'], seconds)
            self.assertNotIn('plants', base['spacewars_match'])
            for enabled in (False, True):
                explicit = tomllib.loads(settings(name, True, enabled))
                self.assertIs(explicit['spacewars_match'].pop('plants'), enabled)
                self.assertEqual(explicit, base)
        self.assertNotIn('plants', tomllib.loads(settings('storm', False))['spacewars_match'])

    def test_wind_pairs_keep_the_same_air_water_and_grass(self):
        with tempfile.TemporaryDirectory() as directory:
            presets = Path(directory) / 'pairs'
            subprocess.run([sys.executable, TOOLS / 'atmosphere-presets.py', '--wind', presets],
                           check=True)
            for name in ('quiet', 'storm', 'shots', 'repeat'):
                calm = tomllib.loads((presets / f'wind-{name}-off.toml').read_text())
                windy = tomllib.loads((presets / f'wind-{name}-on.toml').read_text())
                self.assertTrue(calm['spacewars_match']['atmospheres'])
                self.assertTrue(calm['spacewars_match']['plants'])
                self.assertTrue(calm['material_combat']['water'])
                self.assertFalse(calm['spacewars_match']['storms'])
                self.assertFalse(calm['spacewars_match'].pop('wind'))
                self.assertTrue(windy['spacewars_match'].pop('wind'))
                self.assertEqual(calm, windy)
                self.assertFalse(tomllib.loads(settings(name, True))['spacewars_match']['wind'])

    def test_storm_pairs_change_only_storms(self):
        with tempfile.TemporaryDirectory() as directory:
            presets = Path(directory) / 'pairs'
            subprocess.run([sys.executable, TOOLS / 'atmosphere-presets.py', '--storms', presets],
                           check=True)
            for name in ('quiet', 'storm', 'shots', 'repeat'):
                steady = tomllib.loads((presets / f'weather-{name}-off.toml').read_text())
                gusts = tomllib.loads((presets / f'weather-{name}-on.toml').read_text())
                self.assertEqual(steady, tomllib.loads(settings(name, True, True, wind=True)))
                self.assertTrue(gusts['spacewars_match']['storms'])
                gusts['spacewars_match']['storms'] = False
                self.assertEqual(steady, gusts)

    def test_peaks_and_means_use_distinct_denominators(self):
        early = dict(match_tick='1800', match_seed='42', match_plants='on',
                     plant_patches='2', plant_moss_patches='3', plant_moss_cells='9',
                     plant_tissues='42', plant_steps='1800', plant_track_ns='1800000')
        late = dict(early, match_tick='3600', plant_steps='3600', plant_track_ns='7200000',
                    plant_tissues='35', plant_moss_cells='7', plant_batches='60', plant_light_ns='3600000',
                    plant_draw_calls='7200', plant_draw_ns='21600000')
        values = profile({2: late, 0: early, 1: early})
        self.assertEqual(values['peak']['plant_tissues'], 42)
        self.assertEqual(values['peak']['plant_moss_cells'], 9)
        self.assertEqual(values['moss_patches'], 3)
        self.assertEqual(values['grass_patches'], 2)
        self.assertEqual(values['us_per_step']['track'], 2)
        self.assertEqual(values['us_per_light_batch'], 60)
        self.assertEqual(values['us_per_draw'], 3)
        with self.assertRaises(ValueError):
            profile({0: late, 1: early})

    def test_missing_timers_are_not_zero_cost(self):
        self.assertIsNone(profile({}))
        report = profile({0: dict(match_tick='1800', match_plants='off')})
        self.assertIsNone(report['us_per_step']['advance'])
        self.assertIsNone(report['us_per_draw'])
