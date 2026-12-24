# Orbital Excavation

A driver can blast a way out from under a slab, leave a loose stone
directly in front of the wheels, or cut the last link holding the roof
over the tank. Try **Gate** first in **orbital-excavation.html**.
Watch the second beam in **Top first**.

This local Terrain Lab experiment follows [Orbital Rescue](orbital-rescue.md).
It uses the tank's existing turret, trigger, laser charge and cannon.
The scripts supply driver input at 60 Hz. The ray cast, terrain edits,
gravity and wheel contacts determine where the tank ends up. The green
line records the first crossing by the centre of the chassis at local
x = −10 m on the rotating planet. It gives no protection.

## Gate

Two half-metre stones hang from the tunnel ceiling near x = −9 m.
Each weighs 250 kg. The slab above the entrance still hangs by the
amber link. The two laser operators each use one burst at 5° and one
at 11.67°. Both fire on ticks 41–60 and 71–90, then hold reverse on
ticks 91–310. Each spends 26 kJ and finishes with two cuts.

| Order | First cut at tick 60 | Second cut at tick 90 | Result |
| --- | --- | --- | --- |
| Top first | Lower stone falls intact | Far wall at x = −16.12 m | Stops 3.15 m short |
| Bottom first | Upper stone stays attached | Upper stone | Crosses at tick 273 with full armor |
| Cannon | Shell bursts at tick 42 | Blast clears both stones and breaks the link at tick 43 | Crushed at tick 84 with 90.92 armor |

The gold ring follows the released stone. The strength bars only
measure what remains attached at the original locations. In the
first run both bars read zero after one cut. The lower stone is
still in play. The driver turns the gun down, but the beam passes
over it by the time the second burst begins.

Select **Bottom first**, reduce **2nd pulses** to 19 and select
**Try it**. The upper stone holds at 5%. The tank stops 2.73 m
short. Restore the twentieth pulse to clear it. The separate fixed
cutter stays idle throughout Gate and Roof.

## Roof

The two targets meet at a corner. Aim right for 55 ticks from the
5° start to reach 41.67°, or 56 ticks to reach 42.33°. Both drivers
fire on ticks 77–96 and reverse on ticks 97–306.

| Elevation | Pulses | Result |
| ---: | ---: | --- |
| 41.67° | 20 | The corner comes off. The link stays intact. The tank crosses at tick 238. |
| 42.33° | 20 | The link breaks at 96. The frame yields at 129 and fails at 131 with full armor. |
| 42.33° | 19 | The link stays at 5% and holds. The tank crosses at 238. |

Select **42.33°**, then **Sever**. This stops the replay one tick
before the last pulse. **Drive from T95** repeats the inputs through
that tick and hands over the controls. To spare the link, step once
with **.** and then hold **A**. To sever it, press **Fire ×1**
instead of stepping, then hold **A**. Leaving the brakes on after
that shot delays the loss until tick 135.

The link releases 881.75 tonnes when it breaks. A partly cut link
can still hold the whole slab here. This scene tests connectivity
and [crushing](orbital-pressure.md). It has no gradual load failure
law for that link. The aim difference is specific to this geometry,
the tank pose and the half-metre grid.

## Pinned

Start at tick 30 under the same slab as in Rescue. The fixed cutter
fires straight up on ticks 61–80. Keep the tank in reverse through
449, extending the original drive past tick 269. This matters because
braking alone can change the outcome.

| Input at tick 271 | Armor left | Outcome at eight seconds |
| --- | ---: | --- |
| Keep reversing | 95.77 | 1.90 m short |
| Hold the laser for 20 ticks | 95.77 | One cut, 1.67 m short |
| Fire one shell | 61.43 | Crossed at tick 323 |
| Brake for 30 ticks, then reverse | 95.77 | Crossed at tick 356 |

The blocked shell bursts at the tank and costs 34.34 armor. The
terrain hit registers on tick 271. One tick later another tonne
of rock has broken free. The trial includes the blast impulse
and the terrain change together.

For the last row, select **Pinned**, **Take wheel**, then
**Brake ½ s**. At tick 300 hold **A** to reverse. A separate
control that only braked for 20 ticks stayed short. These results
apply to this starting position on seed 7.

## Controls

- Choose a scene and an input sequence. **Try it** changes the
  firing tick, second burst length or turret movement. **P** pauses,
  **.** steps one tick and **L** cycles through recorded events.
  **G** changes the camera and **H** toggles the targets.
- **Take wheel** pauses before the first shot. For the reverse-only
  control it pauses at 270. Reviewing a live tank in an unmodified
  replay also offers **Drive from** the selected tick.
- Hold **A/D** to reverse or advance. Release to brake. Pan with
  **Left/Right**, set power with **Down/Up**, switch weapon with
  **J** and fire with **Space**. **Fire ×1** holds the trigger
  for one simulation tick. **F** replays and **R** resets for
  manual play. **Z** controls the separate roof cutter.
- The native **excavation** site opens Gate with manual controls.
  **rescue-press** opens the slab alone. Use **T** to change the
  tank weapon, **Home** to fire and **Num 4/6** to drive. Hold
  **Page Down** with **Num 4/6** to pan. The separate cutter uses
  **Up/Down** and **Z**.

## Checks and limits

The nine standard replays run for 480 ticks each. Native Rust and
WebAssembly agreed on all 4,320 samples within 0.000002 m for local
position and 0.000002° for tilt. The other fields matched at single
precision. The keyboard replay reproduced all nine outcomes after
takeover. Twenty-two earlier examples matched their prior output
byte for byte.

The material count stayed at 19,138 cell equivalents in Gate and
19,136 elsewhere. The weapon energy audits passed. No terrain
release was refused and the fine grain pool never filled. These
are constructed scenes using the lab's direct drive and loaded
contacts. Ordinary matches and bots are unchanged.

The workstation probe cloned each state before the measured tick,
alternated the two inputs and took 40 samples per side after four
warmups. Median elapsed times in the repeat exclude cloning and
drawing.

| Step | First input | Second input |
| --- | --- | --- |
| Pinned, tick 271 | Reverse 5.67 ms | Cannon 5.96 ms |
| Gate, tick 60 | Top first 2.01 ms | Bottom first 1.99 ms |
| Roof, tick 96 | Link 3.13 ms | Corner 2.02 ms |

The WebAssembly simulation alone took a median 1.58 ms per tick
in Node. The 95th percentile was 9.29 ms. Three ticks exceeded the
16.67 ms budget, with a maximum of 19.64 ms. Rendering, browser
input and device performance need separate measurements. Pi timing
remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_excavation
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::excavation
SPACEWARS_ORBITAL_SIEGE=excavation cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The offline player, films, build instructions, patch and raw checks
stay on the workstation.
