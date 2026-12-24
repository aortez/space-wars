# The Fallen Bridge

P2 needs to cross a ravine. P1 has a cutting laser and a tall, narrow
sandstone spire. Cut through the foot and let the spire topple toward
the opposite bank. The notch in its side becomes a thin section of road.

## Try it

Choose **Bridge** after [Fault Lines](quarry-fault-lines.md) in the
[Scorched terrain trial](scorched-terrain-trial.md). To start there directly, run

```sh
SPACEWARS_SCORCHED_TRIAL=bridge cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Leave P1 at **5°** and let both tanks settle. Hold **Space** for
   about a third of a second. The first 19 pulses score the foot.
   Pulse 20 severs it and frees 32.5 tonnes of rock.
2. Watch the tower turn. The impact can chip the end, shift the stone
   or leave a step that catches a wheel. Look for the two cyan marks
   showing where the slab bears on the ground.
3. Tap **Tab** for P2 on the right. Hold **A** to cross. The dot
   below the road marks the most stressed section. Above **1×** the
   stone can weaken. Try releasing the throttle near the dot. Try
   backing away with **D** before the crack gets too deep.

**Tab + K** or a click on the rock setting cycles through the four
spires. **T** resets the current one. **J** switches between the laser
and ordinary shells. **V** goes to Wreck for [Demolition](quarry-demolition.md).

### Take over the offline replay

Start with **Crossing** and the middle brake setting, **670**. Use **F**
to advance from one pause to the next. At **Before braking** the clock
reads tick 669. Press **B** to inspect the right tank and hold **A** to
continue left. P2 is already selected. Driving off the weak section
lets the tank cross. Run the same comparison hands off to see the fall.

**P** pauses and **.** advances one tick. **S** restores both views,
**Z** zooms and **H** toggles the markers. **G** starts a comparison or
takes control of the selected side. **R** starts manual play on High notch.
On a narrow screen the side switch below the gauges shows the other run.

## What changed the outcome?

The comparisons use the same laser cut, tank controls, starting positions
and gravity. The two notch heights differ by 2 m. Hard band and Clay band
use the low notch and change only the ten cells at the narrowest section.

| Spire | With no traffic | With P2 driving left |
| --- | --- | --- |
| High notch | The end chips on landing. The span holds. | P2 crosses. The crack stops after five points of wear. |
| Low notch | The span holds. | The bridge splits at tick 790. P2 lands upside down. |
| Hard band | The span holds. | The maximum stress reaches 0.48×. P2 crosses without damaging the bridge. |
| Clay band | The bridge splits at tick 312. | It breaks before the first wheel reaches it. |

**Crossing** changes when the high-notch driver releases the throttle.
Braking at tick 630 leaves the stone just below the limit. At 670 the
tank stops over the weak section. Damage starts at tick 714. Two cells
give way and 13.5 t split off at tick 867. At 720 the tank rolls far
enough to unload the crack. The driver who kept moving reaches the
opposite bank. Those 13.5 t came from the original 32.5 t.

**Reverse** uses the low notch. Both drivers back up for 200 ticks.
Only the tick at which they reverse differs within each pair.

| First reversal | One tick later |
| --- | --- |
| 625 leaves 15 points of wear. | 626 leaves 20. Both bridges hold. |
| 629 leaves 50 points of wear. The crack stops. | 630 lets the crack grow until the bridge splits at tick 924. Both drivers stay up. |
| 651 keeps P2 out of the pit. | 652 drops P2 into the ravine. Both bridges split at tick 792. |

One tick is 1/60 s. These are fixed-input results. A slightly different
landing or approach can change which wheels stay supported. The last
pair shows why the time of the split alone cannot predict a safe crossing.

## How the rock carries a tank

The cut uses the ordinary quarry laser. The tower overhangs its foot.
Gravity and the contacts with the two banks determine its fall. The
simulation never places a road or fixes the stone to either bank.

- After the rapid motion subsides, follow upward contacts from the
  ground through slow clods and grains. The slab can rest on debris.
  A grain riding on the slab cannot support the slab by itself.
- Share the tank's actual mass among wheels touching a supporting
  surface. Count the share touching this fragment directly. With both
  wheels on the slab the load is about 33.02 t.
- Balance the combined weight and its moment across the contacts.
  Assume equal stiffness at each bearing. Remove contacts that would
  have to pull the slab downward and solve again. Two supports at
  least a metre apart are needed for this calculation.
- Inspect sections of the current cell grid in the falling body's own
  frame. At each section sum the moments of the loads and reactions on
  one side. The position and remaining depth of the solid cells determine
  the bending stress. Gaps contribute no strength.
- Use the tension, compression and wear rules from
  [Breaking Point](quarry-stress.md). The most overloaded cell loses
  durability in steps of up to five points. A change of tip or unloading
  clears fractional progress. Committed damage remains. When a cut
  separates stone, the terrain solver creates new physical bodies with
  the inherited motion. Their landing can chip them again.

This experiment estimates bending stress in a slow, supported body.
It treats the stone as rigid until it breaks. [Fracture](quarry-fracture.md)
demonstrates elastic bending with joints. Only one tip advances at once.
The model skips fragments moving faster than 0.8 m/s or rotating faster
than 0.35 rad/s. It omits load transfer through stacked slabs and wheels
riding entirely on loose debris. Ordinary duels, Clock and Spacewars
do not enable this experiment.

## Repeat the checks

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example crossing_trial -- --trace
```

The example lets the tanks settle for 90 ticks at seed 7, then runs
1,100 ticks. The cut starts on tick 1. Control passes to P2 on tick
260. Driving starts on tick 261. A change tick of zero leaves P2
parked. A change tick of 1060 keeps P2 moving through the crossing.
Omit `--trace` for summary rows. Zero in an event column means that
event did not occur.

All 17 runs accounted for 9,169 cells' worth of material, or 2,292.25 t,
with separate checks for sandstone, bedrock and clay. Native and browser
runs agreed within 0.0001 on 26 readings per run, 263 wear steps and the
final masses, centres and angles of 24 moving rock bodies.

On the workstation, one headless browser simulation averaged 0.44 ms
per tick for the continuous high-notch drive and 0.60 ms for the stop
at tick 670. The 95th percentiles were 0.70 and 1.40 ms respectively.
These figures cover three runs after warmup. They exclude drawing,
material audits and the second world in split view. Pi timing is open.
