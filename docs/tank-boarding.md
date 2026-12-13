# Boarding a pilot's own tank

A pilot on foot can board a finished tank of its own side and get out of it again
([#250](https://github.com/aortez/space-wars/issues/250)). In the
`spacewars-tank-control` lab, each pilot starts aboard a ship a short
walk from a friendly tank. Land, get out, walk to its hatch and board.
The lab always enables loose dirt with the selected grain shape. A hit
on the ground throws material up from the crater.

The lab, Scorched Earth and Clock use the same 3.7 m chassis,
[armor](design/material-sources.md#scorched-tanks) and
[drawing](scorched-earth.md#sprung-wheel-comparison). The spokes show how
fast the wheels turn, even when the tank slips on loose dirt.

In an ordinary match, [your outpost builds a tank](spacewars-match.md#let-your-base-build-a-tank)
from local stores. Wait until assembly finishes before boarding.
The government's garrison tank fights for no player, so no pilot can board it.

## What a pilot occupies

A pilot is always one spaceling with one identity. It occupies exactly one of
these:

- its ship, or the escape pod that ship became;
- one tank of its side;
- the ground, on foot, as the only body it has.

A tank records who controls it as a lease: its own control, a pilot's request
to board, or the pilot aboard. A tank has one lease at a time, and a pilot holds
at most one tank. While a pilot holds a tank, the tank takes no other command,
its guard plans nothing for it, and it can't be taken out of the world.

## Player rule

**Which press boards what.** B or X on foot boards the nearest of the pilot's
ship entrances and its own tanks' hatches that the pilot stands within reach
of. A hatch reaches 2 units from the floor beside it, and a ship's entrance 3.
A hatch with no floor beside it can't be boarded at. A tank resting on its end
on level ground has floor at neither hatch, so a pilot can get out of it but
not board it. If the pilot stands within reach of none, the press goes to the
one it is nearest to reaching. Of two as near, the ship comes first, then the
tank with the lower id.

The HUD shows "At your tank's hatch" where the press would board a tank or ask
it to wait. Where the press goes to the ship instead, the HUD shows "At your
hatch" within reach of the hatch the pilot gets out at, if the ship is landed.
A planet's claim or an outpost's capture shows ahead of either.

**Which tanks.** A pilot may board a tank that is live, fights for its side,
and that no other pilot holds. Holding a planet doesn't make another side's
tanks there the pilot's.

**Waiting for the tank.** A pilot boards a tank only while the tank rests
still, on its wheels or not. If only the tank's motion or the pilot's footing
is in the way, the press asks the tank to brake and waits up to 2 seconds, 120
steps, for both to settle. The pilot then boards. The HUD shows "Tank braking"
meanwhile. The request ends without boarding when:

- the pilot presses again;
- the tank is destroyed ("Tank lost");
- the pilot is no longer within reach of a hatch with floor, having walked off
  or had the ground at its hatch dug away ("Too far to board");
- the 2 seconds run out ("Boarding timed out").

Each ending but the pilot's own press shows the prompt quoted beside it, except
that a pilot that has walked to another entrance or hatch it can board at sees
that one's prompt. A step in which the ground changed doesn't end the request,
though no floor can be found in it. Each ending returns the tank, if it is
left, to its own control.

**Riding.** Boarding applies the brake and preserves cannon settings. Release
held controls before driving. Right powers the wheels forward and left
powers them in reverse. Release the throttle to coast, or brake to stop.
Applying reverse while rolling forward slows the tank before it backs up.
The turret holds its aim throughout.

Pan left or right to sweep the turret over the top of the tank. Each end
of the arc stops 5° above the local horizon. The right stick and P1's
arrow keys let you pan and change power while driving. Alternatively, hold
the ship's wing button to use the drive controls for panning, thrust to
increase power and brake to decrease it. Both ship fire buttons fire the
same round with the tank's ordinary power limits and reload time.

| Action | Assigned gamepad | P1 keyboard | P2 keyboard |
| --- | --- | --- | --- |
| Reverse / forward | Left stick or D-pad left/right | A / D | Numpad 4 / 6 |
| Brake | D-pad down | S | Numpad 5 |
| Hold to aim | RB | J | PageDown |
| Pan left / right while aiming | Left stick or D-pad left/right | A / D | Numpad 4 / 6 |
| Increase / decrease power while aiming | A / D-pad down | Space / S | Numpad 8 / 5 |
| Fire | RT, LB or X | E or K | End or Home |
| Exit or board | B | X | Numpad 2 |

With RB held, up and down on the left stick or D-pad also adjust power.
Disconnecting the pad brakes the tank. Release controls on reconnect.
After the pilot gets out, the guard defends the place the pilot left it.

The camera and HUD follow the tank. The HUD shows the tank's identity, tank
and pilot health, turret side and elevation, power, and whether the pilot
can exit. Speed in m/s is relative to the rotating ground. Positive means
forward and negative means reverse, whichever way the turret points.
The ship stays where the pilot left it with its wings open.

**Getting out.** From a tank resting still, however it lies, a pilot gets out on
the floor at the first of its two hatches with floor and room for it. If neither
has both, it gets out on top, over the hull's middle, clear of the hull and its
wheels. It can't get out of a tank that moves or hangs in the air ("Tank
moving"). It can't get out in a step in which the ground changed, nor when every
way out is blocked ("Exit blocked"). A way out is blocked by anything in the
space a pilot's body needs there, and by another pilot on foot standing within
about a pilot's height of it. The pilot gets out moving as the ground there
does, with the health and jetpack charge it had.

**Losing the tank.** A living pilot leaves the destroyed tank on foot with
the same health and jetpack charge. The pilot takes the hull's spin and the
velocity at the point of release. The hit that broke the tank finishes before
the pilot appears. In a match, the survivor gets the same 180 ticks of
protection as a pilot ejected from a ship. The pilot can still face a hard
landing when that runs out.

Release uses the first clear hatch with a floor. If neither works, the pilot
can emerge above the hull even in flight. The game checks the pilot's capsule
against the world and the six pieces of the wreck. In a tunnel with no room
outside, the hull breaks at its ends to leave the crew compartment clear.
[Surface presence](surface-expedition.md) passes to the living pilot with the
same limits on time and distance since the last ground contact.

**Losing the ship.** A parked ship destroyed while its pilot rides a tank is
lost as it would be with the pilot on foot. It leaves no pod. The driver keeps
control of the tank. A free rebuild still requires the pilot to get out and
stand on owned ground. If the ship survives, the pilot can board it as usual.

After every transfer, and after losing a tank, the controls must return to
neutral before the new context takes them, as for the ship.

## Two pilots

Each step answers the seats' presses in seat order, before the shared physics
step. A pilot getting out keeps clear of another pilot put out earlier in the
same step, though the physics hasn't placed that pilot's body yet. So a second
pilot getting out onto a spot just taken gets out at its tank's other hatch or
over the hull, or, getting out of its ship, finds its exit blocked. Two pilots
pressing in one step each board their own tank, each waiting for its own tank to
brake.

## Pause, restart and clones

A paused step changes nothing, though a pilot presses. A request's 2 seconds
count steps, so they don't run while the match is paused. A restart builds a new
round, so no request or rider carries into it. A clone of a round carries its
requests and riders and goes on as the round does.

The work is bounded. A press, a waiting request's step, and a pilot's
observation each look at no more than the world's 16 tanks and their two hatches
each: three short rays at each hatch, and a clearance test for each floor they
find. A forced release can also test up to ten places over the hull and nine
within the crew compartment.

## During construction

A [tank under construction](spacewars-terrain.md#physical-tank-assembly-247)
has no usable hatch. It stays out of the pilot’s transfer choices and the
bots’ boarding observations, even when it is stationary and belongs to that
pilot. The ordinary boarding rule starts when the tank is finished. A
destroyed tank leaves only debris.

## Player bots

The two-seat `spacewars-tank-control` lab uses the player controllers in
Spacewars settings. Choose **Human** for either seat you want to drive.
Choose **Legacy bot** for one seat and **Learned flight bot v1** for the other
to watch them make the same trip. Both seats default to Human.

Each bot waits for its ship to land, gets out and walks to a clear hatch on
its own tank. It lets a pending boarding request finish. Once aboard, it drives
away from the ship for one second, pans toward 60° on the right and adjusts
power to 34. It brakes, waits for the exit to clear and gets out. If the tank
stands between the pilot and the ship, the pilot jumps over it. The guard
takes over on exit. The pilot walks back to the ship, boards it and resumes
its regular mission.

Both bots use the same scripted ground decisions. The learned flight stack
flies transfer and climb legs only. This short trip exercises the handoff
without a flight leg. Choosing targets, firing from the tank and training a
tank policy are future work. In ordinary matches the bots still plan their
usual missions and leave their outpost tanks on guard.

`MissionObservationV1.tanks` records who holds each seat. A braking request
leaves the pilot on foot. Once the pilot boards, the opponent and combat
target refer to the same tank by ID and share its motion and armor. The
parked ship keeps its own position and entrances. A pilot can see the two
clear hatch floors, signed speed, turret orientation and power of a friendly
tank. The transfer reading identifies the selected tank, so ship recovery
can keep walking when the nearest usable hatch belongs to a tank.

To replay both seats on round and angular ground for seeds 42 and 43, run
`cargo test --locked -p spacewars-ai --lib tank_trip`. The test compares
return ticks between the scripted and learned flight configurations. For a
mixed human and bot game, the client test is
`cargo test --locked -p engine-client --bin engine-client tank_lab_bots`.

## Code

- `scenarios/spacewars/src/surface_sortie/tank_access.rs`: which press boards
  what, the request, getting out, and a destroyed tank's pilot.
- `scenarios/spacewars/src/tanks.rs`: the lease and how a pilot's lease holds
  the tank.
- `scenarios/spacewars/src/surface_sortie.rs`: what a pilot occupies, and the
  step's transfers.
- `scenarios/spacewars/src/surface_sortie/tank_control.rs` applies the riding
  pilot's input and sets up the two-seat lab.
- `scenarios/spacewars/src/surface_sortie/hud.rs`: the prompts.

## Verification

Most of the tests are in `surface_sortie::tests::tank_access_tests`, with #250's
acceptance cases in its `acceptance` module. Two guard tests are in
`guard_fixture::tests`, and the cover and flag survey tests are under
`surface_sortie::live_planning`.

- **The whole trip.** In the two-seat round on the material planet, a pilot gets
  out of its landed ship and walks to its own tank. As the tank is set sliding,
  the pilot's press asks it to brake, and the pilot boards once it stops. It
  gets out at one hatch and boards again, then gets out at the other once the
  ground at the first is dug away, and walks back aboard its ship.
  - Each step checks that the pilot has a body only while on foot, and that the
    tanks' leases and the pilots agree.
  - Each transfer keeps the pilot's health and jetpack charge. Each but the
    boarding that waits for the tank leaves the ship and the tank where they
    stood.
  - The ship and tank end undamaged, the tank keeping its aim.
- **The prompts.** In the material lab, a pilot walking from its ship's hatch to
  its tank's hears the ship's prompt, then the tank's, including where both are
  within reach. Just beyond a hatch's reach, no prompt shows.
- **Manual control.** Both pilots board through the client and adjust the
  settings shown on their HUDs. Keyboard and pad drivers coast, reverse and
  brake with a steady turret. The turret sweeps through vertical in both
  directions and holds at both limits. A driver aims, fires and moves
  the tank before leaving it to guard its new position. A quick exit and
  reboard preserves damage, reload time and the identity of a round still
  in flight. With both round and angular grains, a ground hit conserves
  the excavated material and sends grains upward relative to the rotating
  surface.
- **Two pilots.** Both seats' requests in one step, and two pilots getting out
  onto one spot in one step in either seat order.
- **The ground changing.** Real terrain edits at a tank's hatches under a riding
  pilot and under a waiting one, with the ground dug away at one hatch or both.
  Steps flagged as changing the ground, under a waiting pilot, and under a
  riding one whether its tank rests or moves.
- **Pause and clones.** A paused round with a waiting request, and a clone that
  boards and gets out step for step with the round.
- **Each rule.** Each of the following has its own test:
  - boarding a still or moving tank, and boarding again a tank lying on its
    roof after getting out of it;
  - the request's endings and timeout;
  - a hatch's reach;
  - tanks of other sides, or held by another pilot;
  - exits at either hatch and over the hull, from a tank on its roof or on its
    end, and beside another pilot at a hatch;
  - a rider kept in by another pilot standing on the roof by the room over the
    hull;
  - a tank lost on its roof, falling, or boxed in, protection expiry, parked
    vehicle losses, ship rebuilding and the survivor's capture presence,
  - the guard dropping its move for a pilot and counting its tank still afresh
    after;
  - the readers of where a pilot is: capture presence, the wings, pod righting,
    the camera, cover and the flag survey.

```sh
RUST_MIN_STACK=16777216 cargo +1.89.0 test --locked -p scenario-spacewars \
  --lib -- tank_access_tests pilot_takes_its_tank pilot_lets_it_go \
  an_enemy_in_its_tank a_pilot_gone_to_its_tank
```
