# Flooded Quarry

A ridge just 32 cm above the water keeps the second tank dry. Cut the
pillar above the reservoir. When the ledge falls in, follow the water
past the ridge and keep watching the wall **behind** P2. The last piece
of rock to move can be on the other side of the pit.

## Try the cut

This is an optional [Scorched terrain trial](scorched-terrain-trial.md).
Choose **Flooded** after [Cascade](quarry-cascade.md), or launch it directly.

```sh
SPACEWARS_SCORCHED_TRIAL=flooded cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
cargo run --locked --profile ci -p scenario-scorched-earth --example flooded_trial
```

Let the tanks land. Leave P1 at **14°**, hold **Space** for just under
half a second, then release. Watch the red corner of the notch. The
[pillar keeps cracking](quarry-stress.md) after the laser goes out.
The example above fires for an exact number of ticks. Two extra ticks
can change where the slab comes to rest.

**Tab + K** or a click on the mode button starts the next comparison.
**T** resets the same mode. **V** goes to [The Seam](quarry-seam.md).
Release **A / D**
before tapping **Tab** to switch tanks. **J** switches the selected
tank between a laser and shells. Use **Left / Right** to aim and
**Up / Down** to adjust shell speed.

| Mode | Example ID | What happens in the water |
| --- | ---: | --- |
| Full | 0 | Falling rock displaces water. Water lifts and slows the slabs. The current can move soil. |
| One way | 1 | Rock still pushes water aside. Detached slabs feel no water forces. |
| No surge | 2 | Debris passes through the water without raising its level. Detached slabs feel no water forces. |
| No scour | 3 | The water still pushes back. Currents cannot strip or pack the bed. Soaking can still release a slide. |

The same ordinary water forces act on the tanks, wheels, shells, clods
and fine dirt in all four runs. The tanks start parked. Neither tank
has to fire a water round.

## In the offline player

Start with **Surge** and **28** pulses. Press **F** to pause before
water entry. Choose **¼×** and press **P**, or step a tick with **.**.
The two halves run independent copies of the simulation with the same
shot. The left always uses Full.

- **Surge** compares Full with No surge. Follow the waterline as the tip
  goes under. The gauges show how much water is beyond the ridge right
  now. Water can come back over the lip.
- **Lift** compares Full with One way. Watch the angle of the slab. The
  green arrow starts at the centre of buoyancy of the heaviest piece.
  The gauges track its highest downward speed. The lift readout sums
  the upward buoyancy of all slabs, excluding drag.
- **Erosion** compares Full with No scour. Watch gold grains come off
  the lip. The gauges count cells stripped by the current. The orange
  line shows which face is closest to slipping. Change to **60** pulses
  and watch opposite ends of the pit in the two runs.

**H** switches the overlays, **S** toggles split view and **Z** zooms.
**B** switches sides. **G** runs a comparison or hands you the selected
side mid-shot. **R** returns to manual play in Full. The P2 wet reading
is the fraction of the chassis in water.

## What happened

The example lets the tanks settle for 90 ticks, then runs for 20 seconds
at 60 Hz. Times start with the first laser pulse. With 28 pulses a
55 tonne slab broke free at 5.55 s. Its first corner entered the water
at 6.80 s. At 7.48 s water cleared the ridge, the current stripped the
first cell at 8.03 s and water touched the chassis at 8.22 s. The far
wall slipped at **14.40 s**. P2 ended the run about 10 cm from its
starting position with 100 HP. Water applies forces without a damage
penalty for being underwater.

| 28 pulses | Peak downward speed | Most water past the ridge | Cells stripped / packed | First slide |
| --- | ---: | ---: | ---: | ---: |
| Full | 15.49 m/s | 30.94 m³ | 29 / 7 | 14.40 s |
| One way | 20.23 m/s | 33.98 m³ | 32 / 9 | 13.75 s |
| No surge | 20.23 m/s | 0 m³ | 0 / 0 | None |
| No scour | 15.49 m/s | 18.69 m³ | 0 / 0 | None |

P2 got wet in both halves of the Erosion comparison. On the left, the
lip dropped 3.5 m by the end. At their respective peaks, the pit on the
left held 12.25 m³ more water. The intact lip on the right kept enough
water back for the far wall to stand through the end of this run.

