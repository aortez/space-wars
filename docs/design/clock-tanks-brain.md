# Clock Tanks & Scorched Earth: Learned Tank Brain Design

Clock Tanks hosts a Scorched Earth duel. Training, live Clock duels and
[standalone Scorched Earth](../scorched-earth.md#saved-tank-pilots) use
the same `tank_polar_v5` observations and `tank_controls_v1` controls.

All controls and physics follow the repository rules:

- **Shared controls:** A human player (`SeatControls`) and a learned tank brain
  (`TankControls`) drive the exact same sprung-wheel vehicle and cannon
  actuators at the exact same continuous rates. No absolute-angle shortcut or
  ballistic solver is handed to the brain.
- **One world scale:** Clock Tanks (`scenarios/clock/src/events/tanks/entry.rs`)
  and Scorched Earth already operate at Spacewars' metric scale (`scale = 1.0`,
  `SURFACE_GRAVITY = 18.0 m/s²`, 60 Hz fixed tick `DT = 1/60 s`, meters and
  tonnes).
- The scripted CPUs check their footing and the escape route on a steep
  slope. Human and neural pilots decide when to reverse.

---

## 1. Control profile: `tank_controls_v1`

A tank brain or player outputs four channels in `[-1, 1]` (neutral is zero for
every channel), mapping 1-to-1 onto `scenario_scorched_earth::SeatControls`:

| Slot | Name | Type | Meaning |
| --- | --- | --- | --- |
| `0` | `drive` | Continuous `[-1, 1]` | Sprung-wheel hill throttle (`+1` right, `-1` left), rounded to thousandths (`i16` in `-1000..=1000`). Drives hills, crests, craters, and dodges incoming shells or falling digits. |
| `1` | `aim` | Continuous `[-1, 1]` | Continuous turret elevation rate (`±40°/s`, matching human `SeatControls`), rounded to thousandths (`i16` in `-1000..=1000`). Clamped to `cannon::MIN_ELEVATION..=MAX_ELEVATION` (`5°..85°`, or zenith-crossing in planet mode). |
| `2` | `power` | Continuous `[-1, 1]` | Continuous muzzle velocity rate (`±12 m/s²`, matching human `SeatControls`), rounded to thousandths (`i16` in `-1000..=1000`). Clamped to `cannon::MIN_POWER..=placement.max_power()` (`12..~56 m/s`). |
| `3` | `fire` | Held button (`> 0`) | Fires a cannon round whenever `cannon::may_fire` succeeds (`RELOAD_TICKS = 75` / `1.25 s`, `MAX_ROUNDS_PER_CANNON = 4`, `MAX_ROUNDS = 8`). Holding during reload is legal ordinary input and never queues hidden retries. |

### Forward-compatible extensibility for future munitions and tools

Tanks will eventually support multiple munition types (e.g., standard HE
shell, bunker-buster, cluster, or existing experimental laser/water/dirt tools)
and utility power-ups. `tank_controls_v1` deliberately ships with a single
standard shell and the crisp 4-channel core that fits `C3Genome`'s existing
4-head actor cleanly:

- **Control evolution (`tank_controls_v2`):** When additional munitions or
  tools enter gameplay, a new versioned profile (`tank_controls_v2`) will
  append optional slots (such as `ammo_cycle` / `tool_use`) after the four core
  slots without rearranging slots `0..4`, allowing `BrainBinding` capability
  checks to keep `v1` and `v2` cleanly separated.
- **Future observations** — Active munition ID and tool
  readiness flags will append to the end of `TANK_EXTRA_FEATURES` so base
  chassis, turret, and polar geometry channels keep stable semantics.

---

## 2. Senses: `tank_polar_v5`

A tank hull is `~4.0 m` wide (`BEAM_HALF_WIDTH = 2.1 m`). Reusing
`PolarSensor::shared_for_body_length(4.0)` yields a **`150.0 m` 360° polar
field** (`37.5 × 4.0 m`, `1.0 m` inner ring) — covering the entire Clock Tanks
battlefield (`~132 m` wide, `72–88 m` duel range) including every hill crest,
crater, standing Clock digit, and falling digit block in one canonical sensor.

