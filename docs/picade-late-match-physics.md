# Picade late-match physics investigation

The latest work, for #194 and #883, runs the match's updates on a simulation
worker, lightens the pictures that the UI thread draws, keeps the worker's
updates in step with the screen and has the bots sense each update ahead of
it. On `sw-picade.local` the worker roughly halved the gaps over 50 ms and all
but ended those over 100 ms. With lighter pictures, a bot match ran at 49
frames a second, against 45–46 with the worker alone and 44 without it. On the
cabinet's later test stack, seed 271828 ran at 57.2 frames a second with the
worker in step with the screen, and at 58.5 with the bots sensing ahead, when
2.5% of the refreshes showed no new picture. Half of those now follow slow UI
frames. See the sections from "Simulation worker for the match — December 5"
on, at the end.

The October follow-up shares compound thickness across the complete physics
step, saving a further 27.6% and 20.4% of physics time in the same two retained
Pi cases. These are isolated headless comparisons against the per-pass cache,
not live FPS measurements. The shipping candidate is now installed on
`sw-picade.local` and passes a five-minute autoplay observation, including a
completed round and automatic restart. Heavy-scene slowdowns remain. See the
whole-step and live follow-ups at the end for method, limits and evidence.
The subsequent terrain-clipping experiment saves 7.5% of lifecycle time in
the first retained case; it is a separate, smaller improvement. The combined
build is now deployed and qualified below under "Combined shipping deployment".
Entries below retain their original experimental baselines and device states.

Reusing compound-shape thickness within each CCD pass reduces physics work by
47.8% and 40.9% in two retained Picade stress cases. Two control/candidate pairs
per case, run in both orders, preserve every measured native state and all
1,144 retained observation checks. The optimized shipping client is deployed
at 1×. The worst retained window still averages 24.519 ms of physics, above the
16.7 ms budget for 60 updates per second.

The initial investigation was separate from #178 and its opt-in recovery
candidate. The final deployment also includes main's #200 selector without
changing saved bot choices. The initial headless investigation used runtime source
unchanged from `ffee5ba`; `e82b2a4` adds the final publication notes. The initial
Rust addition was the read-only `picade_physics_probe` example. Live diagnostic
fields now expose the existing backend counters as described below.

The [CCD qualification receipt](data/picade-ccd-thickness-v1.json) records the
live capture, fixed inputs, candidate source, binary hashes and comparisons.

## Live settings and scope

The Picade is at 1× raster scale, 1024×768. Its saved automatic-match preset is
heavy asteroids every second, Round grains, and 15/4-second combat breaks.
The saved human seat becomes Legacy v9 for automatic play; the second seat
retains Planner v10. `Round` is the original grain mode with strength and
collapse Off, rather than Weak/Round. The recovery candidate is disabled.

Two live samples motivated the investigation:

| Seed | Tick | FPS / UPS | Native physics mean |
| --- | ---: | ---: | ---: |
| `3057324812542282494` | 12,971 | 5.9 / 29.4 | 19.057 ms |
| `1978168328740471875` | 10,736 | 3.6 / 17.8 | 43.893 ms |

The headless probe follows the launcher's initialization, seat order, four-Hz
observation cadence, destination planner and shared work budgets. It uses the
same seed and saved gameplay settings, recording every action and native timer.
It excludes rendering, camera updates and evidence I/O from physics timings.

**These are new retained stress cases, not exact replays of the old live
states.** The original input streams and solver snapshots were not captured.
The first recreation's P2 remains on its mission path near the live sample's
rebuild period; the second recreation is substantially cheaper than its live
sample. The diagnostic uses Rust 1.89 with static host glibc, while the shipping
client uses Yocto Rust 1.94. Compiler/library and host differences have not been
isolated. The exact 43.893 ms live sample remains unpartitioned; CCD dominance
below is measured on the newly retained headless cases.

## Measurements

The kiosk stayed paused while both probes ran sequentially on the Pi. These
are means within each window, not an optimization comparison. Timers are nested:
CCD is part of physics; first-impact search and clamping are parts of CCD.

| Case / window | Physics | CCD | CCD share | Contact narrow phase | Solver |
| --- | ---: | ---: | ---: | ---: | ---: |
| First seed, ticks 12,852–12,971 | 32.888 ms | 23.738 ms | 72.2% | 3.136 ms | 3.889 ms |
| First seed, ticks 9,061–9,180, worst sampled window | 46.237 ms | 35.879 ms | 77.6% | 3.706 ms | 4.165 ms |
| Second seed, ticks 10,617–10,736 | 12.904 ms | 9.729 ms | 75.4% | 1.180 ms | 1.104 ms |

In the worst window, first-impact search averages 18.472 ms and motion clamping
17.326 ms, with three CCD substeps. This does not establish which shape pairs
or tree traversals account for the expensive sweeps. Final contact-pair counts
are not CCD query counts, and do not prove terrain self-collision.

At tick 12,960 of the first case, the world has 253 physics bodies, 128 loose
grains and four fragments. Grain counts remain within the configured capacity.
Both runs pass all conservation, finite-state/cache and speed audits: 14,040
plus 12,000 ticks, with 234 plus 200 audits. This is not evidence of a body leak.
Device temperature samples are retained with the raw logs; every captured CPU
clock sample reads 1.5 GHz. No whole-game FPS improvement is claimed.

The first dynamic probe could not start because the host linker required
`GLIBC_2.43` from the Pi's `libm`. No simulation tick ran in that attempt. The
successful static binary, failed invocation and all source hashes are retained.
The kiosk resumed automatic play afterward, with PID 2429, zero restarts,
unchanged settings bytes and 1× scale. A later read confirms ticks advancing.

## Initial probe reproduction

The [compact receipt](data/picade-late-match-physics-v1.json) records timings,
populations, checksums, exact configuration and compiler limitations. Full input
and cost traces are retained in `spacewars-handoffs/picade-physics-20261011`.
Use a fresh output directory with the frozen static binary on the Picade:

```sh
./probe --seed 3057324812542282494 --ticks 14040 --out retained-seed-new
./probe --seed 1978168328740471875 --ticks 12000 --out current-seed-new
```

Build the diagnostic with locked dependencies, Rust 1.89, the release profile,
default features and target `aarch64-unknown-linux-gnu`; its target Rust flags
are `-C target-feature=+crt-static`. Strict example Clippy and formatting pass.
No bot defaults, solver limits or historical recovery fixtures change in this
branch.

## Live diagnostic fields

Mission profile version 3 reports Rapier timings and populations in the same
bounded 120-tick window as `mission_world_physics_avg_ms`. It reads the metrics
already copied into each mission sample; it adds no simulation clocks, queries,
or world scans. Reading diagnostics remains observational.

`mission_rapier_ccd_{avg,p95,max}_ms` measures all CCD work. First-impact search
and motion clamping have their own `mission_rapier_ccd_first_impact_*` and
`mission_rapier_ccd_clamping_*` fields. These are nested timings, not additive
to the outer physics timer. `mission_rapier_ccd_samples` explicitly counts
complete CCD measurements. Missing backend timers are excluded from all three
CCD aggregates; no timing fields are emitted when that count is zero. Compare
CCD and physics means directly only when the sample counts match.

Existing broad/narrow-phase, island, solver and update timers are also exposed.
CCD substeps, active/sleeping bodies and contact/candidate populations report
means, maxima and latest values. Contact populations do not count CCD sweeps.
The host FPS/UPS window covers callbacks and can span more simulation ticks.

## Live confirmation and fixed-input diagnosis — October 11

