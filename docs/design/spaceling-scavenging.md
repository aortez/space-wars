# From loose wood to shelter

A stranded spaceling can now bring one fallen evergreen segment to a
clear patch of floor in [Clock](../clock.md#stranded-spaceling). A player
can try the same grip in [Spaceling Lab](../spaceling-lab.md). Both use
the same spaceling and hand.

This is the first step toward [#733](https://github.com/aortez/space-wars/issues/733),
part of [#728](https://github.com/aortez/space-wars/issues/728).

## What the hand can do

The [spaceling controller](../../crates/engine-rapier/src/spaceling/grip.rs)
can test a surface for reach, close on a point, sense the pull and let go.
The host supplies the eligible objects. A player and a decision routine
can both use this interface. Letting go leaves the object with its own
motion and all its existing connections.

The lab's log has the dimensions and mass of one bare, size-one evergreen
segment. The 150 kg segment weighs 2.7 kN under surface gravity. The hand
can exert 2.2 kN along each suit axis. Upright, it can raise an end and
slide the log. A bough with several connected segments and foliage may be
too much for one spaceling.

In a rotating-planet trial, the spaceling walked left for 21 ticks, waited
36, took the log, waited 40 and backed up at full input for 70 ticks. We
tried 40 start times, eight ticks apart beginning at tick 40. With the
stick in the path, the hand slipped in 18 attempts. With it moved clear,
the hand held through all 40. These were repeatable walks through one
layout. They suggest that the route matters even for a piece the
spaceling can move.

## First Clock delivery

At the end of a pause, the visitor looks for a single loose segment at
rest on the closed floor. It checks the hinges. A broken tip can still be
green, and a shed bough can still have several segments joined together.
It leaves larger pieces alone.

The visitor chooses the nearest clear landing, preferring a route toward
the middle of the room. It sets a goal four meters from the wood, lands
two meters from it and walks up to the exposed end. It grips the solid
wood, backs up and slows down before opening its hand. The original
piece must stay within 35 cm of the goal, nearly still on the floor, for
half a second after release. The visitor pauses, then flies away. In an
early trial it walked back through the delivery and pushed it toward the
tree again.

Each visitor makes at most one attempt. A lost grip, a stalled pull, a
knockdown or a new event ends the attempt. The piece stays where physics
leaves it. In a test with a deliberately broken tip, the visitor moved the
260 kg segment with its foliage still attached.

![A stranded spaceling takes the end of a loose segment, backs up and leaves it on the floor](../screenshots/clock/tanks-1024x768-stranded-wood-zoom.png)

The close-up follows one run at 1024×768 with seed 9715, steady lamps and
the reading held at 12:39:50. Preview Tanks, Evergreen, Snow, Snow and
Falling in order, waiting 20 seconds after each storm. The bars broke
branches off the trees. The visitor found its own piece and moved it
3.93 m. The client test `tanks_a_stranded_spaceling_hauls_wood_after_falling`
replays the sequence and saves the strip when `SPACEWARS_TANKS_ARTIFACTS`
names a directory.

## What to try next

Put a movable stick in the path. Can the visitor set down the wood, clear
the stick and return to the same piece? Compare that with trying the
other end, or finding a different piece. Then give the destination a
purpose by choosing a spot under a digit where the visitor shelters.

## When does a pile become shelter?

First try leaning one end on existing terrain to make a dry pocket.
Compare rain reaching the occupied space with and without the wood.
Move a support or knock the roof loose and check that exposure returns.
If a loose roof proves too unstable, the next experiment is one visible
fastening between pieces that already touch. A fastening should take
time and bear real load. It should be possible for the joint to break
and the pieces to become useful again.

A roof that intercepts rain might collect snow, float away in a flood,
or trap the builder. Judge each event by what reaches the spaceling and
whether it still has a way out. Before adding more building actions,
look for a case where shelter actually changes the outcome.

## Starting over in Spacewars

Try the same trip with a pilot stranded near a damaged outpost. The pilot
might brace a ramp with debris or haul material to a repair site. Keep the
hand and the world scale the same. The scenario decides what a repair
requires and how a delivered piece enters the base's stores. If a future
recipe consumes a piece, remove it from the world exactly once. A beam
still supporting a roof cannot also be spent on a repair.
