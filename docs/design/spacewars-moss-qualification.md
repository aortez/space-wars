# Grass and moss in Spacewars matches (#336)

[Plants (next match)](../spacewars-match.md) defaults to Off. With Plants
On, grass and moss share 42 tissue slots. The [placement and growth
rules](../plants.md#moss-in-material-matches-336) apply to new matches,
rematches and Planetary Start.

| Seed 42 at the start | At the cap, 30 seconds | Two seconds after the cut |
| --- | --- | --- |
| ![Two moss cushions beside three grass shoots](../screenshots/spacewars/match-moss-0-0.png) | ![Moss spreads down the left edge of the ledge](../screenshots/spacewars/match-moss-1800-0.png) | ![Moss on the bank and two shoots on the free fragment](../screenshots/spacewars/match-moss-1920-0.png) |

These are player views with the camera aimed at the same ledge. The
[client test](../../crates/engine-client/src/planetary_moss_visual_tests.rs)
compares immediate and retained rendering at 800×480 and 1024×768.
The two normal match cameras can face away from the plants.

## Placement and damage

Across seeds 0–127 with water and atmospheres, 127 worlds admitted
all three pairs. Seed 23 caught a shoreline case where a grid center was
dry but the projected moss was within half a meter of the water. Placement
now checks both cells at the positions used for drawing and damage.
Seed 79 admitted two rock pairs because both grass
beds faced the service approach. The search allows 522 attempts. The
busiest seed tried 134 sites and rejected 131. All 128 mixed worlds kept the
same terrain cells, grass sites and grass placement refusals as the
same-seed grass control.

| Seed | Grass hash | Mixed hash | Soil pair | Rock pairs | Moss refusals |
| --- | --- | --- | --- | --- | ---: |
| 7 | `fbe4b6f78420c3cc` | `22c9d67dcb947824` | P0 (1, 64) | P0 (138, 98), P1 (196, 84) | 13 |
| 42 | `081e79c4ea4d7100` | `8335b85d0366069d` | P0 (39, 1) | P2 (197, 122), P0 (16, 62) | 30 |

Coordinates identify the first moss cell in each pair in its planet's
grid. Each of the two soil strips converts 14 ordinary rock cells
to soil. Moss converts none. Six new size-one moss cells add 72 units
of each reserve to the grass control's 168. On seed 42 the mixed
population reached 42 tissues including 12 moss cells by second 30.
Every new moss cell cost 20 units each of nutrients, water and energy.

The [match checks](../../scenarios/spacewars/src/surface_sortie/grass/tests/matches.rs)
compare the same three strokes at step 1,800 with loose dirt Off, Round
and Angular. The fixed cut splits the grass side of the bed on planet 0.
The mixed run leaves three tissues in two clippings. A separate mirrored
cut frees the other bank. Both original moss cells ride the fragment with
their stores intact and draw two nutrients and two water each on its next
plant tick. The [damage fixtures](../plants.md#moss-after-a-crater-or-impact-335)
cover loads, weapons, burial, loose grains and cleanup.

## Reproduction

The measurement build was commit `12eb7b9cd1c700267c48ceb59d3c611cb8f6666a`,
tree `b46d61b40372a096f125159a904a5e15ff95b52b`, using Rust 1.100.1.
After #1182 merged, the rebase onto `207d69dd` produced the identical
tree at `178d609e`.
The desktop CI profile produced client and CLI SHA-256 prefixes
`40c16495646e8cf3` and `8430e0c11de9fdf5`. The Yocto AArch64 build
used `pi-kiosk-gpu` and `plant-qualification`, optimization level 3, thin
LTO, four codegen units and no final debug information. Its prefixes
were `bb88abd43b7b0a5b` and `a5ceeab0de5064cc`.

```sh
out=$(mktemp -d)
cargo test --locked --profile ci -p scenario-spacewars --features terrain-recovery,plant-qualification --lib surface_sortie::grass -- --nocapture
SPACEWARS_MOSS_ARTIFACTS="$out/images" cargo test --locked --profile ci -p engine-client --features plant-qualification --bin engine-client -- planetary_moss_visual_tests
xvfb-run -a -s "-screen 0 1280x1024x24" cargo test --locked --profile ci -p engine-client --features plant-qualification --test ui_control_functional -- --ignored --test-threads=1 normal_spacewars_new_worlds_rematches_and_relaunch_preserve_settings autostart_bot_matches_use_match_results_repeat_fresh_worlds_and_preserve_humans
python3 -B -m unittest tools.tests.test_plant_qualification
python3 tools/atmosphere-presets.py --plants "$out/presets"
```

The first test runs the full placement survey. Set
`SPACEWARS_MATCH_MOSS_FRAMES="$out/ledge"` for the client test to save
the close-up at five frames per simulated second until the cut, then
at 60 frames per simulated second for two seconds.

Use the [displayed run procedure](spacewars-plant-qualification.md#displayed-measurements)
with three presets per seed. `-off` leaves Plants Off, `-grass` and
`-on` have identical Plants On settings. For `-grass` only, set
`SPACEWARS_PLANT_GRASS_ONLY=1` in the qualification build. The
[capture script](../../tools/match-live-capture.sh) sets this variable
on KMS and verifies the admitted species. It also requests the fixed
edit for `cut-*`. The shipping build has no grass-only switch.

A separate six-second desktop launch with `match-missing.toml` reported
`match_plants=off` throughout play. The settings tests cover pointer,
keyboard and controller input, relaunch and repeated automatic matches. In the
[host test](../../crates/engine-client/src/host.rs), changing the saved
choice leaves the live world intact. The next new match or rematch
uses it. Pausing, cloning or viewing a world does not advance plant
time. The measured rounds below kept the saved and active choices
identical throughout.

Both players have 320 m views with water, normal stars and atmospheres.
Asteroid arrivals are off. `match-*` uses Rule and Planner bots on seed 7
with Round dirt for 600 seconds. `cut-*` uses two idle human seats on
seed 42 with Angular dirt for 60 seconds. Each run starts a fresh client
with isolated settings, the normal simulation worker and no in-play
screenshots. The starting actors, ore and planet shapes match across
all three settings. The two planted variants share the same soil beds.
Use the cut for a matched workload. The bots can make different decisions
as the fights progress.

## How to read the measurements

The [summary tool](../../tools/match-live-summary.py) takes median FPS
and UPS from step 120 to the last in-play poll. Frame interval, simulation
and bot times are the highest rolling p95 in milliseconds. The tissue
column shows the peak population. Plant time sums
tracking, preparation and advance per step. Advance includes light.
Draw time measures scene construction per view. The timers exclude GPU
execution. Raw captures stay outside Git in
`mixed-qual-esINIGLL/final/results`.

The Pi 4 Picade used a 1024×768 display and the Pi 5 HyperPixel an
800×480 display. Both ran the same AArch64 binaries with the ondemand
governor and the retained `linuxkms-femtovg` GPU renderer. Each Pi ran
one trial at a time. The Pi 4 ran the cuts in Off, grass, mixed order
and reversed that order for the bot matches. The Pi 5 did the opposite.
The installed kiosk restarted between trials. The capture script read
KMS traces throughout play and took a screenshot only after each round.

The desktop uses an 800×600 software raster under Xvfb,
so FPS counts submissions. The three variants of each trial ran
concurrently on separate virtual displays. The workstation also ran
builds, tests and an earlier comparison. Small differences in pacing
can reflect contention.

## Match and cut results

| Display | Trial | Plants | FPS | UPS | Frame interval | Simulation | Bots | Tissues |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | Off | 59.5 | 60.1 | 31.02 | 16.07 | 15.50 | 0 |
| Desktop | Match | Grass | 59.4 | 60.1 | 29.34 | 17.88 | 17.20 | 42 |
| Desktop | Match | Mixed | 59.5 | 60.1 | 26.44 | 17.69 | 16.61 | 42 |
| Desktop | Cut | Off | 60.3 | 60.3 | 16.87 | 0.55 | 0.01 | 0 |
| Desktop | Cut | Grass | 60.1 | 60.3 | 16.86 | 0.75 | 0.01 | 42 |
| Desktop | Cut | Mixed | 59.5 | 60.4 | 16.81 | 0.78 | 0.01 | 42 |
| Pi 4 | Match | Off | 59.0 | 60.0 | 31.59 | 31.67 | 28.98 | 0 |
| Pi 4 | Match | Grass | 56.1 | 60.0 | 28.40 | 33.79 | 29.70 | 42 |
| Pi 4 | Match | Mixed | 56.0 | 60.0 | 28.98 | 32.22 | 29.21 | 42 |
| Pi 4 | Cut | Off | 60.0 | 60.0 | 21.65 | 3.66 | 0.02 | 0 |
| Pi 4 | Cut | Grass | 60.0 | 60.0 | 19.12 | 4.61 | 0.02 | 42 |
| Pi 4 | Cut | Mixed | 60.0 | 60.0 | 29.20 | 4.83 | 0.02 | 42 |
| Pi 5 | Match | Off | 60.1 | 60.1 | 18.86 | 14.20 | 12.97 | 0 |
| Pi 5 | Match | Grass | 60.1 | 60.1 | 17.34 | 14.04 | 12.60 | 42 |
| Pi 5 | Match | Mixed | 60.1 | 60.1 | 16.90 | 14.86 | 13.61 | 42 |
| Pi 5 | Cut | Off | 60.1 | 60.2 | 16.74 | 1.39 | 0.00 | 0 |
| Pi 5 | Cut | Grass | 59.5 | 60.1 | 16.73 | 1.68 | 0.00 | 42 |
| Pi 5 | Cut | Mixed | 60.1 | 60.1 | 16.71 | 1.81 | 0.01 | 42 |

All 18 trials reached their time limits without a dropped simulation
backlog. Plants Off reported no plant counters. The planted matches
completed 36,000 steps and 600 light batches each. The cut trials ran
3,600 steps and 60 batches each with plants. No light batch, contact
or damage ray was rejected. No plant kept a stale support.

### Plant cost

Times below are in microseconds. Track, prepare, advance and total
are averages per simulation step. Peak step is the highest single
combined sample. Light measures each batch separately and is already
included in advance.

| Display | Trial | Plants | Track | Prepare | Advance | Total | Light per batch | Draw per view | Peak step |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | Grass | 12.0 | 93.0 | 42.6 | 147.5 | 636.5 | 7.2 | 12138 |
| Desktop | Match | Mixed | 12.0 | 115.9 | 57.9 | 185.8 | 799.7 | 14.7 | 6231 |
| Desktop | Cut | Grass | 7.7 | 86.5 | 35.5 | 129.7 | 527.0 | 6.4 | 1252 |
| Desktop | Cut | Mixed | 9.7 | 105.5 | 52.5 | 167.7 | 715.4 | 12.4 | 1706 |
| Pi 4 | Match | Grass | 36.7 | 305.6 | 194.5 | 536.8 | 2680.4 | 37.1 | 9238 |
| Pi 4 | Match | Mixed | 43.1 | 372.1 | 267.4 | 682.5 | 3570.3 | 83.4 | 15065 |
| Pi 4 | Cut | Grass | 32.4 | 328.4 | 221.4 | 582.2 | 3280.3 | 40.9 | 8640 |
| Pi 4 | Cut | Mixed | 37.0 | 372.7 | 310.8 | 720.5 | 4445.6 | 89.1 | 9715 |
| Pi 5 | Match | Grass | 13.3 | 120.1 | 78.4 | 211.8 | 1265.7 | 11.4 | 3848 |
| Pi 5 | Match | Mixed | 16.8 | 144.6 | 103.6 | 265.1 | 1526.5 | 26.3 | 3837 |
| Pi 5 | Cut | Grass | 10.5 | 122.9 | 67.1 | 200.5 | 1061.9 | 10.2 | 2434 |
| Pi 5 | Cut | Mixed | 11.5 | 146.3 | 105.9 | 263.8 | 1624.4 | 26.7 | 3196 |

On the fixed cut, adding moss to grass cost about 38 µs per step on
desktop, 138 µs on Pi 4 and 63 µs on Pi 5. Scene construction increased
by 6, 48 and 17 µs per view respectively. These are averages from one
trial per setting on each device. The slowest individual plant step
also includes any time the worker was waiting to run.

### What survived

On all three machines player one finished both planted matches with
all three planets. The terrain received 241 deposited cells in each
match. With Plants Off the split was one to two and the terrain
received 115 cells. The sampled peak
number of loose cells ranged from 76 to 83 with plants and was 61 with
Plants Off.

In every cut the same nine cells were removed and one fragment broke
free. With grass alone or both species, three connections broke and
three tissues ended up in two clippings. In each mixed cut all 12
moss cells stayed attached. A separate test shows what happens when
the opposite bank breaks away, carrying the moss with it.

The final counts and stores below matched across the desktop and both
Pis. Stores are totals across all remaining tissue. Energy is chemical
energy in the plant runtime's units.

| Trial | Plants | Tissues | Attached moss | Retired | Nutrients | Water | Energy |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Match | Grass | 21 | 0 | 21 | 728 | 707 | 0 |
| Match | Mixed | 42 | 13 | 4 | 1,090 | 1,075 | 42 |
| Cut | Grass | 42 | 0 | 0 | 953 | 935 | 0 |
| Cut | Mixed | 42 | 12 | 0 | 974 | 960 | 26 |

### Display pacing

The KMS traces count completed page flips. Each percentage is the
share of consecutive flips separated by exactly one display refresh.

| Display | Trial | Off | Grass | Mixed |
| --- | --- | ---: | ---: | ---: |
| Pi 4 | Match | 97.17% | 88.90% | 86.91% |
| Pi 4 | Cut | 99.54% | 99.16% | 98.71% |
| Pi 5 | Match | 99.82% | 99.85% | 99.84% |
| Pi 5 | Cut | 99.86% | 99.58% | 99.87% |

On the Pi 4 the mixed cut reached its highest rolling frame interval
p95 at six seconds, before the edit at 30 seconds. Two of 45 in-play
polls exceeded 20 ms. Across 2,858 traced intervals, 37 took two
refreshes and the rest took one.

On the Pi 4 all three bot matches started at a median 58 FPS over the
first 150 seconds. Over the final 150 seconds the medians were 60.0
with Plants Off, 49.8 with grass and 48.05 with both species. All three
held 60 simulation updates per second. The median number of GL draw
calls per picture rose from 47 to 267 in both planted matches and
from 47 to 55 with Plants Off. The comparisons include changes in
camera views, debris and combat. Use the fixed cut to compare the
cost of adding moss under the same inputs.

The Pi 5 held a median 60.1 FPS over the final 150 seconds in all three
matches. Neither Pi reported undervoltage. The highest temperatures were
72.1 °C on the Pi 4 and 51.8 °C on the Pi 5. Throttling flags were
unavailable. The tests used temporary builds and isolated settings.
Both kiosks returned to Clock with the installed client and settings
hashes unchanged.
