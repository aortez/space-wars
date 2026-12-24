# Scorched terrain trial

Can a hit on one face of a hill lift dirt on the other side? Can that dirt
become ground again? This opt-in trial puts two manual tanks in the
Scorched physics world. It uses the shared tank chassis, suspension,
armor and physical cannon rounds. An ordinary launch still starts a normal duel.
Clock and Spacewars do not use this trial.

```sh
SPACEWARS_SCORCHED_TRIAL=bank cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

Choose a tab or press **V** for the next section. **T** resets the current
section. The launcher also accepts `ridge`, `overhang`, `split`, `valley`,
`dam`, `quarry`, `cascade`, `flooded`, `seam`, `press`, `fracture`, `faults`, `bridge`, `wreck` and `moon`.
In [Valley](terrain-building-rounds.md) you can build cover
with soil fired from the cannon. In [Dam](spillway.md) you can pour
water into a reservoir and breach the bank with a shell. Enable
[erosion](washout.md) to let the water keep digging after impact.
The [Mud Run](mud-run.md) switches add wheel drag in wet sediment and
displacement from falling debris. In [Ruts and slides](ruts.md), the
wheels can dig into wet ground and a soaked face can fall without a shot.
In [Quarry](quarry.md) you can cut through the support holding up a ledge.
[Breaking Point](quarry-stress.md) lets the rock fail under its own weight
or the weight of a tank. In [The Cascade](quarry-cascade.md) the
falling slab can break a lower shelf on impact or overload its support.
In [Flooded Quarry](flooded-quarry.md) it plunges into water. The surge
can erode a ridge, fill a second pit and loosen a wall behind P2.
In [The Seam](quarry-seam.md), water gets under a loaded shelf through
a shell hole. What happens next depends on the material under the ledge.
In [Under Pressure](quarry-press.md) you can drop a block on P2,
then try saving the tank by giving the rock another place to rest.
In [Fracture](quarry-fracture.md) the falling rock itself can bend,
crack and split into pieces that land on P2.
In [Fault Lines](quarry-fault-lines.md) a shell opens a crack in a
sandstone ledge. Follow it through buried clay or try to reopen a scar
in harder rock. Drop the slab on a spur to split it again.
In [The Fallen Bridge](quarry-fallen-bridge.md) you can cut down a stone
spire and use it to cross a ravine. Try stopping on the thin section.
In [Demolition](quarry-demolition.md), select **Wreck** and try
bringing down six levels of masonry with a single shot.
In [Planetfall Duels](planetfall-duels.md), choose **Moon** to drive
over a fallen tower on a rotating planet.

| Control | Effect in the native trial |
| --- | --- |
| **Space** | Tap once for a comparable hit. Hold to repeat. |
| **A / D** | Drive. Release before changing tanks. |
| **Left / Right** and **Up / Down** | Change elevation and power respectively. On Moon, Left and Right pan across the local sky. |
| Tap **Tab** | Take the other seat. The survivor stays playable after a collapse. |
| **J** | Switch the selected tank between shells and soil in Valley, water in Dam or a laser in Quarry, Cascade, Flooded, Seam, Press, Fracture, Faults, Bridge, Wreck and Moon. Elsewhere, restart with whole clods or with fine dirt. |
| **Tab + K** | On Bank or Split, switch the crest layer on or off. Adding it enables fine dirt. On Dam, switch erosion on or off. On Quarry, cycle through stress off, P2 below and P2 on top. On Cascade, cycle through both effects, hit only, load only and neither. On Flooded, cycle through Full, One way, No surge and No scour. On Seam, cycle through Wet clay, Dry clay, Sandstone and Bedrock. On Press, change the block, supports, tank position or wheel contact test. On Fracture, change the stone and support layout. On Faults, cycle through seven ledges and landing sites. On Bridge, change the notch height or the material at the notch. On Wreck, cycle through seven structures. On Moon, cycle through five sites. Each change restarts the section. |

## Things to try

1. **Compare the two banks.** On Bank, press **Tab + K** and wait until
   all 16 mint grains are at rest. Tap **Space**. Watch the magnified strip
   just above the hill. Its line marks the original crest. Select Split
   directly to keep the same layer and repeat. The metre of air in Split
   interrupts the path through the rock. Flying debris can still cross
   the gap later.
2. **Dig up a deposit.** Reset Bank without the crest layer. Fire once and
   watch the bright grains fall among the larger clods. Two mint lines
   mark a new solid cell. Lower the barrel to 5° and reduce power to
   about 13 m/s to hit the pile again. Change to coarse
   with **J** and compare the first impact.
3. **Cross the ridge.** Try driving right over the intact lip. Reset, fire
   once, wait about four seconds, then hold **D**. The broken crest can
   leave a ramp. Watch the wheels lift dirt that had come to rest.
4. **Get out from under the overhang.** Fire once and leave the second tank
   parked. Reset, fire again, tap **Tab** immediately and drive right for
   three seconds. Watch the lower corner of the falling slab hit the floor.
   A hard landing can chip the slab itself.
5. **Make the last cut.** On Quarry, leave the barrel at 14° and hold
   **Space** until the charge runs out. Watch which edge hits the stump.
   Reset and try 11°. A heavier slab can miss the same tank.
6. **Break a second shelf.** In Cascade, fire at 14° for half a second.
   Compare the immediate break with the delayed collapse in Load only.
   In Neither, the falling slab can still chip on the shelf.
7. **Flood the other pit.** In Flooded, cut at 14° for just under half
   a second. Watch the rock turn in the reservoir. Follow the water
   over the ridge and look for a slip behind P2. Repeat with No scour
   to see how much water the intact ridge holds back.
8. **Buy time on a damaged shelf.** In Seam, fire one shell at 6° and
   22 m/s. Watch water reach the red clay, then watch P2 fall. Reset and
   repeat the shot. Switch to P2 just after impact and drive left for
   about 2½ seconds. Keep watching the clay after the wheels stop.
9. **Crush a tank with intact armor.** In Press, hold the laser at 5°
   for a third of a second. Watch the frame buckle under Heavy.
   Try Light, then repeat with one post and two posts.

**Cracked**, **released** and **detached** describe the last direct hit.
**Loose** counts the material still moving or resting outside the terrain,
in whole-cell equivalents. **Settled** counts all deposits since reset.
**Fine** and **at rest** count individual packets still in the world.
**Packed** counts deposits made from fine dirt. **Lifted** counts times
settled packets moved upward again, including wheel contact. **Shaken**
counts only the marked packets lifted by the last pulse. **On landing**
counts cells released on landing. **Kept coarse** replaces that reading
if the fine pool fills.

## Where the motion comes from

A round is a quarter-tonne ball with a 25 cm radius. The streak behind
it shows three ticks of travel at its current speed. The physics solver
exchanges momentum between the ball and loose grains. A cloud can slow
or deflect a round. Its individual grains cannot block the barrel or
trigger the fuse.

The first solid stop supplies the contact point and surface normal.
If the round hits terrain or a clod, a half-metre patch tangent to the
face competes with nearby tanks for a share of that burst. The trial
adds the work of the direct stop once, then spends this combined budget
locally. Two rounds that collide in midair can burst over the bank
without excavating it. A free clod can recoil. A jammed clod can
pass some of the work along its best aligned chain of touching clods,
with losses at each contact and a limit of four contacts.

A transient lattice covers at most 37 by 37 half-metre cells on the
struck body. The contact cell and its face neighbours share the initial
expansion. Axial springs connect neighbouring cells. Diagonals brace
complete squares of material. The solver uses the shared rock constants
with a slice depth that preserves the quarter-tonne mass of a cell.
It advances 56 short steps, enough for a longitudinal disturbance to
travel about seven metres.

Each resting packet in contact with the field samples its actual support.
An outward-moving surface can push the packet off the crest, with an
equal reaction on the supporting cell. The solver deducts that energy
before spending work on fracture and ejection. A cell can lift dust and
remain intact.

Strain above the elastic limit leaves persistent damage. A failed cell
becomes a clod. A high enough local peak can pay for six additional
fracture planes and split it into 16 physical packets. Each is 12.5 cm
across and carries one sixteenth of the mass. The packets inherit the
translation and spin of the parent. Paired impulses spread them using
part of the available launch energy. The cap on launch energy applies
in the parent's frame. Gravity can accelerate falling pieces afterward.

The trial checks room and body IDs before publishing a cut. Detached
regions become rigid bodies. Normal contacts determine who gets crushed.
Only the strongest fresh qualifying landing in a tick can chip a falling
piece, using that piece's share of the work consumed in the contact.

After 18 quiet, supported ticks a packet counts as resting. Every sixth
tick the trial checks up to three sites for 16 nearby resting packets
with matching material and durability, supported by the fixed bank or a
pile standing on it. The proposed surface must be clear of tanks and
everything else outside those 16 packets. At most one site becomes a
solid cell per pass. Its collision surface is rebuilt and it can break
again. Other packets remain in play.

## Reproducing the comparison

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::
```

