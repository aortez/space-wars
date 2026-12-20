# Orbital Load

Can a tank bring down a shelf without firing? Drive onto it for 51 ticks
and brake. The rock cracks and holds. Give it one more tick of throttle
and the shelf breaks 1.63 seconds after you let go. The tank rides the
slab down and lands on its roof.

This local two-seat trial adds bending and delayed failure to the moving
planet in [Orbital Fracture](orbital-fracture.md). The comparisons supply
inputs at 60 Hz. The rock has no collapse timer.

## Try it

Open the workstation copy of `orbital-load.html` offline. Pick a run under
**Compare** or watch the pairs together in `orbital-load.mp4`. Try ¼ speed
and use **P** to pause and **.** to step. **F** repeats the selected
seven-second opening. **R** resets for manual play.

The **root** is the joint where the rock meets the cliff. Its percentage
shows how much of its original bending stiffness remains. Mint joints
are intact, amber ones have weakened and red ones are overloaded. A bar
disappears when the joint breaks. The dashed line marks the original
height in the planet's moving frame. The inset magnifies the actual tip.

**Sag** measures how far the tip has dropped. A negative number means the
pier has pushed it slightly higher. At the first break the gauge freezes
and **Freed** records the mass that lost its connection to the cliff.
**Breaks** keeps counting as the pieces land.

### Three comparisons

1. **One more pulse** starts below an eight-metre shelf. After 12 cutter
   pulses the struck cell has 40% durability left. The crack stops with
   59.8% stiffness at the root. A thirteenth pulse leaves 35% durability.
   The crack keeps growing with the beam off. At tick 72 the tip has
   sagged 19.7 cm and 15.75 t breaks free. A second joint breaks as the
   slab lands on the tank. The tank survives. Neither cut bores through.
2. **One more tick of throttle** starts above the cliff. Watch ticks
   100–150. Both tanks have their brakes on. The shorter drive leaves
   95.6% stiffness. In the longer drive the joint gives way at tick 150
   after 22.1 cm of sag. No weapon fires.
3. **How much pier is enough?** compares a 3.5 m pier and a 1.5 m pier
   under a 14 m roof. Each tank fires one shell at 30° and 48 m/s.
   The wider pier keeps supporting the roof. On the narrow one the root
   starts cracking at tick 16, across the span from the hit. At tick 24
   the root lets go, releasing 27.75 t. Four joints have broken by the
   end of the run. The original recording shows the first crack at
   tick 15 and three broken joints. The moving-surface contact correction
   changed the debris and subsequent landings.

To drive either vehicle, use the [offline controls](orbital-fracture.md#offline-controls).
The tank starts selected. **A/D** drive, releasing the keys brakes,
the arrows change aim and power, **J** changes weapon and **Space**
fires. **Tab** changes seats and **2P** shares the keyboard.

For the native split view, choose `shelf`, `crossing`, `wide-pier` or
`narrow-pier`. Both seats use the [native controls](orbital-siege.md#native-client).
Press **T** to change the tank weapon and **Home** to fire.

```sh
SPACEWARS_ORBITAL_SIEGE=crossing cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

## How the rock fails

The trial partitions the existing half-metre cells into two-metre
sections before the suspension settles. Each section inherits the
planet's motion and has its own mass, collisions and gravity. Adjacent
sections share a bending joint. Only the first attaches to the cliff.
The pier supports the roof through contact alone.

The joints use Scorched's sandstone law. The weaker cell in each pair
across a face contributes its remaining fraction of the row height.
The cube of the surviving height fraction limits bending stiffness.
When stored bending energy exceeds the remaining fracture work, the
crack advances according to the overload and elapsed time. A crack can
stop when the load falls. Lost stiffness never returns. A completely
erased face loses its joint before the next physics solve.

This experiment chooses the sections in advance. [Orbital Undercut](orbital-undercut.md)
finds ledges as players dig. A pulse still travels within a single
material body. Loads cross the section boundaries through joints and
contacts. The planet's orbit and spin are prescribed. Ordinary matches
and bot policies are unchanged.

## Repeat the checks

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_load
cargo test --locked --profile ci -p scenario-spacewars --lib terrain::fracture::tests::load
```

The intact shelf and the 12-pulse shelf held for 4,800 ticks each,
slightly more than one turn. The native and browser runs agreed at
all 42 one-second samples to the precision printed by the example.
Solid cells, clods and groups of 16 fine grains balanced at every
sample, including three separate 30-second mixed-control trials.
The earlier Siege and Fracture comparisons reproduced their saved output.

In one warmed workstation run of the WebAssembly simulation in Node,
95% of 2,520 steps took at most 3.27 ms. The slowest took 5.65 ms.
These timings exclude drawing, frame export and diagnostics. Pi timing
is deferred.
