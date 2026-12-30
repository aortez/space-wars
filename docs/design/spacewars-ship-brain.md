# Spacewars Ship: Unified Learned Brain Design

This document specifies the unified learned-brain control profile
(`ship_controls_v1`), observation schema (`ship_polar_v2`), multi-tier flight
and combat curriculum (`T0`–`T4`, plus future `T5` Clock Arena), and staged
integration for **Spacewars ships** on the general **C3 v5 neuroevolution
stack** (`C3Genome` + `PolarSensor` + `framework.local` remote trainer).

It pivots Spacewars ship learning from the earlier offline Python PPO /
supervised-imitation flight stack
([learned-flight-controller-v1.md](learned-flight-controller-v1.md),
[learned-flight-match-envelope-v2.md](learned-flight-match-envelope-v2.md)) onto
our native Rust evolutionary trainer
([general-trainer.md](general-trainer.md)). The retained Era 2
`learned-flight-stack-v3` (`learned flight v1`) and native rule bots
(`RulePilotV4`, `MissionPilot`) remain intact as live benchmarks and opponents.

All controls and physics follow the repository rules:

- **Shared controls:** A human player and a learned ship brain drive the exact
  same ship rigid body, analog thrust/brake limits, swept-wing dynamics,
  rocket rails, and continuous laser through ordinary `SurfaceSortieScenario`
  actions (`SurfaceSortieAction`, `SurfaceFlightAction`, `SurfaceWingAction`,
  `SurfaceWeaponAction`).
- **Real physical flight:** Training runs under `FlightControlMode::Learned`
  (real thrust, gravity, contact damage, weapons, and swept wings—with hidden
  landing-assist autopilot forces and boundary snap-back disabled).
- **One world scale:** Spacewars ships (`FLIGHT_BODY_LENGTH = 8.0 m`) and the
  Clock (`18.0 m/s²` gravity, metric coordinates) share `engine-rapier` and
  `PolarSensor::shared_for_body_length(8.0)`, so the same `ship_controls_v1` +
  `ship_polar_v2` contract transfers directly to future Clock Ship arenas.
- **Multi-level brain boundary:** Strategic planning remains above the brain.
  The planner (or training tier) supplies explicit navigation and weapon
  orders (`has_nav_goal`, `want_land`, `weapons_free`, and target coordinates);
  the single unified C3 brain executes flying, terrain avoidance, landing,
  lift-off, aiming, and dodging with zero flight-to-combat handoff seams.

---

## 1. Control profile: `ship_controls_v1`

A ship brain outputs **six** post-tanh values in `[-1, 1]` (neutral `0.0` is
strictly idle/off for every slot). Rejecting any non-finite or out-of-range
value releases all six channels to neutral and marks the decision invalid.

| Slot | Name | Decoding (`raw ∈ [-1, 1]`) | Physics Actuator / Meaning |
| --- | --- | --- | --- |
| `0` | `turn` | Continuous `[-1, 1]` (`-1000..=1000` milli) | `SurfaceSortieAction::horizontal` — continuous rotational steering (`±1.8 rad/s` open wings, `±0.7 rad/s` swept). |
| `1` | `thrust` | Analog `[0, 1]` via `raw.max(0.0)` (`0..=1000` milli) | `SurfaceFlightAction::thrust` — `0` when `raw ≤ 0` (clean coasting), smooth analog throttle over `(0, 1]`. |
| `2` | `brake` | Analog `[0, 1]` via `raw.max(0.0)` (`0..=1000` milli) | `SurfaceFlightAction::brake` — `0` when `raw ≤ 0`, smooth analog braking & rotational damping over `(0, 1]`. |
| `3` | `wings` | Held button (`raw > 0.0`) | `SurfaceWingAction::closed` — open wings (`false`) for agile turning and landing; swept wings (`true`) for high-speed cruise (`+45 m/s²` thrust, higher cruise speed, slower turning). |
| `4` | `cannon` | Held button (`raw > 0.0`) | `SurfaceWeaponAction::cannon` — fires the two side-rail rockets (`25` energy/round, `2.0 s` reload, capacity `2`). Holding during cooldown is legal ordinary input. |
| `5` | `laser` | Held button (`raw > 0.0`) | `SurfaceWeaponAction::laser` — fires the nose continuous beam (`12` energy/s, cuts terrain and damages ships; requires `10` energy to restart after depletion). |

