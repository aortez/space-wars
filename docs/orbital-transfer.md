# Orbital Transfer

A tank can start a collapse with two partial cuts. Here an 881.75 t
slab spans the tunnel between two banks. When one end breaks, the
other has to carry the roof alone. The same shot into the right
support can leave a drivable tunnel or crush the tank, depending on
the earlier cut on the left.

## Can one bank hold?

The tank aims left for the first burst at tick 65 and pans right
for the second at tick 229. These are the normal laser and turret
controls. A pulse costs 0.125 kJ and removes five strength points.
Neither burst penetrates a support in any of the nine presets.
All event times below are measured in ticks at 60 Hz on seed 7.

| Pulses left / right | Right breaks | Left breaks | Result after 16 s |
| --- | ---: | ---: | --- |
| 8 / 18 | 404 | — | Left holds at 60% |
| 14 / 18 | 403 | 648 | Tank crushed at 685 |
| 14 / 0 | — | — | Both hold |

In the first 64 ticks, the two supports carried an average of 6.45
and 6.22 MN. With 14 and 18 pulses the laser stopped at tick 246.
The left support had 7.20 MN of capacity left and the right had
2.40 MN. The first chip fell on the right at 387. Its support
failed at 403, 2.62 s after the last shot.

The left support began to wear at 420. Over ticks 420–450 it
carried an average of 13.06 MN. At 463 its own corner came loose.
By 648 the low end of the slab had dropped 51.2 cm and the last
support broke. The frame failed with all 100 armor points left.

With eight pulses on the left, its remaining capacity was 14.40 MN.
It took an average of 12.64 MN over the same interval and carried
the roof to the end. The 14-pulse control without a second burst
shows that the first cut was sustainable on its own.

## Move one pulse

Each tank spends 4 kJ on 32 pulses. In the first two runs moving
one pulse from the right burst to the left reverses the order of
failure. The turret always visits the left side first. The earlier
cut has longer to wear, even with the same number of pulses.

| Left / right | First support lost | Second support lost | Frame lost |
| --- | --- | --- | ---: |
| 15 / 17 | Right at 524 | Left at 657 | 690 |
| 16 / 16 | Left at 532 | Right at 605 | 646 |
| 18 / 14 | Left at 240 | Right at 521 | 568 |

## Ten ticks to spare

The same 14 / 18 cuts leave the tank under the roof. Only the first
tick of a 210-tick reverse command changes. The refuge line at
x = −5 m measures the tank centre in the rotating planet frame.
The roof breaks free at 648 in all three trials.

| Start | Outcome |
| ---: | --- |
| 600 | Crossed the line at 728, frame and armor intact |
| 610 | Crushed under the moving edge at 674 |
| 620 | Pinned near x = −2 m, then crushed at 920 |

The third tank accumulated another 2.52 m of wheel travel between
ticks 700 and 820 while its centre moved less than a centimetre
between those samples. At 919 its frame still had 42.6% integrity.
This is why the replay continues after the first impact. These
three starts illustrate the effects of contacts and slip on this
map. An earlier start does not guarantee a particular survival time.

## How the supports work

[Orbital Shear](orbital-shear.md) holds a slab at one point with
a bending hinge. Here the roof is centred on the radial gravity
line, with the tank underneath. Its two supports join the same
terrain bodies at x = ±1.25 m, y = 20 m. The slab has its own
collision shape and inertia during settling. It counts as loose
only after **both** joints have gone.

Two rigid hinges between the same bodies produced opposing impulses
and left almost no elastic motion to pay for fracture. This map
uses the engine's three-spring anchor geometry. Each end can give
along the beam, across it and in rotation. The joint solver shares
the load. The scenario reads the transverse impulse of the last
solver iteration, scales it by the iteration count and divides by
the tick duration. It filters the signed result over 120 ms before
taking its magnitude. Substeps and solver order affect this estimate.