At seed 7 after 90 quiet ticks, a shot at 24° and 20 m/s released 25 cells
from the uncoated Bank.
In the fine model 15 stayed whole and ten split into 160 packets. One
group of 16 packed back into the bank. The two-shot test in
[`response/tests/fines.rs`](../scenarios/scorched-earth/src/response/tests/fines.rs)
uses ordinary control inputs to dig that cell back out. Counting from
the first tap, the round hit on tick 38, a cell packed on tick 241 and
the next round dug it back out on tick 343.

Adding the starting layer adds one cell to the initial material balance
and raises the starting elevation to 30° on both banks. Eight of its 16 grains
lifted on Bank, peaking about 8 cm above rest. None lifted across the
gap. The underlying cells stayed intact. The overhang lost 65.75 tonnes
in three detached pieces. The largest weighed over 60 tonnes.

In the workstation WebAssembly build, 12 different delays before the
first input gave the same eight versus zero result. With a four-second
wait before driving, the tank crossed the broken ridge in 11 of 12 runs.
All 12 parked tanks under the slab were crushed. All 12 driven clear
survived with full health, and all 12 landings produced fine dirt in
those runs. The exact pile depends on timing. Eleven Bank runs produced
a deposit and six dug one back out with the same second input.

Across four sections and 32 warm runs each, median time for the first
impact tick ranged from 1.25 to 1.74 ms with coarse dirt and 1.35 to
1.88 ms with fine dirt. Over the next 120 ticks the medians ranged from
0.14 to 0.16 ms and 0.72 to 0.84 ms respectively. These are single-world
simulation timings on the workstation. They exclude rendering. Pi timing
is still open.

## Limits

The simulation allows 384 fine packets alongside 384 ordinary clods.
If the fine pool fills, extra cells stay whole. If a cut cannot fit,
the original ground stays in place. Ten of 15 one-minute stress runs
filled the fine pool. The material audit balanced throughout.

A separate test fired repeatedly with varying aim for one minute per
section followed by ten quiet seconds. With the fine pool full during
firing, the 95th percentile ranged from 6.36 to 9.90 ms per simulation
tick. Across all 16,800 ticks, 99 took longer than the 16.67 ms available
at 60 Hz. Other jobs shared the workstation during this test.

The packets stand for batches of dirt in two dimensions. The lattice
lasts for a single impact. There is no long-term sag, atmospheric
transport or liquid flow. The separate [planetary trial](planetary-terrain-trial.md)
tests deposition on rotating ground. [The high quarry](planetfall-quarry.md)
takes the stacked decks and falling rock onto that turning moon.
The banks end 48.25 m from the centre. A grain that flies past an edge
keeps falling outside the map and still occupies a slot.
