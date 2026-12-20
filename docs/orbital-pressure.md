# Orbital Pressure

Cut the corner holding up a slab and try to reverse out from under it.
The first blow can leave a tank intact. If the road braces its wheels
as the rock settles on the roof, the frame can buckle with all 100
points of armor left.

This local experiment follows [Orbital Span](orbital-span.md). Its
24-tonne bridge weighs about 432 kN at surface gravity. The tank frame
starts to yield at 4,800 kN. These drops use much heavier slabs and
keep the existing tank, suspension, gravity and material strengths.

## Try it

Open the workstation copy of `orbital-pressure.html` offline or watch
the three comparisons in `orbital-pressure.mp4`. Pick a run, press **P**
to pause, **.** to step and **F** to replay. In **Time your escape**,
move the slider and press **Try it** to change the first tick in reverse.
Every attempt holds reverse for three seconds and then brakes.

For manual play, press **R**. Hold **Space** to cut the left corner and
press **A** to reverse as the rock breaks free. Try ¼ speed. **D** drives
forward, releasing the keys brakes, the arrows pan and adjust power, and
**J** switches weapons. **Tab** swaps seats and **2P** shares the keyboard.
See the [two-player controls](orbital-fracture.md#offline-controls).

The bracket marks the top of the physical chassis. The drawn turret and
barrel extend beyond it. The arrows show the opposing forces along the
tank's up axis and turn red when the frame absorbs work. The amber trace
tracks roof force, the mint trace tracks frame integrity and the dashed
line marks 4.8 MN on the force scale. The plot compresses high forces and
clips at four times yield. **Peak MN** reports the largest force transmitted
through both faces over a complete transfer window. **Work kJ** counts
what the frame has absorbed. Readings freeze on loss.

## Three comparisons at 60 Hz

The tank starts aimed 5° above the left horizon. The first 19 cutter
pulses leave 5% of one cell. Pulse 20 removes it, giving 16 packets
of fines and releasing the slab. Ticks start after the suspension settles.

| Slab | First reverse tick | First roof load | First yield | Frame after seven seconds |
| --- | ---: | ---: | ---: | --- |
| 395.75 t | 21 | 57 | — | Intact, roof clear |
| 395.75 t | Parked | 55 | 63 | Crushed at tick 103 |
| 197.75 t | Parked | 46 | — | Intact under the rock |
| 263.75 t | Parked | 50 | 63 | Crushed at tick 332 |
| 395.75 t | 39 | 57 | 62 | 31% left, roof clear |
| 395.75 t | 49 | 57 | 130 | Crushed at tick 254 |

**Stay or reverse.** The reversing tank travels about six metres and
its roof carries load for only 20 ticks in total. The parked tank feels
a peak of 59 MN. It survives the impact. Steady pressure consumes the
frame's 1,280 kJ capacity in stages. At tick 73 only 20% remains.

**How much rock?** Three extra metres of thickness change the outcome.
The lighter slab produces a higher peak on landing, 42.6 MN against
37.5 MN. Its highest steady transfer is only 4.16 MN. The roof stays
loaded for 375 ticks without losing any frame integrity. Under the
thicker slab the steady transfer reaches 6.50 MN.

**Time your escape.** The driver starting on tick 39 loses 885 kJ of
frame capacity in one squeeze. Getting clear stops further damage.
The driver starting on tick 49 initially fares better, then the slab
rocks back and holds the tank down.

In a sweep of all 70 starts from tick 21 through 90, 19 tanks finished
intact, nine survived with frame damage and 42 were crushed. Ticks 48
and 50 both finished intact while 49 failed. This fixture is sensitive
to the phase of the rocking slab and wheel contact. A single tick is
too fine a margin to treat as a reliable player cue.

## How a squeeze counts

The existing frame model sums inward normal impulses on the roof and
underside, including the wheels, across collision substeps. The smaller
impulse divided by the transfer time gives the force through the frame.
Once a reading crosses yield on either face, the window lasts 1/30 s.
Moving blows can only use surplus impact work. In these six runs all
frame damage comes from steady windows. The displayed roof force alone
cannot tell you how much the frame will lose.

On a tilted slab the solver can retain points a short way above the
roof alongside the edge carrying the weight. Requiring every point
to be steady vetoed every steady window in the parked heavy drop.
The pressure sites use `FrameSupport::LoadedContacts`. They skip a
point only when the final solve confirms it added no normal impulse.
Missing readings, new impacts, multiple solves or motion at a loaded
point still block steady work. Both faces must carry load. The live
games keep `AllContacts` and the quarry wheel trial keeps its own rule.

The slab starts as anchored terrain until the cutter severs the last
cell. This fixture tests a falling rigid piece, with no bending of the
original overhang or progressive deformation of the tank mesh. The
lighter slab demonstrates a tank pinned under rock. The next trial,
[Orbital Rockfall](orbital-rockfall.md), breaks the roof into blocks
and lets the driver dig through the pile.

## Reproduce it

Run the instrumented openings or drive in the native two-seat view.
The other site names are `burial`, `overload` and `reversal`. Press
**Home** to cut, **Num 4** to reverse, **T** to swap tank weapons and
**R** to restart.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_pressure
SPACEWARS_ORBITAL_SIEGE=press cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

All 120 native and browser checkpoints agreed at the printed precision.
Both builds also agreed on the contact, yield and loss ticks, time under
load and final frame integrity for every slider setting from 21 to 90.
Each run conserved the material count, including the fines. Five previous
examples reproduced their earlier samples byte for byte. Three 30-second
mixed-control runs kept the same material counts at every one-second check.

On the busy workstation, a warmed Node run of the WebAssembly build took
4.73 ms median and 6.58 ms at the 95th percentile across 2,520 steps.
The slowest step took 11.72 ms. These timings exclude drawing, diagnostics
and exporting frames. Pi timing is deferred.
