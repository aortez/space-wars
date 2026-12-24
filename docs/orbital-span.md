# Orbital Span

A shell knocks out two of the three rows anchoring a bridge. On the
flat deck, the last row tears away. On a stepped arch made from the
same 24 tonnes of rock, it holds. You can still bring down the arch
by cutting through the crown.

This local Spacewars experiment follows [Orbital Undercut](orbital-undercut.md).
Both banks carry load from the start. The comparison buttons supply
ordinary tank commands at 60 Hz. The physics decides which joints break.

## Play it

Open the workstation copy of `orbital-span.html` offline. Pick a run
under **Compare** or watch both sides in `orbital-span.mp4`. Use
**P** to pause, **.** to advance one tick, **F** to replay and **R** to
reset for manual play. The tank starts selected. **A/D** drive, releasing
the keys brakes, the arrows pan and adjust power, **J** swaps weapons
and **Space** fires. **Tab** swaps seats and **2P** shares the keyboard.
See the [two-player controls](orbital-fracture.md#offline-controls).

The arrows point in the direction each bank pushes or pulls on the rock.
The two percentages show remaining bending stiffness. Each bar measures
a joint, in order from the left bank to the right. Mint means intact,
amber means weakened and red means overloaded. A cross marks a broken
connection. **Sag** measures the drop at the midpoint and freezes at the
first release. **Freed** counts each section once, when it loses its last
connection to a bank. A broken joint can leave the counter at zero.

### Deck or arch

Fire at 23° above the left horizon and 48 m/s. Both rounds hit at tick 8.
The left joint on each bridge keeps one third of its face and about 4%
of its bending stiffness. The flat deck starts cracking at tick 13.
Its left joint breaks at 15. Its far joint gives way at 34, releasing
the full 24 t. The arch redirects the load into the banks. Watch the
arrows point inward. Both joints hold for the seven seconds of the run.

### Brake on the bridge

Drive onto the deck and let go. Both drivers apply the brakes before
the first crack. Neither fires a weapon.

| Throttle | First crack | Left joint breaks | Last connection lost | Outcome at tick 420 |
| --- | ---: | ---: | ---: | --- |
| 91 ticks | 98 | 120 | None | Tank stays above the gap |
| 93 ticks | 98 | 116 | 177 | Tank rides the deck down |

Try it one tick at a time. Select **Brake on the bridge**, press **.**
once, hold **D** and tap **.** until the counter reads 91 or 93.
Release **D**, then press **P**. A broken left joint still allows the
rock to rest against the bank by contact. The right joint can keep
holding even as the deck sags.

For a third result, keep driving. At tick 146 two sections weighing
6 t together come loose. Three ticks later the other 18 t follow.
Subsequent breaks during the landing do not add to the released mass.

### Cut the arch

Each cutter fires 60 pulses, from tick 19 through 78, removing three
cells. At 75° the arch stays connected. At 85° the cut separates the
two halves at tick 78. Pause there. Each half has its own support.
Bending starts a crack at tick 89, eleven ticks after the beam stops.
The right bank lets go at 102. Twelve tonnes fall onto the tank.
The left half stays up. The tank survives both runs.

## Native client

Choose `deck`, `arch`, `causeway` or `crown` for native manual play.
Use the [native controls](orbital-siege.md#native-client) with **Home**
to fire and **T** to change the tank weapon. The native view shows
bank stiffness, joint marks and released mass.

```sh
SPACEWARS_ORBITAL_SIEGE=deck cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

## What is being simulated

The four sites survey the initial terrain before the suspension settles.
The inspection follows connected columns across local gravity. It accepts
a fully observed underside and two complete bearing faces, up to 64
columns long and eight cells deep. Each of these spans has 32 half-metre
columns and three cells in every column. Raising the middle of the arch
by two metres preserves the mass.

The eight two-metre sections inherit the planet's motion. Seven bending
joints join neighboring sections and two join the end sections to the
banks. Each has its own physical hinge, spring, damage and shared cells.
The connections resist translation and allow bending. The arch can carry
compression through the locked translations. The model has no separate
failure rule for crushing rock in compression. Cutting a face reduces
bending stiffness with the cube of the shared height fraction. Stored
elastic work drives further cracking as in [Orbital Load](orbital-load.md).

The arrows show the last solver substep's impulse in each bank's frame.
Lengths compress at high loads. They show direction and changes in load.
They cannot measure the total weight, especially when sections also
touch a bank or the ground. A through-cut can sever a joint directly
before a bending crack has started.

The trial tracks joint connectivity along each original chain. Independent
chips and dust leave through the usual material simulation. The released
mass gauge excludes that debris and stays cumulative after a landing.
The midpoint follows the panel immediately to the right of center.
A later cut can weaken or sever existing connections. Discovering a new
two-ended span during excavation and joining loose rock back into an arch
remain outside this trial. Normal matches and bot policies are unchanged.

## Checks

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_span
cargo test --locked --profile ci -p scenario-spacewars --lib terrain::fracture::tests::span
cargo test --locked --profile ci -p engine-terrain --lib cohesion
```

The native and browser versions matched at 120 checkpoints, including
the bank impulses, break and release times, tank positions and material
counts. The earlier Siege, Fracture, Load and Undercut sample records
remained identical. Cell accounting balanced in the six openings,
48 additional input sequences and three 30-second mixed-control runs.

A small sweep shows why the cut location matters. Each row below used
12 chosen inputs, observed for 320 ticks. The shell trials used the
same list of aim changes on both spans and fired at tick 12. These
counts describe those inputs only.

| Input | No broken joint | Broken, all sections held | Sections released |
| --- | ---: | ---: | ---: |
| Shell into flat deck site | 4 | 0 | 8 |
| Shell into arch site | 8 | 0 | 4 |
| Drive and brake | 5 | 2 | 5 |
| Cut the arch | 3 | 0 | 9 |

The six openings left the tank alive. In the longer mixed-control runs
two tanks were lost. Neither loss was classified as crushing.
Follow the load through the tank itself in [Orbital Pressure](orbital-pressure.md).

Each timing pass used the WebAssembly simulation in Node after one
warmup run. The measurements cover 2,520 physics steps and exclude
drawing, frame export and diagnostics.

| Workstation conditions | Median | 95th percentile | Slowest | Over 16.67 ms |
| --- | ---: | ---: | ---: | ---: |
| While building and testing | 1.65 ms | 7.22 ms | 40.30 ms | 10 |
| After those jobs finished | 1.10 ms | 4.33 ms | 6.18 ms | 0 |

Pi timing is deferred.
