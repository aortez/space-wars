"""Contract checks for kiosk systemd watchdog, escalation, and trial-boot safety (#1282)."""

import os
from pathlib import Path
import stat
import subprocess
import tempfile
import unittest

YOCTO = Path(__file__).resolve().parents[1]
RECIPE_DIR = YOCTO / "meta-spacewars/recipes-spacewars/spacewars"
FILES = RECIPE_DIR / "files"


class KioskWatchdogContractTest(unittest.TestCase):
    def test_kiosk_service_enables_notify_watchdog_restart_always_and_escalation(self):
        unit = (FILES / "spacewars-kiosk.service").read_text(encoding="utf-8")
        for expected in (
            "Type=notify",
            "WatchdogSec=60s",
            "Restart=always",
            "RestartSec=2",
            "StartLimitIntervalSec=300",
            "StartLimitBurst=5",
            "OnFailure=spacewars-kiosk-escalate.service",
            "NoNewPrivileges=true",
        ):
            self.assertIn(expected, unit)
        self.assertNotIn("Restart=on-failure", unit)

    def test_escalation_unit_is_hardened_and_never_touches_boot_or_hardware_watchdog(self):
        unit = (FILES / "spacewars-kiosk-escalate.service").read_text(encoding="utf-8")
        directives = "\n".join(
            line for line in unit.splitlines() if not line.lstrip().startswith("#")
        )
        self.assertIn("ExecStart=/usr/bin/engine-os-manager kiosk-escalate", directives)
        self.assertIn("ProtectSystem=strict", directives)
        self.assertIn("DevicePolicy=closed", directives)
        self.assertIn("ReadWritePaths=/data/spacewars-system -/run/spacewars-install", directives)
        self.assertNotIn("/boot", directives)
        self.assertNotIn("/dev/watchdog0", directives)

    def test_no_global_runtime_watchdog_is_enabled_in_yocto_layer(self):
        for path in (YOCTO / "meta-spacewars").rglob("*"):
            if path.is_file():
                text = path.read_text(encoding="utf-8", errors="ignore")
                self.assertNotIn(
                    "RuntimeWatchdogSec",
                    text,
                    f"global RuntimeWatchdogSec must stay disabled in v1 ({path})",
                )

    def test_spacewars_user_has_no_reboot_or_poweroff_sudoers_rule(self):
        for path in (YOCTO / "meta-spacewars").rglob("*sudoers*"):
            if path.is_file():
                text = path.read_text(encoding="utf-8")
                self.assertNotIn("reboot", text)
                self.assertNotIn("poweroff", text)
                self.assertNotIn("shutdown", text)

    def test_recipe_tracks_installs_and_packages_watchdog_units(self):
        recipe = (RECIPE_DIR / "spacewars_git.bb").read_text(encoding="utf-8")
        for asset in (
            "spacewars-kiosk-escalate.service",
            "spacewars-kiosk-watchdog-generator",
        ):
            self.assertGreaterEqual(
                recipe.count(asset),
                5,
                f"expected {asset} in checksums, install, SRC_URI, fast-compat, and FILES",
            )
        self.assertIn(
            "${nonarch_libdir}/systemd/system-generators/spacewars-kiosk-watchdog-generator",
            recipe,
        )

    def test_trial_boot_generator_disables_kiosk_watchdog_only_on_tryboot(self):
        generator = FILES / "spacewars-kiosk-watchdog-generator"
        self.assertTrue(generator.is_file())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            normal_boot = root / "tryboot-normal"
            normal_boot.write_bytes(b"\x00\x00\x00\x00")
            out_normal = root / "out-normal"
            out_normal.mkdir()
            env = {**os.environ, "SPACEWARS_TRYBOOT_PATH": str(normal_boot)}
            subprocess.run(["/bin/sh", str(generator), str(out_normal)], check=True, env=env)
            self.assertEqual(list(out_normal.iterdir()), [])

            trial_boot = root / "tryboot-trial"
            trial_boot.write_bytes(b"\x00\x00\x00\x01")
            out_trial = root / "out-trial"
            out_trial.mkdir()
            env_trial = {**os.environ, "SPACEWARS_TRYBOOT_PATH": str(trial_boot)}
            subprocess.run(["/bin/sh", str(generator), str(out_trial)], check=True, env=env_trial)
            dropin = out_trial / "spacewars-kiosk.service.d/10-trial-boot.conf"
            self.assertTrue(dropin.is_file())
            content = dropin.read_text(encoding="utf-8")
            self.assertIn("WatchdogSec=0", content)
            self.assertIn("StartLimitIntervalSec=0", content)
            self.assertIn("OnFailure=", content)

            # Missing tryboot path leaves normal boot behavior intact without failing.
            out_missing = root / "out-missing"
            out_missing.mkdir()
            env_missing = {**os.environ, "SPACEWARS_TRYBOOT_PATH": str(root / "absent")}
            subprocess.run(["/bin/sh", str(generator), str(out_missing)], check=True, env=env_missing)
            self.assertEqual(list(out_missing.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