The diagnostic client at `4d383cf` was built with the shipping Yocto toolchain
and deployed at 1×. Twenty samples cover two automatic matches with the saved
heavy/Round settings. All samples have 120 complete CCD measurements. The
slowest sampled physics window, seed `16293239525808771919` at tick 12,056,
averages 15.451 ms of physics and 11.616 ms of CCD (75.2%). Its first-impact
and clamping means are 5.831 and 5.761 ms. The host reports 7.5 FPS / 37.3 UPS,
over its different callback window. This is direct live confirmation of CCD's
large physics share, not a reproduction of the historical 43.893 ms sample.

The fixed-input runner reconstructs seed `3057324812542282494` through tick
9,060, writes the complete native solver snapshot, then examines ticks
9,061–9,180. It uses the original recorded controls, without rerunning bot
decisions. Both ARM and desktop replays match all 153 original per-second
observation hashes; the two hosts also match the 120 native-state hashes in
the measured window. Terrain conservation, finite-state and speed audits pass.

Query instrumentation changes the diagnosis: actual shape casts total only
about 1.16 ms per tick on the Pi, despite roughly 36 ms of CCD. The desktop
prefilter trace records 552,489 candidate-pair thickness checks across the
120 ticks, with 551,280 rejected before a shape cast. Thickness calculation
accounts for 1.421 of 2.539 ms of instrumented desktop CCD time. A compound's
thickness folds over all child shapes each time it is requested.

The candidate caches that exact property for compound colliders within one
first-impact or clamping call. Both calls immutably borrow collider geometry.
Each local cache is discarded on return, so subsequent shape edits, removals,
handle reuse and CCD substeps require no persistent invalidation. Primitive
shapes still use direct property calls. Threshold arithmetic, filtering,
candidate order, casts, substeps and collision response remain unchanged.

## Focused candidate qualification

The Picade comparison uses the same static ARM toolchain and fixed controls,
with query counting disabled in both diagnostic executables. Gameplay remains
paused during the pair. Means for ticks 9,061–9,180:

| Timer | Control | Cached thickness | Reduction |
| --- | ---: | ---: | ---: |
| Native physics | 46.256 ms | 24.287 ms | 47.5% |
| CCD | 35.947 ms | 14.064 ms | 60.9% |
| Whole native scenario step | 51.322 ms | 29.386 ms | 42.7% |

Starting/ending solver snapshots and observations, plus the entire audit log,
are byte-identical. Every measured tick has matching native-state and scenario
hashes and the same CCD substep count. The instrumented desktop comparison
also preserves all prefilter counts and reduces thickness time from 1.421 to
0.322 ms. Instrumented times include measurement overhead.

Two additional 30-second Weak quarry fixtures, Round and Angular, exercise
release, fracture and deposition with replay. Each shape's complete non-timing
output, observation hash and motion hash matches its control. The 157 engine,
576 Spacewars and 19 Scorched tests pass, including moving-ground and compound
sweep regressions. Nine client diagnostic tests and formatting pass. Existing
ignored long tests remain ignored. Strict Clippy is blocked by existing lints
in unchanged code; it reports no new warning locations in this change.

The initial candidate quarry build reused the control artifact from the shared
Cargo target. It was discarded. Vendor source timestamps were refreshed, the
candidate's Rapier compilation was verified in the log, and distinct executable
hashes were checked before the fixture comparisons.

This initial result covered one paired Pi run on one retained Round-heavy
case, with limited additional destruction fixtures. It motivated the repeated
comparison and shipping-client check below. Captured CPU samples read 1.5 GHz;
temperatures range from 71.6°C to 76.0°C during the initial pair, without
exhaustive throttle monitoring.

After that initial qualification, the Picade resumed automatic play at 1×,
PID 3198 with zero service restarts.
Saved settings remain byte-identical. #178 and bot defaults are unchanged.
Full evidence is in `spacewars-handoffs/picade-live-ccd-20261011` and
`spacewars-handoffs/ccd-fixed-input-20261011`; their source worktrees are excluded
from the portable evidence archives.

## Repeated comparisons on both retained matches

Eight fresh runs use the same verified static control and candidate binaries,
with counting disabled. Each case has two pairs with opposite control/candidate
order. The kiosk is paused for these measurements. Table values are the mean
of the two 120-tick window means for each variant:

| Case / window | Control physics | Candidate physics | Reduction | Control CCD | Candidate CCD |
| --- | ---: | ---: | ---: | ---: | ---: |
| First seed, 9,061–9,180 | 46.976 ms | 24.519 ms | 47.8% | 36.536 ms | 14.181 ms |
| Second seed, 7,861–7,980 | 17.095 ms | 10.103 ms | 40.9% | 12.897 ms | 5.945 ms |

The first case's control means range from 46.839 to 47.112 ms and candidate
means from 24.464 to 24.574 ms. The second case ranges from 16.961 to 17.230 ms
for control and 10.066 to 10.140 ms for candidate. CCD decreases by 61.2% and
53.9%, respectively. These are two repetitions per variant, not a broad
statistical estimate across maps or devices.

Each arm reconstructs the physical world from tick zero using frozen actions.
Across 68,640 replayed ticks, all 1,144 original per-second observation checks
match and all material audits pass. Each case's four runs have byte-identical
starting/ending native snapshots, starting/ending observations and audit logs.
All 120 per-tick native hashes, observation hashes and CCD substep counts in
each measured window match across every arm. Five-second temperature/frequency
samples range from 72.1°C to 79.4°C; all 169 captured CPU clocks read 1.5 GHz.

The [repeated qualification receipt](data/picade-ccd-qualification-v1.json)
records individual runs and shipping evidence. Full inputs, binaries, outputs,
scripts and build artifacts are retained in
`spacewars-handoffs/ccd-cache-qualification-20261011`. Reproduction instructions
require fresh output directories and separate Cargo target directories per
source variant. The performance PR is stacked on #178 so recovery-policy work
remains separately reviewable.

## Optimized shipping client at 1×

The clean `23b51e9af014` source was built with the Yocto Rust 1.94 toolchain,
without `ccd-diagnostics`, and installed with the compatible fast-update helper.
The client hash is recorded in the receipt. The saved heavy/Round preset and
Legacy/Planner defaults remain byte-identical, including 1× raster scale at
1024×768. The helper verified the new client/CLI pair and retained the previous
binaries for rollback.

Sixty-one read-only samples span 644.3 seconds and four automatic matches.
Fifty-nine samples contain complete 120-tick mission/CCD windows; 57 of these
are from matches still in progress. The performance ranges below exclude
incomplete windows and game-over samples:

| Live metric | Minimum | Median | Maximum |
| --- | ---: | ---: | ---: |
| Host FPS | 4.4 | 16.5 | 58.9 |
| Host UPS | 22.2 | 59.0 | 60.7 |
| Physics window mean | 1.550 ms | 6.759 ms | 31.753 ms |
| CCD window mean | 0.706 ms | 3.805 ms | 16.102 ms |

These are different worlds from the earlier diagnostic deployment, not a
paired live benchmark. Host and mission windows also differ. The ranges do
not establish a live frame-rate improvement. The worst sampled physics window
occurs at tick 11,728 of seed `4933744737834333975`: CCD costs 16.102 ms,
the contact narrow phase 5.580 ms and the solver 6.284 ms. Its mean CCD substep
count is four. Caching removes repeated work but does not eliminate expensive
CCD, contact or solver processing in damaged worlds.

Both bots perform on-foot capture and reboarding, and automatic match turnover
continues. Planner enters escape-pod recovery in seed `8247063650597350487`,
progressing from stabilization to landing. The pilot dies before rebuilding;
the match ends with `PilotDeath` at the sampled tick 10,198. No complete
escape-pod-to-ship rebuild was observed in the sampled interval. This bounded
check exercises recovery attempts without establishing universal recoverability
or changing #178's opt-in recovery policy. Ten-second samples can miss brief
states; their ticks are observation times, not exact event timestamps.

