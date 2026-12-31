"""Keep rootfs-only persistent timezone contracts aligned across Yocto and Rust."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class TimezoneContractTest(unittest.TestCase):
    def test_runtime_localtime_and_default_zone_match_rust_and_tmpfiles(self):
        rust = (ROOT / "crates/engine-os-manager/src/timezone.rs").read_text()
        localtime = re.search(r'pub const RUNTIME_LOCALTIME_PATH: &str = "([^"]+)";', rust).group(1)
        zoneinfo = re.search(r'pub const ZONEINFO_ROOT: &str = "([^"]+)";', rust).group(1)
        default_tz = re.search(r'pub const DEFAULT_TIMEZONE: &str = "([^"]+)";', rust).group(1)
        tmpfiles = (
            ROOT / "yocto/meta-spacewars/recipes-spacewars/spacewars/files/spacewars-install.conf"
        ).read_text()
        run_dir = str(Path(localtime).parent)
        self.assertIn(f"d {run_dir} 0755 root root -", tmpfiles)
        self.assertIn(f"L {localtime} - - - - {zoneinfo}/{default_tz}", tmpfiles)

        unit = (
            ROOT / "yocto/meta-spacewars/recipes-spacewars/spacewars/files/spacewars-system.service"
        ).read_text()
        self.assertIn(f"-{run_dir}", unit)

        recipe = (ROOT / "yocto/meta-spacewars/recipes-core/images/spacewars-image.bb").read_text()
        body = re.search(r"setup_spacewars_timezone\(\) \{(.*?)\n\}", recipe, re.S).group(1)
        self.assertIn(f"ln -s {localtime} ${{IMAGE_ROOTFS}}/etc/localtime", body)
        self.assertIn('ROOTFS_POSTPROCESS_COMMAND:append = " setup_spacewars_timezone;"', recipe)
        for pkg in (
            "tzdata-africa",
            "tzdata-americas",
            "tzdata-asia",
            "tzdata-atlantic",
            "tzdata-australia",
            "tzdata-core",
            "tzdata-europe",
            "tzdata-pacific",
        ):
            self.assertIn(pkg, recipe)

    def test_ota_preserves_persisted_timezone_store(self):
        retire = (ROOT / "crates/engine-ota/src/bootstrap_retire.rs").read_text()
        preserved = re.search(r"const PRESERVED: &\[&str\] = &\[(.*?)\];", retire, re.S).group(1)
        self.assertIn('"timezone"', preserved)


if __name__ == "__main__":
    unittest.main()