### Why zero-neutral analog mapping (`raw.max(0.0)`)

- At initialization (`actor.bias = 0`, `tanh(0) = 0`), a freshly spawned genome
  outputs **zero thrust and zero brake** instead of fighting 50% thrust against
  50% brake.
- The brain can cleanly shut off thrust or brake without saturating `tanh` to
  `-∞`, while still retaining full thousandth-step analog feathering over
  `(0, 1]` for gravity hovering and soft touchdowns.
- Every positive-only actuator (`thrust`, `brake`, `wings`, `cannon`, `laser`)
  shares the exact same activation boundary at `0.0`.

---

## 2. Senses: `ship_polar_v2`

### Ship-body observation frame

Unlike ground walkers (which observe in gravity-upright coordinates), ships
observe in **ship-body coordinates** (`Observer::angle = ship.angle`, nose =
local `+y`, starboard = local `+x`):

- Thrust, rockets, and the laser beam always point along `+y`.
- Landing feet always point along `-y` (so upright landing over any planet pole
  or flat Clock floor corresponds to `gravity_x ≈ 0, gravity_y < 0`).
- Works identically in zero-gravity deep space, orbiting/spinning planets,
  obstructed craters, and the flat-gravity Clock arena.

### Polar geometry (`PolarSensor::shared_for_body_length(8.0)`)

- **`300 m` radius 360° polar field** (`37.5 × 8.0 m`, inner ring `2.0 m`,
  `23` radial bands × `64` sectors, sampled occupancy + overlap coverage).
- **`128` first-hit rays** (`hit, distance, surface_vel_x, surface_vel_y`) plus
  the **nearest-surface** record (`6` values).
- **`32` masked object records** (`CREATURE_OBJECT_WIDTH = 18` values each),
  keeping global landmarks first (`Planet`, `Sun` with `heat_radius`,
  `EnclosingEdge`) followed by nearest solids (opponent ship, active rockets/
  projectiles, asteroids, loose terrain chunks, and in future `T5` Clock arenas,
  falling digit blocks).

### Self, weapon & executive-order features (`31 + 22 = 53` scalars)

On top of the 31 shared `CREATURE_SELF_FEATURES` (built in the ship-body frame
with `goal_com`, `target_minus_com_velocity`, COM/origin velocities, spin,
local gravity, planet control-frame velocity & spin, remaining time, health,
grounded contact, weapon energy fraction, hull dimensions, cruise speed, thrust
limit, gravity magnitude, capability flags, and previous flight controls
`[prev_turn, prev_thrust, prev_brake, prev_wings]`), `SHIP_EXTRA_FEATURES`
appends 22 factual channels:

