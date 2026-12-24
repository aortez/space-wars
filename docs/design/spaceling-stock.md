# One peg for the next trip

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

A pilot has one free hand and two boards on the bank. The roof is
wedged against a log. By the time the pilot has freed it, flown it
up the tree and come back for the deck, another flood can have
swept the deck down the drain.

The pilot can now drive a peg through the deck before leaving it
behind. On a dry return it pulls the peg, lifts the same plank and
flies home. If the roof is already on a branch, the pilot can
[store the deck above water](spaceling-loft-storage.md) instead.

These measurements stop at `938a6996`. The [next set of visits](spaceling-crossing.md)
asks what happens when the deck survives but the roof is more
than one loaded flight from the tree.

## Watch the peg

Set up the [running treehouse visit](spaceling-loft.md#watch-a-visit)
at 4:3 with seed 41660 and the clock at 12:28:06. Count from
Falling at 60 ticks per second. Replace the later previews with
light rain at 4,600, 9,620 and 15,120.

| Tick | Where to look |
| ---: | --- |
| 4,600 | Rain interrupts the roof flight. Both boards end up on the bank. |
| 8,946 | The pilot has driven the deck peg, jumps a log and pulls out the roof board by one end. |
| 9,321 | A grip on the other end lets the pilot carry the roof up to the tree. |
| 9,620 | Rain interrupts the roof press. The pilot takes cover. The joint on the bank now joins the deck to a moving drain panel. |
| 13,542 | The joint still holds. The deck has travelled about 80 cm with the panel. |
| 13,543 | The slab springs back, the peg loses its footing and the board comes to rest on the bank. |
| 14,070 | The pilot grips the original deck and brings it to the lower branch. |
| 14,779 and 15,003 | The pilot fastens the roof and the deck. |
| 15,051 | The pilot moves in. Both original boards are in use. |
| 15,120 | The third shower starts. The pilot stays on the floor through all 3,923 ticks of rain and drainage. Water skims the boots for five ticks. |

Repeat the same visit, removing just the deck joint immediately
before the second shower. Now the deck floats over the lip of the
drain. The pilot comes back to a bank with no deck and no usable
saw. It shelters on a digit during the third shower.

The [Clock tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/stock.rs)
make the same comparison during the roof fastening. They follow
the joint from the slab onto the panel and check what is still
there after the drain closes.

## How the peg works

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/stock.rs)
considers a stop by the deck before freeing a trapped roof board
or cutting a replacement. The deck has to lie flat on the bank,
at least 11 metres from its branch. Both ends need support and
the pilot needs room beside the plank. If a log lies in the way,
check the crossing and the landing on the other side.
[Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
checks the route from the digit and the condition of the tree.

The pilot must see and reach the centre of the board with an empty
hand. [The tool](../../crates/engine-rapier/src/spaceling/shelter/build/fastening.rs)
takes one uninterrupted second to drive the peg. On the bank, let
go and hold the tool again for a second to pull it out. The
[withdrawal check](../../crates/engine-rapier/src/spaceling/joinery/stack.rs)
uses the actual joint, the exposed head and the pilot's footing.
A second attachment prevents withdrawal. The [High ground trial](../spaceling-lab.md#high-ground)
in Spaceling Lab lets a player hand this job to the same builder.

The deck uses the same joint identity on the bank and in the tree.
Only a joint to the lower branch counts toward the house. The
[usual floor exchange](../../scenarios/clock/src/arena.rs) keeps
a peg only while the ground still offers a bearing face. On a dry
return the pilot waits for contact with the bank after pulling the
peg. The flight still needs a full charge.

If rain begins during pickup, the pilot can put the deck back.
An upright board can balance on its end. The pilot backs up to
tip it and opens the hand. A brief bounce can lift the boots clear
of the ground. The pilot allows up to 0.2 seconds within 3 cm of
the bank to finish tipping the board. The whole attempt, including
the press, has a two-second limit. A low charge or water at boot
height calls for immediate departure.

## Isolating the joint

In a separate placement check the pilot held its position beside
the board until rain. One control broke off each press just short
of a second. The other completed it. The pilot and board were in
the same places on the last dry tick. We tried each pair with a
light, medium and heavy second storm.

| First shower | Second storm |
| ---: | ---: |
| 4,430 | 9,450 |
| 4,600 | 9,620 |
| 4,660 | 9,592 |
| 4,690 | 9,633 |

Ninety ticks after drainage all 12 loose boards were gone. All
12 pinned boards were still on the bank, 0.80 to 1.45 m from
their earlier positions. By then the temporary pegs were gone.
This check isolates what the current does to the wood. It gives
the pilot no second job.

## What changed on the running clock

First replay the [103 earlier visits](spaceling-loft.md#when-the-next-storm-arrives-early).
Keep the seed, the wait before rain, the two rain starts and the
moving drain. Count a finish when both boards are fixed to their
branches and the pilot is inside at the end. This includes the
one pilot who finished before the second shower in the original
build. The height column records the first sample after the first
drain. High means within a metre of branch height or higher.

| Boards after first drain | Visits | Roof first | With branch storage | With the bank peg and recovery |
| --- | ---: | ---: | ---: | ---: |
| Both low | 74 | 6 | 7 | 52 |
| Roof high, deck low | 19 | 8 | 13 | 14 |
| Both high | 10 | 10 | 10 | 10 |
| All | 103 | 24 | 30 | 76 |

The [branch storage build](spaceling-loft-storage.md) at
`b5097b0b` finished 26 homes with both original boards. The
new builder finished 69 that way and seven with a replacement
cut from the remaining timber. It kept every earlier success.
The 27 misses include 13 pilots who had secured the deck before
the second shower. Saving one board still leaves the problem of
finding a usable roof or a working saw.

Then try first showers at 4,430, 4,600 and 4,660. These leave both
boards low. Start the second shower at every whole second from
6 through 42 after drainage. That gives 37 starts per opening and
111 visits. Watch through tick 21,600. The two groups share
first showers. None repeats the same pair of rain starts.

| Both showers light | Original 103 | Regularly spaced 111 |
| --- | ---: | ---: |
| Finished with branch storage | 30 | 45 |
| Finished with the new builder | 76 | 81 |
| Deck pegged to the bank just before the second shower | 58 | 61 |
| Of those, finished with the peg left in | 45 | 39 |
| Of those, finished with the peg pulled before rain | 0 | 0 |

The last two rows replay the same builders up to the last dry tick.
Remove only the joint for the control. Ninety ticks after the drain
closed, every pinned board was still present and every unpinned
control board was gone. This accounts for 45 of the 46 additional
homes in the original set and all 36 gains in the second. Three of
the 39 builders in the second set had already managed a finish by
another route. The remaining gain in the original set came from
finishing an airborne delivery with a spare at 5,270 and 9,886.

### What the extra stop costs

Time to cover starts at the second shower. Stop the clock at the
first sheltered digit or the first step inside the completed house.
A pilot already home has a wait of zero. Count contact with drops
separately from pooled water at the boots.

| Across the whole set | 103 before | 103 after | 111 before | 111 after |
| --- | ---: | ---: | ---: | ---: |
| Home before rain | 5 | 4 | 26 | 18 |
| Move in during rain and drainage | 0 | 12 | 1 | 21 |
| Mean seconds to cover | 6.46 | 5.76 | 5.53 | 4.88 |
| Longest wait in seconds | 11.53 | 10.90 | 11.93 | 10.83 |
| Ticks with wet boots | 935 | 935 | 0 | 0 |
| Ticks touched by a drop | 115 | 79 | 66 | 97 |
| Of those, ticks inside | 0 | 14 | 0 | 21 |

All 935 wet ticks came on digits. No pilot swam or suffered a new
knockdown. In the first set three earlier successes took longer to
finish, by up to 3.4 seconds. At 4,430 and 10,430 the pilot used
to move in 44 ticks before rain and now arrives 56 ticks into it.
On the deck a splash can reach the suit from the side near the
boots even while the roof sheds the rain above. Spending more
time inside did increase contact with drops in the second set.

## The last trip

Once the roof is fastened the pilot has a new destination for a
loaded flight in rain. The [shared flight controller](../../crates/engine-rapier/src/spaceling/shelter/loft/departure.rs)
estimates the remaining burn, including the initial swing of the
load, and reserves 10% charge. It can put the deck under the roof,
drive its peg while recharging and walk inside. It can also finish
a press already in progress. The tool still needs a full second.
The pilot starts no new lift in rain.

Try 4,430 and 10,093. Change only the second shower from light to
heavy. The jump command went in at 10,060. In both visits the pilot
releases the plank at 10,340 with 27% charge left. With light rain
it moves in at 10,462 and stays. With heavy rain it gets inside at
10,460, leaves at 10,525 with 99% charge and reaches a digit at
10,867 with 27% left. Both pegs hold through the flood. The pilot
leaves the digit at 14,227, stops on the bank to recharge and gets
back inside at 14,670.

Clock samples the water by the branch and along the exit. A pilot
with enough charge can leave when the flood exceeds the high water
it remembers by half a metre. A pilot that misses this warning
while recharging watches the exit directly for the rest of the
storm. The water can rise much faster than a pilot can walk out
under the low beam. When it gets within 75 cm of the branch,
the pilot leaves with the charge it has.

## A log on the deck

A surviving board can still be out of reach. Keep the first shower
at 4,430. In a dry run the pilot asks to jump with the deck at
10,060. Start heavy rain just before or just after that command.
Half a second changes which piece comes to rest within reach.

| Second shower | On the next trip |
| ---: | --- |
| 10,031 | A log lies across the deck. At 14,393 the pilot grips one end of the log. It walks forward, opens its hand at 14,458 and takes the deck at 14,494. It moves in at 14,954. |
| 10,061 | The boots still touch the bank. The pilot saves the board and leaves. On returning, its hand would pick the log from its usual stance. The pilot steps back about 15 cm, turns and takes the deck at 14,545. It moves in at 15,011. |
| 10,062 | The boots have cleared the bank. The pilot flies the deck straight to the tree, finishes the floor and leaves before the exit floods. |

The [builder](../../crates/engine-rapier/src/spaceling/shelter/loft.rs)
asks which object the ordinary grip button would catch. It tries the
step back once, provided there is room behind the pilot. When that
still leaves a log closer, the [clearance check](../../crates/engine-rapier/src/spaceling/shelter/loft/clearance.rs)
looks for a loose body bearing on the deck. It needs solid bank on
both sides, a clear path, an anchored roof and enough force to lift
one end. The 2.2 kN hand can tip the 170 kg log at this gravity.
The log stays on the bank. Only the roughly 11 kg board flies.

The pilot releases as soon as half the board shows or the hand
reaches the middle. A 1.5 second timeout bounds the push. A new
shower interrupts it, frees the hand and sends the pilot to cover.
Clock draws the arm to the live grip point, including during flight.

### One tick at a time

For each opening, move the heavy shower from 50 ticks before to
100 ticks after the dry jump command, inclusive. Keep the first
shower light. Compare the object in hand and follow both board
identities until the pilot is home after the drain.

| First shower | Dry jump | Direct pickup after drainage | Step back | Move log | Finish the flight |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4,430 | 10,060 | 0 | 5 | 47 | 99 |
| 4,600 | 10,282 | 47 | 0 | 5 | 99 |
| 4,660 | 10,427 | 45 | 3 | 4 | 99 |

The 156 interruptions through one tick after the command left
the pilot on the bank. With the bank peg alone, 92 of those pilots
could already retrieve the board. A different stance saved eight
more and moving the log saved the other 56. During those pushes,
the median horizontal displacement of the deck from gripping
the log to releasing it was 1 mm, with a maximum of 4 mm at
millimetre recording precision.

In the other 297 visits the pilot was airborne. All 297 pilots
got inside for 29 to 132 ticks, left for higher ground and came
back. In 58 visits they had to leave below 95% charge. The lowest
charge on reaching the digit was 15%. All 297 saw two ticks of
water at the boots away from the digit. All 453 visits ended
inside with both boards from the start of the second storm.
The timing boundary describes these three approaches. The pilot
uses actual support and charge to decide.

## Change the timing of the tank battle

The comparisons above use a wait of 540 ticks after Tanks. Change
the wait to each of the [36 openings that passed the motor test](spaceling-loft.md#where-the-board-lands).
Record the first jump command with the roof in a dry build.
Start a light shower 60 ticks later. Start another light shower
8, 18 or 26 seconds after the first drain and watch to tick 21,600.
Compare branch storage at `b5097b0b` with the builder at `938a6996`.

| Dry seconds | Peg in at next shower | Finished before change | Finished after change | Mean seconds to cover before / after | Ticks touched by drops before / after |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 28 | 0 | 0 | 5.48 / 5.43 | 5 / 5 |
| 18 | 34 | 0 | 32 | 5.37 / 7.73 | 12 / 38 |
| 26 | 34 | 1 | 36 | 5.48 / 7.45 | 1 / 112 |

All 68 finishes used both original boards. The pilot spent longer
getting to cover in the two longer gaps. No pooled water reached
the boots in the second shower and there were no new knockdowns.
At eight seconds the peg often worked. The pilot still needed to
bring the roof home, sometimes from more than 40 metres away.
[Recharging with the roof in hand](spaceling-crossing.md#which-homes-did-the-stop-save)
helped most at this opening.

### How often is there a workshop?

All these comparisons start with a pilot who has found a working
motor, wood, a flooded bank and two good branches. To see how
often that opportunity came up, we screened seeds in order from
40,000 for a pod and a stranded ending on either side, assuming
the winner was in view. We ran the actual duel for the first
768 matches, through seed 63,477. We gave each visit the same
540-tick wait, light shower, evergreen and fall, then watched
through tick 9,000 from Falling without any extra showers.

- At the start of Falling, 367 visits had no pilot and 310 had
  a pilot without a workshop. In 91 the pilot had a loose motor.
- Of those 91 pilots, 35 died during Falling. Another 43 never
  started a delivery and four abandoned one. Five delivered
  material without getting as far as the motor test.
- Four proved the motor. Three went on to unload freight and
  park it. Only seed 41,660 produced a treehouse.

That is a check on how far we can generalize from these visits.
The screen favours stranded pilots and the timing favours one
particular build. It cannot tell us the chance of seeing a house
on a clock left running.

## When the first shower catches the last delivery

In the run from 4,414 to 5,440, there are 108 starts from 5,313
onward where the pilot can finish the last delivery during the
first rain. It moved in 49 to 153 ticks after the shower began
and stayed dry for both light showers. Previously the pilot left
for a digit and waited until after drainage to finish.

Try the 76 [earlier interruptions](spaceling-loft.md#what-the-second-trip-buys)
with **both** storms set to medium rain, then both heavy. The
first storm used to take the deck and saw every time. At eight
of the 76 starts the pilot now gets the deck pegged, moves in,
leaves for a digit and returns to the intact house after each
storm. The other 68 still end without a house at either strength.

| Both showers, totals for the eight new finishes | Wet boot ticks before / after | Drop contact ticks before / after |
| --- | ---: | ---: |
| Medium | 12,744 / 7,083 | 80 / 25 |
| Heavy | 15,578 / 10,138 | 54 / 59 |

All the wet boots were on digits. For example, with heavy rain
at 5,340 the pilot moved in at 5,466 and started walking out at
5,593. The exit took 41 ticks. The pilot landed on a digit at
5,929 and returned home at 9,920.

## Checks against earlier visits

The following groups overlap. All comparisons here use the same
two builds as the timing check above.

- Try the second shower 6 through 36 seconds after first showers
  at 4,690, 4,709, 4,750 and 4,836 have drained. Also try all 36
  openings with a first shower 18 ticks before the usual roof
  release and a gap of 10, 18 or 22 seconds. All 232 endings
  matched. In 11 the pilot finished the last peg in the rain.
  It was inside 64 to 114 ticks into the shower, 75.8 to 77.5 seconds
  earlier, and stayed on the original boards. Drop contact in
  those 11 fell from six ticks to zero.
- All [292 light-rain visits](spaceling-loft.md#what-the-second-trip-buys)
  still finished before the next shower. The pilot kept the original
  boards in 270. Every [first start from 4,414 to 5,440](spaceling-loft.md#moving-the-first-shower-one-tick-at-a-time)
  also finished. The two sets have 76 starts in common. Across the
  292 later showers the number of visits with drop contact rose
  from 87 to 96, and the total contact time from 586 to 639 ticks.
- In the 203 visits from that sweep where the pilot used the bank
  peg, the median wait from drainage to moving in rose from 33.88 to
  35.63 seconds. All 203 kept the same materials, including seven
  spares. During the later shower the number touched by drops rose
  from 91 to 190 and the total contact time from 611 to 1,241 ticks.
  None had pooled water at the boots or a new knockdown.
- All 12 pilots who left completed homes in heavy rain returned and
  stayed on the deck for a third, light shower. At [12:58](spaceling-base.md#the-1258-visit), the
  storm records in all nine digit visits matched for six storms each.

The sweeps use local replay observations. The focused regressions
run in the regular test suites.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib stack::loft
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::loft
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft
```
