"""Keep one flashed image bootable from a USB disk or the Pi's card slot."""
import re
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RECIPE = ROOT / "yocto/meta-spacewars/recipes-core/images/spacewars-image.bb"


class BootMediumTest(unittest.TestCase):
    def setUp(self):
        self.recipe = RECIPE.read_text()
        self.mount = re.search(r"boot\.mount << 'EOF'\n(.*?)\nEOF", self.recipe, re.S).group(1)

    def test_flashed_root_keeps_device_names_out_of_its_fstab(self):
        # wic would mount /boot and /data from /dev/sda1 and /dev/sda4. A card
        # boot then waits for /dev/sda4 and stops in emergency mode.
        self.assertIn('WIC_CREATE_EXTRA_ARGS:append = " --no-fstab-update"', self.recipe)
        self.assertIn("What=/dev/disk/by-label/boot", self.mount)

    def test_image_installs_the_fat_checker(self):
        packages = re.findall(r'IMAGE_INSTALL:append = "([^"]*)"', self.recipe)
        self.assertIn("dosfstools", " ".join(packages).split())

    @unittest.skipUnless(shutil.which("systemd-escape"), "requires systemd-escape")
    def test_boot_mount_waits_for_fsck_on_its_own_device(self):
        device = re.search(r"^What=(.+)$", self.mount, re.M).group(1)
        check = subprocess.check_output(
            ["systemd-escape", "--path", "--template=systemd-fsck@.service", device],
            text=True,
        ).strip()
        for directive in ("Requires", "After"):
            units = re.findall(rf"^{directive}=(.+)$", self.mount, re.M)
            self.assertIn(check, " ".join(units).split(), directive)


if __name__ == "__main__":
    unittest.main()