The client remains active as PID 4904 with zero service restarts, and the
retained journal contains no error or panic entry for that process. CPU samples
read 1.5 GHz at 70.1–73.5°C. Early and final screenshots were inspected at
1024×768. The first sampling attempt happened before automatic gameplay started
and had no scenario fields; it is retained separately and excluded from these
results. The successful collector explicitly waits for gameplay.

All seven [CI checks on the runtime source](https://github.com/aortez/space-wars/actions/runs/38108025801)
pass, including the Linux workspace/UI checks, deterministic AI baselines,
experimental recovery, Windows and AArch64 builds. Subsequent report-only
commits do not change that tested runtime source. The performance change is
ready for review separately from #178; the remaining slow live windows and
incomplete recovery observation are limits, not solved problems.

## GPU-default follow-up: residual physics costs — October 11

This is a diagnosis on `ca9b229`, not another optimization or a demonstrated
GPU regression. The installed client, CLI and saved settings remain unchanged.
The additional counters are behind `ccd-diagnostics`; lifecycle clocks also
require an explicit replay measurement. Normal client builds do not collect
them. The fixed-input example now reports terrain subphases and the existing
engine material profiler alongside CCD search, bounds and cache counters.

### Live evidence

Twenty-five read-only samples cover 140 seconds of automatic match
`9286148569070392789`, ticks 24,124–30,084. Median sampled window means are
14.024 ms of physics per tick, including 9.861 ms of CCD, and 3.082 ms of
terrain/body lifecycle work. Rendering consumes 7.706 ms of CPU per display
iteration. The host processes a median 4.975 updates per callback, close to its
five-update catch-up limit. FPS ranges from 6.7 to 14.3; UPS from 33.7 to 56.3.
Host and mission rolling windows cover different ticks, so these are not an
additive decomposition of one frame. The renderer reports V3D and no error.

The live interface cannot export a complete replay of this session. Instead,
the existing two retained input streams are replayed with the new counters;
they remain distinct cases, not exact recreations of this new live window.

### CCD screening is still the expensive part

| Per-tick mean | First retained case | Second retained case |
| --- | ---: | ---: |
| Time-of-impact candidate checks | 4,604.075 | 1,516.283 |
| Rejected by relative motion/thickness | 4,594.000 | 1,498.408 |
| Actual top-level shape sweeps | 10.075 | 17.875 |

The final, more detailed first-case pass suspends the already-paused kiosk
process during replay. With the display workload absent, instrumented CCD
averages 18.249 ms per tick. Its nested thickness checks cost 8.748 ms:

- 1,922.925 compound cache requests include 160.608 misses per tick.
- Those misses visit 24,920.025 immediate child shapes and spend 6.735 ms
  calculating compound thickness. The per-pass cache works, but discards its
  results before the next first-impact/clamping pass, and before the next tick.
- Uncached primitive thickness costs 0.589 ms. The rest of the thickness span
  includes cache access, dispatch and instrumentation overhead.
- Existing-contact lookups cost 1.785 ms and candidate traversal 1.713 ms.
  Swept bounds cost 0.292 ms and BVH updates 0.168 ms.
- Actual nonlinear shape sweeps total 1.146 ms. The compound/compound sweeps
  account for 0.767 ms of that.

These timers nest; do not add them to the outer CCD timer. Detailed collection
has substantial overhead: in the earlier pair, with the paused kiosk still
drawing, physics averages 36.325 ms with collection and 31.592 ms without it.
Even collection-disabled runs retain the diagnostic build's conditional code.
Do not treat instrumented component timings as shipping costs or compare the
suspended final pass to that pair as an optimization result.

### Terrain spikes are predominantly settling/packing

In the isolated first case, lifecycle averages 2.889 ms. Checking and depositing
loose dirt accounts for 2.728 ms, including 0.805 ms building the support graph
and 1.370 ms evaluating packing plans. Added-surface assessment alone accounts
for 0.844 ms. Successful collider synchronization averages only 0.077 ms;
ordinary body reconciliation costs 0.109 ms.

The earlier two instrumented windows contain lifecycle peaks of 23.769 and
24.046 ms. Their worst ticks spend 17.108 and 20.958 ms, respectively, in packing
plans. This distinguishes the sporadic planning/clearance cost from continuously
rebuilding all terrain colliders. Packing, surface assessment, clearance and
commit timers are nested, not independent totals.

### Recommended next experiment

1. Extend geometric-property reuse. Start with sharing compound thickness
   across a complete physics step; consider geometry-lifetime caching with
   explicit reshape/removal invalidation. Translation and rotation alone do
   not change local shape thickness. Preserve exact arithmetic and query order.
2. Investigate a cheap, conservative rejection before the existing-contact
   lookup. Most candidates never reach a shape sweep; do not weaken CCD or
   change collision thresholds to skip this work.
3. Separately reduce packing's added-surface/clearance work and allocation.
   Preserve placement checks, material conservation and the simulation schedule.

The paused GPU client continued to consume roughly one CPU core, so future
isolated physics benchmarks should suspend rendering as well as simulation.
The bounded suspension used a 300-second remote timeout, a resume trap and a
disabled service watchdog check. The same PID resumed autoplay with no restart.
This is a separate idle-rendering follow-up, not a physics optimization.

### Verification and retained evidence

Across four ARM replays (35,520 ticks), all 592 original per-second observation
checks pass. All 480 measured native-state/observation hashes and CCD substep
counts match their retained references. Starting/ending solver snapshots,
observations and audit logs are byte-identical. Terrain conservation, finite
state and speed audits pass. The initial desktop diagnostic also matches all
120 measured native states and 153 observation checks.

The focused suites pass: 157 engine tests plus 583 scenario tests, including
three new measurement-lifecycle tests; one pre-existing engine test is ignored.
The normal, non-diagnostic configuration also compiles. Formatting and diff
checks pass. No gameplay fix, commit, application deployment or PR is part of
this follow-up.

The [measurement receipt](data/picade-residual-physics-v1.json) retains means,
counts, hashes and thermal samples. Full local evidence and replay scripts are
in `target/physics-cost-investigation.wycn2MHN/`. ARM diagnostics use Rust 1.89
with static glibc, not the shipping Yocto toolchain. The initial three replays
leave the paused display rendering; the final pass suspends it and also adds
cache-miss counters. These differences preclude direct speedup claims between
those passes. No setting, installed binary or renderer default changed.

## Whole-step thickness cache — October 11

The pipeline now owns one temporary thickness cache after applying user shape
changes, sharing it across first-impact searches, motion clamping and CCD
substeps. Collider poses change in the loop; local geometry does not. Each
step discards the cache, so edits, removals and handle reuse on the next step
cannot read stale values. Primitive shapes still use direct property queries.
No cache is serialized or retained in `CCDSolver`. The public solver methods
keep their signatures and safe per-call caches for standalone callers.

### Isolated Pi comparison

Both variants use the same Rust 1.89 release/static ARM build settings and
diagnostic feature, with detailed collection **disabled** for timing. The
GPU kiosk is paused and its process suspended during each replay, with a
300-second timeout and resume trap. Unlike the earlier GPU-default diagnosis,
no display workload competes with either variant.

Two runs per variant use control/candidate/candidate/control order for the
first retained case and the reverse order for the second. Means per tick:

| Retained case | Per-pass physics | Whole-step physics | Reduction | Per-pass CCD | Whole-step CCD |
| --- | ---: | ---: | ---: | ---: | ---: |
| First, ticks 9,061–9,180 | 23.402 ms | 16.949 ms | 27.6% | 13.682 ms | 7.257 ms |
| Second, ticks 7,861–7,980 | 9.600 ms | 7.640 ms | 20.4% | 5.657 ms | 3.718 ms |

Physics includes CCD; do not add those columns. Cache construction/destruction
now sits at the step boundary, so the outer physics wall timer is the principal
comparison, not just the narrower CCD timer. Solver, contact narrow-phase and
terrain-lifecycle means remain essentially unchanged in the paired runs.

The first pair's frozen candidate predates moving the optional profiling
attributes from the public wrappers to the internal implementation. The final
source is separately rebuilt and rechecked on that case: 17.010 ms physics,
7.330 ms CCD, with identical states. The second case and final counter runs
use that final-source binary; all binary hashes are retained.

Separate counter captures show what was eliminated in the first case:

- Compound computations fall from 160.608 to 27.067 per tick; immediate child
  visits from 24,920.025 to 4,218.175, roughly 83% less repeated traversal.
- Compound requests remain 1,922.925 per tick. Candidate checks remain
  4,604.075, of which 4,594 are rejected and 10.075 reach top-level shape casts.
- The same candidate ordering, thickness arithmetic, rejection thresholds,
  casts, CCD substep counts and collision response are retained.

Those work counts explain the improvement; collection-enabled timer values
are not used for the speedup calculation. Normal builds omit these diagnostic
clocks entirely. The diagnostic compiler/static libc also differs from the
installed Yocto client, so a live-client deployment check remains necessary.

### Regression checks and remaining work

The new work-count test fails with per-pass caching (five compound calculations
instead of one) and passes with the whole-step cache. It covers disabled CCD,
one/multiple substeps and reset between steps. Another regression exercises
in-place edits, compound/primitive transitions, removal with collider arena
slot reuse, continued collision response and byte-identical snapshot
continuation. Existing moving-ground, compound-sweep and contact tests remain.

The normal physics/scenario library suites pass 1,157 tests with five existing
ignored tests. The diagnostic engine/Spacewars suites pass 742 tests with one
existing ignore. Formatting and diff checks pass. Strict all-target Clippy is
blocked by pre-existing lints in unchanged spaceling and Spacewars code; this
change does not address those unrelated warnings.

Eleven qualified ARM replays cover 94,980 ticks. All 1,583 original observation
checks and 1,320 measured native-state/observation hashes and CCD substep counts
match the retained references. Starting/ending solver snapshots, observations
and audit logs are byte-identical; terrain conservation and finite-state/speed
checks pass. A final-source desktop replay separately matches 153 observations
and 120 measured states. The counter runs also retain identical shape-cast,
tree-node and leaf-query counts.

One additional second-case run completed but was excluded from timing because
the kiosk changed from pause to gameplay at completion. The safety guard
stopped the batch without overwriting that UI state. Its state checks still
match; the complete second-case comparison was repeated after the user
confirmed device availability. No service restart was required.

Accepted-run temperature samples span 69.6–76.0°C. CPU samples read 1.5 GHz,
apart from two 1.4 GHz readings in the first 0.3 seconds of their runs, before
the measured windows. These are samples, not continuous throttling telemetry.
The same installed kiosk PID 451 is active in unpaused autoplay with zero
restarts afterward. Client, CLI and settings hashes are unchanged.

The [whole-step receipt](data/picade-ccd-step-cache-v1.json) includes per-run
means, latency distributions, exact compiler settings, source/binary hashes,
work counts and verification results. Full evidence, frozen binaries, source
copies and comparison scripts are retained outside build caches at
`spacewars-handoffs/ccd-step-cache-20261011`; the working copy is
`target/ccd-step-cache.JmZG0nN5/`. Original action streams remain in
`spacewars-handoffs/ccd-cache-qualification-20261011/inputs`.

Even after the saving, the heavier window still needs about 17 ms for physics
alone, plus lifecycle and host/rendering work. This is not a claim of 60 FPS
or a fix for loose-dirt packing spikes. The live-client check below qualifies
deployment; further hot-path changes need separate, similarly measured tests.

## Shipping-client observation — October 11

Built the normal GPU kiosk recipe with Yocto Rust 1.94, release/fat LTO, and
deployed with `./update.sh --fast --target sw-picade.local --yes`. The extra
`ccd-diagnostics` feature is absent from Rapier, the adapter and the scenario.
All ten candidate source hashes still match the tested headless source.
Client SHA-256 is
`70d1e1086e8656de7dec3810b060945ea1f0c7056e2b36d49ab361cac11b916d`.
The CLI and saved settings hashes are unchanged; no image flash or reboot was
needed. Neither Clock device was changed.

Read-only sampling ran for 300.137 seconds at five-second intervals: 61 total
samples, 57 during active gameplay, two in the launcher and two on the result
screen. Seed `3706749222645332783` completed at tick 12,706; autoplay then
started seed `3972511307554219699`, reaching tick 2,912 before sampling ended.
PID 4381 stayed active with zero unexpected service restarts. GPU scene mode
stayed `retained-culled`, with no scene or text errors. The journal contains
no new failure, only the already-present gamepad default-mapping warning.
A screenshot after sampling shows both split-screen views, ships, terrain,
minimaps and HUD rendering normally with V3D direct geometry.

For the 15 active samples at tick 9,000 or later in the first round:

| Reported metric | Median | Sample range |
| --- | ---: | ---: |
| Physics, ms/update | 7.344 | 4.355–11.680 |
| CCD, ms/update (included in physics) | 3.515 | 1.998–5.336 |
| Terrain/lifecycle, ms/update | 4.258 | 2.851–5.873 |
| Drawing CPU, ms/rendered loop | 10.866 | 6.175–14.703 |
| Updates per host callback | 3.425 | 2.183–4.900 |
| FPS | 16.8 | 8.4–27.9 |
| UPS | 53.1 | 41.8–56.8 |

These summarize rolling-window means, not the distribution of all ticks. The
physics window spans 120 updates; rendering/host windows cover their own
iterations. They are not aligned independent totals and must not be added
together. Process CPU is approximately one saturated core in this portion.
All mature-window clock samples read 1.5 GHz, with temperatures 71.6–73.5°C;
these are samples, not continuous throttling telemetry.

This is **not** a before/after performance comparison: the pre-deploy match had
a different seed, tick and geometry. The matched headless replays remain the
evidence for the 20–28% physics saving. The live run confirms successful
deployment and ordinary gameplay progression, not exhaustive correctness or
60 FPS. Exact-state replay checks supply the stronger regression evidence.

The live run also exposes remaining work. At tick 6,400, physics averages
18.992 ms with four CCD substeps: CCD 6.440 ms, contact narrow phase 4.348 ms
and constraint solving 5.916 ms. Terrain/lifecycle is separately 4.788 ms.
Across all active samples, the largest reported lifecycle tick is 38.883 ms.
The earlier instrumented replays attribute similar spikes mainly to dirt
settling/packing, but this shipping sample does not subdivide that timer.
The next experiment should retain the fixed-input/state-equality checks while
reducing that packing work; contact/solver cost and rendering remain distinct
contributors, not effects this cache change claims to eliminate.

The normal match now has a government garrison, which the retained cases
predate. `picade_physics_probe` records in its capture's `config.json` that the
match had one, and `ccd_fixed_input` builds the match with a garrison when the
`config.json` beside the actions it replays says so.

The [live receipt](data/picade-ccd-step-cache-live-v1.json) records the build,
scope and measurements. Raw statuses, process/thermal samples, logs, deployment
output, screenshot, client binary and collector/report scripts are retained at
`spacewars-handoffs/ccd-step-cache-live-20261011/`; working files are in
`target/ccd-live-deploy.VVpDoDmU/`. The candidate remains installed and running
autoplay for further observation. No commit or push was made in this step.

## Terrain clipping scratch — October 11

The CCD optimization and its evidence are committed as `6b9992a`. The next
candidate changes only terrain surface-addition clipping and its tests.
Packing already caches identical alternative tiles; this change reuses the
temporary vertex buffers inside a preview and the piece lists between polygon
subtractions. It still executes the same half-plane arithmetic, deduplication,
area thresholds and ordered clipping/subtraction operations. It does not skip
placement checks, reduce plan budgets, alter material or persist scratch in
simulation state. Preview destruction releases the scratch storage.

### Matched Pi result

The first retained input case, ticks 9,061–9,180, runs twice per variant in
control/candidate/candidate/control order on `sw-picade.local`. Both are Rust
1.89 release/static ARM diagnostic builds with collection **disabled** during
timing. The installed GPU client is paused and suspended with the same bounded
timeout/resume guard. Both controls already include the whole-step CCD cache.

| Cost | Control | Scratch candidate | Reduction |
| --- | ---: | ---: | ---: |
| Mean terrain/lifecycle, ms/tick | 2.851 | 2.637 | 7.5% |
| Lifecycle p95, ms/tick | 9.531 | 8.432 | 11.5% |
| Maximum sampled lifecycle tick, ms | 18.102 | 16.720 | 7.6% |
| Mean complete scenario step, ms/tick | 21.728 | 21.415 | 1.4% |

The controls average 2.849/2.853 ms lifecycle; the candidates 2.640/2.635 ms.
P95 uses nearest rank over the pooled 240 measured ticks per variant. These
are one retained case's timing results, not a live FPS gain, a speedup proven
for every surface/workload, or a fix for the separate 39 ms live lifecycle
spike. Physics and rendering are outside this optimization's scope. The second
retained case is replayed on the workstation for correctness, not a second Pi
speedup claim.

A separate instrumented control/candidate pair attributes the saving to
`packing_surface`: 0.849 to 0.642 ms per tick (about 24% less). Support-graph,
clearance and collider-sync costs remain similar. Material-operation call
counts and CCD work counts are identical. Those clocks include instrumentation
overhead and are not used in the table's speedup calculation.

The timing runs sample 58.9–64.8°C. Each control has a 1.1 GHz reading in the
first 0.3 seconds, before the measured window; all other timing-run clock
samples read 1.5 GHz. These are samples, not continuous throttling telemetry.

### Checks and handoff

The new clipping tests compare every f64 vertex bit and subtraction-piece order
against the original allocating implementation across scales, offsets, empty
and degenerate polygons, thin slivers and sequential inside/outside clips.
Another test verifies reuse of the same two warmed vertex buffers. Existing
surface-area, field-edge, alternative-edit and distance-only cache tests pass.

The normal engine/scenario library suites pass 1,205 tests with five existing
ignores. Diagnostic engine/Spacewars suites pass 742 with one existing ignore.
Strict all-target Clippy for `engine-terrain`, formatting and diff checks pass.
The four timing replays preserve all 612 original observation checks and 480
measured native-state/observation hashes and CCD substep counts. Start/end
snapshots, observations and conservation/finite-state/speed audit logs remain
byte-identical. Both candidate workstation cases also match, covering 286
original observation checks and 240 measured states; a workstation control
replay separately verifies the retained baseline.

Including the two attribution runs, six ARM replays cover 55,080 ticks, 918
original observation checks and 720 measured states/substep counts, all
matching the retained reference. The kiosk resumes unpaused autoplay on the
same PID 416 with zero unexpected restarts and unchanged installed binaries
and settings.

The [scratch receipt](data/picade-terrain-clipping-scratch-v1.json) records the
comparison and the separate instrumented attribution runs. Frozen binaries,
source copies, scripts and raw evidence are retained at
`spacewars-handoffs/terrain-clip-scratch-20261011/`, with working files in
`target/terrain-clip-scratch.mEzCOWNP/`. At the end of this headless
qualification, the clipping candidate is not installed in the kiosk. The
existing CCD-optimized app and settings are preserved; neither Clock device
is changed.

## Combined shipping deployment — October 11

The clipping optimization is committed as `d53f62a`; merge `df0b642` brings in
current main at `a483fa4`. That exact runtime is built with the shipping Yocto
Rust 1.94 release/GPU configuration and deployed using
`./update.sh --fast --target sw-picade.local --yes`. Extra CCD diagnostic
instrumentation is disabled. Both installed executable hashes match the fast
bundle. The saved settings file is byte-identical before/after deployment and
observation; neither `sw-picade-2` nor `spacewars.local` is touched.

A bounded five-minute read-only observation records 61 samples, including 57
active-gameplay samples and two samples of the same result screen. The first
round completes at tick 10,013; the next round starts automatically and reaches
tick 6,720 by the last sample. PID 1636 remains active with zero unexpected
service restarts. Every active sample uses 1×, retained/culled GPU geometry,
and reports no scene or text-cache error. The bounded journal read finds no
new error for that PID, only the existing gamepad default-mapping warning.

This confirms deployment and ordinary round progression, **not an FPS A/B
comparison**. Only three active samples are beyond tick 9,000 in this short
run. Busy periods still slow down; the exact-input headless comparisons above
remain the performance evidence, and the thermal readings are periodic
samples rather than continuous throttling telemetry.

After merging main, the nine engine/scenario library suites pass 1,205 tests
(five existing ignores), the diagnostic engine/Spacewars suites pass 742
(one existing ignore), and client unit tests pass 687 (three existing ignores).
Strict all-target Clippy for `engine-terrain`, formatting and whitespace
checks pass. No workspace-wide Clippy-clean claim is made.

The [combined deployment receipt](data/picade-terrain-clipping-live-v1.json)
records the runtime revision, hashes, tests and observation. Raw statuses,
journal reads, release bundle manifest/binary and bounded collector/check
scripts are retained at `spacewars-handoffs/terrain-clip-live-20261011/`
(working copy `target/terrain-clip-live.JOhhD7pY/`). The optimized app remains
in unpaused autoplay for observation. No further runtime change is included
in this publication step.

## Simulation worker for the match — December 5

For #194 and the first round of #883, the match's updates run on a simulation
worker, as Pizza's do (`docs/pizza-simulation-worker.md`). The UI thread sends
the held controls and the screen's size, and presents each picture the worker
builds. `SPACEWARS_MATCH_SIMULATION_WORKER=0` steps the match on the UI
thread.

### Method

One Yocto build of main at `d44fec18` with the worker ran every run on
`sw-picade.local` (Pi 4 at 1.5 GHz, 1024×768, GPU scene), as the kiosk
service, with the worker switched off or on. Each run was one whole bot match
at the cabinet's saved preset: a value bot against a recovery bot, a
900-second limit, dirt and light asteroids. It started from the launcher's
Play with a fixed seed and ended with the round. `tools/match-live-capture.sh`
read the client's status every second, with the display's flip traces and
each thread's CPU. Runs went off, on, on, off, two minutes apart, at 65–75 °C
with no under-voltage. The runs are kept on the owner's workstation, in
`match-worker-20261205`.

In both seeds' sets, all four runs ended on the same tick with the same
result, the same physics counts and window averages, and final screenshots
identical to the pixel. Samples that two runs took at the same tick hold the
same 36 state fields, wall-clock timings aside.

### Results

| Seed, ticks | Worker | Frames a second | Refreshes without a new picture | Gaps over 50 ms / over 100 ms | UI thread | Whole process |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 12616578969279246616, 15,611 | off | 40.6, 40.1 | 33%, 35% | 525 / 16, 576 / 14 | 93% | 94% |
| | on | 45.7, 44.2 | 24%, 27% | 163 / 1, 173 / 1 | 79–80% | 128% |
| 271828, 26,128 | off | 44.4, 44.2 | 27%, 28% | 655 / 13, 629 / 20 | 94% | 95% |
| | on | 45.1, 44.9 | 25%, 25% | 308 / 0, 314 / 1 | 76% | 122% |

The game ran at real time in every run. Thirteen more matches with the
worker on, one seed each, ran at 42–57 frames a second, with a median of 46.

- The UI thread's own work fell from 21.4 to 16.7 ms a frame (seed 271828,
  traced frames). Gaps over 50 ms fell by half to two-thirds, and those over
  100 ms all but ended.
