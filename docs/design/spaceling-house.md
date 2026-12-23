# A home on the Clock

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

A stranded spaceling can build a house from the wood it finds in a
running visit. Look to the left of the wall. A loose branch in the
pile behind the house can bring down the roof two showers later.
The pilot can pull it free and drive a peg through it before putting
up the wall.

The bank still floods. The pilot walks out, flies to a digit, waits
for the water to drain and comes back to see what needs fixing. In
the visit below it repairs the same house twice.

This is the bank plan. With a flood reading and a suitable tree,
the pilot now prefers [two trips to higher ground](spaceling-loft.md).
That changes the outcome of this same visit.

## Watch the pilot build

For the original bank visit at commit `0c1a32ca`, use 4:3,
seed 41660, 24-hour time starting at 12:28:06. Disable
automatic events. Advance the reading once every 60 physics ticks.

1. Preview Tanks and let it finish. Wait 540 ticks (9 seconds).
2. Preview light rain. After the drain, preview Evergreen. Let the
   tree grow for 600 ticks and preview Falling.
3. Count ticks from the start of Falling. Preview light rain at 8,400
   and again at 15,000. Watch through tick 19,600.

The [bank tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/house.rs)
now start with a loose motor on the west bank. They clear the flood
reading and arrange fallen timber before the survey. The pilot
chooses the work and operates the hand, boots and jetpack.
These times describe the original visit.

| Tick | What to watch |
| ---: | --- |
| 3,433 | The salvaged motor passes its firing test. |
| 3,973 | The pilot starts milling the block that held the motor. |
| 4,571 | Three boards are clear of the mill. The pilot goes to set the post and cut a block from another log. |
| 5,343 | After hauling the block the pilot goes back for the protruding branch. |
| 5,548 | The branch is pegged down. The pilot can lift the block onto the post. |
| 7,296 | The boards are joined and fastened to the wall. The pilot has walked out and back in. |
| 8,528 | The floor starts to sink. The pilot walks clear before taking off at 8,573. |
| 12,468 | The pilot leaves the digit for the spot where it took off. |
| 12,903 | The wall has a new ground peg and the pilot is inside again. |
| 15,128 | The pilot leaves a second time. Watch the floating timber hit the back of the roof. |
| 19,576 | After the second drain the pilot has replaced the ground peg again and moved back in. |

## Choosing a job

The [workshop](spaceling-workshop.md) gives a useful
[digit delivery](spaceling-freight.md) first claim on the wood.
If neither a delivery nor an elevated home is feasible, the pilot
checks the other half of the log it brought here. That half must be too
heavy to fly, loose, resting on the ground and 3.5 to 5.5 metres
from the stand. It will carry the wall.

The [bank survey](../../scenarios/clock/src/stranded/workshop/house/bank.rs)
looks for another log lying 3.5 to 7 metres beyond the post, bare
end toward it. The proposed cut has to yield a block the pilot can
actually lift. The pilot checks the work area and needs 3.2 metres
of clear height for the crossings and the swinging roof. It checks
again before pulling the stand's peg. Without a job the tested
stand stays put.

The survey uses the grove's inventory and the physics world to
find candidates. It considers one layout beside a known workshop.
It cannot scout arbitrary terrain or estimate a future flood line.

## Where the timber goes

| Source in this visit | Job |
| --- | --- |
| 75 kg test block | Three 50 cm boards of 11.25 kg each, with 41.25 kg still clamped to the motor |
| 245 kg leafy tip of the same log | Foot of the wall, pushed into place with the boots |
| Bare half of a second log | 75 kg upper block, dragged clear and then lifted by jetpack |
| Loose 170 kg branch in the pile | Optional stop for sliding timber behind the wall |

