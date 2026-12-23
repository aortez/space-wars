# Keep the last cut

The measurements below follow the original workshop pilot.
See the [integrated Clock visits](spaceling-visits.md) for the
current mill comparison and six-storm build.

At **12:24** a spaceling has a roof in a tree and a floorboard
on the bank. The second flood takes the board. The pilot saves
the mill, pulls it away from a fallen log, cuts a new deck and
flies it 31 metres to the original roof.

The useful spare is still part of the machine. The first two
boards took 22.5 kg out of a 75 kg block. The pilot can cut
another 11.25 kg from the 52.5 kg left on the motor. It has to
keep both pieces of the mill together to do that.

These are matched visits on the original workshop branch, through
`43b65017`. The duel chooses the survivor and sets up the flood
and tree. Changes to the duel, the water or the simulation math
can change the opening even with the same seed.

## Watch the peg

Use the [running Clock visit](spaceling-loft.md#watch-a-visit)
with seed 41660 and a 4:3 room. Start at 12:24:06, wait 540
ticks after Tanks and use the same tree and Falling event.
Count from Falling at 60 ticks per second. Start light showers
at 4,877, 9,280 and 18,423.

| Tick | What to watch |
| ---: | --- |
| 4,877 | The first shower catches the pilot on its way down from the roof. |
| 9,189 | The pilot drives a peg through the bare end of the cutting block while the suit recharges. |
| 9,280 | The floor opens. The peg follows the hinged panel. The pilot leaves for a digit. |
| 13,203 | The floor closes. The peg comes out. The mill is still on the bank. The deck is gone. |
| 13,632–13,782 | The pilot grips the block and backs up. The mill moves 2.33 m, clearing the nozzle. |
| 13,896 | The top of the old block becomes the new deck. The clamp holds the motor on the 41.25 kg remainder. |
| 14,146–14,445 | The suit lifts the board, crosses the bank and opens the hand over the branch. |
| 14,547 | The deck peg holds. |
| 14,599 | The pilot stands inside, 5.29 m above the bank. |
| 15,079 | After eight seconds inside it walks out to check the mill. |
| 15,407 | A fresh peg secures the smaller block. |
| 15,739 | The pilot is back on its deck. |
| 18,423–22,345 | Both boards stay up, the mill stays on its panel and the pilot stays dry inside. |
| 22,346 | The floor closes and releases the peg again. |
| 22,688 | The pilot has gone back and replaced the peg. |

To isolate the peg, pull it at 9,376. By then the pilot has
taken off and cannot replace it. The deck goes in both visits.
Without the peg the block goes down the drain at 11,444, the
motor is gone a tick later and work stops. Both visits used
the same controls, tree, water and weather.

## The same tool in the Lab

In Spaceling Lab, use **Spliced Roof**, the sixth bank trial.
In manual control stand at the end of the block away from the
nozzle, face the wood and hold **I / Y** for a second. Release
before pressing again to pull the peg. The nozzle end is for
sawing. Give the builder control with **J / RB** while the mill
is pegged. It can pull the peg, cut three boards, make the
beam and move in.

The [tool](../../crates/engine-rapier/src/spaceling/shelter/build/fastening.rs)
checks the operator, hand and bearing throughout the press.
The [stance](../../crates/engine-rapier/src/spaceling/joinery/sled.rs)
comes from the local up direction and the motor's actual
mount. The peg holds the wood to its support. A separate clamp
holds the motor to the wood. Neither joint gives the pilot a
stronger hand. Sawing spends wood and leaves the fuel alone.

## Which job comes first?

A loose roof or a board in the hand comes first. The
[builder](../../crates/engine-rapier/src/spaceling/shelter/loft/stock.rs)
can put one board down on the lower limb to free the hand for
the other one. On the bank it can fit a peg to the panel
actually under the boots, then fly over timber on the way back.

When the roof is pegged and the deck is still loose, the
[pilot](../../scenarios/clock/src/stranded/workshop/house/loft/mill.rs)
checks the bare end of the mill on the way to the deck.
It can land there if it is within four metres of the pickup
and the block has another cut left. The suit can spend some of
its recharge time on the peg. A blocked nozzle needs at least
three metres of clear retreat before the pilot attempts a pull.
The pilot stops pulling as soon as there is 1.7 m of working
room. It releases the grip, waits for the block to settle and
hops around to the nozzle.

At **12:16:06**, start the first light shower at 5,043. With
three seconds between the drain and the next shower, the pilot
can still turn back to cover. With four seconds it is already
braking over the mill. It finishes landing and puts the peg in
during the rain. Water at the boots ends the job.

Two smaller movements matter when the next shower comes later.

- At **12:38:06**, try 5,155 and 9,738. The floor changes
  between asking for a jump and taking off. The suit uses a
  little thrust but records no jump. The pilot releases the
  button, keeps the board in hand and jumps from the new panel.
- At **12:24:06**, try 4,877 and 9,340. The pilot finishes a
  pickup while the bank is dry, carries the deck under the
  roof and takes a short step to bring the peg within reach.
  The step is only worth taking if a whole press fits into
  the remaining recharge time.

The [pickup retry](../../crates/engine-rapier/src/spaceling/shelter/loft/departure.rs)
is for a long, loaded crossing to a fixed roof. The first two
seconds of rain are the limit on the bank. Wet boots, a rising
pool at the tree or broken supports can end it sooner. On a
short lift the pilot can still turn for cover and would drop
the wood immediately after takeoff.

### Rain just after takeoff

At **12:28:06** start three light showers at 4,690, 9,153
and 15,060. The loose roof straddles two boughs. The second
shower catches the pilot carrying the deck towards the tree
with 77% charge left.

With the [earlier rule](spaceling-loft-storage.md#when-the-rain-starts-early)
the pilot drops the deck and takes shelter on a digit at 9,450.
The board disappears at 11,481. The house never opens.

With the [new rule](../../crates/engine-rapier/src/spaceling/shelter/loft/departure.rs)
the pilot budgets the rest of the swing, the loaded crossing
and a 10% landing reserve. It opens its hand at 9,389. Seven
ticks later the deck rests on the lower branch. The pilot
recharges there and reaches the same digit at 9,885. Saving
the board costs 7.25 seconds on the way to cover and one tick
of contact with falling water.

After the drain, the pilot fastens the original roof at 13,812,
fastens the deck at 14,037 and steps inside at 14,084. It
stays there for all 3,923 ticks of the third shower and drain.
A drop touches the boot for five ticks. No pooled water
reaches the pilot.

Try heavy rain at 9,153 instead. The
[Clock pilot](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
gets half a second of rain measurements before deciding.
It can still reach the digit directly, so it lets go and climbs.
When there is too little charge for the climb, it needs a dry
landing first. A loose roof alone never counts as shelter.

### A deck underfoot

Sometimes all the material is already in the tree. At
**12:02:06** try light showers at 6,974, 11,617 and 20,760.
The second shower interrupts a pull. The deck stays loose
under the pegged roof.

| Tick | What to watch |
| ---: | --- |
| 16,151–16,272 | The pilot pulls the same board. It lands on edge. |
| 16,414 | A short hop clears the boot that was propping up the board. |
| 16,444 | The pilot lands on the board. It walks across to the wider end of the branch. |
| 16,505–16,626 | A pull from the other side lays the deck under the roof. |
| 16,707–16,787 | The pilot sets the peg. |
| 16,833 | The pilot is inside. It stays there through the third storm and drain, with no drops or pooled water on the suit. |

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/approach.rs)
first lets the board rock. If the board tips towards the boot,
the pilot gives it another second to settle while lining up.
Here the wood stops the pilot 2.4 cm short. After the wait it
allows the same two centimetres of movement as on landing,
in addition to the usual centimetre for the grip. A hop
still needs contact, room over the helmet and charge to spare.

Start the second shower four seconds earlier. Now the boot
already clears the end when the pilot lands. Turning back
can trap it. The pilot steps down and drives the peg without
a second pull.

At 11,537 the pilot brushes a neighbouring bough. Only one
centimetre of the board is under the boot. The pilot keeps
moving in until the board takes its weight two ticks later.
Now it can cross to the far end and pull. At 11,681, contact
switches from board to branch and back in mid-step. The pilot
finishes crossing the plank before it turns to pull.

At **11,472** instead of 11,617 the board swings a little
too far across the branch. Both ends rest on wood, but there
is too little deck under the eave for the pilot to stand
inside. Only a pull towards the middle can help. The pilot
takes one more grip at 16,570, lets go at 16,592 and moves in
at 16,784. In six of ten starts from 11,471 to 11,480 the
pilot used to fall from the branch. It now moves in all ten
times.

A moving board can also free itself. At **12:28:06**, try
light rain at 4,690 and heavy rain at 9,813. The deck is
tipping at about two radians per second when the pilot
would hop. Wait for the spin relative to the branch to fall
to the [limit for pegging](../../crates/engine-rapier/src/spaceling/joinery.rs)
before allowing the extra reach. Here the plank falls flat
before the pilot needs to jump. Start a third shower at
14,804. In light rain the pilot spends the whole shower and
drain inside. In heavy rain it leaves after 259 ticks and
steps back onto the same deck after the drain.

## Go back for the tools

The workshop outlasts the last cut. At **12:16:06**, try
light showers at 4,801, 9,204, 18,347, 27,490, 36,633 and
45,776. The pilot cuts a replacement at 13,533. It drives
a new peg into the remaining block at 15,084. The panel
carries the mill through the third shower and releases it at
22,270. This time a 170 kg log blocks the place to stand.

The pilot comes down from the tree, grips the far end of
the log, backs away from the mill and jumps back over the
log. The peg holds at 22,804. The pilot is back inside at
23,059. In this visit it spends all 15,692 ticks of the last
four showers and drains on the deck. Neither drops nor pools
reach the suit during those ticks.

The [return trip](../../scenarios/clock/src/stranded/workshop/house/loft/visit.rs)
starts with a missing peg or with the pilot seeing an
unsecured mill in water. It needs a quiet bank, at least
eight seconds in the house and a nearly full charge. The
pilot checks the trip again at the lip. It still needs wood
underfoot, the motor clamped and a way back.

Pull the roof peg just as the pilot steps off the branch.
Losing the house ends the job. The pilot used to fall more
than five metres and hit the bank hard enough to knock it
down. If the bank below is dry and clear and there is
room to brake, the suit now finishes the descent before resting.

### Two logs

At **12:50:06**, start light rain at 5,163, 9,566 and
18,709. The pilot kept its original deck. After the second
drain it finds a 210 kg log where it would have to back up
to pull the 170 kg log.

| Tick | What to watch |
| ---: | --- |
| 13,489 | The panel closes and the peg comes out. |
| 13,544 | The pilot clears the eave. |
| 13,776–13,907 | It pulls the heavier log away from the mill. |
| 13,921–13,987 | It jumps back into the gap. |
| 13,988–14,056 | It pulls the lighter log away from the block. |
| 14,059–14,107 | It jumps back over the second log. |
| 14,182 | The peg holds. |
| 14,432 | The pilot is standing inside again. |

The [survey](../../scenarios/clock/src/stranded/workshop/house/loft/mill/clearance.rs)
allows a second pull only if moving one log would clear the
whole retreat for the other. Each has to be loose, resting
and light enough to drag by one end. The grip carries part of
the weight and the bank carries the rest. The pilot checks
again after releasing the first log. It can skip the next
pull if the stance is already open. A new obstruction can
end the trip.

With only one pull available, the pilot stays home. The
block goes down the drain at 21,111 and the motor follows
at 21,112. With both pulls the mill survives. The two pilots
spend exactly the same time inside in each shower, 3,712,
3,768 and 3,923 ticks. On the last visit there are 13 ticks
of contact with falling drops and none in pooled water.

### Rain on the way out

Move that third shower up to **13,562**, eighteen ticks
after the pilot clears the eave. In light rain it brakes,
turns back and spends 3,734 of 3,923 ticks inside. In heavy
rain it climbs to a digit. Both times it loses the mill and
returns to the same deck.

The pilot measures the incoming water over half a second.
If a full recharge at that rate would cover the bank to a
suit width in water, it prefers higher cover. It has to
afford the turn as well as the climb. In lighter rain it
can turn back to the nearer deck if it has room to brake.
The [crossing](../../crates/engine-rapier/src/spaceling/shelter/loft/crossing.rs)
checks the velocity relative to the bank, the space ahead
and the charge for the flight home. Late in the crossing
the pilot can finish braking over the dry panel instead.
Rain during a pull opens the hand.

The same decision matters when the bare end is clear. At
**12:24:06**, keep the first two showers at 4,877 and 9,280.
Start the third at **15,159**. The pilot is already flying.
It used to wait until the water covered its landing. At that
point the suit could start climbing but would run out of
charge before reaching a digit. In heavy rain the pilot now turns
for the digit while it has the charge. In light rain it turns
for the deck and spends 3,715 ticks inside. Both trips cost
the pilot the mill.

Both pilots are 3.17 m off the ground when the rain begins.
Their positions first diverge at 15,189, thirty ticks later.
One is inside by 15,367. The other reaches the digit 40.55 m
above the bank at 15,497 with 11% charge. The digit is high
enough to escape the flood, but the suit still spends 684
ticks in pooled water. After the drain the pilot recharges
on the bank and gets back inside at 19,672.

The open end gives the pilot one more option. Within a second
of horizontal flight at cruising speed, finish a dry landing
and try to drive the peg while recharging. At **12:16:06**,
try two light showers at 4,801 and 9,204 and heavy rain at
14,919. The pilot lands, replaces the peg and takes shelter
on a digit. It returns to its own deck with the mill intact.

## Count the homes and the workshops separately

Repeat the [224 rain schedules](spaceling-eaves.md#interrupt-the-other-seven-builds)
at `7af73bed` and `0f6ccbfe`. In each of seven openings,
start light rain at eight points during a dry build. Leave
eight or 25 seconds after drainage before the next light
shower. After the second drain, wait 87 seconds and try
both light and heavy rain. Watch for two minutes from the
start of that third storm.

Count a home at the end only if both pegs hold and the
pilot is inside with its boots on the deck. Check both
pieces of wood by body identity. Count a surviving mill if
the motor is still there and clamped to the cutting block.
A newly driven peg on its own proves neither result.

| Across the same 224 visits | Before | With the workshop changes |
| --- | ---: | ---: |
| Home after an eight-second gap, out of 112 | 42 | 112 |
| Home after a 25-second gap, out of 112 | 112 | 112 |
| Home on both original boards | 154 | 196 |
| Home on a new deck under the original roof | 0 | 28 |
| Ticks inside in the first shower and drain | 231,492 | 305,684 |
| Ticks inside in the second | 511,898 | 545,252 |
| Ticks inside in the third | 321,714 | 462,448 |
| Ticks in pooled water anywhere | 103,183 | 81,705 |
| Ticks touching falling drops anywhere | 1,042 | 1,155 |

All 154 previous homes survived. In 42 more visits the pilot
saved both boards. In the remaining 28 it delivered a spare.
Those 28 came from 14 different starts through the second
drain. Try the same 14 openings with a light third shower.
Take out the mill peg 96 ticks after the second shower
starts. All 14 pilots lost the mill and stopped outside.

The pilot spent at least as much time inside in every first
storm. It lost up to 161 ticks in 30 second storms and up to
56 ticks in 77 third storms. In 85 visits the suit spent
longer in pooled water. In 50 it spent less. Some escapes
from heavy rain still lead to wet digits. No pilot had to
swim, left the Clock or took a knockdown after rain began.

**The mill survived in 136 visits.** In 108 it still had
the original block after two cuts. The other 28 kept the
motor on the smaller block after spending the last cut.
A fresh peg cannot restore that cut.

| What the first shower interrupted | Home | Motor still clamped |
| --- | ---: | ---: |
| Picking up, flying or pegging the roof | 84 / 84 | 0 / 84 |
| The descent or pickup for the deck | 56 / 56 | 56 / 56 |
| Carrying the deck | 28 / 28 | 24 / 28 |
| Pegging the deck or living inside | 56 / 56 | 56 / 56 |

A loose roof still comes first. In the other four losses,
rain interrupted the deck flight at **12:02:06**. The pilot
was freeing the board in the tree while the mill went down
the drain. These are seven openings where one tree grew
suitable branches. A dry build already worked in each.
[Finding a site](spaceling-eaves.md#try-other-openings)
remains a separate problem.

### Why the roof comes first

We tried stopping for the mill on the way to store a deck
under a loose roof. Look at the 28 visits where the first
shower caught the pilot pegging the roof. Waiting 25 seconds
between floods gave it enough time to keep the house and
mill in all 14 visits. With eight seconds, it lost all 14
homes and 13 of the mills. A pilot on the way down has no
way to know how long the dry spell will last. It puts the
boards first, even when that costs it a working motor.

### A peg comes loose

Take the 56 visits where the first shower caught the pilot
descending or picking up the deck. Start with the same
weather and pull the mill peg two seconds before the third
shower. The pilot leaves home in all 56. In the 28 light
showers it drives another peg 191 to 211 ticks after the
rain starts. In the 28 heavy showers it abandons the mill.
All 56 get back inside.

### Six storms

Use the descent column at each opening. Give the pilot
eight seconds after the first drain and 87 after every
later one. Start with two light showers. For the last four
try all light, alternating from light and alternating from
heavy. All 21 pilots came home with the motor still clamped.
They spent every tick of the later light showers and drains
inside. During the heavy ones they left and came back.

## Checks

Run the physical peg, return flight, manual handoff and running
Clock tests on the corresponding workshop revision.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib peg_a_cutting_block
cargo test --locked --profile ci -p engine-rapier --lib recharge_with_the_roof
cargo test --locked --profile ci -p scenario-spaceling-lab --lib hand_a_parked_mill
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft::recovery::showers
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft::recovery::storage
```
