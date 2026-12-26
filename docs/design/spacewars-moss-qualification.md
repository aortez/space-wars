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
screenshots. The controls use identical starting actors and terrain
generation. Use the cut for a matched workload. The bots can make
different decisions as the fights progress.

## Measurements

The [summary tool](../../tools/match-live-summary.py) takes median FPS
and UPS from step 120 to the last in-play poll. Frame interval, simulation
and bot times are the highest rolling p95 in milliseconds. The tissue
column shows the peak population. Plant time sums
tracking, preparation and advance per step. Advance includes light.
Draw time measures scene construction per view. The timers exclude GPU
execution. The desktop uses an 800×600 software raster under Xvfb,
so FPS counts submissions. The three variants of each trial ran
concurrently on separate virtual displays. The workstation also ran
builds, tests and an earlier comparison. Small differences in pacing
can reflect contention. Raw captures stay outside Git in
`mixed-qual-esINIGLL/final/results`.

| Display | Trial | Plants | FPS | UPS | Frame interval | Simulation | Bots | Tissues |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | Off | 59.5 | 60.1 | 31.02 | 16.07 | 15.50 | 0 |
| Desktop | Match | Grass | 59.4 | 60.1 | 29.34 | 17.88 | 17.20 | 42 |
| Desktop | Match | Mixed | 59.5 | 60.1 | 26.44 | 17.69 | 16.61 | 42 |
| Desktop | Cut | Off | 60.3 | 60.3 | 16.87 | 0.55 | 0.01 | 0 |
| Desktop | Cut | Grass | 60.1 | 60.3 | 16.86 | 0.75 | 0.01 | 42 |
| Desktop | Cut | Mixed | 59.5 | 60.4 | 16.81 | 0.78 | 0.01 | 42 |

All six trials reached their time limits without a dropped simulation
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

On the fixed cut, adding moss cost about 38 µs per simulation step and
6 µs per view on average. The highest rolling simulation p95 in the
bot matches reached 17.88 ms. Bot work alone reached 17.20 ms. The
peaks can occur at different times. The timings describe one desktop
trial per setting.

### What survived

Both planted bot matches finished with player one owning all three
planets and 241 deposited cells. With Plants Off the split was one to
two and 115 cells were deposited. The mixed match peaked at 83 loose
cells, grass at 76 and Off at 61. In all three cut trials the same nine
cells were removed and one fragment broke free. Both planted cuts
severed three connections and left three tissues in two clippings.

Final stores include the remaining plant tissue. The columns give
nutrients, water and chemical energy in the plant runtime's units.

| Trial | Plants | Tissues | Attached moss | Retired | Nutrients | Water | Energy |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Match | Grass | 21 | 0 | 21 | 728 | 707 | 0 |
| Match | Mixed | 42 | 13 | 4 | 1,090 | 1,075 | 42 |
| Cut | Grass | 42 | 0 | 0 | 953 | 935 | 0 |
| Cut | Mixed | 42 | 12 | 0 | 974 | 960 | 26 |

### Hardware coverage

The Pi 4 Picade and Pi 5 HyperPixel still need these six trials on the
current ARM build. The [grass measurements](spacewars-plant-qualification.md)
predate mixed plants. Desktop submissions cannot establish KMS frame
pacing on either display.