The [sawyer](../../crates/engine-rapier/src/spaceling/shelter/mill.rs)
and [builder](../../crates/engine-rapier/src/spaceling/shelter/build.rs)
also work in [Spaceling Lab](spaceling-canopy.md#a-roof-from-three-cuts).
Clock owns the trees, the motor and the orders. The shared
[gatherer](../../crates/engine-rapier/src/spaceling/shelter/build/stock.rs)
uses the local direction of gravity to cross the stock, stand within
reach for a cut and haul the upper block back. The builder changes
sides for the lifting grip. It joins the boards end to end, flies
the beam by one end and lowers it onto the wall.

There are five structural joints. One peg holds the post to the
ground, one joins the wall blocks, two join the boards and one
holds the middle board to the upper block. The pilot checks the
doorway in both directions. The bank is the floor. The Lab's
[raised floor](spaceling-canopy.md#raised-floor) and inside brace
would need more material and room here.

## Leaving and coming back

When rain interrupts a lift the pilot opens its hand and stops
building. As soon as the pilot sets the beam on the wall it must
walk out before lighting the pack, even if the roof peg is still
going in. A sinking panel or water a centimetre above the feet warns
the pilot to leave. The ordinary search for a sheltered digit takes
over beyond the reach of a falling roof.

The [arena](../../scenarios/clock/src/arena.rs) exchanges the closed
bank for two moving panels. A house peg can follow its bearing face
if the new surface is within a centimetre and the angles agree to
0.01 radians. The joint keeps its load and damage. The test stand's
temporary fastening still goes away with the slab.

Here the returning slab rises more than seven centimetres above the
spent panels. The ground pegs come out. The pilot returns to the
remembered exit and [checks the wall](../../crates/engine-rapier/src/spaceling/shelter/build/refuge.rs).
It can replace a missing ground peg if the post has settled on the
new support and the upper joints are still sound. It has to walk
within reach and hold the fastening for a second. A broken roof
joint ends the attempt.

### Rain during a repair

Move the second shower up to tick 12,860. The pilot is halfway
through replacing the ground peg. There is no anchor to follow
when the slab changes into two panels. The left panel can even
have the slab's old identity, with a different centre.

In an earlier version the pilot lost the exit, lit the pack and
broke the roof joint two ticks later. It now measures the way out
on the panel under its boots. It leaves the peg unfinished and
takes off 44 ticks after the rain begins, having walked 2.15 metres.
The roof stays attached with interruptions at ticks 12,831,
12,860, 12,890 and 12,891. Starting rain one tick later,
at 12,892, catches an already fastened post.

Rain gives the pilot a reason to come back after the drain.
If a wall forces the pilot to retreat while the ground is dry,
the pilot gives up on that repair. With medium showers and first
delays of 420, 525 and 900 ticks, remembering every unfinished
repair led to nine or ten visits to the same unsafe wall. Each
pilot now checks the damage once and walks away.

## What one peg changed

A snapped branch can still overlap the cut log. The tree keeps
the two in one collision group until they separate. The pilot
can [pull a visible end clear](../../crates/engine-rapier/src/spaceling/shelter/build/stock/chock.rs)
and peg it down. It leaves room beside the upper block for the lift.
If the end stays tangled or the grip fails, the pilot can still try
to finish the house.

At a first-shower delay of 615 ticks the pilot sees the branch
during the haul. After crossing the block the visible surface is
2.004 metres from the eye, just outside the two-metre scan. The
pilot remembers the earlier sighting. It walks toward that spot and
sees the branch again two ticks later. It must see it to take hold.

For the 540-tick visit repeat the same pull and the same second
of work, withholding just the peg on the loose branch. Both houses
survive the first flood. After it drains, the centre of the unpinned
branch is 0.78 metres from the post. The branch that had been held
down is still 3.72 metres away, even though its peg has come out.

At tick 16,048 in the second storm the unpinned branch overloads
the roof joint. The three boards stay together and come off the wall.
In the other visit a smaller piece hits the roof and the joint holds.
The pilots both stay dry. The difference is whether there is still
a house to come home to.

## Matched visits

Keep the same opening and vary the delay before the first shower
from 0 through 1,080 ticks in steps of 15. Of 73 starts, 36 reached
a successful motor test and 29 built and occupied a house. The
coarser half-second sweep gave 15 builds. The extra quarter-second
starts exposed the missed branch at 615 ticks. After the pilot
remembered the earlier sighting, all 14 extra builders also pegged
the loose branch.

Repeat each of the 36 motor tests with two light, two medium or
two heavy showers at ticks 8,400 and 15,000. Compare with the
Clock code at `fc53a201` using the same physics and controls. The
pilot has no house order there. For all 21 pairs in which the new
pilot also declined to build, the rain measures and final pilot
and workshop states matched.

The table covers the 29 builders at each intensity. Each visit
includes both showers and drains, 7,846 ticks in all. Times are
means per visit. Sample water five centimetres up the suit, using
the digit runoff and the bank pools. Count dry footing when the
pilot is grounded, balanced and dry with a covered digit selected
or standing inside the house. This includes the time away on the
digit. A return means the pilot got back inside after the drain.

| Rain | Wet boots before → now | Dry footing before → now | Less wet / more wet | Back after first | Back after both |
| --- | ---: | ---: | ---: | ---: | ---: |
| Light | 7.08 → 0.00 s | 113.99 → 118.55 s | 23 / 0 | 29 | 29 |
| Medium | 22.85 → 15.46 s | 97.85 → 103.73 s | 26 / 3 | 8 | 7 |
| Heavy | 29.39 → 27.59 s | 90.87 → 93.56 s | 16 / 13 | 0 | 0 |

- In light rain all 29 pilots stayed dry through both showers, up
  from six. Seven lost some time on dry footing as their route
  changed. Withholding only the branch peg also kept all 29 dry,
  but left **zero** back inside after both showers.
- In medium rain the same control put nine pilots back inside
  after the first flood and five after both. The peg can hurt as
  well as help. With heavy rain neither version got anyone back
  inside. At a delay of 1,020 ticks, building cost an extra 196
  ticks of wet boots compared with the earlier Clock.
- No builder was knocked down after the firing test. None swam
  or used breath in these showers. Most exposure was on the digits.
  In heavy rain 17 pilots took one tick of water at boot height
  away from a digit. The new roof bought only about two seconds
  indoors at the start of a shower before the pilot had to leave.

These are selected timings from one seed. At seeds 3268, 41647,
52115, 52441, 83359 and 102911 with delays every 60 ticks over
the same range, 114 starts gave 12 proofs and no house orders.
A useful freight job takes priority. The pilot also needs a heavy
tip, another log pointing the right way and enough clear bank.

### How long does the house last?

Add a third light shower at tick 21,600. All 29 builders stayed dry
through all three showers and moved back into the house a third time.

For the 540-tick opening alone, continue with light rain every 6,600
ticks through tick 61,200. The pilot first moved in at 12:32:13,
finished its ninth repair at 12:48:27 and left on the usual pickup
at 12:49:00. The five pieces were still together. The moving panel
carried the post left each time. Its centre went from −50.23 to
−57.45 metres. The pilot landed at the previous exit, walked to the
post at its new position and drove the next peg there.

Across the nine showers the pilot spent 1,158 ticks inside before
evacuating and had dry boots throughout. With the house order
disabled it spent 2,870 ticks (47.83 seconds) with wet boots and
left at the same time. This visit demonstrates repeated repair.
Staying inside for a whole storm still needs higher ground.

### Did the earlier step change?

The earlier [12:58 step visits](spaceling-base.md#matched-visits)
still matched across 54 showers. Hold 12:58:50, wait 81 seconds
after the first delivery, then leave 45, 56 or 81 seconds after
each drain. Use HHHLLL, HHLLLL and LLHHHL, with H for heavy and
L for light. Wet boots, dry footing, time on the original wood,
swimming, position totals, knockdowns and final perch matched.
All 30 light showers kept the boots dry.

## Run the checks

```sh
cargo test --locked --profile ci -p scenario-clock --lib workshop::house::
cargo test --locked --profile ci -p scenario-clock --lib pins_follow_both_halves
cargo test --locked --profile ci -p scenario-spaceling-lab --lib
```

The tests keep representative visits and the floor exchange.
The timing sweeps and the replay with one peg withheld used local
observers. The game has no switches for these comparisons.
