# Orbital Second Strike

In [Orbital Landslide](orbital-landslide.md), a departing tank leaves
a bank of loose soil that settles into the planet. Here the driver
turns the gun back on that bank. After the first crater partially
fills, a second round can dig up the new ground.

This is a local Terrain Lab trial. It uses the ordinary cannon, the
planet's gravity and rotation, existing terrain fracture and the same
material budgets as the other slides. The presets supply inputs. No
terrain is rebuilt between the two shots.

## Take the shot

In the offline player choose **Second strike → 55°**. **Full run**
shows the fall. **At aim** advances through the same simulation and
starts showing the run when the gun begins to pan.

Select **Take gun**. The simulation pauses at T707. Press **Fire ×1**
to fire at T708, then **P** to watch the result. Or just press **P**
to hold fire. The dots trace the shell every three ticks relative to
the rotating valley. Left and right pan, up and down change power.
Each tick of right pan from the left stop adds two thirds of a degree
to the initial 5°. Try 75 and 84 pan ticks at 12 m/s.

For a closer look, run the preset to the end. **Hit** shows the
approach to contact. **Dig** takes you to the last frame before the
ground opens. Step with **.** and choose **Shell** for the 24 samples
of the latest shell pulse. The white ring marks the contact, orange
shows compression and blue shows tension. **Block** and **Slope**
show the two sides of a rigid landing. Choose a landing in the menu.

## Compare two elevations

The fixed cutter fires 77 pulses. The summit comes free at T108.
The driver starts at T220 and applies throttle for 195 ticks.
By the time the shell lands there are 27 packed bank cells on the
planet. Each half-metre cell weighs 0.25 tonnes.

| Aim | Shell contact | Ground opens | Cells lifted as clods | Cells turned to dust | Cells in detached rock | Packed cells left |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 55° | T810 | T811 | 12 | 9 | 3 | 3 |
| 61° | T811 | T812 | 8 | 6 | 1 | 12 |

At 55° the shell excavates six tonnes of bank material. The blast
also ejects seven cells of the underlying rock. The soil counter
excludes that rock. The original summit remains almost stationary.
Three additional ground impacts follow the blast.

At 61° the shot lands closer to the tank. The smaller crater starts
to fill. Six clods pack at T977, one more at T1007 and another six
at T1140. By then the ground contains 25 cells of fill again.

## Shoot the deposit again

Choose **Fire again → 61° twice**. Both shots use the same power and
elevation. The second fires at T1176 and reaches the changed hillside
at T1280. Step through **Reopen**. Of the eleven cells excavated at
T1281, seven occupied positions that filled after the first shot.
Five cells become loose clods and six become 96 dust particles.

Try **58.3° next**. This changes only the second pan. It also takes
eleven cells out of the bank, this time including eight refilled sites.
**One shot** shows the same valley left alone after the first impact.

Turquoise squares are packed soil. Green squares are positions that
filled since the last excavation. Red outlines briefly show the source
cells of clods and dust. A reopened site is measured by its coordinates.
Different particles may have filled the hole.

## Watch the summit

**On edge** moves the start of the drive forward one second to T160.
The gold pointer follows the original boulder's orientation about its
centre of mass. Aim at 56.3° and compare firing with holding fire.
Both worlds are identical through T707, with the rock at −27.25°.
At T1440 the unshot rock is at −18.38° and the other at −44.97°.
The latter finishes 0.54 m farther right. Both retain their original
23.25 t.

The first small difference in the boulder's horizontal position occurs
at T713, before shell contact at T808. This comparison measures the
whole firing decision, including motion while the shell is in flight.
The crater alone cannot be credited for the turn. Neither run produces
a second downhill charge into the tank.

## Native lab and checks

From the repository root, run the desktop lab with

```sh
SPACEWARS_ORBITAL_SIEGE=second-strike cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The opening plays to the tick before the shot. Home fires. Hold Page
Down and use keypad 4 and 6 to pan, 8 and 5 for power. Release Page
Down and use keypad 4 and 6 to drive. R restarts. Use
`second-strike-early` for the precarious rock or `second-strike-repeat`
to start with the first shot already scripted. The native view marks
packed fill with cyan dots and newly filled sites with green dots.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::slide
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --second-strike
```

Keep any captured output outside the checkout. Across nine 24-second
runs the example checks total material and accounts for the original
82 clods separately in units of one sixteenth of a cell. It counts
packed fill, clods, material in moving terrain and individual fine
packets. Only a successful impact contributes to excavated mass.

The 12,960 native and WebAssembly samples agree on all recorded fields
except tank coordinates, which differ by at most 0.00000382 m per axis.
The previous 27 example traces and eight earlier slope and fracture
comparisons remain byte-identical.

On the workstation, 40 repeated native steps per event gave median
thread CPU times of 4.5 ms for firing, 23.1 ms for the 55° excavation,
21.4 ms for the 61° excavation and 25.7 ms for the repeat. The
WebAssembly simulation without drawing took 5.0 ms median and 9.2 ms
at the 95th percentile. Impact steps can exceed a 16.7 ms frame.
Device timing remains deferred.
