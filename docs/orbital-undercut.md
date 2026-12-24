# Orbital Undercut

Fire into the middle of a roof and both sides can hold. Move the hit a
couple of metres and one of those sides can fall on your tank. The two
shots below leave the same total mass of rock suspended.

This local Spacewars experiment starts with ordinary solid terrain.
The game discovers the ledges during play. The same planet, weapons,
gravity and input clock run on both sides of each comparison.

## Play the comparisons

Open the workstation copy of `orbital-undercut.html` offline. Click a
comparison button for a seven-second run. The film `orbital-undercut.mp4`
shows both runs together and slows the action around each break.

**Split the roof** starts with a tank inside a vault. Both shots leave
the barrel at 48 m/s. Pause at tick 50 and look at the rulers above
the opening.

| Elevation | Left ledge | Right ledge | Combined mass | Outcome |
| --- | ---: | ---: | ---: | --- |
| 85° | 6 m | 7 m | 18 t | Both hold |
| 65° | 4.5 m | 8.5 m | 18 t | The right side releases 12 t |

The longer side lets go at tick 58. A second joint breaks at tick 98
as the falling section lands. The tank survives under the debris.

**Dig into a cliff** starts with a solid face. The tank cuts a slot in
it. Three cells are gone when the first metre of overhang appears at
tick 60. Two more cells disappear and the ledge doubles in length at
tick 100. The first joint is now in the middle of the ledge. The
original bearing has become part of the moving rock.

Both cutters remove five cells. Stop after 109 pulses and the new root
keeps 16.6% of its original stiffness. Pulse 110 leaves half the struck
cell intact, but only 12.5% stiffness. The crack spreads after firing
stops. At tick 119 a tonne of rock drops into the slot.

**Cut the support** uses a single 20-pulse cut through a narrow post.
At 45° the roof keeps a short stub at the tip and holds 16.25 t. At
29° it keeps three more cells, another 750 kg at the far end of the
same eight-metre span. The root breaks at tick 124. The roof comes to
rest on the post.

### Controls and instruments

Use **P** to pause, **.** to step and **F** to replay. **R** resets for
manual play. The tank starts selected. Drive with **A/D**, release to
brake, aim and adjust power with the arrows, switch tools with **J** and
fire with **Space**. **Tab** switches seats and **2P** shares a keyboard.
See the [two-player controls](orbital-fracture.md#offline-controls).

For a precise cut, select **Dig into a cliff**. Press **.** once to fire
the first pulse and pause. Hold **Space** and tap **.** until the tick
counter reads 109 or 110. Release **Space** and press **P**.

The rulers mark original lengths in the planet frame. Mint joints are
intact, amber ones have lost stiffness and red ones are overloaded.
Broken joints disappear. The inset uses a second camera on the same cut.
**Ledges** counts discovered chains. An extension keeps the same chain.
**Rock** totals the mass brought into the chains. **Freed** sums the mass
disconnected at each chain's first break. **Breaks** includes later
breaks as pieces fall.

For native manual play choose `gallery`, `lintel` or `vault`. Use
the [native controls](orbital-siege.md#native-client) with **Home** to
fire the tank weapon, **T** to change it and **R** to restart.

```sh
SPACEWARS_ORBITAL_SIEGE=vault cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

## What makes a ledge

The simulation checks changed chunks for newly empty cells. From each
exposed edge it follows the dominant direction toward the planet's
center to find the underside. It then traces the connected rock in
both directions, checking the perimeter for other attachments. An
intact roof supported at both ends stays in the planet.

A section can span up to four half-metre columns. Each takes its mass
and motion from the planet. Only cells that meet across a section boundary
can carry load there. Continuing a cut can shift the bearing farther
into the cliff. The joint moves to the new body with its existing bend
and damage. The [bending model](orbital-load.md#how-the-rock-fails)
decides whether the rock fails. Detached sections remain physical bodies.

Discovery covers single-ended ledges on the trial planet. A scan can
follow 2–64 columns up to eight cells thick, including stepped undersides.
It leaves ambiguous branches, unknown edges and larger shapes in the
field. A new partition must fit within the trial's 64 solid fragment
slots. Discovery does not scan the interiors of free fragments. Normal
matches and bot policies are unchanged.

## Checks

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_dig
cargo test --locked --profile ci -p scenario-spacewars --lib terrain::fracture::tests::dig
cargo test --locked --profile ci -p engine-terrain --lib cohesion
```

The native example and browser simulation agreed at 120 checkpoints.
Checks include cuts on the sides of the planet, moving a damaged joint
and destroying one shelf while exposing another during the same update.
Cells, full-size clods and groups of 16 grains balanced throughout the
sampled runs, including a 30-second mixed-control exercise at each site.

In 48 additional aiming trials, 16 shells hit the vault. Two originally
spent their work in empty space because the planet had moved between
impact and the end of the tick. The weapon event now supplies the target
pose at contact. All 16 angles exposed two ledges, from 2 m to 11 m
long. Eleven caused at least one break. In the earlier experiments the
correction also changes some debris trajectories and the narrow pier
landing. The original Siege samples still match.

In one warmed workstation run of the WebAssembly simulation in Node,
95% of 2,520 steps took at most 2.57 ms. The slowest took 5.99 ms.
This measures physics without drawing, frame export or diagnostic
scans. Pi timing is deferred.

[Orbital Span](orbital-span.md) follows the load through both banks of a
bridge and lets a cutter split an arch into two hanging halves.
