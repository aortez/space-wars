"""Contract checks for kiosk systemd watchdog, escalation, and trial-boot safety (#1282)."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

YOCTO = Path(__file__).resolve().parents[1]
RECIPE_DIR = YOCTO / "meta-spacewars/recipes-spacewars/spacewars"
FILES = RECIPE_DIR / "files"


def _strip_comments(text: str) -> str:
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))


class KioskWatchdogContractTest(unittest.TestCase):
    def test_base_kiosk_service_is_trial_safe_and_uses_direct_restart_mode(self):
        unit = _strip_comments((FILES / "spacewars-kiosk.service").read_text(encoding="utf-8"))
        for expected in (
            "Type=notify",
            "Restart=always",
            "RestartSec=2",
            "RestartMode=direct",
            "StartLimitIntervalSec=0",
            "NoNewPrivileges=true",
        ):
            self.assertIn(expected, unit)
        for forbidden in (
            "Restart=on-failure",
            "WatchdogSec=",
            "StartLimitBurst=",
            "OnFailure=",
        ):
            self.assertNotIn(forbidden, unit)

    def test_escalation_unit_is_hardened_and_never_touches_boot_or_hardware_watchdog(self):
        unit = _strip_comments(
            (FILES / "spacewars-kiosk-escalate.service").read_text(encoding="utf-8")
        )
        self.assertIn("ExecStart=/usr/bin/engine-os-manager kiosk-escalate", unit)
        self.assertIn("ProtectSystem=strict", unit)
        self.assertIn("DevicePolicy=closed", unit)
        self.assertIn("CapabilityBoundingSet=", unit)
        self.assertNotIn("CAP_SYS_ADMIN", unit)
        self.assertIn("ReadWritePaths=/data/spacewars-system -/run/spacewars-install", unit)
        self.assertNotIn("/boot", unit)
        self.assertNotIn("/dev/watchdog0", unit)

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

    def test_watchdog_generator_enables_escalation_only_on_positive_normal_boot(self):
        generator = FILES / "spacewars-kiosk-watchdog-generator"
        self.assertTrue(generator.is_file())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            # Exact 4-byte normal boot (00000000) generates the normal watchdog drop-in.
            normal_boot = root / "tryboot-normal"
            normal_boot.write_bytes(b"\x00\x00\x00\x00")
            out_normal = root / "out-normal"
            out_normal.mkdir()
            subprocess.run(
                ["/bin/sh", str(generator), str(out_normal)],
                check=True,
                env={**os.environ, "SPACEWARS_TRYBOOT_PATH": str(normal_boot)},
            )
            dropin = out_normal / "spacewars-kiosk.service.d/10-normal-watchdog.conf"
            self.assertTrue(dropin.is_file())
            content = _strip_comments(dropin.read_text(encoding="utf-8"))
            self.assertIn("WatchdogSec=60s", content)
            self.assertIn("StartLimitIntervalSec=600", content)
            self.assertIn("StartLimitBurst=5", content)
            self.assertIn("OnFailure=spacewars-kiosk-escalate.service", content)

            # Trial boot, missing file, truncated bytes, or oversized/malformed bytes
            # MUST leave the base unit trial-safe with NO drop-in.
            cases = {
                "trial": b"\x00\x00\x00\x01",
                "short": b"\x00\x00",
                "oversized": b"\x00\x00\x00\x00\x00",
                "nonzero": b"\x00\x00\x00\x02",
                "missing": None,
            }
            for label, payload in cases.items():
                out = root / f"out-{label}"
                out.mkdir()
                tb_path = root / f"tryboot-{label}"
                if payload is not None:
                    tb_path.write_bytes(payload)
                subprocess.run(
                    ["/bin/sh", str(generator), str(out)],
                    check=True,
                    env={**os.environ, "SPACEWARS_TRYBOOT_PATH": str(tb_path)},
                )
                self.assertEqual(list(out.iterdir()), [], f"case={label}")

    def test_merged_unit_configuration_with_systemd_analyze(self):
        if not shutil.which("systemd-analyze"):
            self.skipTest("systemd-analyze not installed")
        generator = FILES / "spacewars-kiosk-watchdog-generator"
        base_kiosk = (FILES / "spacewars-kiosk.service").read_text(encoding="utf-8")
        base_escalate = (FILES / "spacewars-kiosk-escalate.service").read_text(encoding="utf-8")

        def sanitize_for_verify(text: str) -> str:
            lines = []
            for line in text.splitlines():
                if line.startswith(("Requires=", "Wants=", "After=", "User=", "Group=", "SupplementaryGroups=", "WorkingDirectory=", "EnvironmentFile=")):
                    continue
                if line.startswith("ExecStart="):
                    lines.append("ExecStart=/bin/true")
                    continue
                lines.append(line)
            return "\n".join(lines) + "\n"

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for label, payload, expect_watchdog in (
                ("normal", b"\x00\x00\x00\x00", True),
                ("trial", b"\x00\x00\x00\x01", False),
                ("missing", None, False),
            ):
                unit_dir = root / label
                unit_dir.mkdir()
                (unit_dir / "spacewars-kiosk.service").write_text(
                    sanitize_for_verify(base_kiosk), encoding="utf-8"
                )
                (unit_dir / "spacewars-kiosk-escalate.service").write_text(
                    sanitize_for_verify(base_escalate), encoding="utf-8"
                )
                tb = root / f"tb-{label}"
                if payload is not None:
                    tb.write_bytes(payload)
                subprocess.run(
                    ["/bin/sh", str(generator), str(unit_dir)],
                    check=True,
                    env={**os.environ, "SPACEWARS_TRYBOOT_PATH": str(tb)},
                )
                env = {
                    **os.environ,
                    "SYSTEMD_UNIT_PATH": f"{unit_dir}:",
                    "SYSTEMD_LOG_LEVEL": "debug",
                }
                result = subprocess.run(
                    [
                        "systemd-analyze",
                        "verify",
                        str(unit_dir / "spacewars-kiosk.service"),
                        str(unit_dir / "spacewars-kiosk-escalate.service"),
                    ],
                    capture_output=True,
                    text=True,
                    env=env,
                )
                self.assertEqual(
                    result.returncode,
                    0,
                    f"systemd-analyze verify failed for {label}:\n{result.stdout}\n{result.stderr}",
                )
                combined = result.stdout + "\n" + result.stderr
                if expect_watchdog:
                    self.assertIn("OnFailure: spacewars-kiosk-escalate.service", combined, label)
                    self.assertIn("WatchdogSec: 1min", combined, label)
                else:
                    self.assertNotIn("OnFailure: spacewars-kiosk-escalate.service", combined, label)
                    self.assertNotIn("WatchdogSec: 1min", combined, label)


if __name__ == "__main__":
    unittest.main()