- Each bond uses a 0.5 m high, 0.4 m thick face. The effective
  compliant length is a lab parameter. A 5 cm trial let a surviving
  connection swing more than a metre under the tall roof. The
  experiment uses 1 cm. The nominal 120 MPa rating gives 24 MN
  at full strength. The single-support map keeps its 5 mm hinge.
- As the weaker face deteriorates, all three spring stiffnesses
  and the capacity fall in proportion to the remaining strength.
  The host applies the wear rule from Orbital Shear once per
  solved tick. The engine's ordinary connection damage is off
  for these host-controlled springs.
- Each end accounts for its own released elastic energy. Softening
  releases the reduction in stored bending, extension and shear
  energy at the measured displacement. Only work from load damage
  pays for local abrasion and the exposed corner. Weapon cuts have
  a separate energy account. When a corner or link crumbles, its
  0.25 t becomes sixteen moving grains. A refused release leaves
  the final strength point in place.
- In the 14 / 18 run each end shed 32 grains. The right spent
  19.65 kJ on fracture and the left spent 19.95 kJ. Unused energy
  dissipates. This trial models one rigid slab, two specified
  supports and two possible corner chips. It does not yet find
  weak sections in an arbitrary hillside.

## Play

Select **Transfer**, **14 L + 18 R** and click **R off** once it
appears. The replay pauses one tick before release. Press **.**
to step through the handoff. Bars show load and capacity in MN.
The green tick marks capacity. Red indicates overload. **L**
cycles through events. Pause and drag **View tick** to revisit
a live tank, then choose **Drive from** to take control there.

**Take wheel** in **Transfer** and **Split** pauses at 228 before
the right burst. **Fire ×1** fires one pulse. **P** pauses or
resumes. In **Escape** takeover pauses just before the selected
reverse tick. Hold **A/D** to drive and release to brake.
**Left/Right** pan, **Up/Down** adjust power, **J** switches weapon
and **Space** fires. **Z** operates the separate tunnel cutter.
**G** changes view, **H** toggles the gauges, **F** replays and
**R** resets for manual play.

The desktop client accepts **transfer** and **transfer-short**.
Use **Num 4/6** to drive, hold **Page Down** with them to pan,
switch weapon with **T** and fire with **Home**. Use **Up/Down**
and **Z** for the fixed cutter. Ordinary matches and bots are
unchanged.

## Checks and cost

All nine 960-tick trials conserved 19,333 cell equivalents with
no refused releases. The native repeat matched byte for byte.
Across 8,640 samples the only WebAssembly differences were tank
positions within 0.000002 m. Keyboard takeover reproduced all nine
outcomes. All 24 earlier examples matched their previous outputs
byte for byte.

The workstation probe cloned the state before each step, alternated
the two inputs and kept 40 samples per side after four warmups.
These are repeat medians excluding cloning and drawing.

| Step | First input | Second input |
| --- | --- | --- |
| Transfer, 648 | 8 / 18 at 7.50 ms | 14 / 18 at 2.01 ms |
| Split, 532 | 15 / 17 at 9.16 ms | 16 / 16 at 9.65 ms |
| Escape, 674 | Start 600 at 5.36 ms | Start 610 at 5.40 ms |

The WebAssembly simulation ran in Node. While builds and video
encoding were also running, the median was 8.54 ms per tick and
the 95th percentile was 18.67 ms. Of 8,640 ticks, 594 exceeded
16.67 ms. After those jobs finished, the repeat took 8.43 ms at
the median and 9.51 ms at the 95th percentile. Six ticks exceeded
16.67 ms, with a maximum of 18.95 ms. These measurements exclude
drawing and browser input. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_transfer
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::transfer
cargo test --locked --profile ci -p engine-rapier --lib -- a_host_softens
SPACEWARS_ORBITAL_SIEGE=transfer cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The offline player, films, patch, build instructions, captures and
raw measurements stay on the workstation.
