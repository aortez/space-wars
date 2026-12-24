# Orbital Rupture

A laser cuts most of the way through a wall. Both stones in the
central pier crumble under the weight of rubble. The roof now spans
the full width of the chamber. At its left end, a stone tears loose
in tension. The roof follows it into the tunnel.

This is a local Terrain Lab experiment. It extends
[Orbital Quarry](orbital-quarry.md) by asking how the rock still
attached to the planet carries the load after each break. The
ordinary matches and the original Quarry controls keep their rules.

## Watch the failure travel

Start **orbital-rupture.mp4** at **0:40**, or open
**orbital-rupture.html** offline and select **The delayed fall**.

1. Select **Progressive**. Watch the two orange stones at the top
   of the pier. Orange means compression. Blue means tension.
   The white square identifies the stone closest to its limit.
2. Select marker **2**. Press **.** once to see the second stone
   break on tick 361. Step forward to 373. The green support arrow
   at the foot of the pier has gone. Both walls carry the load.
3. Select marker **3** and step forward. The stone in the roof
   beside the last wall connection tears away. The laser has
   been off for 170 ticks, almost three seconds.
4. **L** cycles through the breaks and the first time more than
   a tonne crosses the dashed line. **Latest** returns to the live
   tick. Use **H** to hide the stress map. Select **First break**
   to replay the same shot and cut under the earlier rule.

