# Grass in Spacewars matches (#304)

**Plants defaults to Off.** Existing settings without a Plants key also
start Off. Turning it on requests up to two small patches on the next
world build. Changing the preference during a round leaves the live soil,
tissues and clock alone. A rematch rebuilds from its seed. A new match
draws a new seed. Rebuilding with Plants Off restores ordinary terrain.

## What to replay

[Generate the presets](../../tools/atmosphere-presets.py) with
`python3 tools/atmosphere-presets.py --plants "$out/presets"`. Both
players have 320 m views. Water, atmospheres and normal stars are on.
No asteroids arrive. Both seats start in ships. Each pair changes only
`spacewars_match.plants`. The missing-key preset uses the match settings
with that key omitted.

| Presets | Seed | Seats | Dirt | Limit | Initial occupied cells | Planted hash |
| --- | ---: | --- | --- | ---: | ---: | --- |
| match-off, match-on, match-missing | 7 | Rule, Planner | Round | 600 s | 61,512 | `fbe4b6f78420c3cc` |
| cut-off, cut-on | 42 | Human, Human, no inputs | Angular | 60 s | 92,351 | `081e79c4ea4d7100` |

Seed 7 admits planets 0 and 1 after 86 refused sites. Seed 42 admits 2
and 0 after 54 refusals. On each admitted planet exactly 14 rock cells
become soil, material 4 with hardness 60. A patch is 7 m across and 2 m
deep. It starts with three size-two roots, two size-one runners and three
size-two shoots. Each patch has 84 units each of nutrients, water and
energy, all tissues at 100 health. At creation no resources have been
collected. The [admission tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/matches.rs)
check seeds 0 through 15 and 42 against the original planets, ore, actors
and garrison. A blocked seed 7 refuses all 600 candidates without
installing any soil, damage records or plant runtime.

