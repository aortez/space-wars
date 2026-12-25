# Clock Crow: Joust Flight Controls, Energy, and Learned Brain Design

This document specifies the playable and learnable **Clock Crow** control
profile (`crow_controls_v1`), its modified NES *Joust* flight and energy model,
its physical interactions with Clock digits and room objects, and the staged
plan for training learned crow brains with distinct personalities.

All controls and physics follow the repository rules:

- **Shared controls:** A human player and a learned brain issue the exact same
  `crow_controls_v1` commands through the same actuator and physics world. No
  control is simplified or auto-repeated for training.
- **One world scale:** All lengths, speeds, impulses, and accelerations are in
  Spacewars metric units (`layout.pitch = 4.0 m`, `SURFACE_GRAVITY = 18.0 m/s²`,
  60 Hz fixed tick `DT = 1/60 s`).
- **Existing scripted callers preserved:** The scripted `Flight` autopilot used
  by Chess, Magpie, and existing ambient visits remains untouched until learned
  crows are explicitly promoted.

---

## 1. Control profile: `crow_controls_v1`

A crow brain or player outputs four channels (`[-1, 1]` before decoding; neutral
is zero for every channel):

| Slot | Name | Type | Meaning |
| --- | --- | --- | --- |
| `0` | `move_x` | Continuous `[-1, 1]` | Analog horizontal thrust in flight (with momentum and air-braking) or analog waddle/skid on a perch or floor. Rounded to thousandths (`i16` in `-1000..=1000`). |
| `1` | `flap_y` | Continuous `[-1, 1]` | Vertical bias sampled when a wingbeat triggers (`+1` strong climb, `0` gentle neutral Joust flap, `-1` full downward dive-flap). Rounded to thousandths (`i16` in `-1000..=1000`). |
| `2` | `flap` | Fresh-press button (`> 0`) | While perched/grounded, launches a Duck-style variable-height leg jump (wings stay folded; releasing early cuts jump height). Once released and pressed again midair, each rising edge fires one discrete Joust wingbeat. Holding does **not** auto-repeat. |
| `3` | `peck` | Fresh-press button (`> 0`) | Rising edge triggers a beak peck on a perch/floor, or a midair peck/head-bob attempt. Holding does **not** auto-repeat. |

### Biased vertical flap curve

When `flap` fires a wingbeat, `flap_y` (`y ∈ [-1, 1]`) maps continuously and
monotonically to a signed vertical force scale `s(y) ∈ [-1, 1]`:

```text
s(y) = 0.5 + 0.5 * y    for y >= 0    (y =  0.0 -> +0.5, y = +1.0 -> +1.0)
s(y) = 0.5 + 1.5 * y    for y <  0    (y = -1/3 ->  0.0, y = -1.0 -> -1.0)
```

- **Neutral tap (`y = 0`):** Delivers `+0.5 * F_MAX` upward — classic *Joust*
  tapping works with zero vertical stick input and gives fine hovering and
  landing-flare control.
- **Up + Flap (`y = +1`):** Delivers `+1.0 * F_MAX` upward — explosive burst
  climb (clears more than a full digit cell in one beat from a standstill).
- **Down + Flap (`y = -1`):** Delivers `-1.0 * F_MAX` downward — active
  power-dive with the exact same peak force magnitude downward as upward,
  allowing crisp stoops through tight gaps or beneath digits.

---

## 2. Modified NES *Joust* flight physics

The controlled crow uses the existing dynamic Rapier disc body (`Bird::crow`,
`radius = 0.4 * pitch = 1.6 m`, `density = 0.5`, `friction = 0.8`, locked
rotation, CCD with `0.25 * pitch` prediction). Unlike the scripted elevator
autopilot in `crow/flight.rs`, there is **no artificial 55% passive glide lift**:

- **Gravity & vertical drag:** Full room gravity `g = 18.0 m/s²` (`SURFACE_GRAVITY`)
  with light vertical air drag `k_y = 0.45 / s` and a CCD-safe vertical speed
  cap of `36.0 m/s` (`9.0 pitches/s`). Releasing `flap` lets horizontal momentum
  and gravity carry the bird in a smooth parabolic swoop.