- The frame rate rose only 1–5 frames a second, because drawing is now the UI
  thread's limit: it took 12.8 ms of the UI thread's 16.7 ms of CPU time a
  frame with the worker, against 10.8 ms without, and the traced frames held
  12% more shapes with the worker. Drawing's wall time, 15.5 and 12.1 ms, also
  counts its wait for the display's previous flip, 2.4 and 1.1 ms.
- Pictures that the worker builds skip the GPU scene's pooled sources, so the
  UI thread frees each one: 1.2 ms a frame, against 0.3 ms.
- The worker does not shorten a heavy update. In one of the thirteen matches,
  mean updates of 13–21 ms around ticks 5,000 and 18,000–21,000, with up to
  199 bodies, made it drop 98 backlogs.

### The CPU's clock

The cabinet's governor is `ondemand` at the kernel's `up_threshold` of 95.
With the worker, the CPU held its top clock in 65–71% of the readings, against
84–89% without. A paired set of the worker build at 95 and at 50, the value
Raspberry Pi OS uses (seed 271828, in the order 95, 50, 50, 95), held the top
clock in 98–99% of the readings at 50 and 66–70% at 95. It ran at 45.6–46.1
frames a second at both, with 23–24% of refreshes without a new picture. At 50
the UI thread's CPU time fell 3%, from 16.6 to 16.1 ms a frame, and drawing
took 15.4 ms of wall time at both, its wait for the display included. All four runs ended alike. The clock does
not explain the small gain, and the cabinet keeps 95.

