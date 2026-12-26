# Orbital rendezvous and zero-g EVA starship boarding

The opt-in `spacewars-rendezvous` and `spacewars-rendezvous-auto` sorties
complete the ground-to-spaceflight progression built in
[crewed planetary escape](spacewars-crewed-escape.md): the canonical
`250.7 kg` armored `SpacelingAssembly` assembles and fuels the Tier-2 heavy
booster on Spacewars' rotating 60 m planet, launches into an orbital
rendezvous trajectory using its real `±5°` nozzle gimbal, cuts off the main
engine (`MECO`) onto a transfer ellipse, separates from the spent booster in
microgravity, flies a Newtonian suit-RCS EVA to a real hull airlock of a
live orbiting Spacewars starship, boards the starship (`PilotLocation::Aboard`),
and fires its main thruster away from the planet.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-rendezvous --seed 42
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-rendezvous-auto --seed 42
```

## Physical design

Every step uses real Spacewars rigid-body dynamics, shared `1/r²` gravity,
and unmodified mass and energy budgets — no docking magnets, no teleportation,
and no ship-swap shortcuts:

- **Live orbiting Spacewars starship:** `world.ships[0]` starts alive
  (`ShipForm::Ship`, `flight_enabled = true`) in a genuine circular prograde
  (clockwise) Keplerian orbit at `r = 148.0 m` (`88.0 m` above the 60 m
  surface, `v_circ ≈ 21.0 m/s`, local gravity `g ≈ 2.97 m/s²`), receiving the
  exact shared Spacewars gravity solver (`GRAVITY_SHIP_TAG`) with zero vacuum
  linear damping. It is phased upstream so it rises into the overhead launch
  window right after `CrewLauncher` completes heavy booster assembly.
- **Microgravity EVA suit RCS (`engine-rapier`):** Surface, Clock, and
  Spaceling Lab (`18 m/s²`) physics remain bit-for-bit unchanged. Below
  `MICROGRAVITY_EVA_MAX_G = 6.0 m/s²` (`h > 44 m` above Spacewars' 60 m
  planet), an airborne jetpack-equipped spaceling enters pure Newtonian EVA
  suit RCS: `walk` (`A/D`) thrusts tangentially at up to `20 m/s²`,
  `jump_held` (`Space`) thrusts radially outward at `40 m/s²`, and releasing
  controls coasts ballistically with zero phantom damping toward stale
  launch-pad velocity. All EVA `Δv` drains the unified suit energy pool
  (`BURN_SECONDS = 3.4 s`, `136 m/s` total radial-equivalent `Δv` budget).
  Detaching a booster harness (`detach_harness`) syncs the suit reference
  frame to live orbital velocity.
- **Orbital EVA boarding gate (`surface_sortie.rs`):** While both the pilot
  and its live, non-landed starship are at orbital altitude (`>= 20 m`), the
  boarding gate (`X` / pad `B`) requires:
  1. No active booster harness (must unlatch with `S` / Down first).
  2. Pilot balanced and within `ORBITAL_BOARDING_RANGE = 5.0 m` of either real
     hull airlock hatch (`hatch_offset(ShipForm::Ship, 0/1) = (±8.0, -5.0)`,
     in clear space outside the wingtips).
  3. Relative velocity between pilot and starship `<= ORBITAL_BOARDING_SPEED = 8.0 m/s`.
  Passing the gate transfers the pilot through the standard `board_ship` path
  into `PilotLocation::Aboard(VehicleId(0))`, leaving the spent `180 kg`
  booster and tank visibly drifting in orbit while giving the pilot full
  Spacewars starship flight controls.

## Autonomous `RendezvousLauncher` mission sequence

`spacewars-rendezvous-auto` drives the mission through `RendezvousLauncher`
(`scenarios/spacewars/src/surface_sortie/heavy_launch/rendezvous.rs`) using
only live sensor readings and ordinary 60 Hz player actions:

1. **Assemble (`Assemble(CrewLaunchStage)`):** Delegates pad assembly, sled
   locking, tank clamping, dual `75 kg` propellant pressing, and crew harness
   latching to the canonical `CrewLauncher`.
2. **Launch window (`WaitWindow`):** Monitors the live phase angle between
   the pad radial and orbiting starship, igniting as the starship enters the
   prograde overhead window (`0.42..=0.62 rad` CCW lead).
3. **Gravity turn & MECO (`GravityTurn`):** Clears the cantilevered gantry
   vertically (`1.6 m`) so the `2.0 m` exhaust plume stays clear, then pitches
   clockwise using the heavy booster's real `±5°` mechanical nozzle gimbal
   until the instantaneous Keplerian apogee radius reaches `148.0 m`, releasing
   the valve (`K`) for Main Engine Cut-Off with spare propellant preserved.
4. **Ballistic coast & stage separation (`Coast` -> `Separate`):** Coasts up
   the transfer ellipse into microgravity (`r >= 138 m`), then pulses `S`
   (`brake_held`) to unlatch the real `FixedJoint` crew harness, leaving the
   spent booster and tank drifting behind.
5. **Microgravity EVA (`EvaApproach` -> `BoardShip`):** Fires closed-loop
   tangential (`A/D`) and radial (`Space`) suit RCS — using natural inward
   orbital gravity when above the airlock — to match velocity and close inside
   the `5.0 m`, `8.0 m/s` envelope of the nearest cyan hull airlock, then
   pulses `X` (`interact_held`) to board.
6. **Starship departure (`AboardFlight` -> `Complete`):** Re-arms vehicle
   controls across one neutral tick, turns the Spacewars starship prograde-outward,
   and fires its real main engine to climb away from the planet.

Any human movement, grip, tool, valve, transfer, or mining input immediately
hands full manual control to the player; **R** restarts the autonomous run.

## Manual controls

- **On the pad:** Same heavy launch complex controls as
  [crewed planetary escape](spacewars-crewed-escape.md) (`S` / Down grip,
  `J` / RB lock/clamp/press/harness, `Space` / A jump).
- **Launch & gravity turn:** Watch the cyan bearing chevron for the starship
  rising overhead, hold **K** / **pad X** to ignite, hold **D** to pitch
  clockwise after clearing the gantry, and release **K** near target apogee
  for MECO.
- **Separation & EVA:** Tap **S** / **Down** to unlatch the crew harness,
  fly to either cyan hull airlock ring with **A / D** (tangential RCS) and
  **Space** (outward radial RCS), and press **X** / **pad B** inside the
  `5.0 m` ring at `<= 8.0 m/s` relative speed to board.
- **Aboard starship:** Standard Spacewars flight (**Space** / **A** thrust,
  **A / D** turn, **S** brake, **J** / **RB** wing sweep). **R** restarts.

## Verification commands

```sh
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::jetpack::
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::heavy_launch::
cargo test --locked --profile ci -p engine-client --bin engine-client client_scenarios::surface_sortie::tests::rendezvous
```