### Self and ballistic features (`31 + 21 = 52` features)

The 31 shared `CREATURE_SELF_FEATURES` include a direction to the move
goal or target, velocity and spin, gravity, time remaining, ground contact,
health, body dimensions and previous controls in `[drive, aim, power, fire]`
order. `TANK_EXTRA_FEATURES` supplies 21 channels for the cannon, orders,
running gear, recent impacts and fine goal displacement.

| Index | Feature | Range / Meaning |
| --- | --- | --- |
| `0` | `barrel_world_sin` | `sin(world_barrel_angle)` in `[-1, 1]` |
| `1` | `barrel_world_cos` | `cos(world_barrel_angle)` in `[-1, 1]` (encodes facing + elevation directly) |
| `2` | `power_fraction` | `(speed - min_power) / (max_power - min_power)` in `[0, 1]` |
| `3` | `reload_ready` | `1.0` when `cannon::may_fire` is `Ok`, else `0.0` |
| `4` | `reload_progress` | `1.0` when ready, else elapsed reload fraction in `[0, 1]` |
| `5` | `target_health_fraction` | Primary target remaining health in `[0, 1]` |
| `6` | `own_shells_fraction` | Own active shells in flight / `MAX_ROUNDS_PER_CANNON` |
| `7` | `enemy_shells_fraction` | Enemy active shells in flight / `MAX_ROUNDS_PER_CANNON` |
| `8` | `last_shot_age` | Ticks since firing divided by 300, capped at 1 |
| `9` | `took_hit_recently` | Falls linearly from 1 to 0 over 180 ticks after a hit |
| `10` | `has_move_goal` | A movement waypoint is set |
| `11` | `has_fire_target` | A live target or fire point is set |
| `12` | `hull_pitch_sin` | Sine of hull angle from world horizontal |
| `13` | `hull_pitch_cos` | Cosine of hull angle, negative when inverted |
| `14` | `left_wheel_contact` | The left wheel touches a surface |
| `15` | `right_wheel_contact` | The right wheel touches a surface |
| `16–17` | `own_impact_x`, `own_impact_y` | Last physical impact of our own round relative to our current position, divided by 150 m in world directions |
| `18` | `own_impact_recently` | Falls from 1 to 0 over two seconds after the impact. All three channels then clear. |
| `19` | `goal_near_y` | Height of the current waypoint or target relative to the tank’s centre of mass, divided by 12 m and clipped to ±1. Zero without an order. |
| `20` | `goal_near_x` | Horizontal offset to the same waypoint or target, divided by 12 m and clipped to ±1. Right is positive from either seat. Zero without an order. |

The ordinary goal vector still spans 150 m. A 3 m rise appears as 0.02
in the long-range channel and 0.25 in the fine channel. A waypoint
6 m to the left reads −0.04 and −0.5 respectively. The pilot sees
where its round landed and must decide what to do next. Expired rounds,
rounds leaving the field and the opponent's shots never set this marker.
The two-second window spans a 1.25 s reload.

Human and neural pilots can turn the wheels at any pitch. Each tire
reports physical contact, even against a wall. The grounded flag requires
a contact normal with an upward component above 0.001 to ignore rounding
noise on vertical faces. The CPU separately checks whether it can settle to
fire. The new horizontal channel in `tank_polar_v5` changes the network
width. Earlier tank brains need retraining.

### Dynamic object stream (`objects[0..32]`)

Targets, the pilot's shells and incoming shells have distinct object
tags. Incoming shells also appear in the hazard cells. Standing digits,
falling blocks and other solid obstacles share the physical world.

## 3. Training and graduation

Each seed runs from both starting positions with fresh memory. The same
landscape and orders apply to both pilots. The sensors keep their world
directions. Both tanks settle before the 25-second clock starts.