- **Grounded leg jump into flap time:** Pressing `flap` while perched or
  grounded performs a Duck-style leg jump (`JUMP_HEIGHT_PITCHES = 1.15`, `4.6 m`
  apex at full hold, `0.08` energy cost, `0.5x` early-release velocity cut for
  short perch hops, wings folded in `Phase::Hopping`). Holding the button rides
  the jump without flapping; releasing and pressing `flap` again in midair
  immediately spreads the wings (`Phase::Flying`) and enters Joust flap time
  with no wingbeat cooldown blocking the first flap.
- **Snappy wingbeat cadence:** One wingbeat spans **12 ticks (`0.20 s`, max 5.0
  flaps/s)** — `1` tick wind-up, `4` ticks powered impulse spread smoothly by a
  half-sine weight, and `7` ticks recovery — preventing overlapping impulses
  while staying crisp like NES *Joust*.
- **Peak flap impulse:** `F_MAX = 14.4 m/s` (`3.6 pitches/s`):
  - Neutral flap (`+7.2 m/s`): single tap hops `~1.44 m` (`0.36 pitches`);
    `2.5` taps/s balances `18 m/s²` gravity for steady level cruise.
  - Full Up + Flap (`+14.4 m/s`): single tap climbs `~5.76 m` (`1.44 pitches`).
  - Full Down + Flap (`-14.4 m/s`): snaps downward into a fast stoop.
- **Continuous horizontal flight & perch waddle:**
  - Airborne: continuous lateral acceleration `a_x = 32.0 m/s² * move_x` up to
    `v_x_max = 26.0 m/s` (`6.5 pitches/s`), with gentle coast drag `k_x = 0.65 / s`
    when `move_x == 0`. Pushing opposite to travel brakes and reverses facing.
  - Perched / grounded: continuous waddle up to `10.0 m/s` (`2.5 pitches/s`)
    with responsive skid braking (`40.0 m/s²`) so fast landings settle with a
    short *Joust*-style skid instead of snapping dead.
- **Wing pose visualization:** Upward strokes sweep the wing from raised (`+1`)
  through lowered (`-1`) proportional to impulse; downward dive-flaps (`s < 0`)
  tuck/snap upward into a steep stoop pose so bold dives read clearly on screen.

---

## 3. Energy system (continuous flight, no nuke-spam)

The crow tracks a normalized energy reserve `energy ∈ [0.0, 1.0]` matching Clock
Duck's energy fraction and overhead meter conventions (the meter hides at `1.0`
and renders only while below full):

- **Regeneration (rest happens on the glide and on perches):**
  - **Active wingbeat stroke (12 ticks):** **`0.0 / s`** — muscles are working,
    not recovering.
  - **Airborne glide (between strokes):** **`+0.50 / s`**.
  - **Perched / standing still:** **`+0.65 / s`**, tapering down to `+0.48 / s`
    at full waddle speed.
- **Flap energy cost:**
  ```text
  cost(s) = 0.05 + 0.13 * s²
  ```
  - **Neutral flap (`s = +0.5`):** `cost = 0.0825`.
  - **Up + Flap (`s = +1.0`) or Down + Flap (`s = -1.0`):** `cost = 0.18`
    (**2.18×** the cost of a neutral flap).
  - **Zero-vertical beat (`s = 0.0`):** `cost = 0.05`.
- **Verified flight regimes:**
  - **Continuous level cruise (`2.5` neutral flaps/s):** `50%` stroke / `50%`
    glide → average regen `+0.250 / s` vs. burn `0.206 / s` (**net surplus
    `+0.044 / s`** — sustainable indefinitely, and smoothly refills energy in
    midair after a climb burst!).
  - **Sustained gentle climb (`~3.0` neutral flaps/s):** mild net drain
    (`-0.048 / s`), allowing long smooth climbs before a brief glide.
  - **Max-rate neutral mash (`5.0` flaps/s, `0%` glide):** `0.0 / s` regen vs.
    `0.4125 / s` burn — drains full tank in `~2.4 s`.
  - **Max-rate Up + Flap spam (`5.0` flaps/s, `0%` glide):** `0.0 / s` regen vs.
    `0.90 / s` burn — drains full tank in `~1.1 s` (~5 power flaps).
