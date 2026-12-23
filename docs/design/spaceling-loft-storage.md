# Keeping the next board above water

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

When a storm leaves the roof in the tree and the deck on the bank,
the pilot goes for the deck first. It carries the board to the
lower branch and leaves it loose. From there it can climb for the
roof. The trip saves a flight across the bank and gives both pieces
a chance to survive another flood.

The [treehouse](spaceling-loft.md) still needs both pegs. The pilot
drives the roof peg first so it can check the overlap before
committing the deck. A branch is the whole storage rack. There is
no new support, inventory slot or joint.

These visits compare `cde9d41b` with the branch storage in
`b5097b0b`. A later builder can [peg a board to the bank](spaceling-stock.md)
when both boards are down.

## Watch it happen

Use the [running Clock visit](spaceling-loft.md#watch-a-visit)
at 4:3, seed 41660, starting at 12:28:06. Count ticks from Falling
at 60 Hz. Replace the rain previews after Falling with three light
showers at 4,690, 9,933 and 15,060.

| Tick | What happens |
| ---: | --- |
| 4,690 | The pilot releases the roof. It straddles two branches. The deck is still at the mill. |
| 8,613 | The bank has drained. The pilot can return from the digit. |
| 9,388 | The pilot opens its hand over the lower branch. The deck comes to rest on it seven ticks later. |
| 9,933 | Rain interrupts the roof press. The pilot is on the trunk side of the loose roof. A short hop clears the board on the way out. |
| 13,856 | Both boards have made it through the second shower and drain with neither peg in place. |
| 14,596 and 14,824 | The pilot has driven the roof peg, then the deck peg. |
| 14,877 | The pilot steps aboard. Both original boards are in use. |
| 15,060 | The third shower begins. The pilot stays balanced on the deck through all 3,923 ticks of rain and drainage. No drop reaches the suit. |

In the earlier build at `cde9d41b` the pilot pegged the roof and
flew back for the deck. Rain caught it on the bank. The deck went
down the drain and the pilot could no longer finish the house.

## How the pilot decides

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft.rs)
uses the local direction of gravity, the motion of the supports and
the ordinary grip, walk, jump and fastening controls.

