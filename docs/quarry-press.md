# Under Pressure

The laser never touches P2. Hold it on the pin above the sandstone
until the block drops. Watch the gap above the wheels. When the frame
gives way the hull sinks between them, even with all the armor intact.

## Play

Choose **Press** after [The Seam](quarry-seam.md) in the
[Scorched terrain trial](scorched-terrain-trial.md), or launch it directly.

```sh
SPACEWARS_SCORCHED_TRIAL=press cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
cargo run --locked --profile ci -p scenario-scorched-earth --example press_trial
```

Let the tanks settle. Leave P1 at **5°** and hold **Space** for about a
third of a second. The pin needs 20 laser pulses. At 19 it still holds.
The pin is a deliberate release mechanism. The separate quarry rule
that lets a weakened support tear under its own weight is off here.

- **Tab + K** or a click on the rig name cycles through the six setups
  below. **T** resets the same rig. **V** advances to
  [Fracture](quarry-fracture.md).
- **Tab** takes the other tank. Drive with **A / D**. **J** switches
  between laser and shells. Use **Left / Right** for elevation and
  **Up / Down** for shell speed.
- The native display compares the smaller of the two forces on P2 this
  tick with the frame's yield load. Damage uses a longer interval.
  **Last** holds the final measurement when the tank goes out.
  **Frame** shows the strength remaining in the structure. **Plate**
  shows the remaining armor.

## Where the load goes

The [shared tank](scorched-earth.md#crushing) weighs about 33 t.
The wide block measures 20 by 16 m. Each half-metre square weighs
0.25 t, so the block weighs 320 t. Four cells of the pin come down
with it. Narrowing the block by 5 m saves 80 t. Both start about half
a metre above the chassis. The barrel and turret are drawn over the
rock. The chassis and wheels carry the load.

| Rig | Change from Heavy | What happened with the 5° cut |
| --- | --- | --- |
| Heavy | P2 under the middle of 321 t | The frame started yielding at 0.90 s and buckled at 1.43 s. |
| Light | 241 t above P2 | Both frame and plate stayed intact for 10 s. |
| Prop | A post under the right end | The block tipped. The frame lasted 2.92 s. |
| Offset | P2 starts 5 m right of centre | The block leaned onto the floor. P2 survived, tilted about 6°. |
| Braced | Posts under both ends | The posts caught the block. The load on the roof fell to zero. |
| Rolling | Experimental wheel contact test | Parked, it buckled at the same time as Heavy. Try driving. |

These are seed 7 runs at 60 Hz after 90 settling ticks. Both Heavy and
Light first squeezed P2 on tick 35. Both sent a large initial force
through the tank, yet neither had any impact work left to spend on the
frame. The biggest steady loads over the next few seconds were
6,260 kN and 4,764 kN respectively. Heavy spent the full 1,280 kJ frame
capacity under sustained pressure. Its armor stayed at 100%.

There are limits to what these results predict. At **8°** the beam
cuts two cells higher, leaving an extra 0.5 t attached to the block.
Light lost 0.66% of its frame in ten seconds. Prop buckled on tick 44.
The result depends on the way the block lands and how the contacts
settle. Even at 5°, extending Light to a minute showed small excursions
above yield. The first cost 1.96 kJ on tick 820. At one minute 98.1%
of the frame remained. Offset and Braced kept full strength for that
minute. A short test under a heavy load gives no guarantee of safety.

The first row of the example revisits **The Seam** with the standard
6° shot at 22 m/s. At 20 s P2 was upside down. The roof and underside
carried about 977 and 277 kN respectively. Only the smaller force could
pass through the frame, about 6% of yield. The tank was trapped with
99.1% armor and a fully intact frame.

## Driving under load

In the driving runs P1 cuts the pin on tick 20. Switch to P2 on tick
21. Drive from tick 22 in the chosen direction. The two runs use
identical inputs and the same 321 t of rock.

| Input over 12 seconds | Heavy with the current rule | Rolling with the trial rule |
| --- | --- | --- |
| Hold D to the end | 100% frame | 84.5% frame |
| Release D after 7 s | Buckled at 10.15 s | Buckled at 10.08 s |
| Hold A for 7 s toward the wall | Buckled at 3.33 s | Buckled at 3.20 s |

Both tanks travelled about 23 m with D held. Under the current rule
a wheel point lifting away from the bed can interrupt the steady load
test even if another point still bears the weight. Rolling lets the
test continue when that receding point carried no normal impulse in
the solve, stayed within the gap tolerance and had little sideways
slip. Missing contact records, impacts, sliding, a missing support
on either side or multiple solves still prevent a steady reading.
Only P2 in Rolling uses this exception.

In the continuous drive the trial counted 198 kJ of work, all early
in the run. Both rules can still leave a moving tank carrying several
times its own weight for seconds. Whether the suspension should keep
yielding during sliding remains open. The trial changes how the frame
recognises a load. The motor, grip, suspension and armor rules stay
the same in every run.

## Reading the example

The [frame calculation](design/material-contact-charges.md#tank-frames)
uses the inward impulses on the two sides of the tank along its own
up axis. An overload on either side starts a 1/30 s interval. Divide
the smaller accumulated impulse by elapsed time. The part above
4,800 kN can do work. A moving contact can spend only the impact work
left after the surfaces have been charged. A steady load can continue
to deform the frame without another impact.

Event columns give the first tick after settling, with zero for no
event during the run. **Drop** marks over 5 t detached by the laser.
**Squeeze** marks over 1 kN on both sides in the same step. **Impact**
and **yield** record the first work the frame absorbed from a blow
or from steady pressure. **Buckle** records frame failure and **out**
records the loss of P2. The two peaks cover completed intervals, one
over all intervals and the other over steady intervals only. **Roof**
and **underside** are the last individual step readings.

The native example checks the solid balance every 20 ticks. All 21
press runs and the Seam reference kept their starting totals. The
offline browser matched 23 readings per side within 0.0001 in 12
paired runs. Earlier results reproduced in all 18 Breaking Point,
12 Cascade, 12 Flooded Quarry and 18 Seam runs.

In headless Chrome on the workstation, one simulation averaged
0.05 ms per idle tick, 0.12 ms for Heavy and 0.13 ms for Light.
Driving averaged 0.13 ms under the current rule and 0.14 ms under the
trial rule. Each measurement covers three 600-tick runs after warm-up,
without drawing. Split view runs two simulations. Pi timing remains
open. Ordinary duels, Clock and Spacewars use their existing rules.
