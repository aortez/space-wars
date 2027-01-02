# A general trainer, starting with the Clock duck

Training is a launcher mode that runs scenarios. Pick a trainee, a recipe and a
compatible brain, start a population, watch it play, and steer the next
generation. The first recipe trains a duck to cross the Clock's Parkour
courses (extended to 2D multi-tier courses, magic door portals and progressive
curriculum in [2D duck courses](duck-2d-courses.md)). The second runs the NES
game Falling. Both use the same job, history
and replay controls. [Trainer roadmap #748](https://github.com/aortez/space-wars/issues/748)

The scenario owns physics, ordinary controls and the facts an observer can
sense. The recipe supplies goals, cases and scoring. The brain sees an
observation and returns controls. The runner owns selection, workers,
checkpoints and saved genomes. This division lets the same duck visit run
under a scripted controller, random play or an evolved policy, and lets a UI
watch any of the three.

## Seeded Clock visit

A case fixes the seed, course pattern, entrance side, clock reading and
screen shape. Shape affects movement speed in body lengths, so a replay uses
the case dimensions even on a differently sized display. Start a duck-only
Clock and step its ordinary physics at 60 Hz. Use the automatic visit's opening
and 68-second visit budget, including its 30 reset ticks (4,050 scored ticks). The training duck takes
move, jump, run and dive as a person's duck does, so a brain and a person play
by the same [push, jump and ledge rules](../clock.md#player-controlled-duck-visits).
The player visit has an earlier exit and its own lifetime. Keep the choice of
input source independent of those rules.

The floor runs on past both edges of the view, and the scripted duck turns
back by rule. Any other driver gets physical walls instead: a wall behind the
entrance, and for a brain one at the far end. Without them a brain walked
back out of the view and fell, or waited off screen for the exit to open.
When the exit opens, the far wall opens at its doorway only. The opening
flap pushes a duck that stands at the wall aside, and it walks out under the
flap. A duck in the air above the doorway is lifted onto the flap, and has
to come back down to leave through the door.

A brain's exit opens once the duck has touched the far wall and then the
entrance wall, with no timer, so the duck crosses the course both ways before
it can leave by the far door.
[#837](https://github.com/aortez/space-wars/pull/837) first asked for that
lap, and also waited for the timer. When the exit opened on the live Clock's
timer alone, every exit in a day of training runs came after a single
crossing and a wait at the far wall, and no champion left by its worse door.
A duck that pushes the same way from both doors makes that crossing from one
of them.

Export wall and exit positions in world coordinates. Until the third crossing,
the episode counts crossings, cleared gaps and landings from the duck's
position and support, the same way for every driver. Replay a case with the
same controls and check the same events, ticks and terminal outcome.
[#750](https://github.com/aortez/space-wars/issues/750)

## Creature controls and brain compatibility

Creature v1 has four held outputs in order. Move ranges from −1 to 1 along
the local horizontal. Jump is the body's ordinary up action, including a
spaceling getting up or using its jetpack. Run and dive are optional buttons.
The duck supports all four. An absent optional button has a neutral effect.
Availability bits let the brain distinguish a body without run from one that
can run and happens to be standing still.

Bind a genome by versioned senses, control profile and required capabilities.
Reject a missing required control with its name. Preserve the existing loader,
identities and practice behavior for saved ship assemblies. Keep ship turn,
thrust and brake in the flight profile. Record previous applied controls in
the observation. Held buttons pass through the body's press, hold and release
semantics. Invalid model outputs release controls and register an invalid
decision. [Control ownership](brain-actions.md) · [#751](https://github.com/aortez/space-wars/issues/751)

## Shared polar senses

The raw Rapier query already works on any physics world. Put the common band
definition, frame, body-length scales and encoding of its geometry alongside
that query in `engine-rapier`. Space Wars and Clock both call this code.
Each scenario supplies the actor pose and motion, colliders to exclude,
gravity and observable objects. Each profile supplies the body-specific
inputs and the meaning of its controls. The recipe supplies the current goal.
This keeps the Clock independent of the flight scenario and of the network
that will consume its readings. [PolarSensor](../../crates/engine-rapier/src/world/polar.rs)

| Block | Contract |
| --- | --- |
| Geometry | Query from the body origin after a completed physics step, excluding the actor's own geometry and sensor-only shapes. Use 23 radial bands × 64 angular sectors, with sampled occupancy and overlap coverage in each cell. Keep 128 first-hit rays with four values each, and one independent nearest-surface record. Hit velocities are relative to the body origin's velocity in the observation frame. |
| Units | One body length is the duck's diameter, the spaceling's standing height or the ship's 8-unit hull. Store the flight band edges divided by eight, including the origin. The first outer edge is 0.25 body lengths and the last is 37.5. Multiply by the body's length when preparing the query. Normalize local distance by 37.5 body lengths, speed by 8.75 body lengths per second, and linear acceleration by 5.625 body lengths per second squared. |
| Frame | For walkers, local +y opposes gravity and local +x points right when standing upright. Use the same basis for the query, vector features, object orientations and movement. Use world axes for zero gravity in the creature profile. On the Clock the goal can be left or right from either entrance. The flight profile retains its ship-relative basis. |
| Shared self and goal | Goal relative to center of mass, target-relative velocity, center and origin velocities and offset, spin, local gravity, control-frame motion, arrival tolerances and dwell where applicable, time left in seconds, and health fraction. A body that lives until a terminal fall has full health during play. Use the schema's fixed scales and explicit presence for optional facts. |
| Profile inputs | The creature supplies width, height, top speed, attainable jump height under the current gravity, gravity magnitude, the share of its grip it has left for hanging from a ledge, supported controls and previous applied controls. Lengths and rates use the same body units as geometry. Flight supplies its thrust, steering and braking limits, cruise speed, wing sweep, previous flight controls and solar exposure/availability. |
| Objects | At most 32 masked records. Common facts are presence, solid or boundary, pose and extent, relative motion, hazard extent/activity and active support or control frame. Reserve distinct typed fields for planet, sun, Clock entrance and Clock exit. Give the two creature hosts one fixed vocabulary, with zero flags for kinds absent from the scene. Expose the exit when visible. Select relevant landmarks first, then nearest solids with stable identity breaking ties. Keep IDs for tracing and pad unused rows with zeros. |

The current flight export has 35 self fields and 4,009 scalar values in all.
Its object positions and radii use the world radius. Keep that packing, scale,
ordering, pose and schema in the flight adapter so saved C3 files and their
readings still match. The creature schema declares its own ordered fields and
uses the common local scale for object geometry. A new scenario type gets a
new name and, if it needs another tensor column, a new schema version. The
sensor's normalized radial coordinates also feed C3's convolution. Derive
them from the shared bands. [Flight encoder](../../scenarios/spacewars/src/surface_sortie/flight_policy_observation.rs)

Check equivalent scaled scenes, a rotated scene under gravity, both entrances,
moving surfaces and a saved ship observation through the common path. Measure
the full 23-band observation on desktop and Pi 4. Later, vary duck abilities,
then run a creature brain on a spaceling on the same course, then on a planet.
Those two transfer tests change body and world separately.
[#752](https://github.com/aortez/space-wars/issues/752)

The [Clock benchmark](../../scenarios/clock/examples/duck_polar_benchmark.rs)
samples a scripted Platforms visit every six ticks. In the initial per-subcell
BVH implementation, across three runs of 110 observations each, the median full
observation took 0.343–0.350 ms on a Ryzen 7 9800X3D and 2.368–2.379 ms on
sw-picade-2 (Pi 4), with p95 ranges of 0.93–3.30 ms and 2.63–2.70 ms under the
optimized CI profile. After broad-phase collider gathering, radial/angular AABB
culling and exact 2D SAT for axis-aligned cuboids, median full observation on
the workstation dropped to ~30 µs (`ci` profile) and ~19 µs (`release`). The
timer excludes scenario stepping, sensor construction, inference and rendering.

### Navigation requests

The planner gives a driver a [`NavigationGoal`](../../crates/engine-rapier/src/navigation.rs).
Supply the destination in world meters and the velocity of that point in m/s.
On a rotating surface, update both each tick and keep the same attempt ID.
Issue a new ID to change destinations or retry. The visit clock in
`CreatureContext` keeps running across waypoints.

| Situation | Arrival rule |
| --- | --- |
| Duck wall or portal, pilot boarding | Leave `arrival` empty. The host checks the actual crossing or interaction. |
| Lab waypoint | `ArrivalCriteria::within(radius)` accepts one sample inside the circle at any speed. |
| [Taking a fresh grip](../../scenarios/spaceling-lab/src/shelter/builder/supply.rs) | Track a standing spot beside the visible end of the log. Approach slowly relative to it, grounded, balanced and facing it. The builder checks the hand's actual target before pressing Grip. |
| [Retained flight policy](../../crates/spacewars-ai/src/flight_stack.rs) | Require distance, relative speed, spin, positive dwell and a deadline of at most 1,800 ticks. Reject requirements the policy cannot represent. Its 35 self fields keep their original scales and order. |

Speed and spin limits are optional. A limit of zero requires an exact match.
Facing uses a world-space unit vector and a minimum dot product. Use the suit's
actual orientation and grip side, since a pilot can walk backward. For a timed
approach, call `GoalProgress::observe` once per simulation tick. Dwell counts
consecutive intervals with both endpoints in tolerance. Arrival on the deadline
counts. Omit the deadline for an open-ended attempt.

The [creature encoder](../../crates/engine-rapier/src/world/polar/policy/creature.rs)
continues to project only the destination and velocity from the request into
`creature_polar_v2`. Its 31 self fields cannot distinguish a pass from a stop at
the same point. Introduce a new schema when a recipe varies these requirements
within a run. Pair optional inputs with presence bits and test a close-range
offset in the gravity-aligned frame, divided by the requested radius and
clamped to ±1 with a positive denominator floor. Keep long-range information
too. At the current scale of 37.5 body lengths, a 0.4 m offset for a 0.9 m
pilot encodes as 0.012, and a centimeter as 0.00030. Evaluate actual pickup,
delivery and balance alongside waypoint crossings.

## Evolving the polar network

Use C3's polar convolution, ray encoder, masked attention over objects and
two 64-wide fusion layers. Size the self and object inputs and the action
head from the observation and control contracts. The existing flight model
has 39,447 parameters. The creature has four action outputs and its own input
widths. Store tensor shapes, schema and decoder identity with the weights and
hash the versioned genome with SHA-256. Breed it with DirtSim's selection
and mutation, described under [Generations](#generations). Order tensor
traversal explicitly so a save and exact resume consume the same random
draws. The trainer uses mutation alone.

The dense checkpoint budgets one million stored parameters across the
population and generation winners. Fifty flight-sized genomes alone exceed
that budget. For C3, write immutable genomes once by hash and atomically
checkpoint references to the population and winners after their files are
durable. Bound weights per genome and bytes per checkpoint. A missing genome
makes resume fail with its ID. Keep the existing dense checkpoint reader for
the arrival recipes. [Evolution storage](../../crates/engine-agent/src/evolution.rs)

The creature v1 takes one observation and decision every simulation tick
(60 Hz), matching physics, contacts and falls. Earlier runs used a three-tick
interval (20 Hz), after a six-tick interval missed a narrow landing on
Platforms while three ticks matched per-tick control on Platforms' scripted
jump pulses (prior to [#894](https://github.com/aortez/space-wars/issues/894),
which moved the duck to the world's pace, about half its full pace). Moving to
per-tick control removes the ~0.8-radius sprint takeoff quantization at Parkour
lips and shortens edge-triggered re-jump latency. The genome and replay record
the cadence. [C3 inference](../../crates/spacewars-ai/src/c3.rs)
· [#753](https://github.com/aortez/space-wars/issues/753)

The creature C3 currently has 23,484 parameters across 15 logical layers
(`polar-conv8x8-haz-ray11-mh4-diagrec48-hybrid16mgu16-v6`, replacing the earlier
18,292-parameter `v5`, 17,012-parameter `leaky32-v4`, 47,444-parameter
`leaky64x64-v3`, 42,740-parameter MGU-16 sidecar, and 39,124-parameter stateless
trunk): `cells` + `hazard_cells` use a 3-dynamic-channel 2D circular polar conv
(`conv1 -> conv2 -> radial 3×16 22.5° pool -> map_fc (384->16)`), `rays` uses a
2-layer 1D circular conv with pre-folded `(sin, cos)` bearings (`ray_conv1 ->
ray_conv2 -> 32×11.25° sectors -> ray_fc (256->16)`), `objects` uses 4-head
(`4×8`) masked set attention, `h1` has 48 diagonal leaky units, and
`h2` has 32 hybrid recurrent units: 16 fast leaky units (`u00..u15`,
`α ∈ [0.02, 0.98]`) paired with 16 Minimal Gated Unit (MGU) input-gated latches
(`u16..u31`, `latch_gate` with closed-by-default hold biases `[-1.0, -4.5]`)
capable of holding multi-second branch memory and writing new state in 1–2 ticks. The closed-loop benchmark drives
one random genome through two Platforms cases from both doors. In an earlier
20 Hz (`39,028`-parameter) measurement, those four short visits took 567 physics
ticks and 142 decisions on each host: across three single-worker runs with the
optimized CI profile, median inference took 72–73 µs on a Ryzen 7 9800X3D and
622–630 µs on sw-picade-2 (Pi 4), with throughput of 14.7–23.8 episodes/s on the
desktop and 6.92–7.13 episodes/s on the Pi. At 60 Hz under the current 68-second
visit budget, the four visits run 11,832 physics ticks (11,688 decisions):
after pre-compiling packed weights, folding `conv1`'s constant radial-coordinate
channels, vectorizing `tanh`, and optimizing the polar sensor, single-worker
workstation throughput improved from 0.61 to 3.96 episodes/s in `ci` (~34 µs
median inference) and from 0.93 to 6.19 episodes/s in `release` (~19 µs median
inference, ~55 µs/tick end-to-end). A follow-up pass splitting `conv1`/`conv2`
into L1-resident even/odd streams, converting `PolarSensor` subcells to SoA with
stack scratch, buffer reuse, direct cuboid raycasts, cached `Arc<PolarSensor>`,
and unchanged anchored `DigitSurface` caching brought portable `release`
throughput to 13.81 episodes/s on the 9800X3D workstation (11.9 µs median
inference) and from 5.96 to 7.87 episodes/s uncontended on Garden's Ryzen 7
3800X (21.4 µs median inference); enabling non-FMA `-C target-feature=+avx2`
via [deploy/build-garden.sh](../../deploy/build-garden.sh) further brings
throughput to 15.91 episodes/s (8.2 µs inference) on the workstation and 8.41
episodes/s uncontended (15.7 µs inference; 5.48 vs 3.86 episodes/s under live
12-worker SMT load) on Garden, with matching closed-loop observation and action
digests across portable and AVX2 x86-64 builds. A further pass factoring
`PolarSensor`'s geometry tables from ~448 KiB down to ~7 KiB of L1d-resident
angular wedges and radial `u64` bitmasks (with branchless radial threshold
scans, direct power-of-two `0.25` cell encoding, and zero-angle `sin_cos`
fast paths), widening `PackedLinear` to 16-wide strips with 4-object batching,
interleaving 16- and 32-lane `fast_tanh`, and removing `conv1`'s per-row stack
scatter raised full-generation Overhangs (800 visits on the 9800X3D workstation)
from 65.9 ep/s (8w) / 60.0 ep/s (16w SMT, negative scaling) to 103.0 ep/s (8w)
and 117.8 ep/s (16w SMT) under `+avx2,+popcnt` — and 136.8 ep/s (16w SMT, 2.08×
over best baseline; 4.7 µs single-thread C3 inference) under non-FMA AVX-512
(`+avx2,+popcnt,+avx512f,+avx512vl,+avx512dq,+avx512bw`), keeping bit-identical
closed-loop action digests with portable SSE2 builds.
Episode throughput varies with the time each candidate stays alive.
[Clock C3 benchmark](../../crates/spacewars-ai/examples/duck_c3_benchmark.rs)

## Duck arrival recipe

The duck starts with the far wall as its goal, and each arrival turns it
toward the opposite wall. Its exit opens when it is back at the entrance
wall, and the exit then replaces the far wall as its goal. Leaving through
the exit ends the visit as a success. Falling into a gap ends it as a failure, since no duck has climbed
out of one.

Each visit scores six whole numbers, compared in this order. The first four
are milestones, which count what the duck achieved. The last two are
measures of how far it got toward the next milestone, and how long it lived
or how soon it left.

1. **Exits:** 1 for leaving through the exit.
2. **Crossings:** arrivals at the wall opposite the one the duck last
   touched.
3. **Gaps:** gaps cleared on the crossing under way, reset to zero when a
   crossing finishes and zero on an exited visit.
4. **Gap reached:** 1 once the crossing under way has brought the duck's
   front to the edge of the gap ahead.
5. **Progress:** the furthest point of the crossing under way, in
   thousandths of the way across.
6. **Ticks:** ticks alive, which only a fall cuts short. An exit counts the
   whole visit and the ticks the duck had left, so a sooner exit ranks
   higher.

The third crossing ends by the open exit, and a visit counts no crossings,
gaps or progress after it. Another lap before leaving earns nothing, and a
fall on that lap still costs the time the duck had left.

The ticks left at the exit keep a perfect visit from being the top score.
Completed crossings already count in **Crossings**, so **Gaps** counts only
the crossing under way and resets to zero when a crossing finishes or the duck
exits. Counting gaps from completed crossings let course draws with more
surfaces outrank faster exits across generations, which ratcheted the stored
champion onto rare high-gap draws and locked the run in the stuck phase. A
champion keeps the median score of its promotion check, and only a leader
that scores above it is checked. If a perfect visit were the top, a duck
that played its check perfectly by luck would stay champion for good, and
the run would stay at the stuck mutation. DirtSim's score has no top either:
it pays for crossings and cleared obstacles per 100 seconds, so a faster
duck earns more.

Progress comes before survival, and moving toward the goal is progress.
Every gap on a Clock course is there from the first tick, so a duck that
walks toward the goal and falls into a gap must outrank one that stands
still, or standing still wins. A fall only ends the visit: the duck keeps
what it earned and loses the time it had left.

Without the progress term, networks that run one way from both doors learned
one door and pressed against the wall at the other. Setting out from that
door lost to standing there unless the same change also cleared a gap, and
in three runs of 100 generations no leader cleared a gap from its second
door. The score before #837 ranked exits, wall arrivals, clears, falls and
time alive in the same order, without progress.

DirtSim's duck fitness adds points for survival, crossings, cleared
obstacles and the exit, and when the duck dies it multiplies them all by the
square of the fraction of the visit it lived. DirtSim's floor starts empty
and, with its obstacle course on, gains a pit or hurdle every 3 seconds, so
running pays before jumping has to. On Clock courses that fitness paid more
for stopping at the first gap than for clearing it and falling at the next.
In six runs of about 100 generations, the leaders stood still or stopped at
the first gap, and five of the runs never cleared one.
[DirtSim duck fitness](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/DuckEvaluator.cpp#L11-L168) ·
[obstacle spawning](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/scenarios/ClockScenario.cpp#L1455-L1481)

Each genome visits every course of its generation from both doors, and
each door totals its visits. Fitness compares the worse door's milestones,
then the better door's milestones, then the worse door's measures, then the
better door's. The worse door decides, as in DirtSim, so a genome that exits
by one door ranks below one that does better from both. The doors meet their
gaps from opposite sides, and a duck learns to clear them from one door
first. When the worse door's progress came before the better door's
milestones, in three runs of 100 generations, champions that cleared gaps
from one door were replaced three times by ones that cleared fewer and
walked a little further from the other door. With milestones first, one of
three runs kept its one-door jumps and went on to clear gaps from both doors.
In the other two, the first lineage to walk or exit decided the run. One
exited by a single door from its second generation and never left the other
door's wall, and the other walked from both doors but almost never pressed
jump. Those runs kept 8 genomes. With 50, as in DirtSim and the automatic
Clock training, the first of the two cleared gaps from both doors as well.
The second still never cleared a gap: its lineage held the jump button from
its first step, and a held button jumps only once, though one release and
press anywhere in the 0.7 seconds before the gap would have cleared it. Its
jump output stayed above 0.36 along the whole walk from both doors, whatever
its previous-jump input, so the button was not held through that input. The
stuck phase's larger mutations, up to 500 weights with a spread of 0.08, ran
for 31 of its 100 generations without bringing it down.

After 300 generations with 50 genomes, the better of those two runs crossed
about twice per visit from each door but never left. The build it trained
with made the exit the goal only while the duck headed for the far wall, so
reaching that wall after the exit opened turned it back toward the
entrance, and it followed its goal. With the exit as the goal from the
moment it opens, the same champion left on 97 of 200 held-out visits, and
by both doors on 28 of 100 courses.

Gap reached keeps a duck that walks to a gap from both doors above one that
exits by one door and stands at the other's wall. Such a network ignores its
goal at that door: in a run where setting out from it paid, the leader
stayed at the wall for 98 generations.
[DirtSim side merge](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/evolution/FitnessModelBundle.cpp#L225-L244)

Training, robust checks and qualification draw courses from separate seed
sets. Vary the course and clock reading in training, with other events
disabled. Score the scripted duck on the same cases for a reproducible
reference. For the learning check, start evolution with random genomes and
compare its champion's exit rate with random play on the same held-out cases,
using the same action range and cadence. Record successes and episode counts
for both. [#754](https://github.com/aortez/space-wars/issues/754)

### Generations

A generation scores the genomes kept from the last one and as many children,
all on the same courses, so every genome is rated on the same scale. To keep distinct strategies alive without starving frontier progress at a
50-genome population, the population is partitioned into **plain islands**
(default `2` demes of `25` genomes for a 50-genome run; configurable via
`--islands 1..16` and clamped to `population / 2` for small populations). Each
island breeds its own children via three-genome tournaments among its own kept
genomes and runs survival ranking locally (children first on ties, best plus
tie-diversity elite, then rank order). Every 100 generations, a simultaneous
**rotating ring migration** copies each island's local leader into the weakest
non-leader, non-champion slot of another island so breakthroughs spread without
erasing independent basins. A run's first generation scores only its starting
genomes.
[DirtSim survivors](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L1661-L1754) ·
[diversity elite](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L306-L391)

The validated robust champion is **pinned** inside its home island: if a noisy
single-generation course draw drops it below its island's survival cutoff, it
replaces the island's weakest survivor instead of being evicted from the
breeding pool. This prevents high mutation from drifting the entire gene pool
below its own champion benchmark.

By default (`--adaptive-mutation true`, configurable at launch or mid-run via
`engine-agent edit`), the trainer runs an **8-arm adaptive mutation
portfolio** derived relative to the configured baseline `(perturbations, resets,
sigma)` (`200, 1, 0.05`), evenly interleaved across all islands (with
`--adaptive-mutation false` falling back to flat baseline mutation):

- **`micro`** (`clamp(baseline / 25, 1..=8)` weights, `0` resets, `0.2× σ`,
  e.g. `8, 0, 0.01`, focused into one uniformly chosen logical layer, skipping
  soft weight decay): surgical single-layer edits for brittle deterministic or
  multi-tier policies without disturbing working skills elsewhere.
- **`fine`** (`0.25×` weights, `0` resets, `0.4× σ`, e.g. `50, 0, 0.02`):
  local refinement for edge-takeoff timing and narrow skill ridges.
- **`base`** (`1×` baseline, e.g. `200, 1, 0.05`): DirtSim's balanced step.
- **`explore`** (`1.6×` weights, `2×` resets, `1.35× σ`, e.g. `320, 2, 0.0675`):
  larger whole-network jumps without destroying locomotion.
- **`layer`** (`1×` baseline, or `1.5× / 1.25× σ` when `Stuck`, focused into
  one uniformly chosen logical layer): adjusts a single sensory encoder or
  recurrent layer without scrambling working layers elsewhere.
- **`head`** (`actor` single-row operator: equal odds of `tune`,
  `zero-recenter`, or `polarity flip`): unsticks saturated binary action rows
  (such as `run` or `dive`) without touching the other three controls or trunk.
- **`unit`** (coupled single `h2` unit: `fusion2` row `u`, `rec2` row+col `u`,
  `actor` col `u`, plus `rec2.leak[u]` + `latch_gate.r_weight[*, u]` for fast
  units or `latch_gate` row/col/bias for MGU latches): rewires one recurrent
  feature end-to-end from sensory input through memory gate to motor output.
- **`nes`** (per-island antithetic Rank-NES around each island's leader): pairs
  mirrored dense perturbations `leader ± δ` (`0.08 × σ × √(64/fan_in)` across
  every layer), aggregates tie-averaged centered lexicographic ranks from
  `Fitness::cmp` (or graduation-aligned `FitnessOrder` on curriculum tiers with
  review slots; see [clock-tanks-brain.md](clock-tanks-brain.md#scoring-and-live-duels))
  into a consensus direction + evolution-path momentum (`β = 0.25`,
  idle decay `0.90` expiring below `0.25` RMS), and proposes up to two
  consensus/path children while reserving at least one mirrored pair whenever
  an island receives `≥ 2` local NES slots (falling back to a single proposal
  or probe when an island gets only 1 slot). In generation summaries,
  `mutation.perturbations` is a rounded, share-weighted nominal budget while
  the `nes` operator itself perturbs all 23,484 parameters densely at
  `0.08 × σ`. Per-island NES state persists atomically in `nes/<gen>.bin` and
  resets before breeding on evaluation/island-partition edits and after
  curriculum graduations.

Each generation measures every arm's **child-beats-parent rate** (strictly
higher fitness than its own parent on the exact same courses), **island
survival rate**, and training-leader bonus (`mutation_stats.leader_arm`; while
`engine-agent analyze` separately reports robust champion promotions per arm),
records them in `generations.jsonl` (`mutation_stats`), and updates per-arm EMA credit
(`α = 0.15`) mapped via softmax with a **6% minimum share floor per arm**. When
stagnated (`Phase::Plateau` / `Phase::Stuck`), `fine` is capped (`30%` / `12%`),
`micro` is capped during `Plateau` (`25%`), and `Stuck` enforces floors
(`layer ≥ 21%`, `nes ≥ 20%`, `unit ≥ 14%`, `micro / head / explore ≥ 8%`,
`fine / base ≥ 6%`, leaving ~9% adaptive slack so `micro` can climb up to ~17%
when larger arms stop surviving; the wild island redirects `fine` and `micro`
to escape arms during `Stuck`). Every non-`micro` adaptive child (when mutation is non-zero)
also receives a gentle **soft excess-RMS weight decay** (`0.001` baseline on
`actor.*`/`query.*`, plus `0.004 × excess` above `2.5×` Xavier init RMS on any
overgrown weight tensor; `*.leak` logits and `latch_gate.bias` are never
decayed) to prevent head saturation over multi-thousand generation runs. Curriculum tier graduations
reset both the portfolio and NES evolution paths.
[DirtSim breeding](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L1756-L1834) ·
[budget mutation](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/Mutation.cpp#L55-L166)

A leader's training score is the best of many noisy draws, so it does not
make the leader champion. Garden's last champion before this check exited
both of its training visits, yet exited from both doors on only 57 of 100
fresh Platforms courses. When a generation's leader beats the champion's
fitness, it plays three fresh sets of courses and becomes champion if the
median of the three beats the champion's. DirtSim re-scores on random
courses. Seeded courses repeat exactly, so the samples here use new seeds.
[DirtSim candidate](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L1152-L1162) ·
[promotion](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L1477-L1515)

The robust checks also drive the stagnation phase (`Normal`, `Plateau` after 5
generations without a gain in robust fitness, `Stuck` after 10, `Recovery` for
3 generations after improving), surfaced in the Training UI status badge and
boosting the `layer`, `head`, `unit`, and `nes` arms' reach and floors when `Stuck`.
[DirtSim training phase](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/TrainingPhaseTracker.cpp#L67-L110) ·
[adaptive mutation](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/AdaptiveMutation.cpp#L36-L154)

A population of random genomes needs steps this large. The duck jumps on a
new press of the button, and this network has no memory, so most starting
genomes hold their jump output on one side of zero for a whole visit. In 169
of 200 visits by one run's 50 starting genomes the duck never jumped, and
one genome cleared a gap, from one door. With DirtSim's budget, three
Platforms runs had a leader clear its first gap from both doors in
generations 15, 27 and 110. With 50 weights at 0.02 and no raising, the same
three seeds had none after 125, 53 and 77 generations. By generation 63 of
the first, all 50 kept genomes descended from one starting genome that walks
into the first gap from both doors, and each held its jump output above 0.5
on every decision.

A population that clears gaps does better with the smaller steps. One
champion cleared 9.6 gaps per course from its worse door and exited from it
on 10 of 16 courses. Fifty children bred from it with DirtSim's budget
averaged 4.9 gaps and exited on 14% of courses, and at the stuck mutation
they averaged 1.2 gaps. Fifty bred with 50 weights at 0.02 averaged 8.1 gaps
and exited on 49%. A champion's robust fitness seldom rises once it is good,
so the run that has learned the most reads as stuck: the three runs spent
237 to 269 of their 400 generations at the stuck mutation. The 50 genomes
that each run kept then trained 40 more generations two ways on the same
courses: with DirtSim's budget and raising, and with a fixed 50 weights at
0.02. In the run that already exited, the average kept genome's exits from
its worse door went from 10% of courses to 14% and 38%. In the second run
its gaps cleared went from 7.4 to 8.4 and 11.1. In the third, which never
crossed the course from its worse door, they went from 2.0 to 2.3 and 2.4.
`engine-agent edit` with `--perturbations 50 --resets 0 --sigma 0.02
--adaptive-mutation false` gives a running population the smaller steps.

A generation plays four courses by default. DirtSim scores four visits, two
from each side, but its score grows with how fast and how far a duck gets,
where ours mostly counts whether the duck left. Eight runs on Garden
continued the v7 screen run's population for four hours, with two or six
courses per generation, with and without raising the mutation, on two seeds.
With two courses no run found a better champion in 190 to 253 generations,
and one seed promoted a worse one: it left by both doors in 53 of the 100
held-out Platforms pairs, against the starting champion's 65. With six
courses every run promoted a better champion by generation 21, and after
four hours the champions left by both doors in 69 to 82 pairs. The genomes
the runs kept improved about as much either way. The runs are
`plateau-c2-adapt-s11` to `plateau-c6-const-s12` in `~/duck-experiments/runs`
on garden.

Six more runs on Garden trained from random genomes on Parkour for 500
generations, with two, four or six courses per generation on two seeds. Each
run's champion was scored along the way on the same 100 held-out Parkour
pairs. For the same number of visits, four courses were never behind six and
were usually well ahead. After 200,000 visits a four-course champion left in
15 of its 200 visits, and neither six-course champion had left at all. On
seed 2, six courses took 600,000 visits to match the champion that four
reached in 400,000; both left 12 times by each door. Two courses learned
fastest on seed 3, but on seed 2 they fell behind four, and their champion
left 7 times by one door and twice by the other. The seed mattered more than
the number of courses. A seed fixes the starting genomes, and each seed grew
the same kind of duck with every number of courses. Seed 2's champions left in
12 seconds on average, half the scripted duck's time, but on 22 courses they
waited at the first obstacle from both doors. Seed 3's champions set out on
every course but almost never left. The runs are `courses2-seed2` to
`courses6-seed3` in `~/duck-experiments/runs` on garden, on the build before
[#894](https://github.com/aortez/space-wars/issues/894) moved the duck to the
world's pace.

With 50 kept genomes on four courses, as the app's new-run form and the idle
autostart set, a generation is 800 visits, plus 24 for a robust check.
`--cases-per-generation 2` makes both half as long.

## Lessons from DirtSim

DirtSim trained its Clock duck first. Space Wars follows the procedure that
DirtSim arrived at, rather than learning its lessons again:

- **Both sides, worse side.** Scoring both spawn sides and keeping the worse
  stops a genome from gaming one side
  ([DirtSim #77](https://github.com/aortez/dirtsim/pull/77)).
- **Robust promotion.** DirtSim replaced single-evaluation fitness with the
  median of fresh samples for promotion
  ([#72](https://github.com/aortez/dirtsim/pull/72)).
- **Part of a crossing counts.** DirtSim pays for the part of a crossing
  under way ([#131](https://github.com/aortez/dirtsim/pull/131)). Here it
  is the first measure, after the milestones and before time alive, so a duck
  that sets out toward the goal from a door it has not learned outranks one
  that stays at the wall.
  [DirtSim crossing progress](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/DuckClockEvaluationTracker.cpp#L86-L103)
- **No credit for camping.** DirtSim's exit is its entrance door, reopened
  only after the duck reaches the opposite wall, so crossing the middle and
  waiting earns nothing ([#128](https://github.com/aortez/dirtsim/pull/128)).
  It also makes every visit cross both ways. The Clock's exit is at the far
  wall, so a brain's opens only after the duck has been to that wall and
  back.
  [DirtSim exit door](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/core/organisms/evolution/TrainingRunner.cpp#L946-L969)
- **Mutation by budget.** A fixed number of weight changes per child, spread
  over coarse segments, replaced per-weight probabilities. A tiny segment no
  longer changes in every child (#131). Adaptive mutation widens the search
  when progress stalls (#128).
- **Roll forward.** DirtSim lost a lot of time keeping old runs and genomes
  compatible after each change. A new Space Wars build deletes the Clock runs
  that another build wrote, and [AGENTS.md](../../AGENTS.md) rules out
  compatibility code for training data.

Space Wars departs from DirtSim where its own needs differ. Its score compares
whole-number terms in order, progress before survival, for the reasons in the
recipe above, where DirtSim adds shaped points
([#118](https://github.com/aortez/dirtsim/pull/118)) and scales them by
survival when the duck dies. It ranks the better door's milestones before
the worse door's measures, where DirtSim keeps only the worse side's
fitness, because a Clock duck meets each door's gaps from one side.
Seeded courses let every visit replay and a run resume exactly. A fall ends
the visit, so there is no health drain. DirtSim has no held-out suite. Here, qualification compares a champion with scripted and
random play on courses that no run trains or checks on.

## Headless runner and live edits

Add `train`, `resume` and `evaluate` subcommands to `engine-agent`, backed by
the same job API the client uses. For example,
`engine-agent train duck-clock --population 50 --generations 100 --seed 1 --out DIR`
runs without a window on desktop or Pi. Write one JSON line per completed
generation to stdout and persist the same record in the run directory.
Include run ID, generation, effective settings, the leader's terms and exits
by door, any robust check, the champion, the mutation and training phase, the
mean and spread per term, elapsed generation time and episodes per second.
Raw runs, checkpoints and replays live on the owner's machine.

Fix the trainee, model and control contracts, recipe and scoring versions
and run seed when creating the run. Expose population size, perturbations,
resets, sigma, adaptive mutation, tournament size, the training case mix and
the courses per generation as generation-boundary edits. Validate a proposed edit against the
complete pending settings, including storage limits. Acknowledge the
generation where it will take effect. A change accepted during generation G
applies when breeding and scheduling G+1. All G candidates finish under G's
settings. Kept genomes play G+1's courses with its children. Keep the scored
settings with each champion and its replay.
Label changes of case mix in history so scores can be interpreted against
their cases.

One job owner serializes edits, pause, checkpoints and generation transitions.
Include accepted pending edits, effective settings, generation and RNG state
in the atomic checkpoint so a stop/resume at the boundary applies an edit
once. Reuse the existing worker pool and fixed-order reduction. Exact resume
requires the same build. A new run can start from saved genomes that fit its
network.
Measure time per generation on the Pi with the same command as on desktop.
[#755](https://github.com/aortez/space-wars/issues/755)

### Running the Clock trainer

Build the runner with
`cargo +1.89.0 build --locked --profile ci -p engine-agent`, the toolchain
that CI uses. Train on framework, garden or a Pi and choose a new directory for each
run. These commands start a population, change settings during a run,
explicitly resume a stopped run, and compare its champion against scripted
and random play.

```sh
target/ci/engine-agent train duck-clock --population 50 --generations 100 --seed 1 --out "$run_dir"
target/ci/engine-agent edit "$run_dir" --case-mix platforms --cases-per-generation 4
target/ci/engine-agent resume "$run_dir"
target/ci/engine-agent evaluate "$run_dir" --pattern platforms --cases 100 --seed 112704
```

Use `--stop-after N` on train or resume to return at a generation boundary.
An edit reports the first generation that will use it. The checkpoint retains
the current population for exact recovery. The archive keeps up to 1,000
distinct champions, deduplicated by content hash and ranked by robust
fitness. This is a storage ranking, not a held-out qualification result. The
latest 32 generations retain their replays and all referenced genomes. Full
score history stays in `generations.jsonl`.

After each durable checkpoint, the owner removes superseded population members
that neither the champion archive nor recent replays reference. Interrupted
cleanup runs again on resume. Open replays hold their genomes in memory so
pinning a visit survives archive pruning. Older replay requests report that
the replay expired; their scores remain in history. This follows DirtSim's
separation of a working population from a bounded, selected genome archive.
`--start-from FILE` on train starts a new population with a saved genome.

### First learning run

Fifty randomly initialized C3 policies trained for 70 generations at seed 1,
under `clock_duck_arrival_v1`, when the exit opened on its timer alone.
Each candidate initially saw two mixed cases. An edit switched to four
Platforms cases per candidate at generation 16. Mutation probability and
scale changed from 0.16 and 0.25 to 0.10 and 0.09 at generation 27.
The selection compared saved winners on mirrored validation cases before
running generation 56 on two fresh suites. Each suite contained ten pairs.

| Fresh cases | Learned exits | Random exits | Scripted exits | Learned pairs with exits from both doors |
| --- | ---: | ---: | ---: | ---: |
| Platforms, seed 112702 | 6/20 | 0/20 | 20/20 | 0/10 |
| Mixed courses, seed 112701 | 9/20 | 0/20 | 20/20 | 0/10 |

All learned exits came from the right entrance. The scripted controller
exited from both doors in every pair. The generation 56 scored replay clears
four obstacles and exits at tick 1,401. Its genome ID is
`d674d885595f8bdce20c3b06ea92ebda0e40f855d1337f6f2331186ba4be223e`.

For a small repeatable run, use `--population 4 --cases-per-generation 2
--generations 2 --workers 2 --seed 1` with the optimized CI profile. Repeated
runs produce the same champion ID and score terms.

## Watching and steering

The Clock workers score independent candidate–case visits in parallel, stepping
physics as fast as the available CPU allows. Choose a replay in the left column.
**Latest** starts with the most recently finished visit. When that replay ends,
the viewer takes the newest available visit and skips any that finished in
between. **Best** shows the champion's best visit from the generation that
promoted it. Each replay uses the original settings and controls. At **1×**
the display targets 60 physics ticks per second. Changing replay speed
leaves worker scheduling and fitness unchanged.

**Pin replay** keeps the selected visit while new scores arrive. The duck and
training workers keep moving. **Follow new** turns automatic selection back on.
Opening **Brain** pins the visit for inspection and closing it restores the
previous setting.

DirtSim's Current pane streams frames from an evaluation while it is being
scored. Its Best pane runs a separate champion simulation paced by wall time.
The Clock viewer uses a finished visit so the operator can pause and step the
exact controls that earned the score.
[DirtSim evaluation worker](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/evolution/EvaluationExecutor.cpp#L318-L361) ·
[DirtSim best playback](https://github.com/aortez/dirtsim/blob/0db5f847e7c059b807eb982702ba26fe9f004bf9/apps/src/server/states/Evolution.cpp#L2172-L2190)

When training completes or is saved and stopped, replays keep playing and loop
after a brief pause on the final frame, and switching views or modes auto-plays
from any paused state. Use **Pause replay** / **Play replay**, **Speed →
Still**, or the Brain Inspector scrubber and step controls whenever you want to
hold a frame. Opening a saved generation directly starts with **Best** playing.
[Completed run](../images/training/clock-duck-completed-1024x768.png)

The main view shows one replay with the generation progress, the fitness plot
and the scores. **Both doors** in the Brain inspector opens a paired comparison.
The desktop view shows the entrances side by side. At 800×480 the left column
switches between the synchronized visits.
[#756](https://github.com/aortez/space-wars/issues/756)

The chart panel switches between five views (**Progress**, **Doors**,
**Behavior** [`Skills` / `Motor`], **Mutation**, and raw **Terms**) via the
buttons above it. In **Progress**, gold **Champ** tracks the champion's
current-tier clear rate on its weaker side. Blue **Pop** shows the population's
mean clear rate with a one-standard-deviation band. Dashed green **Prog**
includes partial course progress. Pink dots mark new champions.

When earlier courses are sampled, dashed purple **Review** estimates how far
the champion got on the weaker side of its review pairs. A new champion can
get farther on review while **Champ** stays at 100%. Partial credit is capped
at 92% per unfinished visit. When reviews mix tiers of different lengths, the
estimate uses the expected course length for that mix.

The graduation status above the plot counts clears across both sides. Hover
over the counts to see the requirements per side. Each side must clear at least
75% of current pairs and 50% of review pairs, rounded up. The 75% guide applies
to current clears only. Progress on an unfinished course never counts as a
clear. A qualifying candidate must then clear at least six of eight fresh
current-tier pairs on each side to graduate.

**Terms** keeps the raw worse-door totals (exits, crossings, gaps, gap reached, progress,
and ticks) with DirtSim's gray **Best** line, blue **Mean** line, and pink
champion markers. A longer run downsamples neighboring generations to fit the
plot width, and vertical markers show course-mix changes and tier graduations.
The plot is drawn into an image because the software
renderer, which the tests and the kiosk's software recovery use, does not
draw Slint paths.

Open **Training** from the launcher, choose **Clock duck · Parkour**, set a
generation budget up to **9,999**, and start the run. **Steer** shows the
settings for the next generation in place of the replay. The rail keeps its
buttons, and Back, **Steer** again, **Latest** or **Best** returns to the
replays.
A badge at the top right shows the run's state: green while it runs, amber
while it is paused or a pause or save waits for the generation to end, and
gray once it is saved or complete. **Pause run** reads **Pausing…** until the
generation ends and then **Resume run**, and **Save & stop** reads
**Saving…**. To watch a scored headless run, pass its directory
to the client. This command plays generation 56 and shows the history through that
generation. Omit the generation to watch the latest winner. Replay opens
read-only and can also run while another process owns the job.

```sh
target/ci/engine-client --training-replay "$run_dir" --training-generation 56
```

[Replay of an 80-generation run at 1024×768](../images/training/clock-duck-1024x768.png) ·
[at 800×480](../images/training/clock-duck-800x480.png)

### Inspecting a decision

The run header counts completed visits in the batch in progress, the
generation's training visits or its robust check, and workers currently
evaluating a visit. The score panel reports the generation leader's
worse-door total by term. Below it are the leader's exits and visits from
each entrance, and the champion's generation and worse-door robust score
(exits with gaps, crossings, or tick score).

Each replay shows Move, Jump, Run and Dive. The bars show the network's
signed outputs, with zero at the center. The labels show the movement or
held buttons passed to the body. Choose **Brain** on a pane to pin the replay
and inspect its latest decision. **Pause replay** holds the scene while
training continues. **Step decision** advances to the next applied decision
(one physics tick during active play).

The polar map centers the duck, draws nearby geometry in cyan and points a
gold arrow toward the current goal. Select an output to see its last 32
decisions and the signed contribution of each final hidden unit. Each of the
32 bars is the unit's activation multiplied by its weight into that output.
Adding the head bias gives the displayed pre-activation. Applying tanh gives
the output passed to the creature decoder.

**Both doors** takes the genome and course from **Best** and runs it
from each entrance with the same seed and clock reading. The two visits advance
together. The scored side uses the recorded controls, and the opposite side
computes its own controls from its observations. Switch panes to inspect either
side at the same tick.
A visit that finishes first holds its terminal frame until its partner ends.

For example, on case `3628204403383288016` at 15:08, the first learning run's
generation 56 champion cleared four obstacles and exited at tick 1,401 from
the right. From the left it cleared none and timed out at tick 2,070.

The inspector recomputes only the replays being viewed. A replay worker checks
each reconstructed decision against the scored controls before displaying
network activity.

[Inspect a decision at 1024×768](../images/training/clock-brain-1024x768.png) ·
[Compare entrances at 800×480](../images/training/clock-brain-800x480.png)

## Background jobs

First host the job in-process for the Training view. Then run that same owner
in its own process. Register a local endpoint and run ID in the user's job
directory. The view lists jobs, connects, requests a current snapshot and the
latest completed generation, then follows newer generation records. On
reconnect, read missed records by generation and refresh the snapshot. Route
edits and lifecycle requests to the owner, which is the sole checkpoint
writer. A disconnected view can use persisted history.

Back and close detach. Pause keeps the job resumable in memory. Save and stop
checkpoints it and releases workers. Resume is explicit.
[#757](https://github.com/aortez/space-wars/issues/757)

### Headless remote training host

On a dedicated headless training machine (such as a Framework desktop/laptop in
another room), run `engine-agent serve` directly or under
[spacewars-trainer.service](../../deploy/systemd/spacewars-trainer.service):

```sh
engine-agent serve \
  --root /var/lib/spacewars-trainer/duck-clock \
  --bind 0.0.0.0:7878 \
  --name framework \
  --auto-start
```

The server owns the run directory, rolls forward by deleting runs from older
builds on startup, restores `last-run` (or starts a fresh 2D curriculum run with
`--auto-start`), advertises `_spacewars-trainer._tcp` over Avahi mDNS when
available, and streams structured telemetry, host CPU/thermal health, replays,
and content-addressed genomes over a length-prefixed JSON TCP protocol. Pass
repeatable `--watch-dir <PATH>` flags to expose additional live or archived run
directories alongside the managed run. Multiple heads can attach simultaneously
and independently select different runs without affecting one another; closing
or switching away from a head detaches without interrupting training.

Ad-hoc CLI experiments can expose the same live protocol by passing
`--serve [ADDR]` to `engine-agent train` or `engine-agent resume`.

To watch **any existing live background run or old saved run** without
restarting it or acquiring `worker.lock`, point `engine-agent watch` at a run
directory or a parent folder of runs:

```sh
engine-agent watch ~/phase1-ablation-20261213 --bind 0.0.0.0:7878 --name experiments
```

`watch` and `serve --watch-dir` share a cached run catalog that probes
`worker.lock` and `checkpoint.json` non-invasively, tails newly completed
generations from running background trainers in real time, and supports
next-generation Steer edits on live background runs via the cross-process edit
mailbox (unless started with `--read-only`).

When two or more runs are available (on a remote server or in local storage),
the Training screen's left rail reveals the **Runs Dashboard** (`Runs (N)`):

- **Run Cards** show live/completed status, generation progress, throughput,
  config/tier tags, validated champion exits, recent behavior rates, and a
  compact progress sparkline, with one-click **Open**.
- **Overlay Race Chart** plots up to 4 selected runs together on a shared
  generation X-axis across **Progress**, **Champ %**, **Pop %**, **Fall %**,
  and **Run %** without switching the active replay stream.
- **Run A vs Run B Compare** picks any two runs' champions (`Cmp` → `Vs A`)
  and plays them side by side on the exact same course with full Brain
  inspection and timeline scrubbing.
- **Training Manager & Queue (`Runs` / `engine-agent queue`):** Managed
  `engine-agent serve` hosts persist an ordered job queue in `<root>/queue.json`.
  Jobs either start a fresh/seeded run (`add-train`) or resume/extend an existing
  run (`add-resume`, including chaining from an earlier queued job's label or
  opening an absolute server path), with composable stop triggers
  (`--generations`, `--max-minutes`, `--stagnation-limit`, `--target-tier`) and
  optional `--auto-analyze` reports written under `<root>/reports/`.
  - **Active Rotation (`--slots`, `--slice-minutes` / `--slice-seconds`, `--mode`):**
    Setting `--slots 1` runs strict FIFO; setting `--slots 2..=16` rotates
    wall-clock turns across the top `N` queue slots at generation boundaries.
    - **`--mode equal` (default):** Each runnable job in the top `N` slots gets
      an equal `slice_seconds` turn.
    - **`--mode priority`:** Shares are weighted by active-window rank over the
      same `k × slice_seconds` cycle: `100%` when 1 job is runnable, `75% / 25%`
      when 2 are runnable, and `50% / 25%` with the remaining `25%` split evenly
      across ranks `3..k` when 3 or more are runnable.
  - **Per-job Pause vs. Queue Hold:** `queue pause <id>` / `queue resume <id>`
    holds a single job in place inside its slot (pausing a live job yields at
    the generation boundary; paused slots remain occupied and do not pull
    waiting backlog jobs into the active window, while runnable shares re-normalize
    over the remaining unpaused jobs). By contrast, `queue pause-after on`
    ("Auto-next: Hold") stops queue advancement after the current job finishes.
  - **Dependency Blocking:** A job whose `--start-from-run`,
    `--start-from-champion`, or `add-resume` target matches an unfinished
    earlier job's label is automatically skipped during rotation until that
    upstream job reaches a terminal state.
  - **Recovery & Rollover:** On restart, `queue.json` is authoritative (respecting
    paused and terminal statuses and verifying persisted run paths and `run_id`
    identities); legacy `last-run` recovery applies only when no `queue.json`
    exists. Compatibility is keyed on each task's training contract and
    checkpoint format version rather than the daemon executable hash, so
    queue/CLI/UI deploys keep active runs alive while contract or format changes
    still roll forward cleanly by deleting stale runs. Use `queue prune` (or
    **Prune** in Training Manager) to clear finished, skipped, and failed
    entries from queue history. When a job finishes, fails, or is skipped, the
    server advances to the next runnable job and updates attached heads in place
    without reconnecting.

```sh
engine-agent queue --remote framework.local:7878 list
engine-agent queue --remote framework.local:7878 schedule --slots 4 --mode priority --slice-minutes 15
engine-agent queue --remote framework.local:7878 prune
engine-agent queue --remote framework.local:7878 add-resume /var/lib/spacewars-trainer/clock-crow/crow-v1-4k --add-generations 4000 --auto-analyze
engine-agent queue --remote framework.local:7878 add-train tank-clock --name tank-v1 --generations 2000 --islands 4 --max-minutes 240 --auto-analyze
```

Attach from any workstation, laptop, or Pi kiosk either by picking a discovered
or saved host in the Training screen's host selector (bookmarks persist in
`training-remotes.toml`, separate from `settings.toml`) or directly from the
command line:

```sh
engine-client --training-remote framework.local:7878
engine-client --training-remote framework.local:7878 --training-read-only
```

Replays, scrubbing, multi-view charts, the Brain sensory inspector, and
comparisons run locally on the attached head from deterministic physics and
cached genomes; **Insights** executes on the remote server and returns its
report with the watchable archetype genomes. Attached heads on a trusted LAN
start with full control and can switch live between **Control** and **View only**
in the header (unless the server itself is started with `--read-only`).

On Linux, the training worker pool (`EpisodePool`) sizes its thread capacity
from the process's `Cpus_allowed_list` cpuset rather than a one-time cgroup
quota check, and polls ancestor cgroup v2 `cpu.max` limits every 2 seconds and
at each batch boundary to cap active workers to `ceil(quota / period).max(1)`
for both `Fixed` and `Auto` configurations. A trainer hosted inside a managed
systemd slice (such as `spacewars-training.slice` on `framework`) can therefore
start while throttled and dynamically scale down and back up under an external
CPU governor without restarting or dropping attached heads.

### Training on a machine with its own display

Run the normal `engine-client` application on the training machine. In App
Settings → Auto-start, choose **Clock training**. After the idle delay it opens
the native Training view and resumes the saved Clock run. With no saved job,
it starts a population of 50 on Parkour courses with a 9,999-generation budget and the
normal automatic worker target. A completed run stays visible for review.
Pause and stop stay effective while the Training view is open. This uses the
existing local trainer and UI callbacks.

For an X11 Linux host, [spacewars-x11.service](../../deploy/systemd/spacewars-x11.service)
starts the application on the attached display without a desktop login.
Install Xorg, xinit, xset, xprop and an EWMH window manager exposed as
`x-window-manager` (Garden uses its installed Marco). Install a host-compatible
build of `engine-client` and [spacewars-x11-session](../../deploy/spacewars-x11-session)
under `/opt/space-wars/bin/`, create the `spacewars` system account, and install
the unit in `/etc/systemd/system/`. The session waits for the window manager
before opening the app so its fullscreen request takes effect. The account
needs the video, input, tty and audio groups supplied by the unit. The host
must permit this account to launch Xorg. Enable the service with
`systemctl enable --now spacewars-x11`. Settings and runs live under
`/var/lib/spacewars`. The app's Auto-start choice persists in `settings.toml`.
To boot a display host directly into a remote trainer's live view (as the
retired Linux `garden` host used to do while watching `framework.local:7878`
before it was repurposed to Windows 11 on December 26, 2026), set
`SPACEWARS_TRAINING_REMOTE` in a systemd drop-in for `spacewars-x11.service`
(with `After=network-online.target avahi-daemon.service`);
[spacewars-x11-session](../../deploy/spacewars-x11-session) passes it as
`--training-remote`, which reconnects automatically in the background while
still allowing Back to return to the normal Space Wars launcher. Long-term
headless training runs on `framework` under `spacewars-trainer.service`, and
any workstation or Windows client can attach live via
`engine-client --training-remote framework.local:7878`.

Build on the target when its system libraries differ from the workstation,
with the toolchain that `rust-toolchain.toml` pins and CI uses, via
[deploy/build-garden.sh](../../deploy/build-garden.sh) (which runs
`cargo +1.100.1 build --locked --release -p engine-client -p spacewars-cli -p engine-agent`
into `target-garden` and enables non-FMA `+avx2,+popcnt` on AVX2 x86-64 hosts or
`+avx2,+popcnt,+avx512f,+avx512vl,+avx512dq,+avx512bw` on AVX-512 hosts like
Framework without `+fma` or `target-cpu=native` so IEEE-754 multiply/add
rounding stays bit-exact with portable x86-64 SSE2 builds; pass `--avx2` to cap
at AVX2 on an AVX-512 host or `--portable` to omit all extra target features,
and unset inherited `CARGO_ENCODED_RUSTFLAGS` or `target-cpu`/`target-feature`
`RUSTFLAGS` so the wrapper reports exact effective flags).
Rust 1.94.0 and 1.94.1 miscompile this recipe's score in optimized builds and
count some exits as none. To train with a new build, stop `spacewars-x11`,
install `engine-client`, `spacewars-cli` and `engine-agent` over the old ones
and start the service.
A run resumes only under the executable that wrote it, so a service restart
with the same build resumes the run through the ordinary Training view.
Training rolls forward: when the app opens, it deletes the Clock runs that
another build wrote, genomes included, and the autostart begins a new run.
The command-line `resume` refuses a run from another build. No host address
is part of these application settings.

`engine-agent edit` also changes the run on the screen, including the resets
and the raising that Steer does not offer. Run the `engine-agent` of the
app's build as the `spacewars` account on the run's directory under
`/var/lib/spacewars/training/duck-clock`, and the app takes the settings at
its next generation.

The first Garden run, `clock-platforms-20261129`, scored 20,000 visits across
100 generations under `clock_duck_arrival_v1`, whose exit opened on its timer
alone. Eight workers took 750.6 seconds of scoring time, averaging 7.51
seconds per generation. The run occupied 2.11 GiB. Two qualification
suites tested the generation 100 champion on ten mirrored Platforms courses
each. On seed 112702 it exited 0/10 left and 5/10 right. On fresh seed 112703
it exited 0/10 left and 6/10 right. The scripted duck exited all 40 visits
and random play exited none. The reports are in the run's `qualification/`
directory on garden.

With walls, Garden trained 2,690 generations, then 9,999 more in a run that a
new build carried over (`run-1796030421251448025`, 8.98 hours of scoring).
On the same two suites its final champion exited 5/10 left and 9/10 right,
then 7/10 left and 8/10 right. On 100 fresh Platforms pairs (seed 112704) it
exited 65 times from the left and 86 from the right, and from both doors in
57 pairs. On 100 mixed pairs (seed 112705) it exited 58, 71 and 41. It fell
in 22% and 30% of those visits, and tagged 0.4 walls per visit to the
scripted duck's 2.4. It never tagged more than one wall in a visit. The
reports are in that run's `qualification/` directory. The app deleted the
run when a newer build opened, and a copy of its runs from before that is in
`~/duck-experiments/app-training-20261204` on garden.

Under `clock_duck_arrival_v3`, three Platforms runs of 50 genomes trained 400
generations each with DirtSim's budget and adaptive mutation. On the same 100
Platforms pairs their champions exited 151, 5 and 1 of 200 visits, and from
both doors in 67, 0 and 0 pairs. An exit now follows about twelve cleared
gaps, where the champion above crossed once and waited. A genome that clears
nine gaps in ten is alive when the exit opens on about one visit in four.
The best champion fell on all 28 visits to the 14 two-platform courses, whose
gaps are wider, and the scripted duck exited all 28. The open exit flap
reaches 4.25 duck radii into the course with 4.25 radii of headroom, and a
duck in mid-jump stops against its edge. One champion ran out of time there
on 17 visits. The best one left over the top of the flap on at least 39 of
its 151 exits, which that version counted: its far wall went away whole when
the exit opened. `clock_duck_arrival_v4` keeps the wall above the doorway.
The runs are `exit50-seed1` to `exit50-seed3` in `~/duck-experiments/runs`
on garden.

`clock_duck_arrival_v7` moves the duck by a person's push, opens a brain's
exit after a lap, and sets the floor's friction at a tenth of the drag at run
speed. In Garden's screen run on seed 1, a generation's leader first exited
by both doors in generation 117. The champion from generation 264 exited 76
times from the left and 74 from the right on the same 100 Platforms pairs,
and from both doors in 65 pairs, a median of 18.5 seconds into the visit.
All but one of its other visits fell, 32 of them before the exit opened, and
the last hung from the open flap's end until time ran out. Until generation
1487 no leader's robust fitness beat its two exits from each door, and from
generation 274 the run read as stuck. The leader that beat it then tied on
exits and crossed more often. Crossings counted past the lap, so a duck that
ran another lap before it left outranked one that left. On the same pairs
the new champion exited 85 times from the left and 43 from the right, and
from both doors in 43 pairs. From the right, half its exits came after
another lap, and 13 of the 18 visits that ran out of time had crossed five
times. The v7 build learned much less on other seeds. After 200 generations
the seed-3 champion crossed no held-out course, and the seed-2 champion
pushed screen-left from both doors, so from the left door it stood at the
entrance wall. Raising the mutation helped: kept at DirtSim's baseline, the
seed-1 and seed-3 populations cleared 2.0 and 0 gaps per course from their
worse door in generations 141 to 150, against 3.2 and 1.9 with raising.

`clock_duck_arrival_v8` counts nothing after the third crossing, so another
lap no longer scores. That made a perfect visit the top score. Garden's
screen run on seed 1 promoted a champion in generation 177 that played two
of its check's three course sets perfectly, and no leader could be checked
after that. On the same 100 Platforms pairs it exited 46 times from the left
and 47 from the right, and from both doors in 25 pairs. Most of its other
visits fell on the first two crossings. `clock_duck_arrival_v9` counts the ticks a duck had left when it exits. On
Parkour, where a course has either three or four gaps per crossing, Garden's
9,999-generation run on seed 1 evolved a generation-6,348 champion that exited
190 of 200 held-out visits (95 from each door, 90 of 100 courses from both,
averaging 30.9 seconds to the scripted duck's 48.5), with zero courses failed
from both doors. Because `v9` still accumulated gaps across completed crossings
ahead of ticks, promotions after 4/4 exits ratcheted on lucky high-gap course
draws (41 to 44 to 45 to 47 of 48 maximum), promoting a slower and weaker
generation-3,891 champion (135 of 200 held-out exits) along the way and locking
out all promotions for the final 3,651 generations: 3,363 of 3,591 4/4 leaders
were skipped before their robust check and all 100 4/4 robust medians failed on
gap count alone. Jumping straight into a wall zone without landing short of it
also skipped the final gap's credit. `clock_duck_arrival_v10` credits remaining
gaps when a crossing reaches the opposite wall and counts only the crossing
under way in `Score::gaps`, so equal-crossing exits (including fully exited
training batches) compare on ticks alone.

## NES games (`nes-falling`, `nes-smb`, `nes-smb-gym`, `nes-contra`, `nes-smb2`, `nes-bubble-bobble`, `nes-smb3`, and `nes-life-force`)

NES cartridges train through the shared `C3Genome` (`creature_polar_v2` /
`contra_polar_v1` / `smb2_polar_v1` / `bubble_bobble_polar_v1` / `smb3_polar_v1` /
`life_force_polar_v1` senses and
`creature_controls_v1` / `contra_controls_v1` / `smb2_controls_v1` /
`bubble_bobble_controls_v1` / `smb3_controls_v1` / `life_force_controls_v1`
outputs) and `CreatureTask` runner
rather than a separate trainer stack, inheriting island evolution, Rank-NES +
mutation arms, remote `engine-agent serve` hosting, Brain Inspector, lesion
knockouts, and cross-body transfer tests. [#758](https://github.com/aortez/space-wars/issues/758)

Each game implements `NesGameAdapter` (`crates/engine-agent/src/nes_training/`),
stepping `engine-nes` at 60 Hz with ordinary NES controller buttons during
gameplay (no game modifications; non-1-1 SMB1 starts only write SMB1's three
level-select bytes during boot, non-Stage-1 Contra starts only write `$0030`
once before `level_routine_00` reads the stage header, non-1-1 SMB2 starts
only write `$0635/$0531/$04E7/$0629` once on the Character Select screen before
SMB2 natively initializes the stage, and non-Round-1 Bubble Bobble starts only
use the ROM's Continue Round / Super Drunk `$0401/$0402/$049A` boot latch during
the 3-frame post-menu window before `$C698` loads the round). Headless training runs with `VideoOutput::Disabled` and caches per-phase post-boot
`RollbackSlot` snapshots for fast episode resets, while Training UI replay
enables `VideoOutput::Enabled` and presents cropped native NES frames
(`256×224`) alongside the Brain Inspector polar view.

- **`nes-falling`** uses the bundled MIT-licensed `falling.nes` cartridge
  (`scenarios/falling/assets/falling.nes`). Its polar sensor projects the shaft
  walls and rising hazard bars with exact velocities, plus coin and heart
  pickups as ego-centric objects. Curriculum tiers advance from 30s (`falling-survive`)
  through 45s (`falling-arcade`), mode 1 (`falling-night`), and 60s (`falling-turbo`),
  ranking full survival first, then 5s stages, coins collected, lives kept, and
  ticks alive.
- **`nes-smb`** targets user-supplied NTSC *Super Mario Bros.* `.nes` ROMs—never
  committed to the repository—supplied via `--rom <PATH>`, `SPACEWARS_NES_SMB_ROM`,
  or auto-discovered in `<config-dir>/roms/`. It defaults to population 100 across
  4 islands with 6 cases per generation. Its polar sensor projects SMB1's live
  2-screen `$0500..$069F` collision ring buffer (exact `$DF96` solidity minus
  `$DEBD` veto `0x5F`/`0x60`, bounded by the `$0725:$0726` loader head), dynamic
  moving platforms and elevators (`0x24..=0x2C`) with exact velocities, rotating
  firebars (`0x1B..=0x1F` via `$CCC7` positions), enemies (including Bullet Bills
  `0x33` and Bowser `0x2D`) using ROM `$E1FD` bounding boxes, Hammer Bro and
  Bowser hammers (`$002A..$0032`), underwater physics and whirlpool currents
  (`$0704` / `$046B..$047C`), power-ups, coins, and flagpole/castle-axe goals
  (`$24`/`$25`/`$C5`) into `CreatureObservation`, mapping `move`/`jump`/`run`/`dive`
  onto D-pad Left/Right, A, B, and Down. Its 10-tier curriculum (`smb-1-1` through
  `smb-full-game`) boots any of SMB1's 32 stages via three boot-time RAM writes
  (`$075F`/`$0760` on the title screen one frame before Start, and `$075C` right
  after Start switches `$0770` to `1`; `smb-1-1` and `smb-world-1` boot
  completely cold with zero RAM writes), drives all subsequent gameplay strictly
  through NES controller inputs, disallows warp-pipe skips, and progresses
  through 1-1, 1-2, 1-3, 1-4, the continuous World 1 gauntlet, underwater
  swimming (2-2/7-2), World 2, Worlds 3–5, Worlds 6–8, and all 32 levels.
- **`nes-smb-gym`** is a separate 5-tier procedural SMB1 training mode that
  runs inside the same verified NTSC *Super Mario Bros.* engine (preserving
  authentic NES physics, controls, enemy AI, collision, and PPU rendering) and
  binds the exact same `creature_polar_v2` / `creature_controls_v1` genome
  contract so trained brains transfer zero-shot to unmodified `nes-smb` stages
  (`--start-from-champion`, `--start-from-run`, `evaluate --task nes-smb`).
  Each generated course edits only PRG-ROM area/enemy stream tables via
  `CartridgeImage::with_prg_edit` inside scratch spans (`$A1AF..$A68D` and
  `$9D70..$9F00`), keeping original `0x25` intact so underground `$1F` exit
  pipes still jump into the real flagpole room:
  - **T0 (`smb-gym-basics`)**: 100% 1-screen mirrored bidirectional 1-waypoint
    rooms (exact interior-layout L↔R mirror via `entrance_right` so
    constant-right play scores zero worse-side exits), focused cleanly on
    decisive bidirectional movement, jump timing, and mandatory `Run/B`
    sprinting (no low ceilings or multi-waypoint switchbacks): narrow–medium
    pits (`2–4` tiles), wide 7-tile sprint pits (strictly impossible walking),
    standard pipe vaults (`h = 2–4`), and tall `h = 5` sprint pipes (`80 px`
    tall, strictly impossible at walking jump height `71 px`).
  - **T1 (`smb-gym-rooms`)**: 100% 1-screen mirrored bidirectional rooms for
    precision jumping, reversals, and dynamic sequential multi-waypoint goals
    (`goal` sensor + `ClockExit` beacon flip live upon each capture, guided by
    a gravity-aware 15×13 BFS geodesic progress field without synthetic sub-leg
    gap quantization so backing out around overhangs and dividers improves
    progress smoothly without vetoing full opposite-door clears): low-ceiling
    pit clearance, wall-flush 2-waypoint switchback climb, 3-waypoint Zig-Zag
    Tower, and 3-waypoint Dual-Wing Bridge + Drop, with T0 sprint rooms
    retained in review so `Run/B` stays intact.
  - **T2 (`smb-gym-scroll`)**: 4-screen randomized scrolling obstacle runs
    (pipes `h = 2–5`, pits `w = 2–6`, Goombas, Koopas, and 2-Goomba squads at
    irregular 6–10 tile spacing) ending at a flagpole.
  - **T3 (`smb-gym-combos`)**: balanced across low brick ceilings + real
    underground `$1F` sideways exit pipes, staircases over pits, elevated
    islands + horizontal patrol lifts (`0x28`), and tight obstacle combos /
    2-waypoint overhang switchbacks (~20% Big Mario starts).
  - **T4 (`smb-gym-real`)**: perturbed 3–4 screen slices drawn from all 19
    unique dry non-maze Worlds 2–8 SMB1 stages (`2-1..8-3`, holding out World 1
    `1-1..1-4` for genuinely unseen zero-shot transfer, excluding water
    `2-2`/`7-2` and maze loops `4-4`/`7-4`/`8-4`, and skipping windows whose
    post-spawn opening starts with an impassable 5+ tile sheer wall), mixing
    ~70% sampled standable 2D waypoint targets with ~30% authentic stage endings.
  Graduation exams require both the overall 75% worse-side exit threshold and at
  least one full paired clear in every major obstacle category (`T0`: narrow
  pit, wide sprint pit, pipe vault, tall `h = 5` sprint pipe; `T1`: low-ceiling
  pit, 2-waypoint switchback, 3-waypoint Zig-Zag arena, 3-waypoint Dual-Wing
  arena; `T3`: underground `$1F` pipe, staircases, islands + lift, tight combos,
  2-waypoint overhang switchback). Both `nes-smb` and `nes-smb-gym` report jump-efficiency and
  left-movement metrics (`jumps_per_visit`, `jumps_per_clear`,
  `left_move_fraction`) without penalizing the fitness score, and
  `engine-agent analyze` automatically appends a held-out zero-shot transfer
  table on unseen unmodified World 1 (`1-1`..`1-4`) across all 16 distinct start
  delays for every `nes-smb-gym` run.
- **`nes-contra`** targets user-supplied US NTSC *Contra* (Mapper 2 / UxROM,
  128 KiB PRG, CHR-RAM) `.nes` ROMs—never committed to the repository—supplied
  via `--rom <PATH>`, `SPACEWARS_NES_CONTRA_ROM`, or auto-discovered in
  `<config-dir>/roms/`. It defaults to population 100 across 4 islands with 6
  cases per generation and uses the 4-slot lossless `contra_controls_v1`
  profile (`move_x`, `aim_y`, `jump`, `fire` mapping 1:1 onto all 8 D-pad aim
  directions plus NES `A` and `B`, preserving real rising-edge firing for
  non-auto weapons and hold-to-fire for `M`/`L`) paired with `contra_polar_v1`
  (`31 + 12` self features encoding aim unit vector, prone/water/invincible
  posture, weapon mode, and outdoor/vertical/indoor/boss flags). Its polar
  sensor projects Contra's live scroll-aligned `$0680..$06FF` `BG_COLLISION_DATA`
  (floors, water, walls, exploding bridges) and moving platforms (floating
  rocks, mine carts) across horizontal, vertical (Stage 3 Waterfall), and
  pseudo-3D indoor base stages (Stages 2 & 4), alongside shootable enemies,
  indestructible bullets/beams, weapon pickups/capsules, boss/core weak spots,
  and Bill's own active bullets. Progress combines stage scroll/room advance
  with boss/core HP damage (reading boss-specific `ENEMY_VAR_1`/`ENEMY_VAR_4`
  fields where Contra stores real HP) and clears on `BOSS_DEFEATED_FLAG`
  (`$003B`). Its 10-tier curriculum (`contra-1` through `contra-full-game`)
  covers all 8 stages individually, 2-stage gauntlets across transitions, and a
  full 1-life 8-stage clear (Stages 1 → 8).
- **`nes-smb2`** targets user-supplied US NTSC *Super Mario Bros. 2* (Mapper 4
  / MMC3, 128 KiB PRG, 128 KiB CHR-ROM, 8 KiB PRG-RAM `$6000..$7FFF`) `.nes`
  ROMs—never committed to the repository—supplied via `--rom <PATH>`,
  `SPACEWARS_NES_SMB2_ROM`, or auto-discovered in `<config-dir>/roms/`. It
  defaults to population 100 across 4 islands with 6 cases per generation,
  rotates deterministically across all 4 playable characters (Mario, Princess,
  Toad, Luigi) by episode seed using real D-pad presses on the Character Select
  menu, and uses the 4-slot lossless `smb2_controls_v1` profile (`move_x`,
  `move_y`, `jump`, `action` mapping onto Left/Right, Up/Down for doors/vines/
  crouch-charge/digging, NES `A`, and NES `B` for pluck/grab/throw/run) paired
  with `smb2_polar_v1` (`31 + 14` self features encoding carried item, crouch
  charge, Princess float timer, climbing/ducking/quicksand posture, horizontal
  vs. vertical area, Subspace/jar state, key possession, boss/crystal/hawkmouth
  flags, and live character float/jump traits). Its polar sensor projects SMB2's
  live decoded PRG-RAM tilemap (`$6000..$695F`, plus `$0700..$07EF` in Subspace
  and jars) using the exact `TileSolidnessTable` across all 16 X/Y scroll
  phases, alongside pluckable grass, doors, vines, locked doors, bombs, keys,
  keys/Phanto/crystal/hawkmouth goals, and 9 object slots split by
  `SpriteFlags46E` into rideable/liftable vs. top-damage hazards and bosses.
  Multi-area progress credits distinct visited areas, key pickup/unlock, boss
  HP damage, crystal grab, and stage clears (waiting for `BonusChance` or
  `GameMilestoneCounter >= 2` so X-3 Birdo hawkmouths advance into the World
  Boss room rather than early-clearing, while disallowing Warp Jar skips). Its
  10-tier curriculum (`smb2-1-1` through `smb2-full-game`) covers 1-1, 1-2,
  1-3, World 1 continuous (1-1 → 1-3), World 2 desert, World 3, World 4 ice,
  World 5 midgame, Worlds 6–7 lategame, and a full 20-stage (`1-1` → `7-2`)
  clear.
- **`nes-bubble-bobble`** targets user-supplied US NTSC *Bubble Bobble* (Mapper
  1 / MMC1, 128 KiB PRG, 32 KiB CHR-ROM, Bank 7 vectors `$CE07/$E882/$CE61`)
  `.nes` ROMs—never committed to the repository—supplied via `--rom <PATH>`,
  `SPACEWARS_NES_BUBBLE_BOBBLE_ROM`, or auto-discovered in `<config-dir>/roms/`.
  It defaults to population 100 across 4 islands with 8 cases per generation,
  deterministically mixing 1-player solo Bub and 2-player Co-Op Bub+Bob (two
  instances of the same genome running with independent recurrent `C3State`s
  from each player's own seat perspective) on normal tiers while requiring 2P
  Co-Op on Super Drunk and Full Run (dual Lightning Potions and the true Happy
  Ending). It uses the 3-slot lossless `bubble_bobble_controls_v1` profile
  (`move_x`, `jump`, `bubble` mapping onto Left/Right, NES `A` jump/bubble-bounce,
  and NES `B` rising-edge bubble blow; Up/Down are masked out by the ROM)
  paired with `bubble_bobble_polar_v1` (`31 + 17` self features encoding facing,
  bubble cooldown, bubble-ride contact, invulnerability, speed/rapid/fire-or-lightning
  power-ups, local stage airflow `(x, y)`, trapped/remaining ratios, Hurry/Baron
  von Blubba pressure, pop/pickup goal type, boss mode, and 2P partner alive +
  relative `(dx, dy)`). Its polar sensor projects the live 24×32 tilemap
  (`$0500..$07FF`, where only `tile == 0` is solid and `tile == 7` is a
  pass-through brick) alongside free/trapped enemies, floating bubbles, Baron
  von Blubba, projectiles, fruits/pickups, Super Drunk + bottles + Lightning
  Potions, and the 2P co-op partner. Non-farmable progress tracks unique
  trapped enemies (bitmask), kills, stage clears, and Super Drunk potion/HP/giant-bubble/victory
  under a strict 1-life rule on either player while terminating Warp Umbrella
  (`$044D`) and Potion Bonus Room (`$045F`) skips as `TimedOut`. Its 10-tier
  curriculum (`bb-r1` through `bb-full-run`) spans Round 1, Rounds 1–9, 10–24,
  25–48, 49–74, 75–99, Secret Rounds A0–B2 (`100..=112`), Super Drunk Boss
  (`round 113`), a 10-round gauntlet, and a Full Run (`R1` → Super Drunk).
- **`nes-smb3`** targets user-supplied US NTSC *Super Mario Bros. 3* (Mapper 4
  / MMC3, 256 KiB PRG, 128 KiB CHR-ROM, internal `"SUPER MARIO 3"` header)
  `.nes` ROMs—never committed to the repository—supplied via `--rom <PATH>`,
  `SPACEWARS_NES_SMB3_ROM`, or auto-discovered in `<config-dir>/roms/`. It uses
  a 4-channel lossless controller profile (`smb3_controls_v1`: `move_x`,
  `move_y` for doors/vines/crouch/slope-slide/pipes, `jump` (`A`), `action`
  (`B` run/P-meter/carry/tail-whip/fire/hammer)) and `smb3_polar_v1` (`31 + 17`
  self features: suit power level, flight/projectile capabilities, P-meter,
  flight timer, holding, swimming, climbing, duck/slide, invulnerability,
  Kuribo's Shoe, autoscroll, vertical stage, P-switch timer, boss active/HP,
  facing), reading the live decoded PRG-RAM tilemap (`$6000..$794F`) with
  `$7E94..$7E9B` per-quadrant solidity thresholds, P-switch coin/brick swaps,
  dynamic moving lifts, 8 object slots (`$0661/$0671`), and 8 `SpecialObj`
  enemy projectiles (`$7FC6`). Mario always starts Small naturally, Warp
  Whistles are disallowed, and the harness navigates the World Map between
  cleared stages on multi-stage tiers while preserving Mario's carried suit.
  A 10-tier curriculum (`smb3-1-1` through `smb3-full-game`) spans all 90
  authentic playable stages across Worlds 1–8 (numbered stages, Fortresses,
  Airships, Desert Pyramid/Quicksand, Sky Spiral Tower, Piranha Traps, Tanks,
  Navy, Hand Traps, and Bowser's Castle).
- **`nes-life-force`** targets user-supplied US NTSC *Life Force* (Mapper 2 /
  UxROM, 128 KiB PRG, CHR-RAM, Bank 7 `"LIFE\0FORCE"` header and vectors
  `$E76B/$E70A/$E7D1`) `.nes` ROMs—never committed to the repository—supplied
  via `--rom <PATH>`, `SPACEWARS_NES_LIFE_FORCE_ROM`, or auto-discovered in
  `<config-dir>/roms/`. It defaults to population 100 across 4 islands with 6
  cases per generation, mixing solo 1P Vic Viper and 2P Co-Op (Vic Viper + Lord
  British sharing one genome with independent recurrent `C3State`s) by episode
  seed, with dedicated solo and 2P Co-Op full-game final tiers. It uses the
  4-slot lossless `life_force_controls_v1` profile (`move_x`, `move_y`, `fire`
  on NES `B`, and `power_up` on NES `A` rising edge for the Gradius upgrade
  bar) paired with `life_force_polar_v1` (`31 + 18` self features encoding
  horizontal vs. vertical stage orientation, scroll lock/speed, stage progress,
  Gradius power cursor/availability, Speed/Missile/Ripple/Laser/Option/Force
  Field levels, invulnerability, boss active/HP fraction, and 2P partner alive
  + relative `(dx, dy)`). Its polar sensor projects the ROM's live `$E3B8`
  terrain collision bitmap (`$0500..$05FF`, covering both horizontal and
  vertical stages including destructible terrain), all 17 object slots
  (capsules, shootable enemies, indestructible projectiles/hazards), Options,
  active boss weakpoints across all 6 bosses (Golem, Tetran, Intruder, Cranium,
  Pharaoh, and Zelos's 2-phase core), and the co-op partner. Ships always start
  at base power with the Konami code disabled (`$07EF == 0`) under a strict
  1-life rule (tracking peak lives per seat so 1-Up pickups never mask a later
  death), while Gradius upgrades carry naturally across stages on multi-stage
  tiers. A 9-tier curriculum (`lf-1` through `lf-full-2p`) covers all 6
  alternating horizontal/vertical stages individually, a 2-stage H↔V transition
  gauntlet, and full 6-stage + escape-tunnel clears in both 1P and 2P Co-Op.
- **Live scenario playback:** Saved or promoted C3 brains can drive the live
  `falling` and `nes` (SMB1, Contra, SMB2, Bubble Bobble, SMB3, and Life Force)
  client scenarios via `SPACEWARS_FALLING_BRAIN` / `SPACEWARS_NES_BRAIN` or
  `Settings.creature_brains.{falling_brain,nes_brain}`, with immediate human
  controller takeover whenever any button is pressed (per-seat in Bubble Bobble
  and Life Force 2P, so a human can watch Bot+Bot co-op or take over P1
  alongside Bot P2).