### Limits

No seed tried on the cabinet ran past 26,128 ticks: 14 bot matches on this
build ended after 3,748–26,128 ticks. The late match past tick 35,000 that
began this investigation is not covered. An update still holds back the
picture while it runs, and the next rounds of #883 take up the drawing.

### Reproduction

Build with `node yocto/scripts/build.mjs --target spacewars`. Copy
`engine-client`, `spacewars-cli` and `tools/match-live-capture.sh` to the Pi,
then run, as the administrator, one capture at a time and two minutes apart:

```sh
sudo bash match-live-capture.sh /tmp/spacewars-match-NAME RUN direct|worker \
  SEED 1500 [CLIENT]
```

The capture copies the cabinet's saved settings with its automatic matches off,
and restores the installed kiosk when it ends. `CLIENT` names another copied
build in the same directory, for comparing two builds. Copy each completed run
into one directory per comparison, named `GROUP-rN`, then:

```sh
python3 tools/match-live-summary.py /path/to/runs
python3 tools/match-frame-trace.py columns /path/to/runs
python3 tools/match-frame-trace.py cost-model /path/to/runs worker
```

The summary prints the whole runs, each part of the match and the final state,
and compares the final pictures. The frame-trace tool also sorts frames by
scene size and tests the refreshes without a new picture for a rhythm.

