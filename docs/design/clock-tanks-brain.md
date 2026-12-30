# Clock Tanks & Scorched Earth: Learned Tank Brain Design

Clock Tanks hosts a Scorched Earth duel. Training, live Clock duels and
[standalone Scorched Earth](../scorched-earth.md#saved-tank-pilots) use
the same `tank_polar_v3` observations and `tank_controls_v1` controls.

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

## 2. Senses: `tank_polar_v3`

A tank hull is `~4.0 m` wide (`BEAM_HALF_WIDTH = 2.1 m`). Reusing
`PolarSensor::shared_for_body_length(4.0)` yields a **`150.0 m` 360° polar
field** (`37.5 × 4.0 m`, `1.0 m` inner ring) — covering the entire Clock Tanks
battlefield (`~132 m` wide, `72–88 m` duel range) including every hill crest,
crater, standing Clock digit, and falling digit block in one canonical sensor.

### Self and ballistic features (`31 + 16 = 47` features)

The 31 shared `CREATURE_SELF_FEATURES` include a direction to the move
goal or target, velocity and spin, gravity, time remaining, ground contact,
health, body dimensions and previous controls in `[drive, aim, power, fire]`
order. `TANK_EXTRA_FEATURES` supplies 16 channels for the cannon, orders
and running gear.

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

Human and neural pilots can turn the wheels at any pitch. Each tire
reports physical contact, even against a wall. The grounded flag requires
a contact normal with an upward component above 0.001 to ignore rounding
noise on vertical faces. The CPU separately checks whether it can settle to
fire. The four inputs added in `tank_polar_v3` change the network width.
Earlier tank brains need retraining.

### Dynamic object stream (`objects[0..32]`)

The polar `objects` tensor carries bounded local-frame positions, velocities,
and radii for:

- The opponent tank (`ObjectKind::TankEnemy` / landmark),
- Active shells in flight (own shells + enemy shells with live velocity
  vectors, enabling both **learned shot bracketing** and **incoming-shell
  dodging** using `C3Genome`'s 32 recurrent units), and
- Nearby falling Clock digit blocks (so a tank can drive out from under a
  25.6-tonne falling numeral).

---

## 3. Curriculum, Opponents & Multi-Island Combat Styles

The pilot plays each case twice, once from each end of the same seeded hill
with the same orders and cover. Its sensors keep their world directions.
Training episodes skip the 6-second theatrical intro/outro (`Raising`,
`BeamDown`, `Settling`, `BeamUp`, `Withdrawing`) and spawn both tanks settled
on the hills ready to fight.

| Tier | Pattern slug | Environment & Opponent | Skills learned |
| --- | --- | --- | --- |
| **T0** | `tank-range` | About 30% hold-fire patrols and 70% stationary targets after a 1.5–4 second ceasefire. Both drills can have digits. The ceasefire can include a move order. | Follow orders, stay upright and learn to hit a target. |
| **T1** | `tank-digits` | Destructible Clock digits overhead (`Classic`/`Matrix`/`Sans`/`Serif`) + `CpuPolicy::Sweep` / `Reactive` opponent firing back. | High-arc lobbing vs. low direct shots under digits, shooting through or collapsing numerals, dodging after hits, surviving craters and falling blocks. |
| **T2** | `tank-duel` | Full Clock Tanks hills + destructible digits vs. mixed `CpuPolicy::Reactive` (with dodge) and `CpuPolicy::Plotted` opponents. | Full real-time artillery combat, anticipating plotted counter-battery fire, repositioning under fire, closing vs. sniping trade-offs. |

### Scoring and live duels

The tank preset splits 100 pilots across four islands. Each pilot gets
four pairs of drills per generation. The trainer compares the weaker side
first. A **success** means reaching a patrol point without firing or
earning a kill. On unfinished visits, milestones count thirds of the
distance to a patrol point or quarters of enemy health taken away.
Hits, proximity and progress also break ties. These four terms clear on
success, so the score alone cannot tell you how a pilot won.

`engine-agent queue --remote framework.local:7878 inspect 44 --last 1`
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

Run `engine-agent tank-bench --remote framework.local:7878 --brain '#44'`
to fetch a champion once and play the battles locally. This leaves the
training queue and the local roster alone. For repeat comparisons, pass
`--brain path/to/pilot.json.zst` or a library name without `--remote`.

- Scorched plays all six CPU choices from both seats on 20 pine hills,
  with fresh pilot memory and a 60-second limit per game. Use
  `--seeds 42,492` for two hills, `--seconds 180` for longer games or
  `--both-ready` to remove the right-hand CPU's opening wait.
- `--clock` plays the digits and duel tiers from both seats on 40 seeds,
  with Clock's opponents and 25-second limit. An enemy that destroys itself
  without giving the pilot kill credit is listed separately from timeouts.
- `Fire%` measures how often the pilot presses fire while the cannon is
  ready. Compare both sides alongside shots, damage and rollovers.
  `--json-out` writes a new file with the genome ID and each battle.
  Keep results outside the checkout. `--format json` prints the same data.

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
memory. This check cannot isolate a single cause. The game and benchmark
always use the full observation.

---

## 4. Staged implementation roadmap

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