| Tier | Pattern | Exercises | Success |
| --- | --- | --- | --- |
| T0 | `tank-patrol` | Drive to a waypoint ahead and return to the start. | Hold fire throughout and stop at both destinations within 25 seconds. |
| T1 | `tank-range` | Level firing bays split by a steep central destructible dirt wall, crossing two independent factors in a 2×2: short (`36–56 m`, `6–8 m` wall) vs. long (`56–80 m`, `7–10 m` wall) range × immediate fire vs. a `0.75–2 s` opening ceasefire. Every T1 generation covers all four cells plus one rotating fifth pair; graduation exams draw 2 pairs per cell. | Survive, obey delayed-fire ceasefires when active, and earn a credited kill on the stationary target (the wall blocks flat `5°` direct fire and punishes charging into the wall with self-damage). |
| T2 | `tank-hills` | Open hills with the left or the right end higher. | Kill the stationary target, including from below. Fire is authorized immediately. |
| T3 | `tank-cover` | Standing Clock digits or a standard standalone Scorched pine field. Clock can issue a staging order. | Observe a 1.5–4 s ceasefire, then kill the stationary target. |
| T4 | `tank-digits` | Destructible digits and a Sweep or Reactive CPU with dodging off. | Win under return fire. |
| T5 | `tank-duel` | Dodging Reactive and Plotted opponents, plus neural sparring in training. | Win full duels. |

On patrol, the two variants place the first waypoint 12–15 m or 15–18 m
ahead. The left seat starts by driving right and the right seat starts
by driving left. A pilot that always drives in the same world direction
therefore misses the first waypoint from one seat and cannot complete
a round trip from either.

At each stop the hull must stay upright and supported within 3.5 m of
the marker at no more than 0.8 m/s for 12 consecutive ticks. After the
first stop the marker moves to the tank's settled starting position.
The timer and pilot memory continue through the turn. The second leg
measures distance from the actual stopping point. The same rules apply
to patrol reviews and graduation exams.

The preset splits 100 pilots across four islands. Each pilot gets six
pairs per generation. T0 uses six patrol pairs. T1 uses five range pairs
and one patrol review. From T2 onward, four pairs exercise the current
tier and two revisit earlier tiers. T5 keeps a CPU pair alongside
opponents from other islands and archived champions.

For graduation, the median validation result must clear at least 75% of
the current tier and 50% of reviews, rounded up, from each side. A fresh
exam then requires six of eight successes per side on the current tier
alone. Each exam uses four pairs of each variant. The hills exam includes
eight starts from below across the two seats. Passing requires at least
four of those starts to succeed. Patrols cannot count toward a gunnery
exam. T5 is the final tier.

### Scoring and live duels

The trainer compares the weaker side first. Successes, milestones, hits
and proximity precede partial progress. On Clock Tank curriculum tiers that
include earlier-tier review pairs, once a pilot clears the primary graduation
bar (`>= 75%` worse-side primary exits), review retention up to the `>= 50%`
review threshold ranks ahead of extra primary clears above the bar so
pilots cannot get stuck at `5/5` primary clears with `0/1` patrols. Once
both bars are met, normal lexicographic comparison resumes. Each patrol leg
earns one milestone at a third of the initial distance closed, a second at
two thirds and a third for a complete stop. Driving through the marker earns
at most two. Firing on either leg invalidates the whole patrol and removes
all milestones. Combat milestones count damage quarters. On a successful
visit the residual terms clear and faster completion breaks ties.

For each authorized round, measure the distance from the muzzle to the
target at launch and the closest approach during that flight. Only score
the round once its outcome is known. A blocked barrel or self-damaging
round earns no proximity credit. A valid round earns the fraction of
its own launch distance closed. A near miss must come within 12 m and
close at least half of the launch distance, even at close range.
The best fraction supplies 60% of combat
progress, with credited enemy damage supplying the other 40%. Closing
the distance before shooting can help land a hit but earns no shell
progress by itself. Actual damage and indirect digit kills still count.
A self-kill clears combat credit. The trigger and aim input counters
describe commands, including commands held against a mechanical stop.