## Lighter pictures on the UI thread — December 6

For the second round of #883. With the worker, drawing is the UI thread's
limit, and two changes lighten it:

- A player's view leaves out the particles and debris that lie wholly outside
  it, as it already left out loose terrain grains. The GPU scene had
  tessellated and uploaded every one, on screen or off; only the cached
  terrain was culled before that.
- The GPU scene hands each drawn picture back to the match's worker, which
  frees it on its own thread and reuses its point storage for the next
  picture. The UI thread had freed each picture itself.

### Method

As on December 5, with two Yocto builds of main at `d44fec18` with the worker:
one as it was, and one with this round's change, the same code as here
formatted differently in three places. Each run was one whole bot match of
seed 271828 on `sw-picade.local`, in the order worker alone, round 2, round 2,
worker alone, two minutes apart, at 55–73 °C with no under-voltage and the
cabinet's `up_threshold` of 95. All four runs ended on tick 26,128 with the
same result and the same physics counts, and their final screenshots are
identical to the pixel. The runs are kept on the owner's workstation, in
`match-worker-20261205`.

### Results

| Build | Frames a second | Refreshes without a new picture | Gaps over 50 ms / over 100 ms | UI thread | Whole process |
| --- | ---: | ---: | ---: | ---: | ---: |
| Worker alone | 46.6, 45.9 | 22%, 23% | 265 / 1, 271 / 0 | 76% | 122% |
| Round 2 | 49.1, 49.4 | 18%, 17% | 225 / 0, 212 / 2 | 70–71% | 115–116% |

In two earlier sets, the worker-alone build ran this seed at 44.9–46.1 frames a
second, so the gain of about three frames a second is larger than the spread
between sets.

| Ticks | Worker alone | Round 2 |
| --- | ---: | ---: |
| Under 9,000 | 49.2, 49.3 | 54.9, 55.0 |
| 9,000–18,000 | 41.5, 40.5 | 42.7, 41.4 |
| 18,000–26,128 | 49.5, 48.1 | 49.9, 51.9 |

Before tick 9,000, 92–93% of the flips came on the next refresh, against 81%.
Between ticks 9,000 and 18,000 the pictures were hardly smaller, at about
6,200 shapes against 6,300, and the frame rate hardly rose.

Over the traced frames (34,680 and 36,337), in ms a frame:

| Part of the UI thread's frame | Worker alone | Round 2 |
| --- | ---: | ---: |
| Projecting the pictures into screen space | 2.1 | 2.3 |
| Encoding geometry, mostly Lyon's tessellation | 5.2 | 3.9 |
| Freeing the worker's pictures | 1.0 | 0.0 |
| GL draw calls and buffer uploads | 1.4 | 1.5 |
| The rest, mostly Slint's own drawing and FemtoVG | 6.4 | 6.5 |
| CPU time in all | 16.2 | 14.2 |
| Waiting for the display's previous flip | 2.6 | 3.4 |

- The traced frames drew 14% fewer shapes, 4,296 against 4,979 a frame. In
  seed 42's bot match on a workstation, the culling left out 37% of the
  shapes, and the visible shapes in every view were the same at each of 38
  samples. How much it saves depends on how many particles and debris lie
  outside the views.
- A least-squares fit over the traced frames gives 8.4 ms of fixed CPU time
  and 1.5 µs a shape with round 2, against 8.6 ms and 1.6 µs.
- The wait for the previous flip sits inside FemtoVG's buffer swap, so a
  frame's drawing wall time counts it. It is time the UI thread has to spare.

### Particle bursts

In five bot matches played on a workstation with the cabinet's settings,
sampled every 10 seconds of match time, an average picture held 5,830 shapes
and the largest 27,256, about 72% of them off screen. Particles were 2,666 of
the average, 96% of them off screen, and in 27% of the samples the two player
views held over 5,000.

The bursts came from debris resting against a planet. The contact rules
sparked debris on a body from the contact's impulse on every step, and an
asteroid sunk into a planet's body takes a support impulse of 2,300–4,200 each
update at a closing speed of 0. That read as an impact of 30–40 damage, 150–200
particles an update, and held the 5,000-particle cap for 20–50 seconds.
Sparking only on a contact's first step, sized by how fast it closed, as a
ship's contact does, ended the bursts in three such seeds on a workstation,
with the same final ticks and the same navigation and strategy baselines. That
change belongs to the contact rules, apart from this round, since it changes
what the match shows.