- [Inspect both pieces](../../crates/engine-rapier/src/spaceling/shelter/loft/recovery.rs).
  A loose roof can wait on its own branch or within reach on a
  neighbouring one. Check the deck's bearing, room to approach the
  grip and the cost of a loaded crossing. [Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
  checks the landing too. If the stock is inaccessible from above,
  try a landing beside the tree and work on the roof first.
- [Lower the deck](../../crates/engine-rapier/src/spaceling/shelter/loft/approach.rs)
  under the roof's shadow when both ends of the roof have support.
  Leave room for a boot on the lip. Check the deck's actual contacts
  before walking off to climb. In Spaceling Lab a breeze can leave
  the edge exposed. A short pull brings the roof upwind. Release
  during the first swing so the board can fall flat.
- [Break off for weather](../../crates/engine-rapier/src/spaceling/shelter/loft/departure.rs).
  On a long crossing the pilot can finish lowering the deck if it
  already needs the branch to recharge. This works with a loose or
  a pegged roof. The remaining loaded flight must leave an estimated
  10% charge in hand. Check again at each step. The pilot starts no
  new lift in rain.

### When the rain starts early

These two flights used the original branch storage rule. The
[later workshop visit](spaceling-mill.md#rain-just-after-takeoff)
repeats the early lift with a decision based on incoming rain
and the energy needed to land the board.

Try moving the second shower to 9,153 or 9,213. At 9,153 the pilot
has 77% charge. It lets go and heads straight for cover. A second
later the pilot has 67%, below the 75% threshold for diverting to
the branch. It holds on for 175 more ticks, sets the deck down,
recharges and makes it to a digit. It gets home at 14,368. Repeat
that second flight with the charge cut to 50% at the start of rain.
The pilot immediately releases the load and lands on the branch
empty-handed. It still reaches cover under its own power.

The decision can change in one tick. We tried all 61 rain starts
from 9,153 to 9,213 inclusive. The pilot decides after the physics
step. At 9,173 the suit still has 75.25% charge and the pilot drops
the board. At 9,174 it has 74.76% and the pilot keeps it. All 21
earlier starts lost the deck. In the other 40 the pilot saved it
and finished, but caught at least one drop on the way out.

## Height and distance

Did the wood survive because it was high, or because it was closer
to the tree? We isolated placement in 12 sets of three physics
checks. Start the first shower at 4,690, 4,709, 4,750 or 4,836.
Start the next one 17, 18 or 19 seconds after the drain. The pilot
has already put the deck down and walked away.

Only in these controls, eight ticks before rain, place the same
loose board flat with zero velocity in each of three locations.
The upper and lower starting positions beside the tree agree in
horizontal position to within 4 mm on the last dry tick. Measure
again 90 ticks after the second drain.

| Placement | Result in 12 trials |
| --- | --- |
| Lower branch, about 5.2 m high | All 12 still rested there. Horizontal drift relative to the branch was under 9 mm. |
| Bank directly below | All 12 survived, 14.2 to 16.2 m from the branch. |
| Bank 27.5 m toward the mill | All 12 went down the drain. |

Closeness helped the board survive. Height kept it ready to use.
In all the builder comparisons the pilot moved the wood itself.

## Two showers close together

We replayed the [103 earlier pairs](spaceling-loft.md#when-the-next-storm-arrives-early)
with the same clock, initial wait and rain starts. Of the 102 pilots
still working at the second shower in the earlier build, 23 finished.
With storage, 29 of those same 102 finished. Four were already home
by the second shower. All the earlier successes held, including the
one pilot that was already home in the earlier build.

| Positions after the first drain | Visits | Finished before this change | Finished with storage |
| --- | ---: | ---: | ---: |
| Both high | 10 | 10 | 10 |
| Roof high, deck low | 19 | 8 | 13 |
| Both low | 74 | 6 | 7 |

This table includes the pilot already home. At the first sample
after the drain, a high board was at most a metre below the
lower branch. Every low board was more than 3.7 m below it.

Only 11 pairs offered a chance to bring up the deck before fixing
the roof. Five of those builders used both original boards before
the change and ten did afterward. One more builder saved a deck
under a pegged roof. Across all 103 visits the pilots spent the
same 935 ticks with water 5 cm above the boots in the second storm.
Ticks with drops touching the suit fell from 125 to 115. No pilot
swam or took another knockdown.

To test the decision more closely, we used the four first showers
from the placement test and tried every whole second from 6 to 36
after drainage. The second start is the first start plus 3,923 ticks
plus the dry interval. Watch through tick 21,600. This gives 124
matched visits in one opening, deliberately chosen for a loose roof
aloft. These counts do not estimate how often the opportunity
arises on a running clock.

| Second shower and recovery | Roof first | Store the deck first |
| --- | ---: | ---: |
| Inside before the second shower | 34 | 45 |
| Inside by the end with both original boards | 52 | 108 |
| Visits with a drop touching the suit | 56 | 28 |
| Ticks with a drop touching the suit | 165 | 62 |
| Ticks with pooled water at the boots | 0 | 0 |
| Additional knockdowns | 1 | 0 |

All 52 earlier successes held. The 16 misses were the four starts
at 6 through 9 seconds, before the pilot could get the deck to safety.
For the 12 starts at 10 through 12 seconds the pilot kept the load
on the diversion and finished every time. The mean time to cover
in those 12 visits rose from 5.35 to 10.20 seconds. In the whole
set the longest wait for cover was 11.27 seconds with storage.
Contact with a drop means a parcel centre inside the oriented
suit capsule, counted once per tick.

How much of that delay comes from keeping the board in hand?
Repeat those 12 starts on the same route, changing only the pilot's
decision to release the grip at the start of rain. It still needs
the branch for a recharge. The empty-handed pilots reached cover
in 9.90 seconds on average. Seven finished their houses. Keeping
the load added 0.30 seconds and saved the other five builds.
Contact with drops rose from six ticks to 23 in those 12 visits.

### Varying the opening

Repeat the [36 successful motor tests](spaceling-loft.md#where-the-board-lands)
with the first shower 18 ticks before the pilot would normally
release the roof. Vary the dry interval after the drain. All 36
give the pilot a chance to bring up the deck before fixing the roof.

| Dry interval | Roof first | Store the deck first |
| --- | ---: | ---: |
| 10 seconds | 0 of 36 | 29 of 36 |
| 18 seconds | 0 of 36 | 36 of 36 |
| 22 seconds | 0 of 36 | 36 of 36 |

All 101 finished houses used the two original boards. In the seven
misses the pilot had at least 78% charge when the rain began. It
released the deck and flew directly to cover. At ten seconds the
new route cost an average of 4.18 seconds getting to cover and
increased contact with drops from seven ticks to 93. At 18 and 22
seconds the pilot reached cover sooner. No pilot swam or took
another knockdown in any of the 108 pairs.

### A roof already pegged

Try 4,430 and 10,050. The first flood sweeps both boards down the
bank. The pilot brings up the roof and fixes it. The next shower
catches the pilot carrying the deck, 21.5 m from the tree with
71% charge. This was the [one high board](spaceling-loft.md#when-the-next-storm-arrives-early)
that did not make it home in the earlier trials. The pilot now
holds on for another 191 ticks, releases the deck at 10,241 and
recharges beside it. After the flood it drives the deck peg at
14,711 and moves in at 14,759.

In six of the earlier pairs the pilot was already diverting with
a pegged roof and enough charge to finish the delivery. Keeping
the load cost 11 to 26 ticks getting to cover. The other five
builders moved in 123 to 192 ticks sooner because they could
skip another trip back to the bank.

| First shower | Second shower, one visit per start |
| ---: | --- |
| 4,430 | 10,050 and 10,205 |
| 4,600 | 10,255 and 10,348 |
| 5,270 | 10,042 and 10,142 |

At 5,270 and 10,042 the deck is the last spare cut from the mill.
The pilot has 52% charge and about ten metres to go. It sets the
spare down at 10,157 and moves in at 14,749. With only 35% charge
at the same spot in a test, the pilot releases the spare immediately,
then retrieves it from the bank after the flood. Both pilots ride out
another shower indoors. With the ordinary charge but a heavy second
storm, the spare reaches the branch and washes off again. Watch the
pilot pick it up at 14,492 and move in at 14,891.

For a separate check we interrupted three long flights at nine
points each. Start the first storm at 4,430, 4,600 or 5,270.
On the return trip the pack first fires with the deck at 9,969,
10,081 or 9,878 respectively. Start light rain 55, 67, 70, 76,
93, 124, 160, 206 or 232 ticks later. The pilot with the new
rule finished 24 of 27 builds. Opening the hand on every
diversion gave nine. All nine still finished with the new rule.
Mean time to cover rose by 0.34 seconds.

We also repeated the six earlier diversions with medium and heavy
rain. Both approaches lost every deck in medium rain. In heavy
rain, finishing the crossing with the load saved four more houses
and kept the two earlier successes. All 39 pilots got to cover
without a swim or a knockdown. Across the 39 comparisons, the
number of finished houses rose from 11 to 30. Reaching cover
took 0.35 seconds longer on average. Ticks with water at boot
height fell from 7,432 to 7,352 and ticks with drops touching
the suit fell from 85 to 76.

## When the water reaches the tree

Try the same 4,690 and 9,213 starts with a heavy second storm.
The water passes the high mark of the first storm while the pilot
is still recharging. Taking that warning as an order to leave
exhausted the pack in midair and called the rescue beam.

[Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
normally calls for an exit when the water rises half a metre above
the previous high mark. A pilot that diverted to recharge and
found footing at branch height can now finish charging while the
exit stays dry. At 75 cm below the centre of the lower branch the
water calls for immediate departure, even during recharge. Check
both the branch and a point 1.5 m out along the escape route.
A severed branch still calls for immediate escape.

The pilot reaches a digit in both visits. Heavy rain lifts the
floorboard off the lower branch, takes the roof down the drain
and strands the deck about 22 m from the tree. Neither board had
a peg. The pilot cannot finish the house.

For the same first shower, try starting a medium or heavy storm at
9,153, 9,173, 9,174, 9,175, 9,213, 9,273, 9,333, 9,393, 9,513,
9,633, 9,813, 9,933, 9,993, 10,113, 10,233, 10,293 or 10,533.
All 34 pilots reached a digit without swimming, a knockdown or a
beam. Three finished in the medium group and five in the heavy
group, up from one and two at `cde9d41b`. Runoff still reached
the boots at the digits. Ticks in standing water fell from 8,791
to 8,073 in medium rain and rose from 12,682 to 12,776 in heavy
rain. Ticks with drops touching the suit rose from 104 to 123
across both groups. The early warning alone had cut short three
recharge stops in the heavy group.

A stronger storm can leave a builder with more to work with.
At 9,993 the pilot has had a roof peg for six ticks. The peg
holds in both storms. In medium rain the loose deck clears the
tree and goes down the drain. In heavy rain it spends several
seconds underneath the upper branch. When the water drains the
deck is just 18.1 m from its bearing. The pilot takes hold of the
original board at 14,443, lands it at 14,701, drives its peg at
14,794 and moves in at 14,847. At 9,933 the same heavy storm
leaves the deck about as close, but takes the unpinned roof away.

## When there is plenty of time

We also held the next light shower at tick 15,000. The 195
opportunities came from 149 consecutive first interruptions at
the nine-second opening and 46 with different waits after Tanks.
Both builders finished every visit. The pilot crossed the bank
once with the deck and made a short climb for the roof, saving
travel even when the flood was too late to threaten the stock.

| Median from the first drain to moving in | Roof first | Store the deck first |
| --- | ---: | ---: |
| Time | 26.85 s | 24.08 s |
| Distance travelled by the boots | 119.49 m | 89.26 m |
| Jet burn at full thrust | 6.22 s | 4.97 s |
| Charge spent, in full reserves | 2.19 | 1.70 |
| Lowest charge | 26.7% | 26.7% |

Charge spent adds each decrease in suit energy, so recharging on
a branch can bring the total above a single reserve. A shorter
route saved charge in every pair. In the later shower, contact
with drops fell from 503 ticks across 76 visits to 35 ticks across
five. A loose deck can still shift. The pilot checks the fit again
before driving the peg.

## When both boards are down

The following checks led to the [temporary peg](spaceling-stock.md).
Here the deck is still loose.

After the first drain in 67 of the 73 unfinished visits, both
boards were more than 3.7 m below the lower branch. Taking one
aloft leaves the other exposed. A second flood can take the mill
as well.

Would it help to fetch the other board first? We replayed all
74 pairs with both pieces down after first showers at 4,430,
4,600 and 4,660. Only in this comparison, exchange the jobs of
the two identical loose boards on the first tick after the drain.
Each board keeps its own position, motion and peg. Two of the
seven successful builders still finished. All 67 misses remained
misses.

### How far would the pilot have to carry a board?

Try rain at 4,430 and 9,450, at 4,600 and 9,620, or at 4,660 and
9,592. Each leaves a flat, loose deck on the bank, about 27.5 m
from the lower branch. In a placement test, move just that board
eight ticks before the second shower. Set it flat at rest as in
the [height comparison](#height-and-distance). Measure from the
branch toward the mill. Try 3 m, then 6 to 12 m in half-metre
steps, then 15, 18, 19.5, 22.5, 25 and 27.5 m. Skip any spot
that overlaps another body or comes within a metre of the pilot.

| Starting distance | Clear placements | Distance 90 ticks after the drain | Finished by tick 21,600 |
| --- | ---: | --- | ---: |
| 3 to 8.5 m | 20 | 17.9 to 32.6 m | 20 |
| 10 to 22.5 m | 24 | 36.1 to 54.8 m | 0 |
| 25 or 27.5 m | 6 | Board gone | 0 |

Ten placements were blocked, including every spot at 9 and 9.5 m.
There is no precise cutoff here. Getting into the successful range
would take a carry of about 19 m or more **before** the next shower.
The pilot can only carry one piece at a time.

## Checks

We also replayed the earlier visits that gave the pilot time to
work. These groups overlap. In particular, 76 of the 292 pairs
are also in the run of consecutive ticks.

- In the [292 light-rain visits](spaceling-loft.md#what-the-second-trip-buys)
  all pilots finished before the next shower. They kept both
  original boards in 270 visits, including two swaps, and used
  one spare in the other 22. They stayed on deck for all 1,145,516
  ticks of the second shower and drain. No pooled water reached
  their boots. Contact with drops fell from 624 ticks in 93 visits
  to 586 ticks in 87.
- For [every start from 4,414 to 5,440](spaceling-loft.md#moving-the-first-shower-one-tick-at-a-time)
  all 1,027 pilots finished. They used the original pair of boards
  in 992 visits.
- In 36 uninterrupted openings at each of three rain strengths,
  the recorded steps and storm totals matched. A first storm of
  medium or heavy rain during a delivery remains a problem.
  At the 76 earlier timings for each strength, neither builder
  finished a house.
- All 12 pilots who left a completed house in heavy rain came
  back and stayed on the deck throughout a third, light shower.
  At [12:58](spaceling-base.md#the-1258-visit) the six storms in
  each of nine digit visits gave the same 54 records as before.

The [engine tests](../../crates/engine-rapier/src/spaceling/tests/stack/loft.rs)
move and tilt the bank and reverse the approach. The [Lab tests](../../scenarios/spaceling-lab/src/shelter/tests/loft.rs)
hand control back during the grip and during recharge. The
[Clock tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/storage.rs)
follow the original board identities through the second storm,
the two real pegs and a third shower.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib stack::loft
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::loft
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft
```