| Index | Feature | Range / Meaning |
| --- | --- | --- |
| `0` | `goal_near_x` | Fine-scale ship-frame nav goal `x` clamped to `[-1, 1]` over `24 m` (`3` body lengths) for pinpoint arrival and landing pads. |
| `1` | `goal_near_y` | Fine-scale ship-frame nav goal `y` clamped to `[-1, 1]` over `24 m`. |
| `2` | `wing_sweep` | Current physical wing sweep fraction in `[0, 1]` (`0` open, `1` fully swept). |
| `3` | `supported_feet_fraction` | Contact-supported landing feet `/ 2.0` (`0.0`, `0.5`, or `1.0`). |
| `4` | `settle_progress` | Current arrival-dwell or landing-settle progress fraction in `[0, 1]`. |
| `5` | `solar_exposure` | Current solar heat hazard exposure fraction in `[0, 1]`. |
| `6` | `rounds_loaded_fraction` | Loaded rocket count `/ 2.0` (`0.0`, `0.5`, or `1.0`). |
| `7` | `reload_progress` | `1.0` when all rails loaded, else active reload progress in `[0, 1]`. |
| `8` | `laser_recharging` | `1.0` while laser is locked out recharging after energy depletion, else `0.0`. |
| `9` | `previous_cannon` | Previous applied cannon trigger (`0.0` or `1.0`). |
| `10` | `previous_laser` | Previous applied laser trigger (`0.0` or `1.0`). |
| `11` | `took_hit_recently` | Exponentially decaying `[0, 1]` damage-recency indicator (`0.96^tick`). |
| `12` | `has_nav_goal` | `1.0` when a navigation waypoint/pad order is active, else `0.0`. |
| `13` | `want_land` | `1.0` when the active nav order asks for an upright landing/settle on feet, else `0.0` (hover/fly arrival). |
| `14` | `weapons_free` | `1.0` when authorized to fire cannon/laser; `0.0` requires holding fire (trigger discipline). |
| `15` | `fire_target_x` | Local combat target displacement `x / 300 m` (zero when `!weapons_free` or no target). |
| `16` | `fire_target_y` | Local combat target displacement `y / 300 m`. |
| `17` | `fire_target_rel_vx` | Local combat target relative velocity `x / 70 m/s` (enables learned lead-aiming without a solver). |
| `18` | `fire_target_rel_vy` | Local combat target relative velocity `y / 70 m/s`. |
| `19` | `fire_target_health` | Combat target remaining health fraction in `[0, 1]` (`0.0` when none). |
| `20` | `goal_vel_near_x` | Fine-scale ship-frame relative nav velocity `x` clamped to `[-1, 1]` over `8 m/s` (`nav_goal_velocity - flight.ship.velocity`, matching the arrival dwell & brake origin frame; zero when `!has_nav_goal`). |
| `21` | `goal_vel_near_y` | Fine-scale ship-frame relative nav velocity `y` clamped to `[-1, 1]` over `8 m/s` (`0.0` when `!has_nav_goal`). |

`31 + 22 = 53` self features fits directly inside `CompiledCreatureEncoder`'s
existing `MAX_SELF_WIDTH = 64` buffer with zero encoder layout changes.

---

## 3. Curriculum: T0–T4 (+ Future T5 Clock Arena)

Every training case runs as a **left/right mirrored pair** (initial bearing,
heading offset, target offset, planet spin, and opponent spawn mirrored across
the symmetry axis) with **worse-side-first** lexicographic scoring so ships
cannot cheat by turning or orbiting in one direction only.

| Tier | Pattern slug | World & Orders | Skills learned |
| --- | --- | --- | --- |
| **T0** | `ship-flight` | Open-space static & moving waypoints across short (`20–70 m`) and long (`90–180 m`) ranges, varied starting speeds and spins. `has_nav_goal=1, want_land=0, weapons_free=0`. | Continuous steering, analog thrust/brake feathering, swept-wing cruise vs. open-wing arrival dwell (`pos ≤ 4 m`, `vel ≤ 1.5 m/s`, `spin ≤ 0.35 rad/s` for `0.5 s`), strict hold-fire discipline (`0` shots). |
| **T1** | `ship-terrain` | Destructible planet terrain + real Spacewars gravity (`1.2–18 m/s²`), spinning/moving planet frames, craters/arches, and sun/asteroid detours. `has_nav_goal=1, want_land=0, weapons_free=0`. | Gravity compensation, terrain/crater clearance, orbiting and moving-frame tracking, swept-wing transfers, sun-heat avoidance. |
| **T2** | `ship-landing` | Touchdown onto marked planet surface pads (`want_land=1`) AND grounded/tilted/crater lift-off to an ascent waypoint (`want_land=0`). `weapons_free=0`. | Upright feet-down descent (`LandingPhase::Landed` for `0.5 s` with zero hull damage) and jammed/tilted surface recovery without hull damage. |
| **T3** | `ship-gunnery` | Armed intercept & firing range around a planet/asteroids (`weapons_free=1`) against stationary and moving/evading target ships + mixed `weapons_free=0` hold-fire retention cases. | Nose aiming, rocket lead vs. continuous laser beam, energy/reload budgeting, collision avoidance while firing, retaining hold-fire discipline. |
| **T4** | `ship-dogfight` | Full 1v1 combat around planet terrain + asteroids vs. scripted Spacewars combat bots (`RulePilotV4`) **and** self-play against hall-of-fame / cross-island ship brains (matching Clock Tanks T2). | Evasive maneuvering, terrain cover, swept-wing pursuit/disengagement, counter-fire, and multi-island combat styles. |
| **T5** *(future)* | `ship-clock` | Ships flying, dodging, and dogfighting around the giant destructible Clock digits under `18 m/s²` gravity using the identical `ship_controls_v1` + `ship_polar_v2` contract. | Tight indoor-gravity maneuvering, shooting through/around destructible numerals, Clock arena dogfights. |

