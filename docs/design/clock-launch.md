# Clock rocket launch

The opt-in `clock-launch` scenario brings the canonical `engine-rapier`
vertical launch stack (`LaunchCradle`, `PropellantTank`, `FuelPress`, and
the closed-loop autonomous `Launcher` controller) directly into the living
Clock world alongside an established evergreen tree, real wall-clock time,
and Clock's weather and event physics.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario clock-launch
```

## Elevated timber launch trestle on the Clock floor

Unlike Spacewars' destructible planet, Clock's floor is a solid slab (or
responsive drain panels during rain). To provide genuine `1.50 m` exhaust
clearance without bypassing `Thruster::exhaust_clear`, two floor-bolted
compound timber trestle bents (`LEFT_TRESTLE` and `RIGHT_TRESTLE`) raise the
split launch deck `1.60 m` above `layout.floor_y`:

- **Real structural connections:** Both timber bents are dynamic rigid
  bodies anchored to `ARENA_FLOOR` via Clock's `house_pin` joints (which
  survive slab <-> responsive-panel transitions when panels close cleanly).
  `LaunchCradle`'s multi-hop `ground_root` resolves `table -> LEFT_TRESTLE -> ARENA_FLOOR`
  and `stop -> RIGHT_TRESTLE -> ARENA_FLOOR`. Breaking a trestle floor anchor
  or placing an obstacle inside the `1.60 m` open blast shaft disarms
  ignition immediately without spending propellant.
- **Canonical Tier-1 hardware & workshop parity:**
  - Salvaged `37.5 kg` pod `Thruster` (`1.8 kN`, `0.5 s` remaining charge —
    exact post-proof-burn state of a Clock workshop pod motor).
  - Dry `12.5 kg` `PropellantTank` (`TankSpec::SMALL`, `22.5 kg` propellant
    capacity, `7.5 kg/s` burn rate, `±3°` mechanical rate-damping gimbal).
  - Two `11.25 kg` `PlankCut::Floor` workshop floorboards (`FLOORBOARD_HALF`
    = `0.075 m × 0.50 m`), matching Clock's `Evergreen::saw_plank` boards in
    dimensions, mass, and rotational inertia.
- **Zero-hack vertical alignment:** `STOP_OFFSET = 0.2515 m` (clearing
  Rapier's contact margin past `tank::HALF.y = 0.2500 m`) lets `Launcher`
  seat the `35.0 kg` fueled tank within `0.2 mm` of the motor axis and
  `0.04°` of vertical.

## Measured flight performance under Clock's 18 m/s² gravity

Every body runs inside `ClockArena`'s `PhysicsWorld` at Spacewars world
scale (`1 m`, `1 t`, `1 s`, uniform `18 m/s²` gravity):

- **Autonomous assembly to ignition (`Launcher`):** `17.17 s` (pegs stop,
  hops the exhaust shaft, pegs loading table, hauls and presses both
  `11.25 kg` floorboards into `22.5 kg` of real propellant mass, slides and
  clamps the `35.0 kg` tank onto the motor nose, retreats `2.65 m` clear,
  and opens the valve).
- **Burnout & Clock departure:** `3.00 s` tank burn (`22.5 kg` at `7.5 kg/s`,
  `v_e = 240 m/s`) followed by the salvaged motor's `0.50 s` remaining
  charge (`3.50 s` total burn) lifts the `72.5 -> 50.0 kg` vehicle straight
  past the Clock digits to **`~64.8 m` burnout altitude at `~43.4 m/s`**
  (`~121 m` apogee), clearing the top of **4:3 cabinet (`94 m`)**, **5:3
  HyperPixel (`75 m`)**, and **16:9 (`71 m`)** Clock frames into space.
- **Persistent trestle & post-launch Clock life:** Once the rocket clears
  the top of the Clock (`y > bounds_max.y + 2.0 m`), its departure is
  recorded in `ClockStrandedAccounting.rockets_launched`, the departed
  rocket bodies leave the arena, the scorched timber trestle and pegged
  guides stay standing on the Clock floor, and the spaceling returns to
  ordinary Clock life.

## Living Clock progression: Workshop → Treehouse → Rocket Launch

Beyond the direct `clock-launch` preview, the living Clock now connects a
stranded spaceling's finished home and powered timber workshop directly into
autonomous rocket construction (`scenarios/clock/src/stranded/launch/progression.rs`):

1. **Prerequisite:** After a stranded spaceling survives a tank battle,
   runs a `0.50 s` proof burn on its salvaged pod thruster, builds a
   2-board treehouse in live evergreen boughs, and settles quietly inside
   for `HOME_DWELL_BEFORE_LAUNCH` (`4 minutes` of calm weather), it checks
   that its horizontal floor mill still holds its salvaged thruster
   (`>= 0.25 s` charge) and uncut `PlankCut::Floor` stock (`THIRD_DECK`),
   and surveys a clear bank site for the elevated trestle.
2. **Real milling & motor reclamation (`LaunchPrep`):**
   - Exits its treehouse cleanly past the roof eave and flies down to its
     floor mill (`DescendToMill`), unpinning the mill first if previously
     secured against a storm (`UnpinMill`).
   - Operates canonical `Sawyer::replacement` and `Evergreen::saw_plank` to
     mill one real `11.25 kg` `THIRD_DECK` board off the `52.50 kg` mill
     block (`MillPropellant`: `52.50 -> 41.25 kg`).
   - Walks behind the horizontal motor and releases the real clamp joint via
     `TestStand::unmount_low` (`UnclampMotor`), reclaiming the exact same
     salvaged `pod::POD_JET` (`0.50 s` charge).
   - Hand-saws a second real `11.25 kg` board off the now-unclamped
     `41.25 kg` stub (`ResawSecondBoard`: `41.25 -> 30.00 kg + 11.25 kg`).
     Every gram of the original `75.00 kg` felled evergreen block is
     conserved: **`22.50 kg` treehouse + `22.50 kg` rocket fuel + `30.00 kg`
     workshop stub = `75.00 kg`**.
3. **Trestle construction & departure:** Constructs `PadLaunch` on a clear
   bank spot using that exact salvaged motor and both real `11.25 kg`
   boards (leaving the 2-board treehouse intact in the evergreen boughs),
   flies onto the `1.60 m` launch deck, presses both boards into `22.50 kg`
   (`3.00 s`) of live propellant, and launches straight out the top of the
   Clock frame (`rockets_launched += 1`). Any intervening Clock event pauses
   `LaunchPrep` cleanly without losing the motor or sawn board and resumes
   once quiet weather returns.

## Crewed Field Foundry & Starship Core escape (`clock-crewed-launch` and Living Clock Act II)

Launching the Tier-1 beacon rocket (`rockets_launched == 1`) is no longer the
end of the Clock story — it unlocks **Act II**, where the `250.7 kg` armored
spaceling operates a real **Field Foundry** on the Clock floor, smelts and
casts its own `45 kg` heavy propellant tank and `45 kg` `StarshipCore`
(`PayloadStage`), assembles and fuels the canonical Tier-2 heavy rocket, and
leaves the Clock under its own power in its unfolded Spacewars starship:

```sh
cargo run --locked --profile ci -p engine-client -- --scenario clock-crewed-launch --seed 42
```

### Elevated heavy launch & foundry complex under 18 m/s²

Because Clock's uniform `18 m/s²` gravity never falls off with altitude and
`ThrusterSpec::HEAVY` requires `2.00 m` of clear exhaust space:

- **Elevated `2.20 m` heavy trestle, Field Foundry apron, and cantilevered
  gantry:** Two compound timber bents (`HEAVY_LEFT_TRESTLE`, `HEAVY_RIGHT_TRESTLE`)
  bolt onto the same static `ARENA_FLOOR` slab via real `house_pin` joints
  (`2.20 m > 2.00 m` exhaust clearance). The left apron carries the unanchored
  `1.70 m × 0.20 m` `ClockFoundry` hearth (`-6.05 m`) and two `75.0 kg` golden
  alloy ingots (`-7.30 m`, `-7.95 m`) beside the cantilevered `3.70 m` service
  deck (carrying two `75.0 kg` evergreen-density timber fuel blocks), the
  `130 kg` open-throat `CrawlerSled`, and the dry `135 kg` heavy booster
  (`14.4 kN`). Neither `HeavyTank` nor `StarshipCore` exists at start — both
  must be physically forged on the hearth.
- **Physically honest induction smelting (`ClockFoundry`):** Shares exact
  physical rules with Spacewars' `FieldFoundry`:
  - The hearth must be bolted (`1.0 s`, `HULL` anchor `foundry_pin`) onto
    `HEAVY_LEFT_TRESTLE` while rooted to `ARENA_FLOOR`; breaking `foundry_pin`
    or a trestle floor anchor halts fabrication without spending ore or energy.
  - Each `1.5 s` induction pour consumes one steady `75.0 kg` alloy ingot staged
    on the crucible (`output_mass = 45.0 kg <= 75.0 kg`, remainder slag), draws
    `0.45 / s` from the suit's unified energy pool (`-30%` net grounded energy),
    and checks the volume above the hearth via `current_cuboid_is_clear`.
  - Cast 1 produces the dry `45.0 kg` `TankSpec::HEAVY` propellant tank; the
    spaceling airlifts it onto the gantry deck (`Carry::over_ledge`), hops over
    to roll and lock `CrawlerSled` + `HeavyBooster` over the `0.42 m` blast
    shaft, clamps the forged tank, and presses both `75.0 kg` timber blocks
    into `150.0 kg` of propellant (`50 kg/s`, `v_e = 288 m/s`).
  - Cast 2 produces the square-symmetric `45.0 kg` `StarshipCore`
    (`0.44 m × 0.44 m`, matching Spacewars Planetary Start); the spaceling
    airlifts it onto the now-empty gantry deck, seats it atop the fueled
    `HeavyTank`, and bolts `core_clamp` (`Job::PayloadClamp` in `engine-rapier`).
- **Stage 1 — `14.4 kN` heavy booster burn (`3.00 s`):** Canonical
  `CrewLauncher` climbs atop the bolted `StarshipCore` (`PayloadStage`), bolts
  its real `FixedJoint` structural crew harness, and opens the valve. The
  `625.7 -> 475.7 kg` crewed stack lifts straight past the lower Clock digits
  to **`~33 m` altitude at `+25 m/s`**. Breaking a trestle floor anchor or
  obstructing the `2.20 m` blast shaft halts ignition honestly without
  spending propellant.
- **Stage 2 — Burnout stage separation & unfolded starship climb:** The tick
  the heavy tank burns dry, `core_clamp` releases with a real
  momentum-conserving separation kick (`-2.5 m/s` on the spent `180 kg`
  Stage-1 `HeavyBooster + HeavyTank`, balanced by `+1.52 m/s` on the
  `295.7 kg` crewed upper stage). While the spent Stage-1 hull arcs back down
  onto the Clock floor, the forged `StarshipCore` unfolds its seat-colored
  Spacewars delta wings and lights its `45.0 m/s²` Spacewars-spec main drive
  (verified against the intact structural crew harness, with inertia-scaled
  attitude stabilization and banking authority up to `±0.55 rad` to cancel
  Stage-1 drift), climbing cleanly out the top of **4:3 cabinet (`94 m`)**,
  **5:3 HyperPixel (`75 m`)**, and **16:9 (`71 m`)** Clock frames
  (`Gone::EscapedByRocket`, `accounting.escaped_by_rocket += 1`).
- **Persistent monuments after departure:** Once the spaceling and its
  departed `StarshipCore` leave the Clock (`spaceling` becomes `None`),
  `Scene.monument` (`HeavyMonument`) keeps the elevated launch trestle,
  anchored **Field Foundry**, cantilevered gantry, locked crawler sled, and
  returning/settled spent Stage-1 booster & empty tank physically live and
  rendered on the Clock floor alongside any standing treehouse and Tier-1
  trestle.

### Living Clock Act I → Act II bridge (`RecoveryDrop`)

In a normal living Clock (outside the opt-in preview scenarios), `20 seconds`
of calm floor after a naturally stranded spaceling's Tier-1 beacon rocket
clears the top of the Clock (`rockets_launched == 1`), a retro-braked orbital
recovery capsule (`RECOVERY_POD`) descends from the top border under real
`18 m/s²` gravity with guided retro-thrust, touches down on a clear floor
bank away from the treehouse and Tier-1 trestle, and unpacks the Field
Foundry, alloy ingots, and dry Tier-2 heavy rail kit. The spaceling jetpacks
over to the `2.20 m` foundry deck, anchors the hearth, smelts and mounts both
`HeavyTank` and `StarshipCore`, rides the two-stage starship ascent out the
top of the Clock (`rockets_launched == 2`, `escaped_by_rocket == 1`), and
leaves its treehouse, workshop, Tier-1 trestle, anchored Field Foundry, and
Tier-2 heavy gantry standing behind.

### Generational Spaceport Reuse ("What can tomorrow's spaceling do?")

Leaving behind a standing `HeavyMonument` is no longer purely decorative
scenery. When a later stranded spaceling arrives on a Clock that still holds
an intact standing spaceport (`trestles_rooted && gantry_intact`, verified
directly against live Rapier floor `house_pin`s and gantry joints):

- **Safe multi-visit arena persistence:** Re-admitting a new stranded
  spaceling reuses the existing `Owner::Stranded` arena claim cleanly, and
  adopting a `Falling` world preserves bolted floor and gantry joints on
  solid banks (while honestly severing any pin over an open center drain).
- **Spaceflight commitment holds `TimeUp`:** Active `LaunchPrep`, `PadLaunch`,
  pending orbital recovery/resupply drops, and `HeavyPadLaunch` builds hold
  `Departure::TimeUp` so a living Clock engineer is never beamed away
  mid-countdown (halted `Stopped` builds release the hold cleanly).
- **Compact orbital resupply & real structural reuse (`SpaceportResupply`):**
  After `MONUMENT_SURVEY_DELAY` (`15 s`) of calm floor beside an intact
  monument, a lightweight orbital resupply capsule retro-brakes onto the
  standing right-trestle apron (`pad_x + 1.65 m`), delivering only expendable
  flight hardware (a dry `135 kg` `HeavyBooster`, two `75 kg` alloy ingots,
  and two `75 kg` timber fuel blocks) onto Spaceling #1's **exact physical
  trestles, `ClockFoundry`, cantilevered gantry, and `CrawlerSled`**:
  - When Spaceling #1's `foundry_pin` and `sled_lock` survived intact, the
    next engineer **skips `AnchorFoundry`, `RollSled`, and `LockSled`
    entirely**, jumping straight to smelting a fresh `HeavyTank` and
    `StarshipCore` (in its own seat colors), fueling up, and launching as
    `escaped_by_rocket = 2` (`monument.launches_completed = 2`).
  - If a storm or impact broke **only** `foundry_pin` while both trestles
    stayed rooted, the next engineer honestly detects the detached hearth,
    re-bolts `foundry_pin` (`AnchorFoundry`), and then launches.
  - If a trestle floor anchor broke, `monument.intact` drops to `false` and
    the next engineer refuses to dispatch resupply or launch off the
    compromised structure, leaving it standing as a ruin.
- **Live diagnostics & CLI inspection:** `ClockStrandedState::monument`
  (`ClockSpaceportMonument`) publishes `pad_x_milli`, `launches_completed`,
  `intact`, `foundry_anchored`, and `sled_locked`, surfaced in both
  `engine-client` diagnostics and `spacewars-cli clock state`.

## Weather and Clock event honesty

- Triggering a live Clock event mid-build (such as `ColorCycle` or
  `DigitSlide`) pauses foundry work, `Launcher`, or `CrewLauncher` cleanly,
  releases any hand grip, and preserves the anchored Field Foundry, cast
  hardware, pegged guides, locked sleds, and pressed propellant mass. When
  quiet floor returns, the pilot flies back onto the complex if it left and
  resumes right where it stopped.
- During `Rain`, the pilot pauses assembly and shelters cleanly while
  conserving forged hardware and pressed fuel; if a draining panel snaps shut
  before closing and unseats a trestle floor anchor, resume detects the broken
  support honestly and halts (`Stopped`) without wasting ore or propellant.

## Verification commands

```sh
cargo test --locked --profile ci -p scenario-clock --lib -- stranded::tests::launch::
cargo test --locked --profile ci -p scenario-clock --lib -- arena::tests:: arena_contract::
cargo test --locked --profile ci -p engine-client --bin engine-client -- clock_launch_registers clock_crewed_launch_registers
```