### The gaps' rhythm

The refreshes without a new picture keep the bots' rhythm in both builds: the
gaps after light frames recur every 250 ms, 15 updates, and at its harmonics.
Each bot surveys the ground around it every 30 updates, the second bot 15
updates after the first.

Profiled on a workstation by the scenario's `sensor-profile` stages (seed
271828, main at `4cef9854`), updates on those ticks took 4.4 ms on average,
against 0.4–0.7 ms on every other tick, and all of the 300 slowest fell on
them. In those 300, building the ground graph's edges took 73% of the time and
its nodes 10%. An update on those ticks makes two to four surveys, for a bot's
ground map, its rebuild previews and its landing objective, with about 8,300
capsule tests and 2,700 floor rays for their edges. No two surveys in a tick
repeat each other's inputs. On the cabinet, one bot's sensing makes the
slowest update of nearly every two seconds, at 25–43 ms. An update that long
holds back the next picture wherever the picture is built. The survey ticks
set which updates can miss a refresh, but how many of them do depends on where
they fall against the screen's takes, which the next section measures. The
bots' budgets are #81's.

### Limits

- One seed on one cabinet. No seed tried on the cabinet ran past 26,128 ticks,
  so the late match that began this investigation is still not covered.
- The Pi 5 and the desktop were not measured. #883 asks for no regression
  there. This round removes work on every target but has not been run on
  them.
- The fixed CPU time of about 8.4 ms a frame (Slint's HUD and FemtoVG, five
  geometry passes, about 43 GL draws) and the bots' survey spikes remain.

### Reproduction

As for December 5, with this round's `engine-client` copied beside the other
as `engine-client-round2` and named as `CLIENT`. With the runs named
`round1-rN` and `round2-rN`:

```sh
python3 tools/match-live-summary.py /path/to/runs
python3 tools/match-frame-trace.py cost-model /path/to/runs round2
python3 tools/match-frame-trace.py scene-size /path/to/runs round2
python3 tools/match-frame-trace.py gap-rhythm /path/to/runs round2
```

The workstation census and the sensor profile came from temporary tests that
are not kept in the repository.

## The worker's updates in step with the screen — December 6

For #883. The cabinet's display refreshes every 16,665.46 µs, by the kernel's
vblank timestamps in the frame traces, 72 ppm faster than the match's 60 Hz
step. The worker's own clock therefore slips a whole refresh against the
display every 231 seconds, and the refreshes without a new picture follow it.
In 20-second windows, the share after light UI frames rose from about 1% to
14–27% and fell back once a cycle, in each of five runs from earlier that day.

The screen takes each new picture just after a refresh: in a traced match,
the takes came a median 16.662 ms apart, and 79% of them 0.35–0.65 ms after
the vblank. The worker builds a picture after an update only once the screen
has taken the last one. Where its updates start late in the refresh, a survey
tick finishes its picture after the next take. Where an update ends just
before a take, its picture waits a refresh, and the next update builds none.
Either way a refresh passes without a new picture.

The UI thread now tells the worker when it takes each picture. The worker
starts its updates 0.5 ms after the punctual takes, moving its clock at most
0.25 ms an update. A take more than 1 ms from the punctual time strays, as
when a slow UI frame delays it or the host's 16 ms timer fires before the
refresh, and is ignored. The worker follows the takes only while they keep the
step's pace within 0.5% and at most half of them stray, so a display at
another rate leaves its clock free. Game time then follows the display's pace,
72 ppm fast on this cabinet, and the match is the same tick for tick.
`SPACEWARS_WORKER_DISPLAY_PHASE=0` turns the alignment off.

### Method

