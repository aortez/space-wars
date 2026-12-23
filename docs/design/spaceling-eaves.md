# Aim a little downhill

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

Rain can miss the roof and still reach the pilot. It lands on
the [high end of the deck](spaceling-bank.md#how-rain-reached-the-boots)
and runs down to the boots. Both boards are half a metre long.
Sliding the deck downhill lets the roof cover more of that high end.

The pilot can change where it aims on the last delivery. In
**71 matched visits**, that cut the number of pilots touched by
drops in the next light shower from **34 to 9**. All 71 stayed
on the deck through the shower and drain in both runs.

## Watch the hand

Use the [running Clock opening](spaceling-loft.md#watch-a-visit)
at 12:28:06 with a 4:3 room and seed 41660. Wait 465 ticks
after Tanks. Count at 60 ticks per second from Falling. Start
light rain at 4,594, 8,997 and 15,920. Compare the
[previous landing](spaceling-bank.md#one-more-pull) at
`c693e8d5` with the downhill aim at `869d5366`.

| What to watch | Previous | Downhill |
| --- | ---: | ---: |
| The hand opens | 15,388 | 15,387 |
| The deck peg holds | 15,487 | 15,486 |
| The pilot steps inside | 15,534 | 15,537 |
| Centre of deck relative to roof on entry | 69 mm left | 20 mm right |
| First drop at the deck, tick 16,880 | 8.8 mm in | 80.9 mm clear |
| Second drop at the deck, tick 17,013 | 42.4 mm in | 47.5 mm clear |

Watch the first drop from 16,878. It passes the roof in both
visits. On the first landing it hits the deck two ticks later
and touches the boots from 16,891 through 16,897. With the new
aim it falls past the deck.

## Where to let go

On a long flight carrying the deck to a pegged roof in still
air, the [builder](../../crates/engine-rapier/src/spaceling/shelter/loft/approach.rs)
measures the lower branch as it comes within two horizontal
metres. It probes the surface from 5 cm above the two ends of
a centred board. It keeps the centre if either probe misses a
bearing or the ends differ in height by less than 1 mm.

The pilot aims to put the deck centre 2 cm downhill of the
roof centre, allowing for movement of the tree. Only shift
downhill from the middle of the branch, by at most 6 cm to
leave room to land. Keep that offset in the moving frame of
the branch until release, even if rain interrupts. Short lifts
and approaches in wind keep their previous targets.

The change goes through the shared movement controls. The hand
still lets go of a swinging board. The joints, water and tree
still move as before. In the visit above, shifting the aim
6 cm moved the deck 8.9 cm relative to the roof at entry.

## Follow the water

Repeat the [third light shower](spaceling-bank.md#a-third-light-shower)
50 seconds after the second drain for the 71 houses the pilot
gained on the [trip to the bank](spaceling-bank.md#what-the-peg-buys).
These are selected visits on one tree. Both pilots used the same
boards and stayed above pooled water for all 3,923 ticks each.

| Third shower and drain | Previous | Downhill |
| --- | ---: | ---: |
| Visits with a splash | 34 | 9 |
| Drops that reached the suit | 42 | 9 |
| Ticks with one or more drops touching the suit | 252 | 50 |

Match each drop by volume and duration. Check its position and
velocity in both runs for the four ticks before it reaches the
deck. Use the board faces that the water solver saw on that
tick. Of the 42 drops that used to reach the pilot, 35 now
missed the deck by 2.3 to 104.6 mm. Seven still reached it.

The pilot shifted its target in 65 visits. At entry the deck
was farther downhill relative to the roof in 56 of those and
farther uphill in nine. The latter include both new splashes.
Each lasted six ticks.

| Wait after Tanks | Light showers | Drop at deck | Previous | Downhill |
| ---: | --- | ---: | ---: | ---: |
| 645 ticks | 4,729, 9,132, 16,055 | 17,146 | 26.4 mm clear | 1.5 mm in |
| 855 ticks | 4,691, 9,094, 16,017 | 17,108 | 7.5 mm clear | 2.7 mm in |

The hand opened one or two ticks sooner in 61 visits and at
the same tick in ten. Moving in took longer in 58 visits, by
at most 18 ticks or 0.30 seconds. Four pilots got in sooner.

## When rain catches the flight

With the nine-second wait after Tanks, start light showers at
4,660 and 9,243. Start the third one at each tick from 15,422
through 15,485. These 64 starts cover the last approach, release
and first moments on the branch.

A trial that kept adjusting the target during the long crossing
cost five pilots the entire third shower at home. Try 15,442 or
15,448 through 15,451. Waiting for the last two metres and
holding the offset through an interruption kept all 64 pilots
inside for part of the shower. All finished at home.

| Across these 64 starts | Previous | Downhill |
| --- | ---: | ---: |
| Ticks inside on the deck | 242,964 | 242,717 |
| Ticks touching drops | 426 | 0 |
| Ticks in pooled water | 0 | 0 |
| Ticks balanced on the deck and clear of both | 242,538 | 242,717 |

Entry came two to nine ticks later. At 15,455, the pilot is
carrying the deck less than a metre from the roof when rain
begins. It gets inside at 15,583 instead of 15,579. Those four
ticks buy a dry visit. The previous pilot took seven ticks of
splash contact.

## Give the tree longer to move

Keep the first two showers and change the dry interval after
the second drain from 50 to **87 seconds**. Play the third
shower once at each strength. Run each visit for two minutes
from the start of that shower. Compare `c693e8d5` with
`869d5366` before changing the way home.

| Across 71 visits at each strength | Previous | Downhill |
| --- | ---: | ---: |
| Light rain, pilots touched by drops | 38 | 5 |
| Light rain, ticks of drop contact | 326 | 27 |
| Medium rain, ticks of drop contact | 2 | 2 |
| Medium rain, ticks in pooled water | 29,212 | 29,465 |
| Heavy rain, ticks of drop contact | 126 | 205 |
| Heavy rain, ticks in pooled water | 47,548 | 47,414 |

In light rain both pilots stayed on the deck and clear of
pooled water throughout. No visit got wetter. In stronger rain
the pilots left the tree at the same tick in each pair. All
drop contact was outside the house and all pooled water at
boot height was by a digit. In heavy rain the suit took more
splashes on the way out or at the refuge. In medium rain one
pilot spent an extra 90 ticks in pooled water.

Both pilots came back to all 71 houses after medium rain.
After heavy rain the numbers were 67 and 68. In the visit
[above](#watch-the-hand), move the third shower to 18,140
and make it heavy. The earlier pilot hit a log on the way
back up at 22,616. With the new landing it came home at
22,670. This depends on where the flood leaves the debris.

## When the old landing disappears

In the other three visits both pegs held, but the pilot
couldn't get back to the tree. Even 200 seconds after the
third shower began at `869d5366`, it was still away.

Use the nine-second wait after Tanks. Start light rain at
5,270 and 9,585, then heavy rain at 18,728. A loose 170 kg
log drifts out from under the tree. It comes to rest across
the place where the pilot took off with the deck. The log
spans −48.83 to −47.83 m. The old landing is at −48.76 m.

At `252a68e9` the [return trip](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
starts by checking the old spot if it's within 12 m of
the branch. If that fails, the pilot tries the six places
it already knows how to check beside the tree. Each needs
[real floor, room to stand and a clear flight](../../scenarios/clock/src/stranded/workshop/house.rs).
This applies to a finished house with both pegs intact.
The pilot still looks for the next board when work is unfinished.

| Tick | What happens |
| ---: | --- |
| 18,972 | The pilot walks off the deck and heads for a digit. |
| 22,503 | The floating log reaches the old spot. |
| 22,651 | The drain closes. |
| 22,796 | The pilot sets off for a landing 4.5 m out from the branch. |
| 22,991 | The boots touch the bank 5.3 m left of the old spot, with 49% charge. |
| 23,111 | After two seconds on the bank, the suit has 99% charge. |
| 23,112 | The pilot jumps. |
| 23,232 | The original deck takes the pilot's weight. |
| 23,239 | The pilot steps inside, 9.8 seconds after the drain closed. |

Move the second shower to 9,651 or 9,790 and the third
to 18,794 or 18,933 respectively. Both pilots also came
home in 588 ticks. Across the 71 visits at each strength,
all the pilots returned to their own decks in 564 to 690
ticks after the medium flood and 563 to 692 after the heavy
one. The three new returns came after drainage, so they
didn't change the water exposure in that storm.

### A fourth storm

Does getting back into the tree help? Give just those three
visits another 30 seconds after the third drain, then try
each strength of rain. The fourth starts at 24,451, 24,517
or 24,656. Keep the downhill aim in both runs. Change only
whether the pilot tries another landing when the old one
is blocked.

| Fourth shower and drain, totals for three visits | Old spot only | Another landing |
| --- | ---: | ---: |
| Light, ticks dry on the deck | 0 | 11,769 |
| Light, ticks in pooled water | 1,929 | 0 |
| Medium, ticks dry on the deck | 0 | 1,242 |
| Medium, ticks in pooled water | 1,875 | 1,012 |
| Heavy, ticks dry on the deck | 0 | 801 |
| Heavy, ticks in pooled water | 1,443 | 2,141 |

In light rain the pilot stayed dry for all 3,923 ticks
in each house. In medium and heavy rain it evacuated again.
In heavy rain it spent 232 or 233 more ticks in pooled water
by the digit, about four seconds per visit. Drops touched
it for three ticks instead of one. There were no swims or
new knockdowns.

The pilots sheltered on different digits. Start the heavy
shower at 24,451. The pilot that left the house flew to the
left side of the clock at −38.1 m. Its counterpart had gone
on to plant a flag after the last flood. It sheltered on
the right, first at 29.9 m and then at 57.9 m.

After each of the six medium and heavy floods, the old spot
was clear again. The returning pilot touched down there at
−48.76 m, then took off for the deck. The alternative had
kept the way home open without replacing the old choice.

Two minutes after the fourth shower began, all nine pilots
that had found another landing were inside on the original
deck. The nine without that option were still away. Both
boards and pegs survived every run. After the third flood
the three resting positions of the log differed by less than
1.5 cm. These visits tell us what a way back is worth in this
particular flood.

## What changed across the other storms

Repeat the [wider check](spaceling-bank.md#the-wider-check).
Use the same 2,929 distinct schedules. Compare the previous
landing at `c693e8d5` with the downhill aim at `869d5366`.

| Across all schedules | Previous | Downhill |
| --- | ---: | ---: |
| Home at the end | 2,625 | 2,625 |
| Home with both original boards | 2,359 | 2,359 |
| Visits with water at boot height | 865 | 865 |
| Ticks in pooled water | 749,155 | 749,237 |
| Ticks touching drops | 12,123 | 8,180 |
| Ticks dry and balanced inside on the deck | 7,654,446 | 7,657,885 |

Every previous home survived. Time inside during the first
storm was unchanged. In 117 second storms the pilot spent
one to twelve fewer ticks inside. In pooled water, 46 visits
got longer by up to four ticks and two got shorter by up to
three. All that difference came at the digit.

The largest gain came in the 2,063 schedules with two light
showers. Contact with drops fell from 7,825 ticks to 3,834.
One visit got wetter and 591 got drier by that measure.
Across the 628 visits with light rain followed by medium
or heavy rain, drop contact rose by 48 ticks in total.

Among the [322 construction visits](spaceling-bank.md#what-the-peg-buys),
the pilot still ended at home in 296, including 265 with
both original boards. Eight second showers cost two to four
ticks inside each. Against the earlier builder at `938a6996`
all 225 existing homes survived, 71 pilots gained a home and
none spent less time inside in either shower.

## Try other openings

Changing the time on the clock gave the pilot seven more
chances to build. We also looked for another tree where it
could do the same job.

Continue the [screen for stranded pilots](spaceling-stock.md#how-often-is-there-a-workshop)
for another 768 seeds, from 63,484 through 85,897. Keep
12:28:06, the nine-second wait after Tanks and the 150
seconds after Falling with no further showers.

- At Falling, 384 visits had no pilot and 305 had a pilot
  without a workshop. That left 79 with a loose motor.
- Seventeen died during Falling, 55 never started a wood
  delivery and two abandoned one. Three delivered material
  without pinning a stand. At 68,482 the pilot pinned the
  stand but stopped while fetching the motor.
- At 73,549 the motor passed its test. The pilot used the
  timber for a digit delivery and parked the motor. None
  of the 768 built a treehouse.

Take all five seeds where the pilot proved the motor across
the two screens. Use 41660, 48409, 56506, 62580 and 73549.
Start at every minute of the noon hour, six seconds in.
Across 300 visits there were 17 working motors. Nine pilots
used one without building a treehouse. The eight that moved
in all used seed 41660. At 12:16 and 12:21 the deck was
3.39 m above the bank. At 12:02, 12:24, 12:28, 12:38, 12:42
and 12:50 it was 5.28 to 5.29 m up.

### Interrupt the other seven builds

Leave the familiar 12:28 opening out. In each other visit,
use the dry build to choose eight moments for a light shower.
Count from Falling. For a flight use the midpoint, rounded
down, between the first carry tick and the first settling
tick. The last column waits ten seconds after entry.

| Start | Grip roof | Fly roof | Peg roof | Descend | Lift deck | Fly deck | Peg deck | Inside |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 12:02:06 | 6,215 | 6,359 | 6,488 | 6,650 | 6,880 | 6,974 | 7,088 | 7,816 |
| 12:16:06 | 4,352 | 4,501 | 4,636 | 4,801 | 5,043 | 5,142 | 5,262 | 5,991 |
| 12:21:06 | 4,308 | 4,450 | 4,578 | 4,734 | 4,964 | 5,057 | 5,170 | 5,897 |
| 12:24:06 | 4,442 | 4,586 | 4,715 | 4,877 | 5,095 | 5,189 | 5,305 | 6,038 |
| 12:38:06 | 4,720 | 4,864 | 4,993 | 5,155 | 5,384 | 5,478 | 5,593 | 6,323 |
| 12:42:06 | 4,433 | 4,576 | 4,733 | 4,868 | 5,086 | 5,180 | 5,294 | 6,028 |
| 12:50:06 | 4,405 | 4,549 | 4,678 | 4,840 | 5,069 | 5,163 | 5,277 | 6,005 |

Start a second light shower eight or 25 seconds after the
first drain. Wait 87 seconds after the second drain, then
try both light and heavy rain. Watch for two minutes from
the third shower. This gives 224 schedules.

Compare the earlier pilot at `938a6996` with the one at
`252a68e9`. Count a pilot as home if it finishes inside on
the deck with both pegs holding. The count rose from 139 to
154. Every pilot that finished at home used both original
boards. No pilot lost a home or spent less time inside
during any of the three storms.

| Across 224 schedules | Earlier | Later |
| --- | ---: | ---: |
| Home after the eight-second gap, out of 112 | 27 | 42 |
| Home after the 25-second gap, out of 112 | 112 | 112 |
| Ticks inside in the first shower | 216,628 | 231,492 |
| Ticks inside in the second shower | 489,802 | 511,898 |
| Ticks inside in the third shower | 292,469 | 321,714 |
| Ticks in pooled water | 110,281 | 103,183 |
| Ticks touching drops | 988 | 1,042 |

All the pooled water came at the digits in the third storm.
Twenty visits got wetter by that measure and 26 got drier.
No pilot swam, beamed away or took another knockdown after
the first shower started. From the first drain onward no
suit ran out of charge.

### Why another 15 pilots came home

Fourteen gains came when rain caught the deck in flight.
This worked at both branch heights, at all seven times and
at either strength of the third storm.

Try **12:16:06** with light showers at 5,142 and 9,545 and
heavy rain at 18,688. The earlier pilot dropped the deck
under the branch. At 13,679 the second flood had carried it
54.7 m from its destination. The pilot stopped building.

The new pilot finished landing the loose board before leaving.
The board stayed on the branch below the pegged roof
through both floods.
The pilot drove the peg at 14,210 and stepped inside at
14,254. It left at 18,932 and came home again at 23,235.
In that last storm the pilot spent 729 ticks in pooled water
instead of 1,226.

The last gain came at **12:50:06** with light showers at
6,005 and 10,408 and heavy rain at 19,551. Both pilots had
already moved in before the first storm. At 23,688 there
was still floor at the old landing. A 170 kg log came within
26.7 cm of its centre. The pilot needs 27 cm on either side
for the suit and its clearance. It landed at −53.98 m at
23,883, jumped at 24,004 and stepped inside at 24,130,
10.9 seconds after drainage.

Separate the two changes by replaying all 224 schedules at
the two intermediate revisions. At `c693e8d5` the pilot
already had 153 homes. The downhill aim at `869d5366` kept
all 153. It cut contact with drops in the last shower by 46
ticks in total and added 170 ticks in pooled water by digits.
Trying a second landing at `252a68e9` changed just the heavy
12:50 return.

### What was left of the workshop

All 70 misses began with rain in one of the first five
stages in the table, from gripping the roof to lifting the
deck. The second shower came eight seconds after the first
drain. Work stopped 123 to 230 ticks after the second drain.
The pilot had lost the roof in 14 visits and the deck in 56.
In 28 of the latter the roof was still pegged in the tree.

Check the motor, its block and both boards 90 ticks after
the second drain. Those 70 visits have just 35 different
openings up to that point. For each, try the same first
shower with 25 seconds to work instead of eight.

| Still in the world | Eight seconds | 25 seconds |
| --- | ---: | ---: |
| Motor and block | 0 | 0 |
| One board | 35 | 0 |
| Both boards | 0 | 35 |

The motor and its block survived the first drain in all 70
openings. Both were gone after the second drain. When the
pilot needed a replacement, it had lost the
[equipment to cut one](../../scenarios/clock/src/stranded/workshop/house/loft.rs).
In [the next visits](spaceling-mill.md) the pilot secured the
mill, freed the nozzle after the flood and delivered a new
deck to the tree in all 28 cases with a pegged roof.

## Checks

At 12:28, repeat the [749 interruptions on the bank](spaceling-bank.md#unstack-the-boards)
and the [952 starts on the last trip](spaceling-bank.md#move-the-shower-along-the-last-trip)
with the downhill aim. Every pilot finished inside with its
two original boards. Across the 952, 608 pilots spent time
inside in the third shower, as at `76c1e1c5`. Two fewer
stayed inside for the entire storm, 182 instead of 184.
Ticks with drops touching the pilot fell from 4,057 to 1,810.

To check the return route, look for visits where the pilot
left with both pegs holding. Across 4,960 recordings at 12:28
this gave 779 visits, or 769 distinct schedules. Replay those
779 with the alternative landing. Only the
[three returns after heavy rain](#when-the-old-landing-disappears)
changed. The [12:58 digit shelters](spaceling-base.md#matched-visits)
still matched all 54 storm records.

The [shared test](../../crates/engine-rapier/src/spaceling/tests/stack/loft.rs)
puts the pilot on both sides of a moving bank in tilted
gravity. The [Clock tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/arrival.rs)
follow the rain over the deck and two successive evacuations.
They check the actual footing on the bank and on the deck
when the log blocks the old spot and when it clears.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib aim_downhill
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft::recovery::arrival
```
