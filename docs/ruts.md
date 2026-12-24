# Ruts and slides

In the [Dam trial](spillway.md), park a tank in wet ground and spin its
wheels. It can dig itself into a hole. Try a short reversal before the hole
gets too deep. Or leave the tanks parked, fill the reservoir and watch the
upstream face of the dam. The water can weaken the foot of the bank enough
for a slab to fall under its own weight.

These are optional experiments in the local [Scorched terrain
trial](scorched-terrain-trial.md). Ordinary matches are unchanged.

## Drive out of a rut

```sh
SPACEWARS_SCORCHED_TRIAL=dam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Click **Enable ruts**. This also enables [erosion](washout.md) and
   [mud](mud-run.md). Leave debris and slides off for this comparison.
2. Give the tanks 1.5 seconds to land. Hold **Space** for P1's full
   24 m³ pour, about 3.2 seconds. Wait another 4.8 seconds.
3. Tap **Tab** for P2. Raise the barrel to **37°** with **Right**.
   Keep 39 m/s power and tap **Space** once.
4. Nine seconds after the shot, hold **A** for nine seconds. Look for
   orange marks where spinning wheels have cut the bed. They disappear
   when solid soil fills the cuts. Water alone leaves them open.
5. Press **T** to reset with the same settings. Repeat the shot. This
   time drive left for one second, reverse with **D** for half a second,
   then hold **A** for the remaining 7.5 seconds.

In the fixed input run, holding left dug eight half-metre cells out of the
bed. Water covered all eight. The deepest cut reached a metre below the
original valley floor. The tank travelled just 0.50 m. A brief reversal
at one second let the tank reach the far slope. It cut six cells and one
filled back in. The motor and controls were identical in both runs.

### When does reversing help?

Each entry is P2's net travel to the left in metres over the same nine
seconds. The reversal columns give the time from starting the drive to
switching the motor to reverse for half a second.

| Shell angle | Mud alone, hold left | Ruts, hold left | Reverse at 1 s | At 1.5 s | At 2 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| 19° | 4.19 | 4.44 | 4.26 | 4.27 | 4.46 |
| 28° | 3.22 | 4.10 | 3.73 | 3.57 | 4.42 |
| 37° | 4.08 | 0.50 | 4.78 | 2.17 | 0.69 |

At 19° the wheels compacted sediment without digging a single cell. At
28° the later reversal worked best of the three. Changing the shot changes
where the water, rubble and silt end up. These are three shots on one
landscape. The winning timing for one can cost ground on another.

## Break the bank without a shell

Start a fresh Dam trial and enable **mud**, **debris** and **slides**.
Let P1 pour, then leave both tanks alone. A gold line grows up the face
under the most strain. The slides button counts detached slabs. The
cracked, released and detached readings at the top describe shell impacts.

With 8 m³ the bank stayed up throughout a 20-second test. With 16 m³
the first failure came 9.90 seconds after the pour began. With 24 m³
it came at 6.57 seconds. That first failure released nine clods and a
two-tonne slab. Gravity tipped the slab into the water. A second failure
brought the total to eleven clods and two slabs. Submerged debris
displaced up to 2.89 m³. The remaining wall held back almost all the
reservoir. The same pours with slides off left the bank standing.

To combine the experiments, enable all four switches and repeat the
drive. With the full pour the bank begins to collapse before the
eight-second shot. At 19° P2 covered 0.32 m with all four effects and
3.97 m with mud and debris alone. At 37° it covered 4.77 m and 4.60 m
respectively.

Each switch restarts the scene. Turning mud off also turns ruts off.
Slides can run without mud or debris. **Tab + K** switches erosion off
and clears the extra effects. Leaving Dam clears them too.

## How the soil moves

**Compression.** Each column tracks how soaked the exposed bed is.
Half a metre of liquid gives a full wetting target. Wetting takes about
1.25 seconds to close 63% of the gap to that target and drying takes
four seconds. A supporting wheel squeezes the resting sediment according
to its normal impulse and the wetness. This reduces the effective
thickness by up to 35% and raises the current speed needed to lift a
sample. Stirring or transport loosens the sample again. The compression
reading sums the estimated pore volume lost across repeated loading.
Water volume and soil mass stay constant.

**Excavation.** At the actual ground contact the wheel's tangential
velocity includes its spin. Rolling without slip adds no work. On a
sufficiently wet surface, the trial accumulates a shear work estimate
from normal impulse, wetness and slip above 0.12 m/s, using a traction
factor of 0.38. An intact cell takes 18 kJ to release. Damaged cells
take less. The cell becomes sixteen physical grains totalling 0.25 t.
They start inside the cut and fly up in the direction of rim slip.
Their launch uses at most a quarter of the estimated work. The water
solver sees the new floor and later deposits can rebuild it.

**Bank failure.** A step at least one metre tall exposes a face.
Wetting at its foot depends on water depth relative to the exposed
height, with a three-second response time. The foot's strength falls
from the equivalent weight of 11 m of intact soil to 0.75 m when fully
soaked. Damage further reduces it. Strain builds under sustained overload
and recovers when the load eases. Failure releases the foot and opens
a vertical seam one cell behind the face. The ordinary terrain solver
detaches unsupported pieces. Gravity and collisions determine their
motion. There is no explosion impulse.

The trial admits one bed change per water tick, prioritising a wheel
cut, then a slide, then ordinary erosion or packing. A cut needs room
for all its pieces before the bed can change. A new floor clears the
old surface's accumulated work and the history of affected faces.

## Limits and reproduction

These rules model a half-metre grid in a flat valley. The shear budget
estimates work from contact impulses. Wetting and the simple vertical
crack approximate a local bank failure. They do not solve seepage or
stress throughout a hillside. Water still has one free surface per
column. Rubble displacement is optional and detached slabs still
receive no corresponding lift force. See [Mud Run](mud-run.md#limits)
for the water model's limits.

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example rut_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::ruts response::flood
```

The [example](../scenarios/scorched-earth/examples/rut_trial.rs) runs 27
cases at 60 ticks per second with seed 7. It starts the clock after 90
quiet ticks. The driving cases fire at tick 480 and start moving at
tick 1,020. The bank cases pour for 64, 128 or 192 ticks and stop at
tick 1,200 without firing. The checks account for all 48 m³ of water
including reserves and 3,104 t of soil across all forms. Hand timing
can change the result.