One Yocto build of the cabinet's test stack that day, with this change: round
2, the debris–body sparks fix (#920), the ground survey's box and threads
(#924, #930) and the hull bound (#931). Each run was one whole bot match of
seed 271828 on `sw-picade.local` as on December 5, with the alignment off,
on, on and off, two minutes apart, at 69.6–74.0 °C and the cabinet's
`up_threshold` of 95. All four runs ended on tick 27,103 with the same result
and the same physics counts, and their final screenshots are identical to the
pixel. The runs are kept on the owner's workstation, in
`match-worker-20261205`.

### Results

| Alignment | Frames a second | Refreshes without a new picture | Flips on the next refresh | UI thread | Whole process |
| --- | ---: | ---: | ---: | ---: | ---: |
| Off | 54.5, 54.3 | 8.8%, 9.0% | 90.5%, 90.5% | 65% | 107% |
| On | 57.2, 57.2 | 4.5%, 4.6% | 95.4%, 95.3% | 70–71% | 117% |

| Ticks | Without a new picture, off | Without a new picture, on |
| --- | ---: | ---: |
| Under 9,000 | 6.1%, 6.2% | 4.2%, 4.5% |
| 9,000–18,000 | 9.5%, 9.7% | 4.4%, 4.2% |
| 18,000–27,000 | 11.1%, 11.1% | 4.9%, 5.1% |

- With the alignment on, the worker followed the takes in 93–96% of the status
  samples after the first minute. Its phase error was about 29 µs, 5–6% of
  the takes strayed, and it measured the display's period as
  16,665.47–16,665.48 µs, as the vblanks give.
- The refreshes missed after light UI frames fell from 3,501 to 1,593 over each
  pair of runs, and those after heavy frames from 574 to 523. In 20-second
  windows, the share after light frames peaked at 16–22% each cycle with the
  alignment off and stayed at 1–7.5% with it on.
- What remains keeps the bots' rhythm: 99% of the gaps after light frames fell
  in each trace's two best 50 ms windows of the 250 ms survey cycle, against
  79% with the alignment off. They are survey ticks that still take longer than
  a refresh: in a traced match, the ticks where one bot's ground survey meets
  the other bot's rebuild preview took 19.8 ms on average from tick 9,000.
- Showing more pictures, the UI thread was busy 70–71% of the time against
  65%, and the worker 39% against 35%.

### Limits

- One seed on one cabinet. The Pi 5 and the desktop were not measured.
- Pizza's worker does not report its takes, so it keeps its own clock.

### Reproduction

As for December 5, with `free` in place of `worker` for the runs with the
alignment off:

```sh
sudo bash match-live-capture.sh /tmp/spacewars-match-NAME RUN worker|free \
  SEED 1500 [CLIENT]
```

The match's status lines `match_worker_display_locked`,
`match_worker_display_error_us`, `match_worker_stray_takes_percent` and
`match_worker_take_period_us` report the alignment, and
`tools/match-live-summary.py` and `tools/match-frame-trace.py` read the runs as
before.

## The bots' sensing ahead of each update — December 11

For #883. With the worker in step with the screen, about three quarters of the
refreshes without a new picture still followed light UI frames, and 96–99% of
those fell in two 50 ms windows of the bots' 250 ms survey cycle. An update ran
both bots' sensing and planning before it stepped the world, so on a survey
tick its picture came out only after the survey. In a traced match on
December 6, a bot's navigation survey took 8.6 ms at the median and 11.5 ms at
the 90th percentile, and the rest of that update 5.1 ms.

Sensing for an update reads only what the last update left, and nothing
changes that between updates. The worker now lets the bots sense the next
update as soon as it has published a picture and applied any request made
meanwhile, in the time it would otherwise wait for the next update
(`Simulation::prepare`). The update then only steps the world and builds its
picture. The match plays exactly as before. A picture built between updates
keeps the bots' HUD labels from before the sensing, and a description made
between updates shows their planners after it.

### Method

Two Yocto builds: the build of the section above with the in-place deposit
refresh (#943) and the moved relocation preview (#945), and that build with
this change. Each run was one whole bot match of seed 271828 on
`sw-picade.local` as on December 6, the two builds alternating two minutes
apart, at 70.1–74.5 °C and the cabinet's `up_threshold` of 95. All four runs
ended on tick 27,103 with Player 1's win and the same physics counts, and
their final screenshots are identical to the pixel. The runs are kept on the
owner's workstation, in `match-worker-20261205`.

On a workstation, two whole bot matches with the cabinet's settings played the
same with the bots sensing ahead and sensing in the update, compared every
3,000 ticks by a fingerprint of the match's observation and both bots'
telemetry: seed 987654321 to its end on tick 31,502 and seed
12616578969279246616 to the time limit on tick 54,000.

### Results

| Sensing | Frames a second | Refreshes without a new picture | Flips on the next refresh | UI thread | Whole process |
| --- | ---: | ---: | ---: | ---: | ---: |
| In the update | 57.2, 57.3 | 4.7%, 4.3% | 95.2%, 95.7% | 70% | 116% |
| Ahead | 58.6, 58.5 | 2.5%, 2.6% | 97.5%, 97.5% | 72% | 118% |

| Ticks | Without a new picture, in the update | Without a new picture, ahead |
| --- | ---: | ---: |
| Under 9,000 | 4.7%, 4.2% | 3.7%, 3.8% |
| 9,000–18,000 | 4.4%, 4.3% | 2.9%, 3.1% |
| 18,000–27,000 | 4.9%, 4.3% | 1.0%, 0.8% |

- The refreshes missed after light UI frames fell from 1,521 to 548 over each
  pair of runs. Those after heavy frames, over 16 ms, stayed at 544 and 555,
  and are now half of what remains.
- The survey rhythm has nearly gone. The traces with four or more of the
  worker's gaps after light UI frames fell from 96, which held 747 such gaps,
  to 5, which held 28.
- The worker stayed in step with the screen in 94–95% of the status samples
  after the first minute, with a phase error of about 29 µs. The share of
  stray takes fell from about 5% to 2%.
- The UI thread was busy 72% of the time against 70%, showing more pictures.
  The worker's share stayed at 38–39%: its work moved, but didn't grow.

### Limits

- One seed on one cabinet. The Pi 5 and the desktop were not measured.
- A sensing longer than about 20 ms can still hold the next picture past its
  take. A bot's slowest sensor reading took about 11 ms in these runs.
- The early match improved least.

### Reproduction

As for December 6, with this build's `engine-client` copied beside the other
and named as `CLIENT`. The workstation comparison came from a temporary test
that is not kept in the repository.

## Cached terrain projected only when read — December 12

For #883. With the bots sensing ahead, half of the refreshes without a new
picture followed UI frames of 16 ms or more. Most of those frames come where
the bots' views zoom out and show the most terrain: in seed 271828's match,
under tick 3,000 and from tick 12,200 to 15,400. There 10–19% of the UI
thread's frames took 16 ms or more, against 0.5–1.0% in the rest of the match,
and projecting the scene took 2.4–2.6 ms of each. The cached terrain is 97–99%
of such a picture's primitives. The GPU scene's plan projected every chunk's
points and then checked the chunk against its hint, but the renderer draws a
chunk that hits its cache exactly from the cache and never reads those points.

The plan now makes those checks before it projects a layer. A chunk whose
points and styles are bit for bit its hint's gets no draws, and the renderer
makes them from the hint only when it reads them: on a cache miss and for a
zoom's fallback pieces. The pictures are exactly the same. The
[GPU renderer notes](gpu-renderer-prototype.md#projecting-cached-groups-only-when-read)
describe the plan, and `spacewars-cli host gpu-plan prepared` selects the
previous one in a running client.

### Method

Two Yocto builds: the sensing-ahead build of the section above, and that build
with this change. Each run was one whole bot match of seed 271828 on
`sw-picade.local` as on December 11, the two builds alternating two minutes
apart, at 68.7–73.5 °C and the cabinet's `up_threshold` of 95. All four runs
ended on tick 27,103 with Player 1's win and the same physics counts. Three of
their final screenshots are identical to the pixel, and to those of
December 11. The fourth, from a run without this change, differs from them in
24 pixels of the "Player 1 wins" banners, as a run of an older build did on
December 6. The runs are kept on the owner's workstation, in
`match-worker-20261205`.

On a workstation, the release build's prepared and lazy plans took turns on
seed 271828's pictures at eight ticks from 300 to 3,000, with the cabinet's
settings.

### Results

| Plan | Frames a second | Refreshes without a new picture | Flips on the next refresh | UI thread | Whole process |
| --- | ---: | ---: | ---: | ---: | ---: |
| Prepared | 58.7, 58.6 | 2.4%, 2.4% | 97.6%, 97.7% | 72% | 118–119% |
| Lazy | 59.1, 59.0 | 1.7%, 1.6% | 98.3%, 98.4% | 69% | 115–116% |

| Ticks | UI frames of 16 ms or more, prepared | UI frames of 16 ms or more, lazy | Projection, prepared | Projection, lazy |
| --- | ---: | ---: | ---: | ---: |
| Under 3,000 | 18.7%, 17.0% | 12.8%, 11.5% | 2.62, 2.56 ms | 1.13, 1.12 ms |
| 3,000–12,200 | 1.0%, 1.0% | 0.6%, 0.6% | 1.26, 1.33 ms | 0.65, 0.64 ms |
| 12,200–15,400 | 11.8%, 10.1% | 4.2%, 3.9% | 2.45, 2.40 ms | 1.16, 1.16 ms |
| 15,400–27,103 | 0.5%, 0.5% | 0.2%, 0.5% | 0.85, 0.82 ms | 0.46, 0.46 ms |

- Projecting the scene took 45–56% less time throughout: 1.46 ms less a frame
  under tick 3,000, and 1.26 ms less from 12,200 to 15,400. On the
  workstation, the lazy plan took 56–61% less time than the prepared plan at
  every tick, 0.103 against 0.264 ms at tick 900, which predicted about 1.6 ms.
- The UI thread's CPU time a frame fell by 1.14 and 0.97 ms in those two
  stretches, and by 0.3–0.5 ms elsewhere: its other stages took 0–10% longer.
  With less to do, the CPU held its top clock in 37–42% of the readings,
  against 43–44%, and the text drawing, which this change doesn't touch, took
  3–9% longer.
- The scene's encoding now also makes the draws that the plan no longer makes.
  While the views zoom in, the renderer draws thousands of polygons a frame
  from their draws rather than their zoom templates. In the frames with 1,500
  or more such polygons, 2,700 on average, encoding took 13.7–14.3 ms against
  12.1–12.3 ms, though the whole frame took 25.3–26.0 ms against
  27.3–27.4 ms.
- In the traces, the UI frames of 16 ms or more fell from 1,582 to 887 over
  each pair of runs, and the refreshes missed after them from 495 to 303.
  Those missed after lighter frames fell from 543 to 413.
- The worker stayed in step with the screen in 98% of the status samples after
  the first minute, against 95–96%.
- Under tick 3,000, 11–13% of the UI thread's frames still take 16 ms or more.
  Encoding the scene, 4.4–4.5 ms a frame there, is now its largest stage.

### Limits

- One seed on one cabinet. The Pi 5 and the desktop were not measured.
- The plan still checks every placed chunk's points and styles against its
  hint. On the workstation that is 38% of the prepared plan's time, and nearly
  all of the lazy plan's.

### Reproduction

As for December 11, with this build's `engine-client` copied beside the other
and named as `CLIENT`. The workstation timing came from a temporary test that
is not kept in the repository.
