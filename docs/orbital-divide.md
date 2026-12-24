# Orbital Divide

A laser cuts up through the roof of a tunnel. On one side of the gap
a heavy overhang leans on a pier. On the other, rubble pulls down on
a short ledge. Both can crack on the same tick.

This local Terrain Lab experiment extends [Orbital Rupture](orbital-rupture.md).
The ordinary matches and all earlier trials retain their own rules.

## Catch the two failures

Start **orbital-divide.mp4** at **0:40**, or open **orbital-divide.html**
offline, choose **Six ticks apart** and select **Divide**.

1. Select **Cut** and press **.** once. The laser has removed the third
   stone at tick 240. The gap separates the roof into two sections.
2. Drag the timeline to tick 252. The left wall carries 36.5 kN of
   attached rock and 217.7 kN of rubble. The right wall and the pier
   together carry 135.9 kN of rock and 36.1 kN of rubble. The white
   squares pick out the stone closest to failure in each section.
3. Select marker **3**. Step back one tick with the slider to tick 452.
   Both stones have just lost six points of durability. The blue stone
   in tension has 16% left. The orange stone in compression has 3%.
4. Step forward twice. At tick 454 the pier stone crumbles. On the
   next tick the blue stone drops to 10%. Its ledge tears away at
   tick 460, a tenth of a second after the pier broke. The load on
   that ledge had been building before the pier failed.
5. **L** cycles through the cut, the pressure breaks and the first time
   more than a tonne is below the dashed line. **H** hides the stress
   map. **Latest** leaves the history view. Select **Rupture** to
   compare the same inputs under the earlier rule.

