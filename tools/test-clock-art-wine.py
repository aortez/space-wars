#!/usr/bin/env python3
"""Exercise the packaged Clock art launcher on a private Wine desktop."""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

from PIL import Image, ImageChops
from Xlib import X, display, error, protocol
from Xlib.ext import xtest

POSES = {
    "duck.png": (13, 8),
    "crow.png": (14, 11),
    "crow-peck.png": (14, 11),
    "magpie.png": (18, 12),
    "magpie-peck.png": (18, 12),
    "neon-tetra.png": (20, 10),
    "zebra-danio.png": (20, 10),
    "corydoras.png": (20, 10),
    "spider.png": (14, 12),
    "spaceling.png": (12, 20),
    "sheep.png": (20, 12),
}


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def unpack(package, destination):
    """Check the shipped drawings before the studio can fill in missing ones."""
    drawings = destination / "Clock Art"
    drawings.mkdir(parents=True)
    with zipfile.ZipFile(package) as archive:
        members = {n.replace("\\", "/"): n for n in archive.namelist()}
        poses = {f"Clock Art/{name}" for name in POSES}
        check(
            {n for n in members if n.endswith(".png") and n.startswith("Clock Art/")} == poses,
            f"Expected all {len(POSES)} Clock Art PNGs in the ZIP",
        )
        for name in ("clock-art.cmd", "engine-client.exe", *poses):
            check(name in members, f"Missing {name} in the ZIP")
            with archive.open(members[name]) as src, (destination / name).open("xb") as dst:
                shutil.copyfileobj(src, dst)
    for name, dimensions in POSES.items():
        with Image.open(drawings / name) as png:
            check(
                png.format == "PNG" and png.size == dimensions and png.mode == "RGBA",
                f"Wrong format for {name}",
            )
            png.verify()


