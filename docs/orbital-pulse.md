# Following the first 16.67 ms inside a falling slab

The [previous collision experiment](orbital-contacts.md) left one
especially slow moment in [Orbital Escape](orbital-escape.md). A
474.5-tonne slab tips over a parked tank and breaks its frame at
tick 392. On the second ground impact at tick 422, the simulation
solves 3,700 joints between 1,897 cells of rock.

Working on four cells at a time cut that impact from **151.13 to
97.21 ms** of CPU time on a Pi 4. The complete replay took slightly
longer in these runs. Most of the ten seconds of play is spent doing
other work, and the cabinet was also running an automatic match.

## A dark cell can still transmit a force

During the first of the impact's 384 integration steps, only two joints
crossed the display cutoff of 0.0001 kJ. All 3,700 transmitted force or
torque. The solver includes damping from relative velocity. A joint
can carry that force even when its stored energy reads zero. Small
rounding differences in the translating and rotating rock also appear
when the display is sensitive enough.

Over the whole impact, 1,420,272 of 1,420,800 joint visits transmitted
a nonzero impulse. Only 290,868 crossed the display cutoff. In a
separate test, ignoring all joints at or below that cutoff preserved
the crack locations and times on all four strikes. It changed the
final velocity or spin of every cell. Those values determine how
pieces fly apart.

## Four cells in the original order

The new solver uses four lanes of single-precision arithmetic from
`wide`, already part of the physics dependency tree. Each strip covers
four successive vertical positions at a fixed horizontal coordinate.
Only occupied strips need storage. A gap has no stiffness. A broken
joint can still push when the two sides close.

The solver reads the right and upper neighbors before updating their
velocities. It carries forces to the next column and the next strip.
Each cell receives contributions in the original order, from the left,
below, right and above. Tied peaks keep the first sign. If any joint
can break, the solver visits the candidates in mesh order to spend
the remaining impact energy. It records the peak before releasing
the broken face in the same step.

This keeps the original 384 steps and 24 display frames. Each frame
holds the largest load by magnitude over 16 steps. The first two
cracks at tick 422 open at 3.04 and 3.95 ms. The block loses a
quarter-tonne chip. At tick 495 nine more joints break and the
remaining block stays together.

## How much time changed

The table gives median milliseconds of simulation thread CPU time.
Each native number combines 20 repeats at seed 7 with the parked tank.
The two builds ran in the order original, new, new, original. Each
batch measured 600 consecutive ticks, then warmed up twice and timed
ten steps from the same preceding state at each selected event.
Copying, profiling and drawing are outside the timer.

| Event | Pi 4, 64-bit release | Workstation, CI profile |
| --- | ---: | ---: |
| Blast, T65 | 96.29 → 99.84 | 17.56 → 17.48 |
| Buckling, T365 | 14.62 → 15.13 | 3.04 → 3.06 |
| First ground impact, T406 | 143.53 → 89.55 | 29.23 → 16.44 |
| Second ground impact, T422 | 151.13 → 97.21 | 30.34 → 18.22 |
| Rolling debris, T470 | 36.60 → 39.00 | 7.46 → 7.50 |
| Fourth ground impact, T495 | 149.66 → 97.05 | 30.36 → 17.71 |

The third impact at T436 appears only in the continuous runs. It took
150.97 and 152.69 ms on the Pi before the change, then 96.41 and
102.61 ms. Averaging the two runs on each side, **the four ground
impacts together fell from 603 to 392 ms**. The remaining 596 ticks
went from 13.74 to 14.45 seconds. For the whole replay the means were
14.34 and 14.85 CPU seconds. Elapsed time exceeded the 16.67 ms budget
on 279 and 262 ticks before, then 255 and 312 ticks after.

The Pi ran the probes at reduced priority while a separate automatic
Spacewars match continued. A two-second preflight reading showed
about 72% idle CPU across four cores. Cabinet readings varied from
10.7 to 60 FPS. Temperature readings ranged from 66 to 72 °C. This
comparison isolates shorter impacts more clearly than any change in
sustained cost. The [earlier measurements](orbital-contacts.md)
used a cabinet running Clock.

The 16-thread workstation was busy. The one-minute load average reached
53 during the native runs and idle CPU was near zero. Average CPU time
for a replay was 3.05 seconds before and 3.04 after. Elapsed times
ranged from 2.92 to 18.16 seconds. An isolated comparison in one
executable alternated the two force loops for 20 pairs after two
warmups. The T422 loop went from **16.46 to 4.60 ms**.

WebAssembly needs the SIMD instructions enabled for this layout to
pay off. With ordinary wasm32-wasip1 builds in Node, the second
impact went from 39.83 to 40.81 ms. With both builds compiled with
`+simd128`, it went from **39.07 to 24.37 ms**. These are medians of
16 alternating pairs per event after two warmups, restoring the
module memory before each timed step. The offline player uses the
SIMD build. No renderer runs inside these timings.

## What matched

- Twelve runs of the native fault example covered soft landings,
  repeated strikes, different depths of loose material and all nine
  escape presets. All 64,260 ticks and 434,711 recorded positions and
  signed loads matched byte for byte.
- A separate comparison replayed the inputs to 367 impacts. Across
  13,968,768 cell updates, each component of displacement, rotation,
  velocity, spin and the signed peak matched bit for bit. The results
  included 630 new cracks. A test with two equally costly cracks and
  one remaining share of work checks which joint breaks first.
- All 5,400 WebAssembly ticks agreed with the native readings within
  0.000004 m per tank position axis. All other recorded fields agreed
  exactly. The parked replay conserved 21,635 cell equivalents,
  crushed the tank with 100 armor left and opened 46 road cells.

## Next measurement

In separate Pi sampling passes, the slab solver accounted for 713
of 1,193 samples at T422 before the change and 253 of 739 afterward.
The pressure wave in the road still accounted for 152 samples. At
T470, 182 of 273 samples after the change fell in Rapier. The next
useful comparison is to separate the cost of finding debris contacts
from solving them while the slab rolls. Those ticks outnumber the
four landings.