`engine-agent queue --remote framework.local:7878 inspect RUN --last 1`
shows counts for each side of the latest population and the median sample
that earned the champion promotion. Both include any review drills. Each
reports completed patrols and kills separately, shots, unauthorized shots,
credited hits and damage, self-damage, self-kills and visits with a rollover.
A tank that rolls and recovers still counts once. Only generations evaluated
by a trainer that records these counters have this breakdown.

Both clients resolve the Clock tank preference, a named brain, or
`SPACEWARS_CLOCK_TANK_BRAIN` against the same library. Clock rotates the
roster between visits. Scorched uses the match seed and seat index to pick
a repeatable pairing and resets each pilot's memory on restart. Both clients
fall back to scripted pilots if the roster is empty.

The observation builder lives in `scenario_scorched_earth::pilot`. In a
standalone duel the other tank is the fire target and there is no movement
order. The time input counts down the same 25 seconds as in training and
stays at zero for the rest of the duel. Both pilots see the battlefield
before either receives this tick's drive, aim, power or fire input. Player
joins and tank selection settle before the client assigns the pilots.

### Comparing a pilot with the scripted opponents

Run `engine-agent tank-bench --remote framework.local:7878 --brain RUN`
to fetch a champion once and play the battles locally. This leaves the
training queue and the local roster alone. For repeat comparisons, pass
`--brain path/to/pilot.json.zst` or a library name without `--remote`.

- Scorched plays all six CPU choices from both seats on 20 pine hills,
  with fresh pilot memory and a 60-second limit per game. Use
  `--seeds 42,492` for two hills, `--seconds 180` for longer games or
  `--both-ready` to remove the right-hand CPU's opening wait.
- `--patrol` tests the usual forward-first order and an independent
  reverse-first order from each seat on the same hills. The table separates
  all four combinations and counts first stops, complete trips and visits
  with unauthorized fire. JSON records `first_stop_tick` when a pilot
  received the return order, even if it later fired.
- `--range` plays T1 through T3 on 40 seeds from each seat. It counts
  shots fired during the ceasefire and the number of battles affected.
  For a short check use `--range --seeds 42,1066` to cover both T3 hosts.
- Compare a frozen brain on identical seeds with `--without-near-x`,
  `--without-height` or `--without-impact`. These switches mask the selected channels
  at decision time. They measure reliance on those observations. To
  measure how a sensor affects learning requires a separate training run.
- `--clock` plays the digits and duel tiers from both seats on 40 seeds,
  with Clock's opponents and 25-second limit. An enemy that destroys itself
  without giving the pilot kill credit is listed separately from timeouts.
- `Fire%` measures how often the pilot presses fire while the cannon is
  ready. Compare both sides alongside shots, damage and rollovers.
  `--json-out` writes a new file with the genome ID and each battle.
  Keep results outside the checkout. `--format json` prints the same data.

The combat table splits starts by side and height and counts wins from both ends
of the same battlefield. Height differences under 0.5 m count as level.
Launch statistics include rounds still in flight at the limit. JSON
records elevation, power, positions and outcomes for each launch. A null
end means the round was still flying. The recovery comparison takes the
first new launch strictly after the first self-damaging impact. A round
already in flight cannot be a response. Only resolved follow-ups count
toward repeat damage or hits.

In a paired check against Learning + move, three early range champions
gave a stronger average fire signal from the left on all 20 hills while
ready. After the first five seconds, the generation 34 pilot fired 195
times from the left and twice from the right. Every trigger press while
ready produced a shot.

