#!/usr/bin/env python3
"""Write fresh, paired Spacewars settings for atmosphere qualification (#435)."""

import argparse
from pathlib import Path

# P1, P2, seconds between Heavy arrivals (zero turns them off), dirt.
PRESETS = {
    "quiet": ("rule-bot", "planner-bot", 0, "round"),
    "storm": ("destination-bot", "value-bot", 1, "weak-angular"),
    "shots": ("human", "human", 0, "round"),
    "repeat": ("recovery-bot", "value-bot", 0, "angular"),
}


def settings(name, air):
    p1, p2, interval, mode = PRESETS[name]
    auto = name == "repeat"
    limit = 12 if auto else 60
    return f'''last_scenario = "spacewars"

[audio]
muted = true

[autostart]
enabled = {str(auto).lower()}
activity = "spacewars-bots"
delay_seconds = 5

[launch]
scenario = "spacewars"
seed = 7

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
starfield = "normal"
time_limit_seconds = {limit}

[video]
fullscreen = true
show_fps = false
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new staging directory")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    for name in PRESETS:
        for air in (False, True):
            tag = name + ("-on" if air else "-off")
            (args.output / f"{tag}.toml").write_text(settings(name, air), encoding="utf-8")


if __name__ == "__main__":
    main()
