# A timber shelter on a turning planet

The one-pilot `spacewars-field-build` trial starts on a 60 m radius planet
with a jetpack, two half-metre blocks and a 1.6 m roof beam. The base spans a
terrain chunk boundary. Only this trial equips the fastening tool. Match
rules, claims, boarding and the hatch trials keep their existing controls.

## Try it

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-field-build --seed 42
```

1. The pilot starts facing the base. Stand still with an empty hand and hold
   **J** or **RB** for one second. Orange rings mark live pins. Release and
   press again to withdraw a bare peg from the same side.
2. Tap **S** or **D-pad Down** to grip the other block. Walk with **A/D**
   or the left stick. Jump with **Space** or **pad A** and hold in flight
   for lift. Release the block on the base with another grip tap. Let it
   settle, face the joint and hold the tool again. Repeat with the beam.
3. Press **K** or **pad X** to drop one offcut above the roof. To undermine
   the footing, aim with the arrows or right stick and mine with **E** or
   **RT**. **R** restarts the trial.

## What the trial checks

`SurfaceSortieState::field_build_actions` asks the canonical `ShelterBuilder`
for inputs each tick. It sends the same walk, jump, grip and Wings button
states as a player through the 60 Hz sortie step. `Fastening` works on a
`ShelterSite` rebuilt from live `terrain.wood` bodies. Moving, taking a grip,
using another tool or losing a valid contact cancels partial work.

`TimberPeg` checks that the boots and the bearing face share a rigid body.
It tests the actual surface at the hole, aligns the pin to the local face
and measures slip and spin relative to the support. A loaded face can sink
up to twice the solver tolerance, bounded between 1 and 2 cm. The open gap
and the end-to-end height difference still have a 1 cm limit.

The planet body survives a crater. After terrain edits, before the next
solve, Spacewars checks material just inside each ground pin in planet
coordinates. Removing the footing releases that joint and leaves the two
timber seams intact. A mechanical overload instead leaves a failure record
and the HUD reports the broken pin.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib field_trial
```

The scripted pilot carries the upper block and `TimberBeam`, pins both,
walks out and comes back under the roof. The test checks contact with the
falling offcut and another 20 seconds of rotation without knockdown or
joint loss. It then cuts the footing by both excavation and blast. A
separate carry test moves the base before driving the ground peg.