To try a different cut, select **Progressive** and **Take over**.
The simulation pauses at tick 180. Use **Wall**, **Pier** or the angle
slider. Hold **Z** to cut, release it to pause or use **+1 pulse**.
Press **P** to let the roof settle. **Retry** repeats the shot.
The [manual controls](orbital-quarry.md#play-the-cut) still apply.

## Three matched shots

Each side starts from the same two tunnels on a rotating planet.
Seed 7, 90 warmup steps, 60 Hz. A tank fires once at 5° and 48 m/s
on tick 61. The vertical laser starts on tick 181 when used. The
film shows 12 seconds of simulation per scene, with pauses and
slow motion around the failures.

**First break** lets the ledge survey take over after one pressure
failure. **Progressive** keeps solving the remaining structure
while at least two supports are connected to an intact top row.

| Film | Laser | Pressure failures, in ticks | First tonne exceeded | Below at 12 s | Below at 30 s |
| --- | --- | --- | ---: | ---: | ---: |
| 0:00 | Off, first break | 315 | — | 0 t | 0 t |
| | Off, progressive | 315, 381, 515, 618 | — | 0.25 t | 0.25 t |
| 0:20 | 80 pulses, first break | 293 | 349 | 7.25 t | 10.75 t |
| | 80 pulses, progressive | 293, 355 | 475 | 7.75 t | 13 t |
| 0:40 | 79 pulses, first break | 296 | — | 0 t | 0 t |
| | 79 pulses, progressive | 296, 361, 429 | 495 | 8 t | 8.25 t |

**Below** weighs blocks and whole clods whose centres are in the
shaft below the line at the instant shown. They can move back
out. Individual grains and rock attached to the planet stay out
of the reading. The longer runs received no further input.

### Four breaks

With both walls intact, the pier loses its two neck stones in
compression. The underside then cracks in tension, followed by
the left end of the crown. A single 250 kg clod drops below the
line. The rest of the roof stays up.

### The last support

Cutting all four wall stones costs 52 kJ. After the first pressure
break, one pier stone still connects the roof to the ground.
It gives way on tick 355. This leaves just the right wall.
A jointed section comes free on tick 369, compared with 316 in
the original Quarry. The extra support delays the release by
0.88 seconds. More than a tonne gets through 2.1 seconds later
than in Quarry.

### The delayed fall

After 79 pulses the last wall stone has 5% durability left.
It is still connected. The pier breaks twice before the roof
itself tears at the wall on tick 429. A jointed section comes
loose on tick 442. Both lasers have 36.625 kJ left.

To isolate the effect of the missing stones, I also tested
the three shapes with an identical 180 kN spread evenly over
the roof. This is a separate static calculation.

| Shape after 79 pulses | Compression on the right neck stone | Tension at the left end of the crown | Pier reaction |
| --- | ---: | ---: | ---: |
| Both neck stones | 239 kPa | 690 kPa | 94.2 kN |
| One neck stone | 808 kPa | 903 kPa | 91.2 kN |
| No neck stones | — | 2,756 kPa | 0 kN |

The total force on the pier barely changes after the first break.
The remaining stone sees over three times the compression it had
before. After the second break, tension concentrates at the wall.
In the moving simulation the load also varies as the rubble settles.

## When the roof can break again

- Keep the first pressure failure tick and record each successful
  removal with the position, signed stress, limit and face direction.
  A laser cut or a direct impact can open the roof independently.
- Crushed stone becomes 16 grains. A stone that tears loose becomes
  a clod. Neither gets an extra kick. A refused removal leaves the
  rock in place and adds no break to the record.
- Preserve the durability the remaining stones have already lost.
  Discard fractional wear and the old pressure samples. Collect
  twelve fresh contact readings before applying stress again.
  The map goes blank while the measurements accumulate.
- Trace the occupied cells after a hole opens. Load must still reach
  two of the left wall, right wall and pier base through shared
  faces. The detached foot of a pier contributes no support.
  Rebuild the frame from the surviving cells for the next solve.
- When the load surface opens or only one support remains, recheck
  the deferred ledges. Gravity, contacts and joints decide what
  moves. The frame cannot resume loading a detached roof.

The [Keystone model](orbital-keystone.md#how-the-rock-carries-weight)
still measures vertical contact pressure on one bounded roof.
It can follow several failures while that roof remains intact.
It cannot yet split the calculation across a gap in the top row
or follow loads through the moving pieces.

## Checks

- All 4,320 recorded native and WebAssembly samples matched within
  the numeric tolerances, including the break history, stress field
  and support forces. Each side agreed through its first pressure
  calculation that removed a stone. All six runs accounted for
  19,302 cell equivalents at every tick.
- An independent dense frame solve checked 1,244 live readings.
  The largest differences were under 0.00005 kN in support forces
  and 0.0015 kPa in cell stress.
- With the same shot and 20 pulses, I tried every third degree
  from 0° to 90° and the pier preset at 34°. At 12 seconds, 28
  runs had three pressure breaks and four had four. Only 69°
  left over a tonne below the line, at 1.25 t. All 32 native and
  browser endpoints agreed, including every break tick.
- Nineteen earlier examples matched their previous output byte for
  byte. Tests also cover a direct breach before any pressure break,
  a refused second break, load redistribution, delayed release,
  desktop controls, offline playback and touch input.

### Limits in longer runs

The grain pool holds 384 grains. In the 30-second progressive
80-pulse run it blocked 99 attempts to crush loose rock. A single
stone can account for multiple attempts. The material stayed in
the world.

Separate 30-second stress tests drove and fired both vehicles and
steered the cutter. All runs kept the material count. Later
vehicle motion and hit counts can differ between native and
WebAssembly. In a 1,200-tick trace with the 80-pulse setup,
the first observed difference in Rupture was 0.12 mm in tank
position at tick 767. The cannon hit counts differed at tick 958.
The earlier Quarry also showed small motion differences. Pressure
damage and break counts agreed throughout both traces. The paired
films and the angle checks use the single tank shot above.

### Workstation timing

I cloned each simulation one tick before the event and timed the
full physics step, alternating which side ran first. Medians cover
40 repetitions per side after four warmups. The two sides include
different piles, contacts and joint work by these ticks.

| Progressive event | Tick | First break | Progressive |
| --- | ---: | ---: | ---: |
| First fresh reading, uncut roof | 327 | 2.92 ms | 3.13 ms |
| Last pier stone, 80 pulses | 355 | 5.08 ms | 5.83 ms |
| Roof tears, 79 pulses | 429 | 4.01 ms | 6.07 ms |

All 240 timed native steps took under 16.67 ms. Across 4,320
WebAssembly steps in Node without drawing, the median was 3.84 ms
and the 95th percentile was 5.52 ms. One step took 16.97 ms.
Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_rupture
cargo test --locked --profile ci -p scenario-spacewars --lib -- quarry terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=rupture cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The desktop client shows the chamber and surface side by side.
Use **Up/Down** for the tunnel laser, **Z** to fire, **Home** for
the tank cannon and **R** to reset. The chamber display counts
pressure breaks and reports when the ledge survey takes over.
Use the offline player for matched shots and the timeline.
