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

## Weather and Clock event honesty

- Triggering a live Clock event mid-build (such as `ColorCycle` or
  `DigitSlide`) pauses `Launcher` cleanly, releases any hand grip, and
  preserves all pegged guides and pressed propellant mass. When quiet floor
  returns, the pilot flies back onto the `1.60 m` deck if it left and
  `Launcher::resume` picks up right where it stopped.
- During `Rain`, the pilot pauses assembly and shelters cleanly while
  conserving pressed fuel; if a draining panel snaps shut before closing
  and unseats a trestle floor anchor, `Launcher::resume` detects the broken
  support honestly and halts (`Stopped`) without wasting propellant.

## Verification commands

```sh
cargo test --locked --profile ci -p scenario-clock --lib stranded::tests::launch::
cargo test --locked --profile ci -p scenario-clock --lib arena::tests:: arena_contract::
cargo test --locked --profile ci -p engine-client --bin engine-client clock_launch_registers
```
