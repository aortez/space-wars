# Breaking Point

Fire for half a second, then let go. The laser has cut through just one
cell and scored a second. Can the pillar still hold the ledge?

This local experiment adds progressive failure to [Quarry](quarry.md).
It runs only when selected. Both tanks keep their usual controls.

```sh
SPACEWARS_SCORCHED_TRIAL=quarry cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

## Try it

Tap **Tab + K** or click the stress button to cycle through three setups.
Each change restarts the quarry. **T** resets the current setup. Leaving
Quarry clears the setting. Press **V** for [The Cascade](quarry-cascade.md)
to see a falling slab break a second shelf.

| Setup | What to try |
| --- | --- |
| Stress off | The original quarry. A partial cut stays in place. |
| P2 below | Keep P1 at 14°. Hold **Space** for about half a second. Release and watch the left side of the pillar. |
| P2 on top | Tap **Tab** for P2, drive right with **D** and try reversing with **A** as the pillar starts to crack. Repeat after P1 cuts a small notch. |

Gold marks rock in tension and blue marks compression. The bars grow
as the load approaches the local limit. Red means the limit has been
exceeded. A peak reading of 1.2× means the most stressed face is 20%
over its remaining strength. The reading can rise even as a driver
backs away if the crack weakens the rock faster than the load falls.

## What happened in the comparisons

The example waits 90 ticks for the tanks to settle, then runs each case
for 720 ticks at 60 Hz. The first tick after settling is tick 1. These
are particular shots and drives on seed 7. Small changes in input timing
can change the fall, especially where the slab strikes the stump.

**Notch.** P1 fired at 14° with P2 parked below. The control took the
same shot with stress off and stayed up in all three cases.

| Pulses | First damage from stress | Ledge broke free | P2 after 12 s |
| ---: | --- | --- | --- |
| 27 | None | Held | 100 HP |
| 28 | Tick 55 | Tick 333 | 100 HP |
| 30 | Tick 38 | Tick 293 | Crushed on tick 380 |

The 30-pulse shot left the laser with 63.75 kJ. The pillar shed one
cell at a time on ticks 76, 195, 250 and 293. The last one released
55 tonnes of rock, 4.38 seconds after firing stopped. Both the 28-
and 30-pulse cuts released the same mass. Only one crushed the tank.

**Drive.** P2 started above the pillar. P1 fired either 24 pulses or
none. P2 started driving right after 39 ticks. A 0.75-second drive left
the notched support just below its limit. A one-second drive broke it
on tick 386. With intact rock the same drive held, as did a 1.5-second
drive. The notched ledge also held when the tank stayed parked.

**Reverse.** No shots. After 15 ticks P2 drove right on intact rock and
then either released the throttle or applied reverse for two seconds.
Coasting led to collapse in all three runs. Reversing after 2.00 seconds
saved the ledge. At 2.10 seconds, a cell lost five points of durability
but the crack stopped. At 2.20 seconds, the crack kept growing after
the tank backed away. The ledge fell on tick 487. The tank survived.

## How the load moves

At the end of a physics tick, the trial inspects horizontal sections
of fixed rock above the upper road. For each section it walks the solid
cells at and above that height, following shared faces. Each connected
group loads only the strips that meet solid cells immediately below it.
The mass of each half-metre cell is 0.25 t. The ground pulls at 18 m/s².

The tank's actual chassis and wheels total about 33.02 t. The trial
divides that mass equally among wheels with a supporting contact. Only
contacts on the fixed group contribute to its load, at their contact
positions. A wheel in the air contributes no contact. A tank on a
falling slab stays in the normal collision solver.

For each group, the trial computes the weight and its signed bending
moment about the centre of the supporting strips. If their combined
width is A, the load is W and the moment is M, a face at offset x
carries W/A + Mx/I. Each strip of width b contributes b³/12 + bd²
to I, with d measured from the same centre. Gaps add no strength.
Both edges of each strip are checked. The experimental limits are
13,000 kN/m in tension and three times that in compression, scaled
by the cell's remaining durability.

Only the most overloaded cell grows a crack each tick. Above a ratio
of one, it accumulates 65 times the square root of the excess in
durability points per second, capped at 140. The trial applies damage
in five-point steps or the smaller amount left at failure. Unloading
or moving to a different cell clears incomplete progress. Applied
damage stays in the rock and also affects later laser and shell hits.

Each failed cell becomes 16 physical grains with no launch impulse.
The ordinary terrain split creates any detached bodies. If debris or
body capacity runs out, the trial retains the cell and retries while
the overload persists. All 18 cases retained the original 2,145 tonnes
across the field, fragments, loose grains and deposits.

This is a slow bending and compression estimate for the upright quarry.
It does not simulate elastic sag, multiple simultaneous crack fronts,
rapid impact stress or the static weight of loose piles. The existing
blast and collision solvers still handle impacts. The limits and damage
rate are experimental game parameters.

## Workstation timing

In headless Chrome, six warm runs per case gave 4,320 ticks per case.
One idle quarry averaged 0.041 ms per tick with stress off and 0.086 ms
with stress on. The 27-pulse comparison averaged 0.062 and 0.109 ms.
With stress on, the 30-pulse collapse averaged 0.259 ms and the one-second
drive over the notch averaged 0.353 ms. Their 95th percentiles were
0.60 and 0.80 ms. These times include a single WebAssembly simulation
and exclude drawing. Pi timing remains open.

## Repeat the native comparisons

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example stress_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::stress
```
