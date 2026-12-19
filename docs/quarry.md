# Quarry

The first tank has a clear shot at the narrow support under a rock ledge.
The second tank sits on the road 12 m below. Can you bring down the ledge
with one charge, then get the other tank out from under it?

Quarry is the seventh section of the [Scorched terrain trial](scorched-terrain-trial.md).
The laser is available only here. Both seats are manual.

```sh
SPACEWARS_SCORCHED_TRIAL=quarry cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

## Play

1. Let the tanks settle. Leave P1 at 14° and hold **Space** for two seconds.
   Watch the percentage left in the cell at the tip of the beam. Release
   early and the damage stays. Keep firing to expose the next face.
2. Release **Space**, tap **Tab** and hold **D** to drive P2 right.
   Try leaving P2 parked first so you can see where the slab lands.
3. Press **T** to reset both tanks and the terrain. Change the elevation
   with **Left / Right**. Compare a low cut through the waist with a high
   one near the head of the support.
4. Tap **J** to switch the selected tank between laser and shells.
   **Up / Down** adjust shell speed. Switching preserves the charge and
   the cut. **A / D** drive either tank. **V** opens [The Cascade](quarry-cascade.md).
5. Press **Tab + K** to try [Breaking Point](quarry-stress.md). Cut part
   of the way through, release the trigger and watch the crack. Press
   **Tab + K** again to start P2 on the ledge and drive it toward the edge.

## What a pulse does

Each tank carries 78 kJ. At 60 Hz the laser spends 0.125 kJ per pulse,
even on a miss. Each pulse traces up to 52 m from the turret pivot.
A solid obstruction inside the barrel counts. Tanks and loose clods
block the beam without taking beam damage. Flying shells and fine grains
let it through.

The first terrain face takes five points of damage out of 100. The beam
can score a moving, rotating slab too. A fresh half-metre cell takes
20 pulses and a final 10.5 kJ discharge, for 13 kJ total. A perfect
charge cuts six cells. After a breakthrough, the next pulse traces the
changed world. If the charge or room for debris runs out, the last
piece of rock stays in place.

Each cut turns a quarter-tonne cell into 16 grains. They inherit the
rock's motion and leave the surface at 3 m/s relative to it. They can
settle, pack into ground and be cut again. Six complete cuts spend
63 kJ on fracture and 6.75 kJ on ejection. The remaining 8.25 kJ
dissipates. This model uses rock toughness and a fixed discharge.
It does not simulate heat flow or melting.

With stress off, a single connected cell can hold the ledge. This is the
default for all the shots below. Once the last connection breaks, gravity
pulls the detached rock down. Contact with the stump can turn it. The
slab's motion and collisions determine whether the tank gets crushed.

## Repeat the shot

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example laser_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::laser
```

The example uses seed 7, waits 90 ticks for the tanks to settle, then
runs each case for 480 ticks. Tick 1 is the first pulse. All 12 runs
accounted for the original 8,580 cells, or 2,145 tonnes, including loose
material and deposits. With P2 parked, these cuts gave different falls.

| Elevation | Pulses | Detached rock | What happened |
| --- | ---: | ---: | --- |
| 5° | 80 | 60 t | The slab missed P2. |
| 11° | 100 | 56.75 t | The slab missed P2. |
| 14° | 119 | None | The last cell held at 5% durability. |
| 14° | 120 | 54.75 t | The slab crushed P2 on tick 205. |
| 8° or 20° | 120 | None | Six cuts left a connection. |

In the escape runs P1 fired 120 pulses at 14°. P2 waited after the cut,
then drove right until three seconds after release. Waiting 0.25 s left
P2 at full health. Waiting 0.50 s put P2 under the slab on tick 207.
Waiting 0.75 s left P2 with 96.84 health. These are three trajectories
through a moving hazard. Even the time between reset and the first
pulse can change the outcome of a manual shot.