- **Exhaustion behavior (graceful fatigue, never a dead brick):**
  - When `energy >= cost`, the full requested impulse fires and deducts `cost`.
  - When `energy < cost`, remaining energy is spent and impulse scales linearly
    with `energy / cost` down to a tired-flutter floor of `0.15` of neutral
    (`~1.08 m/s`, which at 5 Hz produces `5.4 m/s² < 18 m/s²` so mashing on an
    empty tank flutters downward until the bird glides briefly to recover).
  - A `0.20 s` glide immediately restores a full neutral flap.

---

## 4. Solid digit Joust bounces and pecking

### Solid digit collisions

A player- or brain-controlled crow needs the **entire lit clock face** to be
physical, not just one-way top perches:

- All anchored lit digit cells are mirrored into a single fixed compound body in
  `ClockArena` (`CROW_DIGITS`, `1` body + up to `MAX_DIGIT_CELLS` cuboid
  colliders with `restitution = 0.0`, `friction = 0.65`), rebuilt only when the
  displayed cells change (same pattern as Aquarium and Tanks).
- **Top landings:** Because collider restitution is `0.0`, landing on a digit
  top, floor, snow pile, or treetop sticks cleanly without awkward vertical
  pogoing.
- **Side and underside Joust bounces:** When the crow is airborne and strikes a
  non-footing solid surface (contact normal `|nx| > 0.5` or `ny < -0.5`) with
  incoming closing speed above `2.0 m/s`, the controller reflects the closing
  component along the contact normal with `BOUNCE_RESTITUTION = 0.55` (and a
  minimum crisp rebound of `3.2 m/s` on moderate side hits) — matching the
  tactile platform deflection of NES *Joust*.
- **Rollover clearance:** If a minute rollover lights a cell directly over the
  crow's disc, the crow is nudged to the nearest clear face outside the new
  cells rather than receiving a violent solver ejection.

### Pecking (grounded and midair)

- **Grounded / perched `peck`:** Enters a crisp `16`-tick peck (`22`-tick
  cooldown) showing the `PECKING` silhouette pose and projecting a beak-tip
  interaction point in front of the bird (nudging loose dynamic bodies like
  coins or snowballs if within beak reach and recording a peck contact).
- **Midair `peck`:** Enters a `12`-tick midair beak-jab / head-bob (`18`-tick
  cooldown) rendered via the `lean` pose channel (so wings remain visible while
  flying!). Checks the same beak-tip reach zone in front of the crow so hovering
  beside a coin, digit, snowball, or the Duck genuinely attempts a peck, and in
  open air produces a readable head-bob.

---

## 5. Staged implementation & learned brain roadmap

### Slice 1 — Playable Joust Crow (implemented)

1. `CROW_PROFILE` (`crow_controls_v1`), `CrowControls`, and `CrowDecision`
   decoder in `crates/engine-common/src/brain_controls.rs`.
2. `ClockCrowInput` and `TogglePlayerCrow` / `PlayerCrowInput` scenario
   actions + diagnostics (`ClockPlayerCrowState`) mirroring `ClockDuckInput`.
3. `scenarios/clock/src/crow/joust.rs` (Duck-style grounded leg jump into Joust
   flap time, biased `flap_y` curve, energy system, solid-digit Joust bounces,
   ground + midair pecking) and `CROW_DIGITS` compound solid face in
   `ClockArena`.
4. Controlled crow wing poses (including dive-flap tuck and folded-wing hop),
   midair peck head-bob, ground peck, and overhead energy meter when `< 1.0`.
5. Keyboard (`K` toggle player crow, `Left/Right` `move_x`, `Up/Down` `flap_y`,
   `Space/Z` `flap`, `X` `peck`) and gamepad (Left Stick X/Y, A `flap`, X/B
   `peck`) controls in `engine-client`.

### Slice 2 — Crow Senses, Curriculum & Multi-Island Training (implemented)

1. **Senses (`crow_polar_v2`):** Reuses `PolarSensor::shared_for_body_length(3.2)`
   (`120 m` full Clock-face reach, `0.8 m` inner ring) plus `31` shared
   `CREATURE_SELF_FEATURES` and `10` `CROW_EXTRA_FEATURES` (`stroke_ready`,
   `stroke_progress`, `wings_open`, `peck_ready`, `goal_is_perch`,
   `goal_is_peck`, `goal_is_exit`, `goal_near_x`, `goal_near_y`,
   `settle_progress`) packed into `C3Genome` (`self_width = 41`). The near-goal
   offset channels (`tanh(Δ / 4 pitch)`) preserve crisp sub-cell alignment near
   4 m digit tops where room-scale `Δ / 120 m` shrinks below 0.03.
   `C3Lesion::NoGoal` and causal sensory attribution cover both the goal vector
   and `crow_extras[4..10]`, while body attribution covers the crow's wing/peck
   timing flags (`crow_extras[..4]`).