Current training recipe: **`spacewars_ship_v5`** (`ship_polar_v2` + `ship_controls_v1`,
default `6` mirrored pairs/generation across `4` islands, `20 s` / `1200`-tick visits),
with T0 (`ship-flight`) stabilization shaping tightened to a `5.0 m/s` relative-speed
scale and `0.25/0.25/0.50` speed/spin/joint weights while T1 and T2 ascent retain the
`14.0 m/s` (`0.40/0.40/0.20`) schedule.

---

## 4. Staged Implementation Roadmap

### Slice 1 — Contracts, 6-Action `C3Genome`, `ShipEpisode` & Throughput Benchmark (implemented)
1. Added `SHIP_PROFILE` (`ship_controls_v1`), `SHIP_SENSES` (`ship_polar_v1`),
   `SHIP_SLOTS` (`["turn", "thrust", "brake", "wings", "cannon", "laser"]`),
   `ShipControls`, `ShipDecision`, `BodyProfile::ship()`, and
   `BrainBinding::ship()` in `crates/engine-common/src/brain_controls.rs`.
2. Added `SHIP_EXTRA_FEATURES` (`20` features) and `ship_extras` on
   `CreatureObservation`, plus body-relative observation support
   (`SurfaceSortieState::observe_ship_into`) in `engine-rapier` /
   `scenario-spacewars`.
3. Generalized `C3Genome` (`crates/spacewars-ai/src/c3.rs`) from hardcoded `4`
   outputs to `MAX_ACTIONS = 6` (`19,958` parameters for ships; `infer_n::<N>`,
   `infer_ship`, `infer_actions`, `action_count`), keeping all existing 4-action
   organisms (Duck, Crow, Tank, Spaceling) unchanged and bit-identical.
4. Built the lightweight headless `ShipEpisode` harness in
   `scenarios/spacewars/src/surface_sortie/ship_episode.rs`, profiled and
   optimized `PolarSensor` in `crates/engine-rapier/src/world/polar.rs`
   (adding exact-parity `Polyline` BVH segment culling, cached
   `RotatedWedgeCache` + rotated-frame SIMD cuboid/`CompoundSummary`
   rasterization, rotated-polygon analytic 2D SAT, and precomputed ray
   directions), and measured single-core `--release` end-to-end throughput
   (`ship_c3_benchmark`, full 60 Hz physics + 300 m polar sensing + 6-action
   C3 inference):
   - **`T0 OpenFlight`:** `9,822 ticks/s` (`163.7× RT`; `step 18.1 µs`, `obs 70.3 µs`, `infer 13.0 µs`, ~`4.1 s/gen` for `100` pop × `8 × 20 s` on `24` workers; up from `1,548 ticks/s` / `25.8 s/gen`).
   - **`T1/T2 Planet`:** `12,585 ticks/s` (`209.7× RT`; `step 16.6 µs`, `obs 51.3 µs`, `infer 11.3 µs`, ~`3.2 s/gen`; up from `1,717 ticks/s` / `23.3 s/gen`).
   - **`T3/T4 Duel (2× C3)`:** `4,243 ticks/s` (`70.7× RT`; `step 31.6 µs`, `obs 181.2 µs`, `infer 22.6 µs`, ~`9.4 s/gen`; up from `739 ticks/s` / `54.1 s/gen`).
   - **`Full Arena`:** `5,519 ticks/s` (`92.0× RT`; `step 68.1 µs`, `obs 92.4 µs`, `infer 12.5 µs`, ~`7.2 s/gen`; up from `1,155 ticks/s` / `34.6 s/gen`).