The planting version is `5350415253450001`, the shared grass policy
`6772617373000002` and physiology version 3. A new root, runner or shoot
costs 6, 2 or 4 of each resource. Development costs 10 of each per size.
An unobstructed shoot gets 1,000 light, with 250 required locally. After
60 seconds of shade a shoot loses one health per second even if connected.
See [growth, upkeep, recovery and captures](../plants.md#grass-on-a-spacewars-planet-299)
and [material match rules](../plants.md#grass-in-material-matches-303).

Each planet gets at most 4 × 25 × 2 placement attempts. The two patches
share 42 tissue slots including dead tissue and clippings, at most 21
per support. Every 60 physics steps permit one light batch and one growth
intent across the world. Samples age at most 59 steps. The light pass
admits at most 2,048 bodies and 2,048 colliders, with 131,072 shape and
vertex visits and 64 footprint slots. Contacts have 512 visits per step.
Weapon visibility gets 65,536 visits per step. A refused growth site is
an ordinary policy decision. A discarded light batch, contact search
or visibility ray is counted separately.

## Repeatable damage

| Full bed at 30 seconds | Two seconds after the cut |
| --- | --- |
| ![Seven shoots on continuous soil](../screenshots/spacewars/match-before-cut.png) | ![Three shoots on the bank, three on a fragment and one in the gap](../screenshots/spacewars/match-after-cut.png) |

At step 1,800, both runs queue the same three capsule strokes through
planet 0 around cell (36, 2). The control never searches for a planting
site. The first subsequent physics step applies the cut. Nine cells are
removed and a three-column fragment breaks free. The 42-tissue bed
loses three connections, with three detached tissues in two clippings.
The [qualification code](../../scenarios/spacewars/src/surface_sortie/grass/qualification.rs)
requires a separate build feature. The live edit additionally requires
`SPACEWARS_PLANT_CUT=1` for the two-seat seed 42 match.

The [transfer tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/transfer.rs)
follow light on spinning soil with and without camera reads, check
deposition for both grain shapes and repeat excavation on a fragment.
Removing both full rows from a mature Orbit bed leaves all 21 tissues
unattached. Four minutes later all 21 have retired. The remaining
terrain hash stays unchanged and the clippings have no root income.
The same suite covers a clipping resting on fertile soil without rooting.
The [sun tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/sunlight.rs)
cover night recovery, sustained local shadow, an eclipse, a hole through
terrain, invalid sources and exhausted geometry budgets.

[Combat tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/damage_tests.rs)
cover walking, landing, a commanded tank, paid regrowth, laser and shell
pass-through, solid blockers and one terrain cut per hit. Pausing and
drawing between shell steps leaves the trajectory, charged tissue and
hard hit identical to uninterrupted play. At the tissue limit, cloning
with all three cuts pending preserves the result in dirt Off, Round and
Angular. Both sides account for every occupied, loose and removed cell.

## Run the checks

```sh
out=$(mktemp -d)
cargo test --locked --profile ci -p scenario-spacewars --features terrain-recovery,plant-qualification --lib surface_sortie::grass
SPACEWARS_GRASS_ARTIFACTS="$out/frames" cargo test --locked --profile ci -p engine-client --features plant-qualification --bin engine-client -- planetary_grass_visual_tests
xvfb-run -a -s "-screen 0 1280x1024x24" cargo test --locked --profile ci -p engine-client --test ui_control_functional -- --ignored --test-threads=1 normal_spacewars_new_worlds_rematches_and_relaunch_preserve_settings autostart_bot_matches_use_match_results_repeat_fresh_worlds_and_preserve_humans
python3 -B -m unittest tools.tests.test_plant_qualification
```

The [client test](../../crates/engine-client/src/planetary_grass_visual_tests.rs)
follows an intact root beside the cut. Compare `cut-1800-0.png` with
`cut-1801-0.png` and `cut-1920-0.png`. It checks immediate and retained
geometry at 800×480 and 1024×768. These are close-ups. The split-screen
match keeps the ordinary player cameras, which can face away from a bed.

## Displayed measurements

The desktop and ARM binaries came from commit
`29a8c7a2ae1381eff7eeb9b903404384c8d4e11d`, tree
`28966a506ed8c325d5ea37e63ba0610324efd96d`. Desktop SHA-256 prefixes
are `f8064d081a62d7c2` (client) and `1b8cfc459acf6cbd` (CLI).
The Pi client uses the Yocto cross toolchain with `pi-kiosk-gpu`,
`plant-qualification`, optimization level 3, thin LTO, four codegen
units and debug information disabled on the final binary. Its SHA-256
prefix is `904b21f388675bd3`, with `20197eb078f47985` for the CLI.
The shipping client uses fat LTO and one codegen unit.

Build a fresh client and CLI with Rust 1.100.1. Use a separate process
and config directory for each run. The following example is for the
desktop cut. For the normal match use the matching TOML and seed 7
and omit `SPACEWARS_PLANT_CUT`.

```sh
cargo build --locked --profile ci -p engine-client --features engine-client/plant-qualification --bin engine-client -p spacewars-cli --bin spacewars-cli
python3 tools/atmosphere-presets.py --plants "$out/presets"
mkdir "$out/client"
cp "$out/presets/cut-on.toml" "$out/client/settings.toml"
export SPACEWARS_CONTROL_SOCKET="$out/control.sock"
SPACEWARS_AIR_PROFILE=1 SPACEWARS_PLANT_CUT=1 SPACEWARS_MATCH_SIMULATION_WORKER=1 \
  SLINT_BACKEND=winit-software target/ci/engine-client --config-dir "$out/client" \
  --fullscreen --renderer raster --raster-scale 1.0 --seed 42 --ignore-physical-controllers
```

Start Play and sample `target/ci/spacewars-cli --socket "$SPACEWARS_CONTROL_SOCKET" status`
once a second. For KMS use the [capture script](../../tools/match-live-capture.sh)
on a staged copy of the client, CLI and presets with `MATCH_CAPTURE_PRESET`
and `MATCH_CAPTURE_BACKEND` set. Select `worker` and pass the seed and
a wall timeout longer than the round. The script checks the live setting,
seed, renderer and damage. It restores the installed kiosk on exit.
The [summary tool](../../tools/match-live-summary.py) includes the
`plants` section with `--json`. Keep raw runs outside Git.

The [#194 method](https://github.com/aortez/space-wars/issues/194) uses
the same binaries and initial conditions for each pair. Compare the
medians of live FPS and UPS from step 120, excluding game over.
Timing columns use the **highest rolling p95** reported in those polls.
Windows overlap. The frame interval includes time outside the callback.
The plant timers are cumulative CPU-side wall times. Tracking precedes
terrain work. Preparation reconciles supports and sets up damage.
Advance includes failure application, pose updates and the once-per-second
light and physiology work. Light is nested in advance. Drawing measures
scene construction per view. Worker physics, weapon queries, rasterization
and GPU execution are outside those plant timers.
