#!/usr/bin/env python3
"""Write fresh, matched Spacewars settings for atmosphere, wind, storm or plant checks."""

import argparse
from pathlib import Path

# P1, P2, seconds between Heavy arrivals (zero turns them off), dirt.
PRESETS = {
    "quiet": ("rule-bot", "planner-bot", 0, "round"),
    "storm": ("destination-bot", "value-bot", 1, "weak-angular"),
    "shots": ("human", "human", 0, "round"),
    "repeat": ("recovery-bot", "value-bot", 0, "angular"),
}


PLANT_PRESETS = {
    "match": ("rule-bot", "planner-bot", 0, "round"),
    "cut": ("human", "human", 0, "angular"),
    "recovery": ("human", "human", 0, "angular"),
}


def settings(name, air, plants=None, *, wind=False, storms=False):
    p1, p2, interval, mode = (PLANT_PRESETS if name in PLANT_PRESETS else PRESETS)[name]
    auto = name == "repeat"
    limit = {"match": 600, "cut": 60, "repeat": 12}.get(name, 60)
    seed = 42 if name in ("cut", "recovery") else 7
    climate = 'climate = "mild"\n' if name == "recovery" else ""
    vegetation = "" if plants is None else f"plants = {str(plants).lower()}\n"
    return f'''last_scenario = "spacewars"

[audio]
muted = true

[autostart]
enabled = {str(auto).lower()}
activity = "spacewars-bots"
delay_seconds = 5

[launch]
scenario = "spacewars"
seed = {seed}

[material_combat]
dirt_mode = "{mode}"
loose_dirt = true
mission = "dogfight"
water = true

[material_combat.asteroids]
interval_seconds = {interval}
severity = "heavy"

[spacewars]
player_1_controller = "{p1}"
player_2_controller = "{p2}"
seat_count = 2
player_1_view_height = 320.0
player_2_view_height = 320.0

[spacewars_match]
atmospheres = {str(air).lower()}
wind = {str(wind).lower()}
storms = {str(storms).lower()}
{climate}{vegetation}starfield = "normal"
time_limit_seconds = {limit}

[video]
fullscreen = true
show_fps = false
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new staging directory")
    pairing = parser.add_mutually_exclusive_group()
    pairing.add_argument("--plants", action="store_true", help="pair Plants with calm air")
    pairing.add_argument("--wind", action="store_true", help="pair Wind with air and plants on")
    pairing.add_argument("--storms", action="store_true", help="pair Storms with wind, water and plants on")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    for name in (PLANT_PRESETS if args.plants else PRESETS):
        for enabled in (False, True):
            tag = name + ("-on" if enabled else "-off")
            if args.storms:
                tag = "weather-" + tag
                text = settings(name, True, True, wind=True, storms=enabled)
            elif args.wind:
                tag = "wind-" + tag
                text = settings(name, True, True, wind=enabled)
            elif args.plants:
                text = settings(name, True, enabled)
            else:
                text = settings(name, enabled)
            (args.output / f"{tag}.toml").write_text(text, encoding="utf-8")
    if args.plants:
        # Identical settings. The qualification build alone can suppress moss.
        for name in ("match", "cut"):
            (args.output / f"{name}-grass.toml").write_text(
                settings(name, True, True), encoding="utf-8")
        (args.output / "match-missing.toml").write_text(settings("match", True), encoding="utf-8")


if __name__ == "__main__":
    main()
