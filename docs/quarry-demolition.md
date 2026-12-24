# Demolition

One shell can bring down a six-level stack. The shot hits the foot of
a post. The first crack from bending opens six metres to the right,
over a different pier. When the cap falls, it changes the load again.
A second crack can pass through the ceiling above P2.

## Fire one shot

Choose **Wreck** after [The Fallen Bridge](quarry-fallen-bridge.md)
in the [Scorched terrain trial](scorched-terrain-trial.md). To start
there directly, run

```sh
SPACEWARS_SCORCHED_TRIAL=wreck cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Press **Tab + K** twice to go from **Tower** through **Vault** to
   **Stack**. You can also click the site name. Wait for the tanks
   to settle.
2. Leave P1 at **5°** and **20 m/s**. Tap **J** to load an ordinary
   shell. Tap **Space** once. Watch the slender post on the left,
   then the sandstone over the middle pier.
3. **T** resets the current layout. Advance two more sites to **Long
   rib** and try the same shot. **V** continues to [Moon](planetfall-duels.md).

**A / D** drive, **Left / Right** change elevation and **Up / Down**
change shell speed. Tap **Tab** to take the other tank. The laser starts
selected on both tanks. Hold **Space** for about a third of a second to
cut through one cell of sandstone. A longer burst can hit the next piece.

### Offline comparison

Open `demolition.html` from the local bundle. It starts on **Stack** in
manual play. The same **J** and **Space** shot works here. For the paired
laser tests choose a comparison, then **None**, **19** or **20** pulses.
The two sides run independently with identical inputs.

- **F** runs to the next pause. Try **Stack**, **20** and **Before cut**.
  On tick 19 the post has 5% durability left. Press **.** once to finish
  the cut. Press **F** again to inspect the first damage over the pier.
- **P** pauses or resumes. **B** switches sides and **S** restores the
  split view. **H** toggles load markers and **Z** zooms.
- **G** takes over the selected side. Driving, aiming or firing also
  takes control. **R** resets that side for manual play. The comparison
  buttons start fresh runs. A narrow screen starts with one side visible.

## Read the load

Gold arrows show weight passing between independent pieces. Cyan arrows
mark weight going into fixed terrain or into rubble resting on that terrain.
A number beside an arrow is the weight at that contact in tonnes. The
**Carried** reading is the most weight any one moving piece takes from
above. Each piece also carries its own weight. Adding every arrow would
count the same rock many times.

**Levels** counts the longest chain of balanced pieces. The bright mark
shows the section with the highest stress relative to its remaining
strength. Above **1×**, the mark turns red and damage can accumulate.
A missing reading means the model found no balanced span to measure.
**Splits** counts new fragments from sustained bending. **Chips** counts
cells released by later collisions. The initial shot is separate.

## Results at the starting sights

Both tanks settled for 90 ticks. The clock below starts with the first
input. Each comparison ran for 960 ticks at 60 Hz. All seven layouts
stood untouched, and all seven still stood after 19 pulses. Pulse 20
cut through one sandstone cell. The tanks stayed parked.

| Comparison | Result after the cut |
| --- | --- |
| Stack | The beam went from carrying 80.43 t to 92 t. Wear began on tick 28. The beam split on 141, the clay on 526. Impacts released 25 cells. P2 survived in the rubble. |
| Tower | A 34 t spire toppled across the roof. The thin clay ceiling broke on ticks 412 and 555. The vault, with wider pier tops and two rows of sandstone, held. |
| Ribs | A 4.5 m bedrock band delayed the first split until tick 239. The clay split on 511. Extending the band by 0.5 m at each end kept peak stress at 0.91×. The stacks had equal mass. |
| Crown | Three 80 t slabs rode an 80.25 t shelf down. Without props P2's frame started yielding on tick 106 and failed on 134. With two props the frame stayed intact. Both tanks retained full armor. |

The **ordinary shell** on Stack struck on tick 31 and released 16 cells.
Bending damage began on tick 37. The beam split on tick 150 and the
ceiling on tick 376. P2 survived. The laser and shell leave different
rubble around the same support.

## How it works

The quarry uses half-metre cells, a quarter tonne per cell and the shared
18 m/s² gravity. Numbered pieces start as separate terrain bodies. The
post, tower foot and shelf pin belong to the fixed rock until cut. Rapier
handles motion, impact and contact. The [tank frame](quarry-press.md)
measures compression separately.

Each tick, the slow-load calculation follows upward contacts from the
ground through resting pieces. It visits the upper pieces first, skipping
paths that would feed a load back into itself. On each body it balances
the weight and first moment of the rock, supported wheels and loads from
above. A contact can push only. The support below receives each reaction
at the same horizontal position. Only the display groups adjacent arrows.

The bridge calculation tests bending on each balanced span. The most
stressed cell can wear in five-point steps. Committed damage stays on
the body when it turns or unloads. Losing a cell can free grains and
split off real terrain. Subsequent loads use the changed shape.

This is a vertical, slow-load approximation. It needs at least two
distinct bearing positions to balance a piece. Fast impacts, single-point
balances, side friction and wedging can still affect motion without
appearing in the arrows. It does not solve horizontal arch thrust or
advance multiple cracks simultaneously. The trial changes no live match.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example demolition_trial -- --trace
cargo test --locked --profile ci -p scenario-scorched-earth --lib demolition
```

The example audits the material balance every 20 ticks. The trace adds
each wear step, final body poses and final grouped contacts. All 21
browser runs agreed with the native runs within 0.0001 in the reported
units. The cannon shot has its own regression test. Small changes to
where or when a shot hits can change the landing. Device timing remains
unmeasured.

[The high quarry](planetfall-quarry.md) takes the load calculation
onto a rotating moon. Try the same second shot one degree apart.