To investigate, replay the observations in separate copies of the network
without feeding their decisions back into the duel. In this check, zeroing
only horizontal target displacement left the bias at 20 hills for all three
pilots. Zeroing horizontal barrel direction instead reduced it to 4, 4 and
0 hills for generations 11, 18 and 34. Clearing memory every tick also
changed the split. The pilots appear sensitive to barrel direction and
memory. This check cannot isolate a single cause. The game and the default benchmark use the full observation.

---

## 4. Implementation history

### Slice 1 — Shared Control Contract, External Seats & Throughput Benchmark (implemented)

1. `TANK_PROFILE` (`tank_controls_v1`), `TANK_SENSES` (`tank_polar_v1`),
   `TankControls`, `TankDecision`, `BodyProfile::tank()`, and
   `BrainBinding::tank()` in `crates/engine-common/src/brain_controls.rs`.
2. Per-slot `external_seats: [Option<SeatControls>; 2]`, `TankControlState`,
   and `HostedDuel::set_external_seat` / `tank_control_state` / `set_seat_label`
   / `reset_reload` in `scenario-scorched-earth` (so either or both tanks can be
   driven by human/brain `SeatControls` alongside CPUs with zero physics drift).
3. **Measured release throughput** (`clock_scale_combat_duel_throughput_benchmark`,
   132 m Clock-scale destructible hills, 192 grains, slumping, 19 shells/duel):
   **`366.8 ms` per 20 s duel (`3,272 ticks/s`, `54.5×` realtime on 1 core)**.
   With 24 workers on `framework.local` (including polar sensing + AVX-512 C3),
   a 25 s combat window with 4 mirrored pairs per generation (`8` visits/genome)
   is projected at `~15–20 s/gen` — fast enough for full multi-island evolution
   without altering terrain or cannon physics.

### Slice 2 — `tank_polar_v1`, T0–T2 Curriculum, Trainer & UI (implemented)

1. Extended `CreatureObservation` with `TANK_EXTRA_FEATURES` (`10` features,
   `self_width = 41`), added `CreatureTask::ClockTank` +
   `ClockTankCoursePattern` (`tank-range`, `tank-digits`, `tank-duel`), and
   generalized `C3Genome` (`SensesSchema::{Creature, Crow, Tank}`).
2. Built combat-only `TankEpisode` (`scenarios/clock/src/events/tanks/episode.rs`)
   with shared `observe_tank_into` and scripted reference baseline using ONLY
   ordinary continuous `tank_controls_v1` actuators (`100%` on T0 `TankRange`,
   strong T1 `TankDigits` & T2 `TankDuel` win rates against live CPUs).
3. Wired `engine-agent` (`--recipe tank-clock`, `clock_tank_duel_v1`,
   `tank_controls` replay traces, `AnalysisSuite::ClockTank`, `LiveCreatureDriver::decide_tank`)
   and `engine-client` training UI + Brain Inspector (`Drive`, `Aim`, `Power`, `Fire`).

### Slice 3 — Live neural Clock Tanks and Scorched Earth duels (implemented)

1. Clock assigns a pilot per seat from the saved roster. The director can
   give a seat a movement or fire order, or switch its pilot during a visit.
2. Standalone Scorched Earth uses the same sensor, brain library, control
   rates and gun reload. The player can take either tank or watch a fight
   in Demo. Driving courses and terrain experiments keep their own drivers.

### Six-tier artillery training

The `clock_tank_duel_v6` recipe keeps `tank_polar_v5`, `tank_controls_v1`,
and `islands_pinned_nes_v6` unchanged while decoupling T1 `tank-range` into an
independent 2×2 of range (`36–56 m` vs. `56–80 m`) × fire authorization
(immediate vs. `0.75–2.0 s` ceasefire, preserving identical range width and
wall geometry across matched pairs) across every training generation,
validation sample, graduation exam, and default `tank-bench --range` suite.
Start with a fresh tank training run (earlier tank checkpoints roll forward
under the new recipe without affecting non-tank runs), while existing
`tank_polar_v5` library brains remain compatible with live Clock, standalone
Scorched, and `tank-bench`.