2. **Curriculum (`CreatureTask::ClockCrow`, recipe `clock_crow_joust_v2`,
   CLI `--recipe crow-clock`, 100 genomes / 4 islands, `32 s` visits, mirrored
   left/right):**
   - **T0 · Flight (`crow-flight`):** Single cross-room digit perch landing
     (`12`-tick calm settle with `peck` released so T0 brains cannot latch
     `peck = 100%`) followed by a reverse-direction upper exit on the spawn
     side. Teaches takeoff, horizontal braking, precision perch landings, and
     bidirectional flight cleanly before chaining multiple perches.
   - **T1 · Perches (`crow-perches`):** Quiet face with two elevated perch
     stops on opposite sides followed by an upper exit.
   - **T2 · Solid Digits & Rollovers (`crow-digits`):** All four Clock fonts
     (`Classic`, `Matrix`, `Sans`, `Serif`) with solid digit cuboids, Joust
     side/underside rebounds, floor dive/climb, and a live mid-visit minute
     rollover.
   - **T3 · Forage & Peck (`crow-forage`):** Swoop to ground, digit-top, and
     midair hover-peck targets, trigger an explicit `peck`, perch calmly, and
     climb back out through the central colon corridor or outer aisles.
   - A scripted reference crow using only ordinary `crow_controls_v1` inputs
     solves 100% (`192/192`) of fresh mirrored seeds across T0–T3.
3. **Training UI, Brain Inspector & Analysis (`engine-agent` + `engine-client`):**
   - Selectable as **Clock crow · Joust Flight** in Training setup, headless
     `engine-agent --recipe crow-clock`, and remote `:7878` watch/control.
   - Output meters, Brain Inspector rail/header/attribution, memory/goal
     lesions, `Vs Script`, `Random`, `Challenge`, Insights, and brain-library
     saving all support `CreatureTask::ClockCrow` (`Move X`, `Flap Y`, `Flap`,
     `Peck`).

### Slice 3a — Live Autonomous Neural Clock Crows (implemented)

1. **Settings & Brain Library (`ClockCrowBrainMode`):**
   - `ClockSettings::crow_brains` (`Mix` default, `Neural`, `Scripted`) exposed
     as **Crow Brains** under Clock Settings → Visitors (both Pause and
     Launcher menus), plus `CreatureBrainSettings::clock_crow_brain` and the
     `SPACEWARS_CLOCK_CROW_BRAIN` override.
   - `LiveCreatureDriver::decide_crow()` decodes `crow_controls_v1` directly
     from saved `ClockCrow` brains in the creature brain library.
2. **Live Neural Flocks (`scenarios/clock/src/crow/polar.rs` + `ClockCrowBrainHost`):**
   - `CrowEpisode` and live Clock visits share `observe_joust_crow_into`
     (`crow_polar_v1`, 38 self features + 120 m polar map).
   - When a neural visit is selected, `ClockState::claim_crow_visit_for_brain()`
     converts the whole 1–4 bird `CrowVisit` onto Joust physics sharing a
     single solid `CrowDigits` compound face, assigning each flockmate its own
     independent `LiveCreatureDriver` / `C3State` (cycling across installed
     island brains in multi-bird flocks so distinct lineages fly together).
   - Ambient neural crows follow seeded digit-perch / optional floor-peck /
     upper-exit itineraries, respect `DEADLINE` / `CROW_TICKS`, hide the human
     energy meter, yield immediately to human `K` takeover (`TogglePlayerCrow`),
     and defer live `crow_brains` mode changes until the active visit ends.

### Slice 3b — Weather, Flock & Roommates Curriculum (next)

1. Train initial T0–T2 `ClockCrow` brains on `framework.local`
   (`engine-agent --recipe crow-clock`) and promote distinct island lineages to
   the creature brain library.
2. Expand to **T3 · Weather, Flock & Roommates** (rain/puddles, snow piles,
   flockmates, and curious visits near the Duck) once base T0–T2 task mastery
   is established.