For another angle, choose **Divide** and **Take over**. The tank fires
and the simulation pauses at tick 180. Aim with the slider. Hold **Z**
to cut, release to pause or use **+1 pulse**. Press **P** to let the
roof settle. **Retry** starts over. The [manual controls](orbital-quarry.md#play-the-cut)
still apply.

## Same energy, different geometry

Seed 7, 90 warmup steps, 60 Hz. The tank fires once at 5° and 48 m/s
on tick 61. The laser fires on ticks 181 through 240. In each of the
six runs, 60 pulses remove three stones and use 39 of the available
78 kJ. The recorded readings match within each pair through tick 239.
The film follows 15 seconds of simulation per scene, slowing down at
the breaks. For the last column I left the simulation running with no
further shots.

| Film | Laser | Rule | Pressure breaks through 15 s, in ticks | Below at 15 s | Below at 30 s |
| --- | --- | --- | --- | ---: | ---: |
| 0:00 | 62° | Rupture | — | 0 t | 0 t |
| | 62° | Divide | 308, 370, 432, 493 | 1 t | 10 t |
| 0:20 | 55° | Rupture | — | 0.50 t | 0.50 t |
| | 55° | Divide | 299, 362, 424, 485, 576, 645, 706 | 6.75 t | 8 t |
| 0:40 | 50° | Rupture | — | 0.25 t | 0.25 t |
| | 50° | Divide | 324, 387, 454, 460, 546, 608, 669 | 8.75 t | 13.50 t |

**Below** is the current mass of blocks and whole clods with their
centres below the line in the shaft. They can come back out. Individual
grains and attached rock are excluded.

- **The short ledge** holds throughout the film. Across the gap, the
  seven stones that remain on the right carry 18.08 kN of their own
  weight with no rubble on them.
- **Pier first** loses the pier, then two stones at the right wall,
  then three at the left. The reading exceeds one tonne at tick 586.
- **Six ticks apart** loses two stones on the left before the pier
  starts to crumble. Both sides take damage together on nine ticks.
  The reading exceeds one tonne at tick 506. The second pier stone
  and two stones at the right wall fail later.

### One stone longer

**orbital-divide-later.mp4** picks up where the 62° scene ends.
At tick 900, ten stones on the left carry just 2.8 kN of rubble.
A loose stone settles on the tip, extending the ledge by half a
metre. The new section carries over 100 kN of rubble by tick 932.
The added stone at (−4, 23.5) m tears free on tick 979. All ten
of the original stones are still there on the next reading.

The mass below the line exceeds one tonne at tick 1017, reaches
8.25 tonnes by tick 1140 and ends at ten tonnes. Both ledges
remain attached. The laser has been off since tick 240.

## What carries the load

Rupture passes the chamber to the ledge survey when the top row
opens. Divide uses the same rule until a top stone is missing.
Then it traces the remaining rock through shared faces. An intact
lower course can carry a load across a notch. Two empty courses
can leave separate sections supported by different walls, or by
the same wall at different places. A pier foot cut off from the
roof contributes no support.

Each section needs some rock in the original two roof courses
and an unbroken path to either wall or the ground. One fixed end
suffices for a cantilever. The ledge survey can claim unsupported
pieces. A deposit changes the load paths just as a hole can.

- Use the [Keystone frame](orbital-keystone.md#how-the-rock-carries-weight)
  for each attached section. Apply vertical contact forces to the
  exposed top or second course. Add the weight of each 250 kg stone
  in the rotating frame using the planet's gravity and spin. The
  **Rock** and **Rubble** columns show downward forces in kN. The
  green arrows show the support reactions.
- Measure every section before changing any stone. Each section
  can damage its own most heavily stressed stone in the same tick.
  A crushed stone yields 16 grains. A stone torn away becomes a
  clod. A refused break keeps the stone in place.
- Keep twelve consecutive samples of pressure for each section.
  Reshaping a section clears its samples and fractional wear.
  Unchanged sections keep theirs. Committed damage stays with the
  surviving stones. A stale contact sample still resets the whole
  measurement. A blank reading means the next window is filling.

This test starts counting the rock's own weight at the first breach.
That choice keeps the approach to the cut identical to Rupture, but
introduces a change in loading there. The structural calculation
covers one nine-metre chamber, omits solar tides and treats its
anchors as fixed. Detached pieces interact through gravity, joints
and collisions. There is no structural link across open air.

## Checks

- The browser and native builds agreed on all 5,400 recorded ticks
  across the six film runs. I checked the first pair through tick
  1800 as well. Each side retained 19,302 cell equivalents.
- A separate dense calculation checked 3,369 live readings, including
  2,913 on individual sections. The largest differences were under
  0.0002 kN in support forces and 0.011 kPa in stress.
- The 32 cuts from 44° through 75° used the same 60 pulses.
  All native and browser endpoints matched, including the tick
  of every pressure break. There were four to eight breaks per
  run. At 15 seconds, 27 of the 32 runs had more than a tonne
  below the line.
- The roof can also split without the laser. With 18 ticks of
  tank aim, an impact opened it on tick 140. Rupture released
  a ledge on tick 151. Divide still had two supported sections
  at tick 240, with one tonne below the line compared with seven.
- Twenty earlier examples matched their previous output byte for
  byte. Tests also cover loads isolated by a through cut, the
  remaining strength of a notched roof, refused breaks, deposits,
  keyboard controls, offline playback and touch input.

### Longer runs

At tick 1105 of the 62° run the loose rock first ran into a limit
on crushing. Over 30 seconds the 62°, 55° and 50° Divide runs
recorded 153, 101 and zero refused attempts respectively. A loose
stone can retry over many ticks. The stone stays in the world.
No pressure break of attached rock was refused in those runs.

In separate 30-second tests both vehicles drove and fired while
the cutter moved. Material counts held. Later movement can differ
between the native and browser builds. In a 1,200-tick trace using
the 55° setup, the first measured difference in Divide was in the
ship's heading at tick 291. One component differed by about 0.00000003.
The tank's position differed by 0.24 mm at tick 446 and cannon hit counts
differed at tick 533. Rupture also showed drift. Pressure damage
and break counts agreed throughout both traces.

### Workstation timing

For each event I cloned both simulations just before the tick and
timed the entire physics step. Medians cover 40 repetitions per
side after four warmups, alternating the order. These measure
different piles, contacts and joints as well as the structure.

| Event in Divide | Tick | Rupture | Divide |
| --- | ---: | ---: | ---: |
| First readings after the 62° split | 252 | 4.92 ms | 5.01 ms |
| Right wall tears after the 55° cut | 485 | 3.94 ms | 5.72 ms |
| Both sides take damage after the 50° cut | 452 | 3.36 ms | 3.94 ms |

All 240 native steps in the repeat after the builds finished
took less than 16.67 ms. Across the six recorded runs in Node,
5,400 WebAssembly steps without drawing had a median of 3.86 ms
and a 95th percentile of 5.74 ms. The longest took 15.01 ms.
During concurrent builds and tests, two native steps and 88
WebAssembly steps exceeded that time. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_divide
cargo test --locked --profile ci -p scenario-spacewars --lib -- quarry terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=divide cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The desktop client shows the surface and the chamber together.
Use **Up/Down** to aim the tunnel laser, **Z** to cut, **Home**
to fire the tank cannon and **R** to reset. After a breach, the
chamber display counts attached sections and pressure breaks.
Use the offline player for the matched shots and the timeline.
