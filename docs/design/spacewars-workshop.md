# A powered workshop on a turning planet

The opt-in `spacewars-workshop` sortie starts with one pilot, a half-metre
timber block across two terrain chunks and a loose `Thruster`. It uses the
same rotating 60 m radius planet as the [field build](spacewars-field-build.md).

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-workshop --seed 42
```

## From loose parts to boards

1. Start at the bare right end. Hold **J** or **RB** for one second to
   drive the peg. An orange ring marks the pin. Release the tool between jobs.
2. Jump left past the motor with **Space** or **pad A**. Face right, tap
   **S** or **D-pad Down** to grip the bell and walk back. Hold the tool
   as you bring the upright casing flush against the timber.
3. Back away at least 2 m and stand still with an empty hand. Keep 1.5 m
   clear behind the nozzle. Hold **K** or **pad X** for half a second to
   proof the stand. Release to save the rest of the one-second charge.
4. Return to the motor, face it and press the tool to open the latch into
   your grip. Tug back briefly and tap grip to let the motor tip. Push the
   flat end against the block and hold the tool to clamp it low.
5. Cross to the bare end and hold the tool to pull the peg. Return to the
   nozzle end and hold for a second per cut. Grip each board and pull it
   clear before the next cut. A board resting flat on the ground can be
   pinned with the same tool. **E** or **RT** mines and **R** restarts.

## What the trial checks

The stand checks the support body under the boots and timber. Changing
terrain faces on that body keeps a peg press alive. The installed pin
defines upright for a proof burn. Once unpinned, the saw measures the
clamp in the timber's frame so a change of contact normal at the seam
doesn't shift the cut.

The casing receives radial gravity with loose wood. Each valid pulse adds
force to the casing before the shared Rapier step. Spacewars clears the
force afterwards. The test compares a half-second burn to an idle copy
and checks for the motor's 1.8 kN in clamp shear and ground-pin compression.
Excavation or a blast removes an unsupported ground joint before the next
solve. The clamp stays on the falling block. A mechanical overload leaves
a failure record.

After the low clamp seats, `workshop_sawyer` resumes the canonical
`Sawyer`. At 60 Hz, `sawyer_actions` sends the same pilot, tool and valve
inputs through the sortie step as manual play. Each cut keeps the upper
piece's identity and transfers the clamp to the shrinking block. The
test checks all three grips, total timber mass and a new ground pin
through the first board.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::workshop::
```
