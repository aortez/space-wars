# Planetary launch on a turning planet

The opt-in `spacewars-launch` sortie brings the canonical
[vertical flight](spaceling-vertical-launch.md) onto Spacewars' rotating,
destructible 60 m radius planet.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-launch --seed 42
```

## Working the planetary pad

Spacewars' destructible rock uses 1 m cells, so a rough exhaust pit is
excavated into the planet and bridged by two anchored timber cribbing sills
that form the narrow vent throat. A separate test verifies that the pilot
can excavate the same 1.5 m exhaust clearance directly with the mining beam.

1. Start on the right sill facing the stop. Hold **J** or **RB** for one
   second to peg the stop. Release the tool between jobs.
2. Hop left over the motor and vent with **Space** or **pad A**. Walk up to
   the loading table and hold **J** or **RB** to peg it onto the left sill.
3. Tap **S** or **D-pad Down** to grip the nose board, slide it flush
   against the stop, and tap again to release. Let it settle, then hold
   **J** or **RB** to clamp the board onto the motor's flat nose.
4. For an optional static proof, hold **J** or **RB** again to pin the
   overhang to the loading table. Retreat at least 2 m clear on the rock
   bank, stand still and hold **K** or **pad X** for half a second. Return
   to the table and withdraw the proof pin with **J** or **RB**.
5. Stand at least 2 m clear with an empty hand and hold **K** or **pad X**
   through burnout. Releasing the valve in flight cuts the burn cleanly
   with no second ignition. **E** or **RT** mines the rock banks and **R**
   restarts.

## What the trial checks

`LaunchCradle` follows a single intact anchor hop from the cribbing sills
to the planet body, so operators, guide pegs and casing lips can bear on
either the anchored sills or bedrock while staying bound to the same
rotating planet. Cratering the rock beneath either sill's bedrock anchor
releases that sill before the next step and immediately closes the valve
without spending propellant. Blocking the 1.5 m exhaust shaft or standing
within 2 m likewise refuses ignition without spending propellant.

The staged nose board matches a real `Sawyer` floor cut from
[Spacewars' powered workshop](spacewars-workshop.md) in dimensions, mass
(11.25 kg) and rotational inertia. Combined with the unchanged 37.5 kg,
1.8 kN, 1.0 s `Thruster`, the 48.75 kg craft climbs under Spacewars'
inverse-square radial gravity (18 m/s² at the 60 m surface) while
inheriting tangential motion from the planet's spin:

| Configuration | Measured planetary apogee | Flat-gravity lab (`spaceling-launch`) |
| --- | ---: | ---: |
| Full motor, 1.0 s | 29.06 m | 19.4 m |
| After 0.5 s restrained proof | 5.17 m | 4.85 m |

The camera stays framed close on the pad during assembly, then follows the
airborne motor and widens through coast and descent. The host clears motor
forces after every physics step, including the final pulse.

```sh
cargo test --locked --profile ci -p engine-rapier --lib spaceling::joinery::launch::
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::launch::
cargo test --locked --profile ci -p engine-client --lib client_scenarios::surface_sortie::tests::launch_shares_the_tool_and_valve_between_keyboard_and_pad
```
