# Orbital Shatter

A quarter-tonne chip flies out of a crater, spins almost one and a
half turns and lands on the tank under its barrel. The tank survives.
In another run a 5.75-tonne boulder tips into the hole it just helped
dig. Both pieces started in the same 48.5-tonne overhang.

[Orbital Fault](orbital-fault.md) lets the weight of a cliff tear it
free. This Terrain Lab experiment follows the stress through the
detached rock when it lands. Ordinary matches and the original Fault
trial keep their existing rules.

## Try it

Open the offline player and run **Rockfall** with **Drive T52**.
After the impact, select **Split T263** to see the last intact frame.
Press **.** once to watch the pieces separate. Select **Block** and
drag the slider through the impact. The white ring marks the contact.
Orange shows compression. Cyan shows the energy available to open,
slide or bend a face. Red marks a break.

Select **Road** to see the other side of the collision. **Exit**
returns to the replay. Press **Shatter** to rerun the same inputs
with only the existing chip rule. Press **Chips only** to switch back.

## One tick apart

Drive right for 195 ticks, starting at tick 52 or 53. In both runs
the fixed cutter starts at tick 90, the first crack opens at 128,
the seventh frees the block at 165 and the tank crosses the green
line at 211. The blocks graze the bluff differently on the way down.

| Start | Strongest contact | Normal speed | Work on the block | Broken faces | Pieces at that contact |
| --- | ---: | ---: | ---: | ---: | --- |
| T52 | T263 | 6.89 m/s | 236.76 kJ | 20 | 39, 5.75, 1.25, 1.25, 1 and 0.25 t |
| T53 | T258 | 6.90 m/s | 132.55 kJ | 8 | 39 and 9.5 t |
| T6 | T206 | 13.88 m/s | 793.60 kJ | 1 | 48.25 and 0.25 t |

At T52 the last face breaks 11.68 ms into the pulse. Breaking the
faces costs 27.45 kJ. Relative motion between the pieces takes
93.88 kJ. The smaller pieces can keep losing material. One tonne
becomes 0.75 t of solid rock and a chip on the next tick.

At T53 the first split finishes in 8.51 ms. The 39-tonne survivor
splits again at tick 270. Both runs dislodge twelve road cells in
total. The impact display describes the strongest single contact,
so the later breakup does not change its piece count.

**Drive T6** gives the fastest hit in this set. It clips a corner.
The first break opens after 0.22 ms and takes just one cell with it.
The new chip travels 3.29 m, turns 536 degrees clockwise and ends
1.73 m from its starting point. The 5.75-tonne piece in **Drive T52**
travels 1.98 m, turns 42 degrees counterclockwise and ends 1.76 m
from its start. These are paths of the centres of mass in the rotating
planet frame, from the first separated sample through tick 480. The
turns are net changes in orientation. The road catches the heavier
rock before it can roll far.

Other controls exercise two limits.

- In **Cannon**, aim for 32 ticks. A 49.25-tonne block takes 14.23 kJ
  and stays whole. At 46 ticks a 50-tonne block takes 323.38 kJ and
  loses two quarter-tonne pieces. At 33 ticks the hill stands.
- In **Undercut**, 85 tank pulses leave one crack. The 86th releases
  50.5 tonnes. At tick 194 the block takes 528.73 kJ and loses only a
  quarter-tonne corner. Its landing still dislodges fifteen road cells.

## What happens during the hit

1. Capture the two local points, impulse and incoming motions of
   one real ground contact. For an approach above 2 m/s, estimate
   the work from normal impulse, closing speed and rebound. Cap it
   at the loss of translational and rotational energy relative to
   the moving planet. Keep the strongest qualifying contact in the
   step. The usual chipping pass skips that body for the step.
2. At the next material update, the road takes its usual half of the
   loss. The moving rock can spend the other half. Check both terrain
   revisions before using their respective contacts. The measured
   approach and effective mass limit the incoming motion of the rock.
   Only the measured point can push back. The block can lift away.
3. Use the same stiffness and fracture cost as the attached cliff.
   An intact face costs 1.5 kJ. The weaker neighbour sets the remaining
   strength. Follow axial deformation, shear and bending for 384 small
   steps over one game tick. Compression alone cannot tear a face.
   Open faces can push together again. Internal cracks persist across
   impacts and follow the cells into their new local coordinates.
4. Find groups still joined by intact faces. The largest keeps the
   original body. The other groups become independent rigid bodies
   through the existing terrain release machinery. If the partition
   is refused, the block keeps its previous shape and cracks.
5. Fit a velocity and spin to each group. Remove the common translation
   and rotation from these changes, limit their energy to the remaining
   budget, then add the motion already solved for the parent. This
   preserves the parent's linear and angular momentum at separation.

The 24 display samples show the largest signed face load seen by each
cell in that interval. Neighbours may show the same face. Adding the
colours would double-count energy. The solver uses small deflections
and a single support point per impact. A broad simultaneous landing
can be sensitive to which contact wins. The pulse ends after one tick.
An enduring vibration, a long downhill run and fracture from a stack
of resting rocks remain outside this trial.

## Reproduce the experiment

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --shatter
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --chips
cargo test --locked --profile ci -p scenario-spacewars --lib -- fault::shatter
SPACEWARS_ORBITAL_SIEGE=shatter cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Use `shatter-high` for the taller hill. The native client starts in
manual play. **T** switches the tank weapon, **Home** fires, and
**Z** runs the fixed cutter. The examples use seed 7 and nine input
sequences per rule. The example without flags runs the original Fault
comparison. Keep traces, the player and the films on the workstation.

## Checks and cost

All nine runs repeated byte for byte. The offline simulation matched
the native traces for both rules across 8,640 ticks and 71 fields.
Only tank coordinates differed, by less than four micrometres. All
material cells were accounted for, both laser budgets balanced and no
release was refused in these trials. All 27 earlier terrain example
outputs matched their saved traces.

For each timing pair, clone the state just before the hit, alternate
the order of the rules and time one complete simulation tick. Exclude
cloning and rendering. Each workstation run uses four warmups and 40
measured pairs per contact. The ranges below span two runs.

| Contact | Median with ordinary chips | Median with block fracture |
| --- | ---: | ---: |
| Drive T52, tick 263 | 10.32–11.06 ms | 12.71–14.65 ms |
| Drive T53, tick 258 | 11.51–11.78 ms | 13.27–14.12 ms |
| Cannon 32, tick 157 | 8.14–11.29 ms | 9.30–13.33 ms |
| Drive T6, tick 206 | 14.05–14.18 ms | 16.29–16.39 ms |

The fastest collision reached 17.55 ms at the 95th percentile in
the second run. Some impact ticks exceed the 16.67 ms budget for
60 Hz even before drawing. Device timing remains open.
