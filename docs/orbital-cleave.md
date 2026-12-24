# Orbital Cleave

The smallest of three cuts did the most damage to a tank. For
half a minute it looked like the safest cut.

In [Orbital Transfer](orbital-transfer.md) one solid slab could pull
off its supports. Here the middle of the roof can break away from
either shoulder, even while the whole assembly is falling. You can
see which layers have broken, whether a piece is still attached to
a bank and how far it has actually fallen. Those give three different
answers when the tunnel jams.

## One more pulse

A tank cuts one cell at the bottom of the right seam. A fixed
laser points up the left seam, cutting through two cells and
weakening a third. All three crews remove exactly the same three
cells with their lasers. They differ by one tick of trigger time,
or 0.125 kJ, between neighbours. The middle block, or crown, starts
at 52 tonnes. Each shoulder adds 4.5 tonnes.

| Vertical pulses | At 14 seconds | Drop at 60 seconds | Tank frame at 60 seconds |
| ---: | --- | ---: | ---: |
| 56 | Hanging from the right, down 1.4 cm | 1.49 m | 83.6% |
| 57 | Wedged between the banks, down 12.3 cm | 10.4 cm | 100% |
| 58 | On the tank, down 1.40 m | 1.56 m | 96.1% |

All three tanks still had 100 armor. These are measurements at 60 Hz
on seed 7. A one-pulse difference changes how the blocks meet.
The results describe these runs, with no universal safe pulse count.

- **56 pulses.** The left seam opened at tick 364. The lower and
  middle bonds at the right bank failed at 394 and 482. One upper
  bond kept a path to the bank. The left bank broke at 1809 and
  the right at 1810. The crown separated from the right shoulder
  at 1814. It touched the tank at 2078 and the frame yielded at
  2083, almost 29 seconds after the last shot.
- **57 pulses.** All three pieces lost their last path to a bank at
  tick 378. Two bonds still joined the crown to the right shoulder.
  The wedged assembly never touched the tank in the full minute.
- **58 pulses.** All twelve bonds had broken by tick 371. The crown
  took another five seconds to drop half a metre. Contact began at
  687 and the frame yielded at 692.

Try changing the second run. Rewind to tick 700, take the wheel
and fire three more vertical pulses. The remaining right seam
opens at 723. By 840 the crown has dropped 1.54 m. The frame
still reads 100% at the end of a minute.

## Splitting in flight

**Depth** uses a 71.5 t crown. The tank pans for 234 ticks and
fires from 245 to 264. The vertical cutter starts at 300.

| Vertical pulses | First tick the crown is loose | Drop after 14 seconds | Detached rock then |
| ---: | ---: | ---: | ---: |
| 20 | Still attached | 0.3 cm | 0 t |
| 40 | 398 | 18.2 cm | 79.75 t |
| 60 | 365 | 1.60 m | 74.50 t |

At 40 pulses the lasers cut three bonds. Strain broke the other
nine, drawing 13.50 kJ of fracture cost from 17.02 kJ of released
elastic energy. The loose pieces jammed.

At 60 pulses the upper bond at the left seam broke at tick 357.
It released 0.320 kJ against a remaining fracture cost of 0.150 kJ.
The laser finished cutting that cell at 359. The right bank failed
at 365. For three ticks the crown and right shoulder were falling
together. At 368 their last bond broke. The left shoulder stayed up.
Less rock came loose but the extra clearance let the crown fall
almost nine times as far.

## Escape

On the lighter roof, keep the 60-pulse cut and reverse for 210 ticks.
Starting at 285 put the tank centre across the refuge line at
tick 453. The left shoulder stood on end behind it. Starting at
305 left the tank 1.32 m short of the line at tick 840. Both
frames stayed intact. A parked third tank gives a reference.
Reversing changes the contact history as well as the tank position.

## How a seam breaks

The trial partitions the existing terrain into three moving bodies
before warmup. Four vertical seams join them to each other and to
the banks. Each seam has three independent elastic bonds between
neighbouring half-metre cells. A missing face releases just its bond.
A damaged face reduces the stiffness and the energy needed to separate
the pair. The weaker of the two faces governs.

After each solve the trial compares stored linear and bending energy
with rock toughness times the volume of a cell at the remaining
strength. A full bond costs 1.5 kJ. A mechanical break removes the
spring and leaves the two solid cells in place. Excess energy
dissipates. The lasers pay their own cutting and ejection costs.
Exposed surfaces can still touch, slide, jam and shed material.
The next solve redistributes the forces across surviving bonds and
contacts. Filtered shear is a diagnostic, separate from the energy
test.

A section counts as detached once no bonded path leads to either
bank. Loose tonnes measure current detached bodies. Drop follows
the original bottom centre of the crown in planet coordinates.
The four possible seams and the shape of the crown are set by the
fixture. The solver determines whether, when and in what order they
fail. Finding a fracture path through arbitrary terrain is still open.

## Play

In the offline player select **Depth**, then **60 pulses**. Click
**R bank · free** and press **.** to see the release. Step three
more times to see the split. Each bright vertical bar is one bond.
Amber marks a weakened or highly strained layer. A ring marks a break.

In **One pulse**, pick **56 pulses**. At 14 seconds click **Watch to
40 s**. Click a break to rewind or continue with **Watch to 60 s**.
The rewind control keeps the last 14 seconds. To try the second cut
in the 57-pulse run, pause at the first stop, drag **View tick** to
700 and choose **Drive from T700**. Click **Roof laser**, **90°**,
then **+1 pulse** three times. Press **P** to let the rock settle.

**Take wheel** pauses just before the tank fires in the first two
scenes. In **Escape** it pauses just before the reverse input.
Hold **A/D** to drive and release to brake. **Left/Right** pan, **Up/Down**
adjust power, **J** switches weapons and **Space** fires. **Z**
operates the fixed cutter. **L** cycles events, **H** toggles the
gauges, **G** changes view and **F** replays the demo.

## Checks and timing

The nine standard runs repeat exactly on the native build. The
long comparison follows the three lighter cuts for 3,600 ticks
each. At every tick the laser budgets passed, the material count
balanced and terrain diagnostics reported no refusals or issues.
Native and WebAssembly agreed on all fracture, mass, energy, damage
and timing readings. The largest difference in tank position was
under four micrometres. All 25 earlier reference traces repeated
byte for byte.

At the three sampled events the native build took 0.75–1.81 ms of
median thread CPU per step over two sets of 40 trials per side.
In Node the WebAssembly simulation took 0.84 ms at the median
and 9.09 ms at the 95th percentile during concurrent work. 170 of
7,560 steps exceeded 16.67 ms. After the builds and recording, the
repeat took 0.74 ms at the median and 1.84 ms at the 95th percentile
with no steps over 16.67 ms. These figures exclude drawing and
input. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_cleave
cargo run --locked --profile ci -p scenario-spacewars --example orbital_cleave -- --minute
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::cleave
SPACEWARS_ORBITAL_SIEGE=cleave cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Use `cleave-light` for the lighter native roof. The native client
starts with manual controls. **T** toggles the tank weapon. The
replays use the same game with recorded inputs. The offline player,
films, patch and raw evidence stay on the workstation.