def wait_for(probe, description, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = probe()
        if result:
            return result
        time.sleep(0.12)
    raise RuntimeError(f"Timed out waiting for {description}")


def find_window(desktop, process):
    check(process.poll() is None, "Launcher exited before the studio opened")
    for window in desktop.screen().root.query_tree().children:
        try:
            if window.get_attributes().map_state != X.IsViewable:
                continue
            title = window.get_full_property(desktop.intern_atom("_NET_WM_NAME"), X.AnyPropertyType)
        except error.BadWindow:
            # Wine can close a transient window between the two X requests.
            continue
        if title and b"Art Studio" in title.value:
            return window


def grab(window):
    size = window.get_geometry()
    pixels = window.get_image(0, 0, size.width, size.height, X.ZPixmap, 0xFFFFFFFF)
    return Image.frombytes("RGB", (size.width, size.height), pixels.data, "raw", "BGRX")


def click(desktop, window, x, y):
    rect = window.get_geometry()
    xtest.fake_input(desktop, X.MotionNotify, x=rect.x + x, y=rect.y + y)
    xtest.fake_input(desktop, X.ButtonPress, 1)
    xtest.fake_input(desktop, X.ButtonRelease, 1)
    desktop.sync()


def close_window(desktop, window, process):
    message = protocol.event.ClientMessage(
        window=window,
        client_type=desktop.intern_atom("WM_PROTOCOLS"),
        data=(32, [desktop.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]),
    )
    window.send_event(message)
    desktop.flush()
    check(process.wait(timeout=12) == 0, "Studio did not exit cleanly")

    # Wine can return from cmd before X11 retires the old window. Don't let
    # the next launch attach to it while it still has the Art Studio title.
    def closed():
        try:
            return window.get_attributes().map_state != X.IsViewable
        except error.BadWindow:
            return True

    wait_for(closed, "the previous Art Studio window to close")


def capture(window, output, name, matches, timeout=10):
    def probe():
        shot = grab(window)
        return shot if matches(shot) else None

    try:
        shot = wait_for(probe, name, timeout)
    except RuntimeError:
        grab(window).save(output / "failure.png")
        raise
    shot.save(output / (name + ".png"))
    return shot


def changes(before, after, region):
    return ImageChops.difference(before.crop(region), after.crop(region)).getbbox() is not None


def ready(im):
    # Both birds should have ink and a background, regardless of the palette.
    for x in (im.width // 4, im.width * 3 // 4):
        body = im.crop((x - 100, 220, x + 100, im.height - 180))
        if len(body.getcolors(1024) or []) < 2:
            return False
    return True


def exercise(desktop, folder, output, log):
    def launch():
        process = subprocess.Popen(
            ["wine", "cmd", "/c", "clock-art.cmd"], cwd=folder, stdout=log, stderr=log
        )
        window = wait_for(lambda: find_window(desktop, process), "Art Studio", 35)
        return process, window

    process, window = launch()
    # The private desktop has a fixed 96 dpi. Compare regions of the same
    # window to avoid relying on another machine's fonts.
    original = capture(window, output, "original", ready)
    w, h = original.size
    left = (25, 200, w // 2 - 8, h - 152)
    right = (w // 2 + 8, 200, w - 25, h - 152)
    status = (25, h - 91, w - 25, h - 23)
    drawings = folder / "Clock Art"
    check({p.name for p in drawings.glob("*.png")} == POSES.keys(), "Unexpected drawing set")
    duck = drawings / "duck.png"
    with Image.open(duck) as source:
        sample = Image.new("RGBA", source.size, (60, 200, 165, 255))
        sample.putalpha(source.getchannel("A"))
    sample.save(duck)
    good = duck.read_bytes()
    edited = capture(window, output, "edit", lambda im: changes(original, im, right))
    check(not changes(original, edited, left), "The original pane changed with the edit")
    duck.write_bytes(b"unfinished PNG")
    error = capture(window, output, "error", lambda im: changes(edited, im, status))
    check(not changes(edited, error, right), "The malformed save displaced a valid edit")
    duck.write_bytes(good)
    capture(
        window,
        output,
        "recovered",
        lambda im: not changes(edited, im, status) and not changes(edited, im, right),
    )

    previous = edited
    for index, name in enumerate(("crow", "crow-peck", "magpie", "magpie-peck"), 1):
        click(desktop, window, int(18 + (w - 36) * (index + 0.5) / 5), 170)
        previous = capture(
            window,
            output,
            name,
            lambda im, old=previous: all(changes(old, im, area) for area in (left, right, status)),
        )
    # Animate alternates between the standing and pecking magpie.
    click(desktop, window, 32, h - 130)
    standing = capture(
        window,
        output,
        "animation",
        lambda im: changes(previous, im, left) and changes(previous, im, right),
    )
    wait_for(lambda: not changes(previous, grab(window), left), "return to the pecking pose")
    check(not changes(previous, standing, status), "Animating selected a different file")
    click(desktop, window, 32, h - 125)  # Stop the peck animation.
    previous = grab(window)
    groups = {
        name: int(18 + (w - 36) * (index + 0.5) / 5)
        for index, name in enumerate(("neon-tetra", "spider", "spaceling", "sheep"), 1)
    }
    for index, name in enumerate(("neon-tetra", "zebra-danio", "corydoras", "spider", "spaceling", "sheep")):
        if name in groups:
            click(desktop, window, groups[name], 118)
        else:
            click(desktop, window, int(18 + (w - 36) * (index + 0.5) / 3), 170)
        previous = capture(
            window, output, name,
            lambda im, old=previous: all(changes(old, im, area) for area in (left, right, status)),
        )
        if name in groups:
            click(desktop, window, w * 5 // 8, h - 125)  # Turn, hang, fly or tuck.
            alternate = capture(
                window, output, name + "-alternate",
                lambda im: changes(previous, im, left) and changes(previous, im, right),
            )
            click(desktop, window, 32, h - 125)
            capture(
                window, output, name + "-moving",
                lambda im: changes(alternate, im, left) and changes(alternate, im, right),
            )
            click(desktop, window, 32, h - 125)
            click(desktop, window, w * 5 // 8, h - 125)
            wait_for(lambda: not changes(previous, grab(window), left), "neutral pose")
    close_window(desktop, window, process)

    missing = drawings / "crow.png"
    crow = missing.read_bytes()
    missing.unlink()
    process, window = launch()
    capture(window, output, "reopened", lambda im: not changes(edited, im, right))
    check(duck.read_bytes() == good, "Reopening replaced the edited PNG")
    check(missing.read_bytes() == crow, "Reopening did not recreate the missing pose")

    # The shortcut and the launcher share one game window. Look near the
    # floor for the custom body, away from the comparison pane and tabs.
    def duck_color(im, color):
        floor = im.crop((0, h * 3 // 4, w, h))
        return sum(n for n, rgb in floor.getcolors(w * h) if rgb == color) > 30

    click(desktop, window, w - 190, 44)
    capture(window, output, "in-clock", lambda im: duck_color(im, (60, 200, 165)))
    live = Image.new("RGBA", sample.size, (240, 40, 190, 255))
    live.putalpha(sample.getchannel("A"))
    live.save(duck)
    capture(window, output, "live-edit", lambda im: duck_color(im, (240, 40, 190)))
    close_window(desktop, window, process)

    # Keep the original silhouettes and use test colors absent from the room.
    # A spotlight warms the spider, so allow a range of saturated pinks.
    def colored(im, pink, minimum=56):
        def match(rgb):
            r, g, b = rgb
            if pink:
                return r >= 235 and g < 130 and b > 200
            return r < 145 and g >= 238 and 40 <= b <= 132
        return sum(n for n, rgb in im.getcolors(w * h) if match(rgb)) >= minimum

    for name, x in groups.items():
        path = drawings / (name + ".png")
        with Image.open(path) as source:
            alpha = source.getchannel("A")

        def repaint(rgb):
            fixture = Image.new("RGBA", alpha.size, (*rgb, 255))
            fixture.putalpha(alpha)
            fixture.save(path)

        repaint((240, 12, 225))
        process, window = launch()
        wait_for(lambda: ready(grab(window)), "Studio")
        click(desktop, window, x, 118)
        capture(window, output, name + "-edited", lambda im: colored(im.crop(right), True))
        click(desktop, window, w - 190, 40)
        # Wait for the actual game window and, for Aquarium, rising water.
        def in_clock(im, pink):
            # Keep the multicolor string lights and the hatch out of the
            # sample. A reload must also remove the previous body color.
            field = im.crop((5, 108, w - 5, h - 8))
            # Following the pilot should reveal much more than the few
            # pixels the full room would show at the same resolution.
            minimum = 500 if name == "spaceling" else 56
            return (im.getpixel((18, 28)) != original.getpixel((18, 28))
                    and colored(field, pink, minimum)
                    and (pink or not colored(field, True, minimum)))
        capture(window, output, name + "-playing", lambda im: in_clock(im, True), 45)
        repaint((22, 248, 45))
        capture(window, output, name + "-reloaded", lambda im: in_clock(im, False))
        close_window(desktop, window, process)


def run(package, output):
    server = shutil.which("wineserver") or next(
        (
            p
            for p in ("/usr/lib/x86_64-linux-gnu/wine/wineserver", "/usr/lib/wine/wineserver")
            if os.access(p, os.X_OK)
        ),
        None,
    )
    check(server, "Missing wineserver")
    folder = Path(os.environ["WINEPREFIX"]) / "drive_c" / "Art Studio"
    desktop = display.Display()
    with (output / "wine.log").open("wb") as log:
        try:
            subprocess.run(["wineboot", "--init"], stdout=log, stderr=log, timeout=60, check=True)
            fonts = folder.parent / "windows" / "Fonts"
            for relative in (
                "dejavu/DejaVuSans.ttf",
                "msttcorefonts/Arial.ttf",
                "msttcorefonts/Arial_Bold.ttf",
            ):
                font = Path("/usr/share/fonts/truetype") / relative
                if font.is_file() and not (fonts / font.name).exists():
                    (fonts / font.name).symlink_to(font)
            unpack(package, folder)
            exercise(desktop, folder, output, log)
        finally:
            # WINEPREFIX belongs exclusively to this invocation.
            subprocess.run([server, "-k"], stdout=log, stderr=log, timeout=10, check=False)
            subprocess.run([server, "-w"], stdout=log, stderr=log, timeout=15, check=True)
            desktop.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zip", type=Path, help="Trusted windows-client.zip")
    parser.add_argument("--output", type=Path, help="New directory for captures and Wine log")
    parser.add_argument("--xvfb", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    check(args.zip.is_file(), f"Missing ZIP {args.zip}")
    if not args.xvfb:
        # Xvfb's zero refresh rate with RANDR breaks the Windows frame timer.
        os.execvp(
            "xvfb-run",
            [
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1280x860x24 -dpi 96 -extension RANDR",
                sys.executable,
                __file__,
                "--xvfb",
                *sys.argv[1:],
            ],
        )
    if args.output:
        args.output.mkdir(parents=True)
        output = args.output.resolve()
    else:
        output = Path(tempfile.mkdtemp(prefix="clock-art-results-"))
    print(f"Captures and log in {output}", flush=True)
    with tempfile.TemporaryDirectory(prefix="clock-wine-") as work:
        os.environ.update(
            WINEPREFIX=str(Path(work) / "wine"),
            WINEDEBUG="-all",
            WINEDLLOVERRIDES="winemenubuilder.exe=d;mscoree,mshtml=",
        )
        run(args.zip, output)
    print("PASS: packaged PNGs, reload, bad save, recovery, all poses, animation, reopen and live Clock edits")


if __name__ == "__main__":
    main()