### Slice 2 — T0–T4 Curriculum, Scripted Reference, `engine-agent` & UI (implemented)
1. Implemented mirrored T0–T4 case generators (`ShipFlight`, `ShipTerrain`,
   `ShipLanding`, `ShipGunnery`, `ShipDogfight`), lexicographic
   worse-side-first scoring, hold-fire discipline checks, graduation gates, and
   T4 self-play dual-seat episodes in
   `scenarios/spacewars/src/surface_sortie/ship_training.rs`, validated by a
   scripted `ship_controls_v1` reference baseline passing all five tiers.
2. Wired `CreatureTask::SpacewarsShip` (`--recipe ship-spacewars`,
   `spacewars_ship_v1`) into `engine-agent` (`Trainer`, `ManagedServer` /
   queue, dual-seat T4 self-play league & replay validation,
   `AnalysisSuite::SpacewarsShip`, `LiveCreatureDriver::decide_ship`) and
   `engine-client` (Training Setup, Training Manager / Queue / Filter, dual-seat
   playback, and 6-channel Brain Inspector with `Turn`, `Thrust`, `Brake`,
   `Wings`, `Cannon`, and `Laser` causal attribution).
3. Ready to build (`deploy/build-garden.sh`), deploy to `framework.local` and
   `garden.local`, and queue `ship-v1`.

### Slice 3 — Live Spacewars Match Integration & Benchmarks (in progress)
1. **Live `"c3 ship"` match seat (implemented):**
   - `MaterialMissionPilot::ship_orders()` (`crates/spacewars-ai/src/mission_ship_orders.rs`)
     translates `MissionBot`'s strategic executive (`Launch`, `Transfer`,
     `Capture` orbital arc vs aligned `want_land = true` touchdown, `AvoidSun`,
     `Disengage`, `Hunt`, `Assault`, `Raid`, `Repair`, `Colonize`) into
     orthogonal `ShipOrders`, returning `None` on non-ship phases (on foot,
     landed hatch exit, escape pod, tank, recovery) so scripted `MissionBot`
     resumes cleanly.
   - `SpacewarsController::C3ShipBot` (`"c3 ship"` in match launcher/settings)
     runs `C3ShipHost` (`crates/engine-client/src/client_scenarios/surface_sortie/mission/c3_ship.rs`)
     under `FlightControlMode::Learned` with automatic library selection of the
     highest-generation `SpacewarsShip` brain (or `SPACEWARS_SHIP_BRAIN` /
     `settings.creature_brains.spacewars_ship_brain`), graceful fallback to
     scripted `MissionBot` when no ship brain is installed, live `scene brain`
     hot-swap support, and optional `SPACEWARS_C3_SHIP_COMBAT=0` gating to
     isolate nav+landing from combat.
   - `engine-agent brain promote --remote <HOST:PORT> <RUN> --name <NAME>`
     fetches a remote run's champion via `GetRunChampion` directly into the
     local creature-brains library without needing SSH copies or a remote
     server restart.
2. Future follow-ups: standalone Ship Duel preset, head-to-head match
   benchmarks against `"learned flight v1"` / `RecoveryBot`, and `T5` Clock
   Ship Arena / live Clock Ship visits when ready.
