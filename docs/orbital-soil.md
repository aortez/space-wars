# Orbital Soil

Try **Dig or climb** at 93% throttle. Then move the slider just one
point higher. On this half-metre step the tank goes from travelling
10.38 m to digging itself in after 3.57 m.

The tank has the same motors, tires and suspension as
[Orbital Traction](orbital-traction.md). This experiment lets the
wheels change the ground under them. A loaded tire firms up the
surface. A slipping tire can tear it open. The next wheel has to drive
over whatever the first one left behind.

## Take the wheel

Open the local **orbital-soil.html** offline. Select a scene, then
choose one of the two inputs. **P** pauses, **.** advances a tick and
**F** replays. In **Dig or climb**, set the throttle and click **Try
it** for a fresh attempt. Try ¼ speed to see the grains move.

* Press **R** for manual control. **A** reverses and **D** drives
  forward. Release to brake. In the middle scene the slider also
  sets manual throttle. **E** toggles the route brake. Both drivers
  in every comparison start in direct drive.
* The left and right arrows pan the gun. Up and down change power.
  **J** switches weapons and **Space** fires. **Tab** switches to the
  ship. **2P** shares the keyboard using the
  [two-player controls](orbital-fracture.md#offline-controls).
* Cyan bars show how firmly the wheels have pressed each surviving
  cell. The smaller amber bars track shear work against the strength
  of intact fill. Orange outlines mark wheel cuts still open in the
  solid bed. Loose grains can support a tire inside an open cut.
  The outline clears when solid terrain fills it again.

The local **orbital-soil.mp4** shows both runs side by side in each
scene. Both views follow the tank. The metre marks move with the road.
**Travel** measures the chassis along that road. **Rims** measures
the mean absolute distance turned by both tires relative to the hull.
**Slip** measures sliding at the strongest loaded contact of each tire.
A free wheel can spin without registering any slip.

## Three comparisons

The six runs use seed 7. Each starts after the suspension settles and
lasts 360 ticks at 60 Hz. No driver fires a weapon. Travel includes
coasting and braking through the last tick.

| Ground | Input | Travel | Rim travel | Cuts | Open | Loose grains |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Flat | Full throttle immediately | 10.64 m | 10.89 m | 1 | 1 | 16 |
| Flat | Wait 0.50 s first | 10.80 m | 10.92 m | 0 | 0 | 0 |
| 0.5 m step | 100% throttle | 4.02 m | 11.25 m | 12 | 12 | 192 |
| 0.5 m step | 65% throttle | 7.31 m | 7.62 m | 0 | 0 | 0 |
| 1 m bank | Reverse at 1.50 s | 1.74 m | 5.83 m | 6 | 6 | 96 |
| 1 m bank | Reverse at 3.00 s | 1.41 m | 9.26 m | 8 | 7 | 112 |

### The first bite

Both drivers get 270 powered ticks. The first driver loses a cell
under the front tire on tick 2. The other waits 30 ticks before
accelerating. The tires use that time to compact their launch patches.
To isolate the effect, a test copies the waiting tank and its world
just before launch and clears only the loading history in one copy.
That copy cuts the bed. The other rolls away cleanly.

### Dig or climb

The chassis gains 2.12 m in its first second under full power and
only 0.24 m in its last. The deepest cut reaches a metre below
the original surface. The wheels release three tonnes
of soil. In the second after each release, the largest measured
displacements of individual grains are 1.32 m back and 0.70 m up.
Those are separate maxima in the planet's frame, including collisions.

A control run keeps the step rigid. The same motor and brake commands
carry the tank 11.71 m. The yielding bed costs 7.69 m of travel.

In a sweep of all 101 whole percentages, 0 through 72% made no cuts.
From 73 through 93% the wheels made one cut. From 94 through 100%
they made eleven or twelve. The 93% run went farthest. These are
results for this road, launch pose and input duration. A different
approach can put the tire on a different part of the step.

### Get unstuck

Both drivers reverse at full power for one second. The first switches
after 90 forward ticks, cuts three more cells in reverse and backs up
0.73 m. The second pushes for 180 ticks, then backs up 1.28 m without
cutting another cell during reverse. The later driver skids through
one more cell while braking. Sixteen resting grains eventually rebuild
one solid cell. The right panel ends with eight cuts and seven holes.

## What moves the dirt

Only these three sites have the two-metre layer of dry fill. The bed
starts loose at handover. Warm-up establishes the tank pose before
the soil starts recording loads. The layer uses the second terrain
material on this road. The rock underneath resists the wheels.
The ordinary weapons can still damage both materials.

The solver reports the loaded contact on the rotating planet. The
trial uses that local position and normal to find the cell. It
reconstructs the contact on the current 0.65 m tire and compares
the two bodies' velocities there, including spin. Using the earlier
world-space solver point with the final velocities gave roughly
0.42 m/s of spurious slip on the flat. The original Traction gauge
stays available for reproducing that experiment.

The wheel model borrows the slip allowance and force estimate from
the [Dam trial](ruts.md). It counts upward-facing contacts on the fill
with a local normal component of at least 0.35. Normal impulse
accumulates up to 50 kN·s per cell. This raises the shear work
required to break an intact cell from 2 to 6 kJ. Existing damage
reduces the threshold in proportion to durability, down to a quarter.
Each loaded contact adds an estimated work in kJ of

```
0.38 × normal impulse in kN·s × max(0, absolute slip in m/s − 0.12)
```

At most one wheel cut is admitted per tick. It uses the cutter's
terrain edit and admission checks. The whole 0.25 t cell becomes
sixteen physical grains, each 12.5 cm across. The grains inherit
the moving surface's velocity. The fastest grains are near the
exposed edge in the direction of slip. Reversing the slip mirrors
the spray. The added motion uses at most a quarter of the cell's
accumulated work, with a 12 m/s cap on each launch increment.
Gravity, tires, other grains and the ground take over from there.

This is a local strength model. Compaction changes resistance to
shear, with no change to cell volume or mass. The work estimate
uses normal impulse and slip, independent of fuel accounting. The
trial adds no extra recoil impulse to the wheel. Real contacts
supply the reaction once the grains move. There is no moisture,
continuous soil strain or sideways flow out of the two-dimensional
slice.

## Reproduce the runs

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_soil
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::soil --nocapture
SPACEWARS_ORBITAL_SIEGE=soil cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native two-seat view opens on the half-metre step. Use
`soil-flat` or `soil-bank` for the other roads. **Num 4/6** drives,
**E** switches the route brake, **Home** fires, **T** switches weapons
and **R** resets. The left stick gives proportional throttle.
The [example](../scenarios/spacewars/examples/orbital_soil.rs)
supplies the same timed controls as the offline comparisons.

The browser and native runs agreed at all 144 sampled states and
on the measured outcomes at all 101 throttle settings. The eight
earlier orbital examples reproduced their saved output byte for byte.
Ordinary matches have no wheel excavation.

## Limits under sustained fire

The fine pool can hold 384 grains. At capacity a tire cannot open
another cell until space is available for all sixteen grains. The
coarse pool has room for 384 clods. A blast that would overfill that
pool can be refused as a whole. The player reports refused releases
beside the material count. Hover over that count to see the request
and the room available at the last refusal.

Three longer runs mixed driving, aiming and firing for 1,800 ticks
each. Both builds retained the original material totals on all three
roads. Their trajectories diverged under sustained fire. On the step
the native run refused a request for 153 clods with 76 slots left.
The browser run refused 332 with 145 slots left. The driving
comparisons reproduce across builds. The longer mixed runs check
capacity and material accounting only.

A warmed workstation sample of 2,160 simulation steps with the
browser build in Node took 0.58 ms at the median and 3.56 ms at the
95th percentile. The slowest step took 9.79 ms. The full-throttle
step run alone took 2.80 ms at the median, compared with 0.25 ms at
65%. That includes moving and colliding with the loose material.
It excludes startup, drawing and diagnostic scans. Pi timing is
deferred.

For the next experiment, [Orbital Shock](orbital-shock.md) follows a
cannon impact through a hill and into the loose grains on its crest.
