# World scale

Every scenario is a facet of Spacewars, so everything physical in the game is
made at Spacewars' scale. A tank, a spaceling, a tree or a duck is made once,
at this scale, and any scenario can take it in as it is, with no conversion.

A scenario chooses its camera: how much of the world it shows, and where. It
doesn't choose its own units or gravity. Another scale is a deliberate
exception, named below with its reason, never a default.
[#894](https://github.com/aortez/space-wars/issues/894) tracks the scenarios
still moving to the scale.

## The scale

| Quantity | Unit | For example |
| --- | --- | --- |
| Length | meter | Spacewars' spaceling stands 0.9 m tall, Scorched Earth's tank is 3.7 m long over its wheels, and a Garden Lab cell is a meter. |
| Mass | tonne | The material library's densities are near the real materials' in tonnes per cubic meter: armor 8.0, a hull 2.7, rock 2.5, soft tissue 1.0 and wood 0.6. |
| Time | second | |
| Gravity | 18 m/s² at the ground | `engine_rapier::SURFACE_GRAVITY`. A tank's cannon is tuned to it. |

Each thing has one size. Spacewars' pilot is the spaceling, and a scenario
doesn't shrink or grow it, or anything else, to suit its camera.
Scorched Earth and the duel Clock hosts take their sprung chassis from
`engine_rapier::tank`. It measures 3.7 m over the wheels and weighs about
34.64 t at world scale. Spacewars still fields its 4.4 m tank.
[#766](https://github.com/aortez/space-wars/issues/766) tracks the move to
the smaller tank, including shared armor and artwork.

Clock's creatures, the spider and the duck among them, are magic beings.
They grow giant in the clock, where they draw their power from, and outside
it they might be small. Their size in the clock is that giant form, in
meters at the world's scale like everything else there. A scenario that
brings one in sizes it for its own story rather than converting a scale.

In space, a planet pulls by Newton's law, with Spacewars' own constant,
`engine_core::constants::GRAVITY`. A planet's weight for gravity isn't its
material's mass: Spacewars' surface games weight each planet so that its
surface pulls 18 m/s².

## Named exceptions

- **Spacewars' arcade game.** Its units are the world's, but its planets pull
  about 39 times as hard at their surfaces, and its flight is tuned to that.

- **Clock's chess board and its cast.** The birds set out a board that fits
  between the floor and the digits. A board that fits in widescreen would be
  too small to read in portrait. Its pieces and the duck that walks on it
  follow the board's size. They share the room's gravity.

## Where each scenario stands

| Scenario | Today | Status |
| --- | --- | --- |
| Spacewars' surface games and the tanks' proving ground | Meters, 18 | At the scale. |
| Spacewars' arcade game | Meters, with planets about 39 times as heavy | Named exception. |
| Scorched Earth | Meters, 18 | At the scale. |
| Rover Lab | Meters, 18 | At the scale. |
| Garden Lab | Meters, 18 | At the scale. |
| Terrain Lab and Spaceling Lab | Meters, 18, with Spacewars' spaceling | At the scale. |
| Clock | Its room's units on the camera's ruler: a meter is a quarter of the face's pitch, 4.69 units on the cabinet, and the room pulls 18 m/s². Everything in it falls at that pull, the Tanks it hosts among them, and what it made for another keeps its shape there, slowed as a fall is on each display: by 2.17 on the cabinet, 1.95 on the HyperPixel and 3.24 in portrait. Its coordinates and some of its sizes are still in room units, so a few things differ by display, the Digit Slide's weights among them. Its spaceling is Spacewars' pilot, 0.9 m tall. | Moving: its sizes and coordinates next. |
| Material Lab | Its branch cases are in meters and tonnes, at 18. Its platen presses with a gravity of its own, 50 to 400 m/s² along its axis, and its free pairs' masses are chosen for each collision rather than taken from density and volume. engine-rapier's material compression takes bodies of 5 to 80 t only: pressing at 18 would take a platen of 103 to 822 t, and an armor block of the pairs' volume weighs 160 t. | The branch cases are at the scale. The platen and the free pairs are still moving. |
| The material library's fixtures | 18 | At the scale. |
| Pizza | Meters, 18. Its balls are discs of wood 3.54 m deep, a depth at which Spacewars' constant pulls them as Pizza's own did. | At the scale. |
| Chess, Line Mover, the NES games and Null | No physics | |