Longer cuts need not produce a larger flood. At 30 pulses in Full,
the slab turned differently and only 16.36 m³ reached the other pit
at the peak. The pit side of the ridge slipped at 19.57 s. At 60 pulses
the cut released 54.75 tonnes. In Full, the far wall at x = 22.25 m
slipped at 12.98 s. In No scour, the reservoir side of the ridge at
x = 12.25 m slipped at 16.03 s.

### What changes when you drive

Press **F** at 28 pulses, stay on the Full side, tap **Tab** and hold
**A** to drive P2 towards the ridge. The player pauses at tick 380.
With one neutral tick after changing seats and two seconds of drive,
the slab rolled farther across the lip. Just five cells washed away.
The peak volume in the pit fell to 11.97 m³ and the far wall held.
Delaying that drive to tick 515 gave 30.98 m³ and one slide.

This is sensitive to the solver. Switching seats alone reproduced the
parked run. With drive engaged, the slab's speed differed by about
0.000002 m/s at tick 411, while P2 was still dry. The number of collision
substeps differed at tick 419. The resulting change in landing grew
large enough to change the flood. These runs cannot tell us how much
water a tank could physically block. Keep P2 parked to compare modes.

A follow-up repeated this pair with a ceiling of one, two, three or four
continuous collision detection substeps per tick. The build normally
allows four. Both runs started from scratch at each setting.

| Substep ceiling | First difference in slab motion | Peak past ridge, parked / driving | Slides, parked / driving |
| ---: | ---: | ---: | ---: |
| 1 | 411 | 31.89 / 30.71 m³ | 1 / 1 |
| 2 | 439 | 31.78 / 33.48 m³ | 1 / 2 |
| 3 | 430 | 30.12 / 34.10 m³ | 1 / 2 |
| 4 | 411 | 30.94 / 11.97 m³ | 1 / 0 |

The first difference in each pair came before the driving tank got wet.
At a ceiling of one it still appeared on tick 411, even though both
runs always took one step. Substep count alone cannot explain it.
Changing the ceiling also changes the fall itself. These tests leave
the source of the first difference open. [The Seam](quarry-seam.md)
uses a separate measurement on a frozen piece of ground to isolate
the change in bending when a driver moves.

## What the simulation counts

The two [Dam](spillway.md) water stores supply 48 m³. All of it starts
in a 12.5 m wide pool beneath the ledge. The floor is at −16.75 m,
the level surface at −12.07 m and the crest at −11.75 m. The downstream
reading sums the columns starting at x = 13.25 m, beyond the original
crest, even after erosion. The example records first entry above
0.001 m³ of immersed slab, spill above 0.01 m³ downstream and first wet
contact above 0.001 of the chassis area. A zero event tick means the
event never happened during the run.

After a physics step, [Mud Run](mud-run.md) samples debris on a 16 by 16
grid per half-metre cell. Clods and fines use discs. Detached rock uses
its occupied cells in their current pose, including any new holes.
Rubble leaves 20% open to water. Each sample displaces water once.
Grains take priority where samples overlap, then the first slab covering
that sample gets the lift. A new cut invalidates the old slab shape.

After the water flows, each slab's samples are clipped to the new
waterline. Their combined area determines lift at 18 m/s². The first
moment locates that lift relative to the centre of mass. The second
moment and the current through each sample enter the same bounded drag
calculation used for the tank. An off-centre wet patch can turn a slab.
The bed can change through [erosion and deposition](washout.md) or
[wet slides](ruts.md). Wheel excavation stays off.

There is one free surface per column. The model cannot trap air under
a ledge or throw a sheet of spray. The rock changes the volume available
to the water. The solver does not also transfer the opposite drag impulse
back to the current. Tanks feel water forces but do not displace water.
Ordinary duels, Clock and Spacewars do not enable this trial.

## Checks

All twelve native combinations of pulse count and mode retained the
initial 9,162 cells (2,290.5 tonnes) and 48 m³ of water. No force sample
was rejected. The player matched 27 reported values per side across
nine paired comparisons within 0.0001. The trial evaluates rotations
for grain release at double precision before rounding. This removed a
five-tick discrepancy in the 30-pulse slide between native and browser
runs. A fragment's spin still differed slightly between targets.
All 18 earlier Breaking Point and 12 Cascade results stayed unchanged.

In headless Chrome on the workstation, Full averaged 0.13 ms per idle
tick and 1.11 ms with the 28-pulse shot. The 95th percentile for the
shot was 1.80 ms. Each figure covers three runs of 1,200 ticks after
warm-up, with one simulation and drawing excluded. Split view runs two
simulations and draws both. These timings do not cover Raspberry Pi.
