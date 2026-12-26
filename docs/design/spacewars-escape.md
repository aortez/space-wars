# Planetary escape with manufactured propellant

The opt-in `spacewars-escape` sortie extends
[planetary launch](spacewars-launch.md) with live variable-mass rocket
propulsion: a spent `0.0 s` salvaged thruster, a refillable `12.5 kg`
`PropellantTank`, and two `11.25 kg` workshop-equivalent floorboards that
the pilot presses into real propellant mass to achieve hyperbolic planetary
escape from Spacewars' rotating 60 m planet. For the Tier-2 crewed heavy
booster that carries the `250.7 kg` armored spaceling itself into space,
see [crewed planetary escape](spacewars-crewed-escape.md); for the same
canonical `Launcher` stack running inside the living Clock world, see
[Clock rocket launch](clock-launch.md).

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-escape --seed 42
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-escape-auto --seed 42
```

## Autonomous launch and seamless manual takeover

`spacewars-escape-auto` runs the same rotating-planet escape pad under the
canonical closed-loop `Launcher` controller
(`crates/engine-rapier/src/spaceling/shelter/launch.rs`). Every step drives the
spaceling through the same 60 Hz walk, jetpack, grip, tool, and valve action
packets as a human player:

- **Closed-loop pad frame:** `Launcher` derives all approach, grip, press,
  seating, clamping, and standoff targets live from the motor, loading table,
  stop, and payload bodies in the pad's own frame (no hardcoded world
  coordinates or tick schedules), working identically across flat labs, tilted
  pads, and Spacewars' rotating 60 m planet.
- **Full autonomous sequence:** Pegs the stop, crosses the exhaust pit, pegs
  the loading table, hauls and presses both `11.25 kg` workshop boards into the
  `PropellantTank`, seats and clamps the `35.0 kg` fueled tank onto the spent
  motor nose, retreats `2.65 m` clear onto the left rock bank, and holds the
  valve through burnout to planetary escape.
- **Seamless handoff & safety:** Any movement, grip, tool, valve, or mining
  input yields immediate manual control (pressing **R** restarts the autonomous
  run). `Launcher::resume` picks up cleanly from any partial manual setup, and
  cratered sills or a blocked exhaust shaft halt cleanly (`LaunchStage::Stopped`)
  without wasting propellant.
- **Sawyer continuity:** Automated tests verify that boards milled by canonical
  `Sawyer` match `spacewars-escape` feedstock in dimensions, `11.25 kg` mass,
  and rotational inertia, and fuel an unassisted autonomous planetary escape.

## Working the escape pad

1. Start on the right sill facing the stop. Hold **J** or **RB** for one
   second to peg the stop. Release between jobs.
2. Hop left over the motor and vent with **Space** or **pad A**, walk up to
   the loading table, and hold **J** or **RB** to peg it onto the left sill.
3. Walk left to the two `11.25 kg` workshop boards staged on the outer left
   sill. Tap **S** or **D-pad Down** to grip a board, drag it beside the
   loading table and tank, and tap again to release.
4. Stand on bare sill facing the tank with an empty hand and hold **J** or
   **RB** for one second. `FuelPress` consumes the board and adds its exact
   `11.25 kg` mass directly into the tank's live Rapier mass properties
   (`12.5 -> 23.75 -> 35.0 kg`). Load one board for a high suborbital arc
   or both boards for planetary escape.
5. Tap **S** or **D-pad Down** to grip the fueled tank, slide it flush
   against the stop, tap to release, let it settle, and hold **J** or
   **RB** to clamp it onto the spent motor nose.
6. Hop or walk at least 2 m clear onto the left rock bank and hold **K** or
   **pad X** through burnout. **R** restarts.

## Physics and measured flight regimes

Every part obeys Spacewars' world scale (`1 m`, `1 t`, `1 s`, `18 m/s²`
surface gravity on the 60 m rotating planet):

- **Live mass and inertia:** `PhysicsWorld::set_collider_mass_properties`
  updates the tank's mass (`12.5..35.0 kg`) and cuboid rotational inertia
  immediately on every press and every burn step while preserving velocity.
- **Mass conservation:** `FuelPress` removes each `11.25 kg` loose board
  only when its full mass fits inside the tank's `22.5 kg` capacity and
  transfers that exact mass to `PropellantTank`. Surplus boards are refused
  without destruction.
- **Tank-fed Tsiolkovsky burn:** `Thruster::fire_with_tank` burns tank
  propellant first at `7.5 kg/s` at unchanged `1.8 kN` thrust
  (`v_e = 240 m/s`, `1.5 s` per board, `3.0 s` full tank), falling back to
  any sealed internal charge only after the tank runs dry. During tank-fed
  thrust, a real `±3°` (`0.052 rad`) mechanical rate-damping nozzle gimbal
  deflects the `1.8 kN` thrust vector at the nozzle bell (with real cosine
  loss, zero target attitude reference, zero force after burnout, and
  honest saturation under gross eccentric loads). Unguided `Thruster::fire`
  remains unchanged.
- **Specific orbital energy:** Relative to planet 0 (`mu = GRAVITY * M / dt`),
  escape is proven when `E = 0.5 * v² - mu / r > 0` with outward radial
  velocity.

| Configuration | Launch mass -> dry mass | Burn time | Burnout altitude & speed | Outcome |
| --- | ---: | ---: | --- | --- |
| Dry tank + spent motor | `50.0 -> 50.0 kg` | `0.0 s` | Refuses ignition | Grounded (`!ready`) |
| 1 board (`11.25 kg` fuel) | `61.25 -> 50.0 kg` | `1.5 s` | `18.22 m`, `24.07 m/s` (`v_esc = 40.97 m/s`, `E = -549.6 J/kg`) | `59.17 m` suborbital apogee, falls back |
| 2 boards (`22.5 kg` fuel) | `72.50 -> 50.0 kg` | `3.0 s` | `57.63 m`, `50.80 m/s` (`v_esc = 33.39 m/s`, `E = +732.6 J/kg`) | **Planetary escape** (`197.91 m` at +3 s coast, `44.39 m/s`, `E = +731.3 J/kg`) |

Safety checks remain identical to `spacewars-launch`: cratering a sill
disarms ignition without spending propellant, blocking the `1.5 m` exhaust
shaft prevents firing, and severing the nose clamp mid-burn shuts the valve
immediately and preserves remaining tank propellant.

```sh
cargo test --locked --profile ci -p engine-rapier --lib set_collider_mass_properties
cargo test --locked --profile ci -p engine-rapier --lib thruster::
cargo test --locked --profile ci -p engine-rapier --lib spaceling::joinery::fuel::
cargo test --locked --profile ci -p engine-rapier --lib spaceling::joinery::launch::
cargo test --locked --profile ci -p engine-rapier --lib spaceling::shelter::launch::
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::launch::
cargo test --locked --profile ci -p engine-client --bin engine-client client_scenarios::
```
