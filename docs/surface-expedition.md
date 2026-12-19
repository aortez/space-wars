# Surface Expedition

For the combined destructible-ground acceptance scene, choose
**spacewars-terrain** and see [Spacewars Terrain](spacewars-terrain.md).
It shares Expedition's pilots, claims and recovery, with aimed mining and
ownership loss when a flag's supporting material is destroyed or detached.

An opt-in, one- or two-player planet-to-planet loop on the experimental Surface
V1 world. Choose **surface-expedition** in the launcher, or run:

```sh
cargo run -p engine-client -- --scenario surface-expedition --seed 0
```

In the launcher's **Settings → Players**, choose **1** (the default) or **2**.
The choice persists and applies to direct launches too:

```toml
[surface_expedition]
players = "two" # "one" is the default, including for older settings files
```

This evolves the existing Expedition entry, not a new scenario. It shares the
Surface Sortie controllers, Rapier world, gravity solve and natural landing
rules, with travel enabled. **Planet claiming does not require an outpost.**
The older terminal/capture/repair model remains in the pinned Sortie and
compatibility fixtures for future infrastructure work. Ordinary Spacewars,
its docking rules, services, bots and protocols are unchanged.

See [Surface Sortie](surface-sortie.md) for landing controls and
[Surface V1](surface-compatibility.md#surface-v1-experiment) for the experimental
world parameters and known physical limits.

## Playtest the loop

1. Land rear-first and settle on both rear feet. B / X disembarks; release
   controls afterward. The ship must be physically landed to enter or exit.
2. On a neutral planet, stand still on the actual surface for **3 seconds**.
   A flag rises at your contact point, and the planet becomes yours when it
   reaches the top. There is no terminal to find and no extra capture button.
3. On an enemy-owned planet, walk **within 3 world units of the existing flag**.
   Stand still for **3 seconds to lower it**, then **another 3 seconds to raise
   your replacement**. Landing elsewhere cannot remotely remove a flag.
4. Return to your own cyan hatch, board with B / X and take off with A / Space.
5. Fly to another planet using the minimap, brake with Down / S, face away from
   the surface, land and repeat. Previously claimed planets stay yours.

Left/right turns aboard and walks on foot; A / Space thrusts or jumps.
Start / Esc pauses. R or the pause menu restarts the same seed with fresh
ownership. Ships start at full health. This loop has **no repair service**.

### Flag and contest rules

Claims require real contact with that planet's terrain, a balanced spaceling,
and support-point relative speed at most 1 world unit/s. Standing on a nearby
ship or unrelated platform does not count. Flag proximity is measured from
the actual surface contact point to the flag base, not from the ship.

While an enemy flag is lowering, its owner still owns the planet. Once fully
lowered, the planet becomes neutral and a new flag starts at height zero at
the claimant's contact point. No time spent lowering counts toward raising.
The replacement must finish rising before ownership changes to the attacker.

Leaving eligibility, jumping, walking too quickly, boarding or being knocked
down resets the **unfinished stage**. Interrupted lowering restores the
defender's still-owned flag; interrupted raising removes the unfinished flag.
A completed lowering stays completed: the planet remains neutral if the
attacker subsequently leaves. Partial progress never transfers to another
claimant.

Any live opposing surface force on the planet prevents starting or advancing
lowering/raising, including the final ownership step. This includes distant or
knocked-down pilots, occupied or empty landed ships, and live tanks of another
side, upright or overturned, moving or still. Friendly units, a player's own
tanks among them, unowned units, wrecks and nearby flying ships do not block.
Boarding represents the pilot by the vehicle and does not change the vehicle's
allegiance. A tank's allegiance is set when it is placed, to a government
hostile to both players or to one player, and nothing changes it afterward. A
government is no player seat, and neither a capture nor a lost flag converts,
repairs or replaces a tank.

Opposition preserves partial time only while the same claimant still qualifies.
Losing footing, balance or flag range cancels normally; clearing the opposition
then resumes only a still-valid attempt. Simultaneous claimants do not win by
seat iteration order. An arriving defender does not revoke completed ownership.
Destroying the flag footing neutralizes ownership without retiring its defenders,
so the replacement flag remains gated.

Membership requires actual native terrain support: a contact that holds the
unit up, pushing it away from the planet's center. A tank has it through any
wheel or chassis contact of that kind, so a tank on its back still counts, but
one touching only a steep wall does not. Pilots, tanks and other registered
ground units retain their last association across a brief hop/contact gap for
less than one second and at most eight world units from their last supported
body position, measured in the planet's moving frame. Only new support
refreshes that interval. Foreign support, such as a detached fragment or loose
grains beneath a unit, ends continuity at once, as do clear departure, death,
retirement and allegiance reassignment. A touch from the side or from above is
not support, so a ship or tank brushing or riding a hopping tank leaves its
grace alone. Ships require current landing-foot contact; applying thrust clears
membership immediately. Approach frames and gravity selection never establish
surface membership.

When an occupied tank breaks up, its living pilot takes its place in the
capture check that step. The last supported position and elapsed gap follow
the pilot. Contact with a detached platform on the final step ends membership
as usual. An airborne crew gets no new grace interval from ejection.

The HUD shows ownership, lowering/raising progress and why progress is blocked.
Minimap planet colors show completed ownership; triangles locate flags, even
while raising or lowering. A rising flag does not prematurely recolor the
planet. Flags move and rotate with their planet at their original contact
location. Tanks are drawn as in Spacewars, in their player's color or a
government's olive, with a bar above each that its health fills. The minimap
marks each tank as it marks a flag, above the tank against its gravity with a
leader down to it: a hull in the tank's color, upright against that gravity,
with a barrel along its cannon's aim.
Rounds, the laser and hard crashes wear a tank's armor, as
[Spacewars bodies](design/material-sources.md#spacewars-bodies) describes, and
a tank whose armor fails breaks up.

### Tank fire

A tank's command aims its cannon and holds its trigger. `TankCommand` gives the
barrel's `elevation` above the horizontal. Autonomous commands range from 5°
to 85°. A [pilot aboard](tank-boarding.md) can pan through 90° to the other
side. The barrel's `facing` is 1 for the side clockwise of the tank's up
and -1 for the other. The command also gives the `power` a round leaves at,
12 to 48 relative to the hull, and whether `fire` is held. Each
value is held to its range, and a command with a value that isn't a finite
number is refused. Up is against the gravity the tank's chassis feels, or the
hull's up where it feels none, so a tilted tank aims as a level one does. A
tank's snapshot gives that up as of the last step, as its `up`.

Tanks fire the shared cannon's rounds by its rules, in
`crates/engine-rapier/src/cannon.rs`, which
[Scorched Earth](scorched-earth.md#armor-and-shells) fires by and tests. Each
step, the tanks holding their triggers fire in id order, each once its cannon
has reloaded, 75 ticks after it last fired, and while fewer than 4 of its
rounds and 8 tanks' rounds in all are in flight. Ships' shells don't count. A
round leaves the muzzle, or the point where something other than its own tank
stands in the barrel, at its power along the barrel plus the velocity the hull
gives the barrel's pivot. A round that starts in a blocked barrel bursts in its
first step on what blocks it, and its blast costs the tank that fired it about
19 health.

- A round is a shell of the cannon's size and mass, in its casing, carrying its
  [payload](design/material-sources.md#payloads). It meets every solid from
  launch, except that it passes through the tank that fired it on its first 8
  steps, which carry it clear of the hull. Every other tank meets it at once.
- It falls by the gravity where it is on every tick, as the tanks do, rather
  than by seven times that on every 7th tick, as other debris does.
- It flies for 600 ticks and then vanishes without bursting. Terrain it lands
  on takes a ship's shell's crater, and it bursts there. It never leaves a
  wreck.
- Its hits, direct and by its blast, name the side of the tank that fired it,
  a government's or a player's. Where a match credits a seat with a hit on a
  ship, a pod or a pilot on foot, a player's round counts once for that
  player's seat, whether it struck or only its blast reached, and a
  government's counts for none.
- This game's planets are weighted to pull about what Scorched's ground
  does, 18, at their surfaces, so a round's arcs are Scorched's, bent round
  the planet. On a 60-radius planet, a round fired at 45° comes down about 14
  units along the surface at power 12, 50 at power 24, 84 at power 30, more
  than a fifth of the way round, and 97 at power 32, after nine and a half
  seconds. From power 33 it is still in flight when it expires, and at full
  power it leaves faster than that planet's escape speed, about 45. A steep
  shot at the least power comes down beside the tank that fired it: about 6
  units off at 75°, within its blast's reach, and on the tank itself at 85°.

#### Shot records

Each round a tank fires has a record, for the tanks' controller (#240) to aim
by. `SpacewarsState::tank_shots` lists a tank's records, oldest first, and
`tank_shots_ended` lists each record that ended in the last step that advanced
the world. A paused step, or one after the game is decided, leaves that list as
it was, so a reader that polls tells the records apart by their ids. A record
holds only what happened, and predicts nothing.

- **Launch.** The tick; the elevation, facing and power fired with; the up
  they were measured from; the hull's motion; the barrel's pivot and
  direction; where the round started and its velocity; and whether something
  stood in the barrel. The barrel is cast against the world as the last step
  left it, less the bodies of what has left the game since.
- **Flight.** After each step: how many steps the round has flown, where it is,
  and how it moves. The step that stops a round leaves it turned back from what
  it met, so an ended shot's flight tells of the rebound.
- **End.** The tick, where the shot ended, and how. It burst on a tank, a ship
  or pod, a pilot on foot, a rover, a piece of debris, the ground or something
  else, or in flight where its shell died another way. Or it expired after its
  600 ticks, or its shell was removed. The end also tells what the shot's hit
  and blast together charged each body it harmed, in that body's health, the
  worst harmed first, for up to 8 bodies, and where the shot's energy went. A
  body is charged no more than it had left.

A command can name a target: a ship or pod, a pilot on foot, a tank, a rover or
a piece of debris, by the id that `DebrisState::id` tells. The target only
labels the records of the shots fired under that command. Such a record adds
where the target was and how it moved as the tank fired and after each step of
the round's flight, and the closest the round came to where the target really
was. It sees the target as the step that fires the shot begins, once the world
holds a body for just what the game then holds. Each step samples the target
before the shot's blast can push it and before a target that the step destroyed
leaves the world, so the record of a shot that destroyed its target still tells
where the target was. A target that the world holds no body for adds nothing.
Naming a target changes nothing about the round or what it can hit, and it
blocks no claim.

A tank keeps the records of its rounds in flight and of the last 4 of its
shots to end. When a tank leaves the world its ended records go with it, and
its rounds in flight keep theirs until they end. Clearing the tanks drops
every record, and a rebuilt world starts with none. No two shots in a world
share an id, and a record that has ended never changes.

#### Opponents and sight

A tank can tell which units near it oppose it, for its own control to choose
among. `tank_opponents` gives the units of other sides whose centers of mass
lie within a range of the barrel's pivot: the nearest 8, nearest first. Ships
and pods, pilots on foot and rovers fight for their players, and tanks for
their own sides, so a government's tank opposes every player's unit and none
of its own government's. A unit counts while the game holds it and the world
holds its body. A ship the game holds dead is no opponent, though its body
stays until the step reconciles. Nothing of a player the game holds
eliminated is anyone's opponent, so a pilot who has died is none, though the
world still holds the pilot's body. Telling opponents casts nothing.

`tank_friend_near` tells the nearest unit of a tank's own side, other than
the tank itself, whose center of mass lies within a range of a point. A unit
counts as it does among a tank's opponents, and telling it casts nothing.

`tank_sight` tells whether the line from a tank's barrel's pivot to a body's
center of mass meets anything else first. The line meets what a round would,
except the tank itself and shells, so the planet blocks a unit beyond the
horizon and a rock between them blocks it too, but a tank's own round on its
way hides nothing. Each line is one cast. The tanks' work counts every tank's
lines together as `sight_casts`, from the start of a step until the start of
the next, so lines told between steps count with the step before them.

The world answers a line as its last step left it, less the bodies it has let
go since, and may miss a body it has taken up or moved since until the next
step. Between steps it may still hold the bodies of some of what left the
game in the last step, such as a rover destroyed then. Once a step has brought
the world to just what the game holds, it holds none of them.

Sensing regressions on the material planet cover the nearest opponents and
their bound, units of every kind and when each counts, the nearest friend
near a point, and sight blocked by the planet and by a rock but not by a
shell.

#### Guards

The game can give a tank a guard, control that runs inside the game's own
step and fights from where the tank stands, or drives it a little way when it
can't fight from there (#240). `guard_tank` gives one, and `tank_guard` tells
what it is doing. A guard only ever gives its tank a `TankCommand`, the
command a host gives a tank it drives itself.

A guard plans every 6 ticks, on one of six turns. As it begins, it takes a
turn that the fewest other guards plan on: the one its tank's id leaves as a
remainder by 6, or the next such after it. A world holds at most 16 tanks, so
no step plans more than 3 guards, and each plan looks along at most 8 sight
lines. A guard plans once the world holds just what the game holds and before
the tanks fire, so its command takes effect in the same step and its sight
lines meet nothing that has left the game. Between plans, its tank keeps the
last command. Each plan:

- follows the guard's own rounds, and learns from each round's record as the
  round ends;
- keeps or chooses a target among the opponents within 120 units, as below;
- drives the tank a little way if the guard can fight no opponent from where
  the tank stands, as below;
- aims by the shared cannon's bracket, which Scorched Earth's CPUs also aim
  by, from a rough power that the planet's pull gives, ahead of a ship that
  flies, as below;
- holds the trigger once the tank has stood still for 30 ticks and none of
  the guard's rounds is in flight.

So a guard fires one round at a time, and learns from each before it fires
the next. A tank stands still while its chassis moves less than 0.5 a second
against the ground under it and turns less than 0.2 radians a second against
the planet, so a tank on a turning or moving planet settles too.

A guard fights first an opponent it can fight from where its tank stands: one
the tank sees, that the rough reckoning reaches, for the tank at rest where it
stands, from the elevation the guard would begin at, with a round that spares
the tank, that isn't spent, and with no friend of the tank near it, or near
where the guard would aim ahead of it. A guard begins at 50°, raised 10° at a
time up to 80° while the target is too close, or for a ship, until it can aim
ahead of it. A round that strikes an opponent bursts within a quarter unit of
its hull, and its blast reaches 5 from there. A tank's hull reaches about 2.6
from its center of mass, as do the circles a blast meets it as, a rover's as far
and a pilot's on foot less, and a ship's about 5.9 with its wings closed. So a
friend counts as near within about 10.7 of an opponent's center of mass, or 14
of a ship's, since a government's friends are tanks. The guard also checks where
a round that misses would come down to tank height, holding its fire if a friend
stands within about 8 of that landing point, and holds its fire (`OutOfReach`)
on a moving ship it cannot aim ahead of when the ship would move past its own
hull reach before an unled round could arrive. An aim the guard keeps ahead of a
ship can differ from the one it chose the ship by, so before it fires the guard
looks once more for a friend near the aim and landing point it would fire at. Of
the opponents it can fight, the
guard keeps its target though another comes nearer, or else takes the nearest,
and of two as near, the first by their bodies' order. The guard keeps its target
until the tank hasn't seen it for 30 ticks, holding its fire, in case the target
comes back into sight, and then takes another. With no opponent it can fight,
the guard keeps its target if the tank sees it, or else takes the nearest it
sees, and holds its fire: as too close, out of reach or blocked, as the
reckoning or its rounds show, or because a friend stands near. The list of
opponents holds the nearest 8, so a target that 8 nearer opponents push off the
list is let go, and the guard chooses among those. The tank looks along a line
only to an opponent the guard would choose by it, and along each at most once a
plan.

A round spares the guard's own tank where its blast stays off the tank. The
guard holds its fire as too close where the opponent, or where the guard would
aim ahead of a ship, stands within the friends' clearance of the tank's center
of mass, about 10.7, or 14 for a ship, as it does for a friend near either,
since a round can meet a ship before it reaches the aim. It also holds its fire
as too close where the round it would fire, with the power the bracket gives,
would come down to the height of the tank's center of mass within about 8 of it
if it met nothing on its way. A round that comes down farther bursts within a
quarter unit of the ground, and its blast reaches 5 from there, so the tank's
hull stands beyond it. A round bursts on what it meets first, so the guard also
holds its fire as too close where the round would meet another opponent on its
way out from the muzzle while still within about 8 of the tank. It follows the
round a 120th of a second at a time, for at most a second, against where each
other opponent stands and how it moves against the ground, and takes each
opponent's hull to fill all it reaches from its center of mass: 6 for a ship,
2.7 for a tank, a rover or a pilot. A ship's hull fills only part of its reach,
but its player may turn it as the round comes by. From rest, an ordinary
Spacewars ship turns a right angle in 0.37 s with its wings open, or 1.18 s with
them closed, and a ship in surface flight in about 1 s, or 3 s or more with its
wings swept. The reach bounds the hull however the ship turns, though in surface
flight, where ships turn more slowly, it holds the guard's fire more often than
the hull needs. The tank may fire up to a plan after the guard judges, so the
guard gives each hull the room its opponent moves in that time at its speed now.
As it chooses an opponent, the guard judges the round by the power the bracket
would begin with for it, as the guard's rounds have scaled the bracket's powers.
At the target it keeps, while the geometry it began there holds and a power
reaches the target from the bracket's elevation, it judges which opponents stand
in the way of the round the bracket gives, which is the one it fires. Once the
power the bracket gives would bring the round down beside the tank though the
reckoning reaches the target, the target is spent, as below. Whether the
opponent, or where the guard would aim ahead of a ship, stands within the
clearance, and whether another opponent stands in the round's way, the guard
judges afresh at each plan, so it fights a ship that comes to hang clear of the
tank, and a tank beyond a ship once the ship is out of the way. So a guard fires
neither at a pilot or a rover beside its tank, nor at a ship flying low beside
it, nor at a tank beyond a ship beside it, nor a round at a ship overhead that
would come down beside the tank if it missed. It judges only opponents in its
round's way, not friends, and in a crowd of guards, a round that misses can
still come down on another guard (#825). Nor does it judge an opponent that
strikes its tank after it fires: a ship turning as it flies low past can fling
the tank into its round's way.

The rough power is the one that brings a round down at the target's height,
where the target is then, as the planet's pull alone draws the round by
gravity's inverse square from the muzzle, with the hull's motion and the
planet turning. The pull is the planet's own, from its mass, as the world's
gravity draws it. Against each target the match regressions place in a
guard's sight, the first round strikes. The bracket learns what the reckoning
leaves out: the ground in the way, the sun's and other planets' pulls, and the
rounds' own steps. The material match moves each planet round the sun as the
sun's pull would, so in the planet's frame the sun's pull all but cancels.
The guard finds the power by halving a range of powers, which assumes that
more power carries a round farther round. That holds at the spins the
reckoning is checked at, up to 0.05 radians a second either way, and the
material match turns its planets at most 0.04; random worlds turn planets up
to 0.52, where it may not.

A guard aims ahead of a ship or a pod: at where it would stand as a round came
down there, if it moved on against the ground as it moves at the guard's plan.
The guard seeks that point by the secant method over how long a round flies,
reckoning the flight to where the ship stands and at most 8 more, until a round
to a point comes down within half a unit of where the ship would stand by then.
The search starts from where the ship stands, so a guard leads only a ship that
a round reaches there, and for a fast one it may miss a point that exists. It
aims there only if that point lies within 30 of the ship, as far as a ship
flying 3 a second goes in the 10 seconds a round lasts, and no lower than the
planet's surface, or than the ship if it is lower already. Otherwise it aims
where the ship stands. The guard knows nothing of what the ship will do, so a
ship that turns or stops while a round flies leaves the round where the guard
reckoned, and a ship that bobs back and forth is hit less than if the guard
didn't aim ahead of it.

A guard begins again for a new target, once its tank has moved a unit or its up
has turned 8°, once where it aims has moved a unit, and once its tank settles
if it began before then, since the hull's motion as the tank fires carries the
round. A ship that flies on takes the aim with it, so the guard begins again as
the ship goes, and carries nothing from one of its rounds to the next. Each
time, it aims from the start elevation of 50°, and as it begins, the barrel
rises 10° at a time, up to 80°, while the target is too close: while even the
least power that rises to the target's height comes down more than 1.5 past it.
So a target above the ground can be too close for a low elevation and within
reach of a higher one. For a ship, the barrel rises instead to the first of
those elevations at which the guard can aim ahead of it, if there is one.
Between beginnings, the barrel rises only for what rounds show: after a round
that met something, and after a round at the cannon's least power that came
down past the target, since the bracket would only fire that power again. With
the barrel at 80°, such a round shows the target too close, and two rounds in a
row that met something show it blocked, since one may have met something only
in passing, and the guard holds its fire rather than fire the same round again.
Rounds can also raise the barrel past where the reckoning reaches the target,
and the power the bracket gives can come to bring a round down beside the
guard's own tank. In each case, the target is spent: the guard holds its fire at
it, and meanwhile fights another opponent it can, until the target or the tank
has moved a unit or the tank's up has turned 8°, when the guard begins again. A
target too close for every elevation as the guard begins is too close as well,
and one that no power reaches from the elevation the guard began at before its
round expires is out of reach. The guard holds its fire at either without
spending it, so it fires once the target comes within reach of a round that
spares its tank. A target, or where the guard aims ahead of it, can move less
than a unit and past the reach of the barrel as the guard began it, and then the
guard begins again if a new beginning reaches the target. For a target too
close, the bracket begins from the least power that brings a round down at the
target's height, which comes down nearest it, so once the target comes within
reach by less than a unit, the guard fires about the power that reaches it.

The guard reads each of its rounds' records in the frame of its tank's
planet:

- a hit harmed the target, passing within 2.5 of its center of mass;
- a blocked round left a blocked barrel, harmed its own tank more than the
  target, or stopped on the ground or a tank more than 2 short of the target
  and more than 1.5 above the target's height;
- a long round expired, or stopped on the ground or a tank more than 1.5 past
  the target along the ground, and a short one more than 1.5 short of it;
- any other round tells nothing of the power, including one that met another
  round, a ship, a spaceling, a rover or debris, which it met by chance.

The guard reads what a round showed against the reckoning of the plan that
fired it, so a push to its tank while the round flies changes nothing it
learns, unless the push carries the tank a unit or turns its up 8°, so that
the guard begins again, which leaves the round stale. A round leaves at the
plan that fires it unless the cannon is still reloading or the world already
holds as many rounds as it allows. One that leaves later carries the hull's
motion as it leaves, not as the plan reckoned.

A round fired at another target, from another place or at another elevation, or
whose target stood more than a unit from where the round was aimed by the time
the round ended, is stale and teaches nothing. The guard reads where the target
stood then about where the planet stood then, taken back a few ticks along the
planet's motion, so a guard on a planet that orbits learns as one on a still
planet does. The tanks' work counts the guards' plans in a step as
`guard_plans`.

A guard that can fight no opponent from where its tank stands drives the tank a
little way along the ground, by the tanks' own driver. The driver won't drive
the tank without ground under its wheels, tilted less than about 46° from up,
nor onto ground ahead that is missing, that steps up or down by more than 0.6
or turns more than about 32° from the ground under the tank, or that has
something in the way of the tank's hull. Nor will it drive while the ground is
being rebuilt, or once its queries of the ground run out. Once the tank has
settled and none of the guard's rounds is in flight, the guard drives toward its
target if the target is out of reach or blocked, and away from it if it holds
its fire at it as too close, by where the target stands, not where the guard
would aim ahead of a ship. Where it holds its fire as too close because another
opponent stands in its round's way, the move is for that opponent instead, away
from where it stands. With no target, it drives toward the nearest opponent
the tank tells, which the tank doesn't see. It drives only for an opponent whose
center of mass stands within 40 of the barrel's pivot. It begins no move for a
target it holds its fire at for a friend beside it, nor for a target the tank
has lost sight of, for the 30 ticks it keeps one. As the tank drives, the barrel
turns to face the opponent, and the guard doesn't fire. A move ends at the first
plan at which:

- the guard has been able to fight an opponent at each plan while the tank
  drove a unit, so that a tank that creeps once it stops stands clear of the
  edge of reach;
- the opponent is no longer one the tank tells within 40, or stands the other
  way;
- the driver has refused the ground ahead at two plans in a row, or the tank
  has moved less than a quarter unit along the ground in 30 ticks, counted from
  the move's start, as against ground it can't climb, however it shakes. Then
  the guard makes no move that way until the tank stands a unit from there;
- the tank reaches the last 0.25 m of its 12 m leash in the direction of
  travel. The guard allows one planning interval at full speed for braking.
  It measures from where the tank first settled in the turning frame of
  its planet;
- the guard has driven the tank 30 in all;
- the move has lasted 300 ticks (5 seconds). The lower chassis sees a
  tank across the smooth proving ground at about 27 m. From 37 m away
  the guard needs just over four seconds to drive into sight and stop.

Then the tank brakes, and the guard neither fires nor moves until the tank has
stood still for 30 ticks from then. It fights from there, or holds its fire as
before. The post, the distance driven and the count of moves stay with the
guard whatever it targets and whatever pushes its tank, so neither a change of
target nor a hit extends them. A guard makes at most 8 moves, makes no move
toward its leash from within a unit of it, and drives only on its post's
planet. It doesn't patrol or drive back to its post: with no opponent the tank
tells within 40, it holds the tank where it stands. `tank_guard` tells the way
the tank drives, why the last move ended or why the guard made none it would
have, how far along the ground the tank stands from its post, and how far and
how many times the guard has driven it.

Guard regressions on the material planet cover a guard striking a near tank with
its barrel raised and then a far one it turns to face, one round at a time,
never a tank of its own side, with rounds that spare its own tank, and planning
once every 6 steps; holding its fire at an opponent the planet hides; and the
same fight running the same way twice. On the proving ground, a guard:

- told a power that carries long ranges back by what its rounds show;
- raises its barrel for a ship hanging too near for the start elevation, and
  lowers it again once the ship moves off;
- learns nothing from a round whose target moves off while it flies, or had
  moved as the round ended;
- strikes with its first round on a planet turning either way;
- keeps its target while another opponent comes nearer;
- strikes a tank it can reach before a nearer ship hanging too close above
  it;
- holds its fire at an opponent with a friend of its tank beside it, makes no
  move for it, and strikes a farther opponent instead;
- keeps a target that drives off beyond the horizon until the tank hasn't seen
  it for 30 ticks, fighting it on if it comes back into sight and otherwise
  turning to another opponent;
- turns to another opponent once its rounds show that it can't serve its
  target with the barrel at 80°, and holds its fire once they show that of
  two opponents, rather than turning from one to the other, until one of them
  leaves the game or its tank moves;
- holds its fire at a target that its rounds raised the barrel past the reach
  of, and strikes another opponent once one comes;
- fires at a ship hanging too close above it once the ship comes down within
  reach, though by less than a unit, with about the power that reaches the
  ship, and its rounds spare its tank;
- holds its fire as too close at a ship within reach where the power the
  bracket gives, the cannon's least, would bring its round down about 4 from
  its tank;
- begins again for a ship that rises less than a unit, past the reach of the
  barrel as the guard began it, and fires from the higher elevation a new
  beginning takes;
- raises its barrel after a round at the least power that passed its target,
  or one that met something, and once its barrel is at 80°, holds its fire
  after the first, or two in a row of the second, until its target moves.
  Where such rounds have scaled the bracket's power down as far as it goes,
  for a target 15 along the ground rebuilt smooth, it holds its fire as the
  barrel reaches 80°, before it fires there, since that power would bring its
  round down beside its tank;
- holds its fire at a ship hanging too close above it, and at one high and
  far round the planet that each round would expire before reaching;
- keeps its barrel when its round meets another guard's in the air;
- keeps its barrel and its round in flight when its tank is pushed, and
  strikes from a new geometry after a push as it learns;
- learns from each round on a planet that orbits the sun;
- strikes a ship that flies off, whether it crosses or climbs, aiming ahead of
  it, and holds its fire once the ship is gone;
- holds its fire at a ship flying low past it while the ship stands within the
  friends' clearance of its tank, though it would aim ahead of the ship clear
  of it, and strikes the ship with rounds that spare the tank;
- holds its fire at a tank while a ship beside its own tank stands in its
  round's way, and strikes the tank once the ship is out of the way, with
  rounds that spare its tank;
- strikes a tank clear of a ship beside its own, rather than a nearer tank
  that the ship stands in the way of;
- strikes a tank clear of a ship turning beside its own, rather than a nearer
  tank whose rounds would pass within the ship's reach, where the turning hull
  may meet them;
- turns from a tank whose round would come within the reach of a ship beside
  its own once its rounds have raised the barrel, though a round from where it
  began passes clear of it, and strikes a tank the other way instead;
- fights a ship that brakes to hang clear of its tank, though it held its fire
  as too close while its aim ahead of the ship stood within the clearance;
- raises its barrel for a ship coming close, to aim ahead of it, higher than it
  fires at the ship hanging still there;
- keeps its aim ahead of a ship while it stays within a unit, and begins again,
  ahead of it, for a ship its barrel no longer reaches;
- holds its fire at a ship beside a friend, or where it would aim ahead of the
  ship, though the friend stands clear of the other, and strikes another
  opponent instead;
- holds its fire for a friend near the aim it keeps ahead of a ship, though it
  chose the ship by an aim clear of the friend;
- leads a ship by how it moves over turning ground, on a planet turned well
  round: not at all one that the ground carries along, and along its way one
  that flies over it;
- fights a driving tank where it stands.

The proving ground's blocks stop a tank that drives about 3 from the top. So
in the tests above where a guard holds its fire at a target it would drive
for, the guard has made all its moves, and the tests of moves rebuild the
ground smooth, as a match's is. There, a guard:

- drives toward an opponent beyond its horizon, on a planet still and turning,
  stops a unit past where it could first fight it, and strikes it once the
  tank settles;
- drives away from a ship hanging too close above it, with its barrel at 80°,
  to a unit past where it could first fight it. It fires from where the tank
  stops, and fires on without another move once the tank creeps half a unit
  back;
- drives away from an opponent beside its tank, nearer than the friends'
  clearance, to a unit past where it could first fight it, and strikes it from
  there with rounds that spare the tank. Held to its post, it holds its fire;
- drives away from a ship flying low past it by where the ship stands, not
  where it aims ahead of it, so that no move ends lost at the next plan;
- drives away from a ship that comes to hang beside its tank in the way of its
  rounds at a ship more than 40 off, which it wouldn't drive for, and fights
  again from where it stops, unharmed;
- drives toward a target its rounds show it can't serve, and strikes it from
  where the tank stops;
- ends a move once its tank has moved less than a quarter unit along the ground
  in 30 ticks, held where it stands as against ground it can't climb, from the
  start of the move or after driving a little, and shaking up and down or not.
  It holds its fire until the tank has settled again, and makes no other move
  that way;
- stops short of a gap cut between it and an opponent, where the ground still
  holds the tank up, makes no other move that way from there, and stops short
  of the gap again once the tank stands 3 back;
- drives no farther than its leash from its post, nor 30 in all, as ships
  that follow the tank hang too close above it on either side, and ends each
  move by 300 ticks;
- makes no move toward its leash from within a unit of it;
- makes no more than 8 moves for an opponent beyond its horizon that moves to
  the tank's other side during each, settling before each;
- waits for its round in flight to end before it drives toward a target that
  has moved beyond its horizon;
- drives back each time its tank is pushed out of sight of its opponent, and
  fires from where it stops between moves, until it has driven as far as it
  may, before it has made all its moves, and keeps its post. Then it holds the
  tank where the last push left it. The test carries the tank back 5 as each
  round ends;
- ends a move toward an opponent the tank doesn't see once it can fight another
  the tank sees, though the tank first saw that one where the guard couldn't
  fight it;
- drives on past an opponent it could fight for only a plan, until it has
  been able to fight one while the tank drove a unit;
- takes its post where its tank first settles, not where the tank fell from;
- ends a move once its opponent stands the other way, and holds the tank where
  it stands once the opponent is beyond 40, though the tank still tells it;
- ends a move once its tank stands on another planet than its post, counts
  none of the tank's way since its last plan, and makes no other move. The
  proving ground has one planet, so the test moves the post to another.

Two guards that face each other fire along nearly the same arc from either
end, so their rounds meet in the air and neither strikes the other: on still
and turning planets, and at every spacing tried. Guards are meant for the
government's tanks, which fight both players (#232), so none faces another,
though nothing yet stops a player's tank from having a guard.

Unit tests check the rough power against a stepped flight, with the planet still
and turning both ways and at targets above the ground; the least power reaching
a target it comes down within 1.5 of, and the one for a target too close; where
a round comes down to a height, against a stepped flight; that a round spares
the tank that fires it only where its blast stays off the tank; that a round
meets a body beside the tank only where the body stands in its way out from the
muzzle, or comes into it, while the round is within a blast's reach of the tank,
over ground still or turning; that a guard's aim ahead of a flying target comes
down where the target will stand, goes no farther than 30 nor below the surface,
and raises the barrel only as a lead needs; the reckoning's orbits that never
come down to a height, and a round fired straight up; the planet's own pull; the
reading of records; whether a round's target kept its place on a planet that
moves and turns; and that a friend beyond the clearance stands beyond a round's
blast, by the hulls and blast circles the world holds and a ship's hull at each
angle of its wings. A test of a world full of tanks checks the guards' turns.

##### Guard acceptance scenes

`GuardFixture` runs scripted scenes of #240's acceptance on the tanks' proving
ground, rebuilt smooth as a match's planets are, with both dirt shapes. In
every scene the guards plan on time and within the budget above, fire one round
at a time, hold their fire while they drive and for 30 ticks after, drive on
only within their limits and their moves' deadlines, harm their own tanks with
none of their rounds, and all survive. Scene by scene, a guard:

- `spaceling`: strikes a player's pilot on foot;
- `tank`: reads its first round at a player's tank as short, since the script
  slows each of its rounds as a weak charge would, finds the power that
  strikes the tank, and strikes it with its first round once the tank is
  carried from 18 m on one side of the guard to 21 m on the other;
- `rover`: attacks a player's patrol rover as it drives by. Its rounds miss,
  since a guard leads only what flies;
- `ship`: strikes a landed ship;
- `pass`: aims ahead of a ship that comes level over it and strikes it, and
  has no target once the ship has climbed out of range;
- `choice`: fights the open opponent first, holds its fire at the one beside a
  friend, and strikes that one once the friend has gone;
- `occlusion` fires only while its opponent is in sight and remembers it
  briefly once it hides. With the shared armor the opponent leaves after
  the second hit, before a third would destroy it.
- `pursuit`: drives a short way and strikes an opponent that began beyond its
  horizon;
- `gap`: stops short of a gap on the way to such an opponent, still standing;
- `harry`: is knocked about while its opponents move from side to side, drives
  until a limit stops its moves, and fires again from where it stands;
- `crowd`: is one of 14, whose tank ids alone would put them all on one turn,
  among two more tanks, two circling ships and two pilots, which puts the
  budget under load.

A second world built from the seed replays every sample of each scene.
`planetary_guard_lab` runs one headless and prints its step times and the
guards' share of each, budget counts, checks and a replay hash, and with
`--output` keeps the trace:

```sh
cargo run --release -p scenario-spacewars --example planetary_guard_lab -- \
  --shape round --case crowd
```

With the earlier 4.4 m chassis on the Pi 4 `sw-picade`, the lab timed plans in
the `crowd` scene at 0.84 ms at the median and 1.8 ms at the 99th percentile,
0.36 and 0.75 ms a plan. The whole step took 16 to 19 ms at the median there,
nearly all of it outside the guards. In `pass`, one guard's plan took 0.30 ms
at the median and 0.74 ms at the 99th percentile, and the whole step 1.2 ms.
The slowest steps vary from run to run with the kiosk's load: one plan in
`pass` once took 3.3 ms.

### Two-player expedition

Each pilot has its own assigned ship, input state, landing gate, transfer
history and motion diagnostics. Players start near separate planets when the
layout permits; they can travel to the same planet and physically meet there.
Each split-screen pane follows its active actor with its own HUD and minimap.
World physics and ownership are shared.

Assigned gamepads use Left/Right, A, B and Down. Keyboard P1 uses A/D, Space,
X and S; P2 uses numpad 4/6 to turn/walk, 8 to thrust/jump, 2 to board/exit and
5 to brake. Existing gamepad assignment and reconnect rules still apply.

Only your own ship can be boarded. One pilot's neutral-after-transfer gate
does not interrupt or arm the other. A hatch exit occupied by another spaceling
is blocked, including transfers in the same physics tick. Spacelings and both
ships collide in the same Rapier world.

### Ship loss and recovery

Expedition now keeps the pilot and vehicle lifecycles separate:

- Destroying an **occupied ship** leaves that same pilot aboard a flyable escape
  pod. Pods use the same bounded flight assist and a scaled pair of rear feet;
  they must actually land and settle before B / X can disembark. Planet ownership
  is not required to fly, land or exit a pod.
- Destroying an **empty ship** leaves its existing on-foot spaceling alive.
  The dead ship disappears; it does not create an empty pod or a second creature.
- Without a full ship, stand balanced and still on an **owned planet for 8
  seconds** to rebuild. You can first claim a neutral planet using the normal
  flag rules. Rebuilding requires no outpost or flag proximity. Jumping, losing
  support/balance, moving too quickly or losing ownership resets unfinished
  construction. Standing on a ship or unrelated platform does not qualify.
- A replacement appears nearby, at full health, with local surface velocity and
  spin. It must settle naturally; walk to its cyan hatch and board normally.
  Its pilot remains on foot, and an old pod is removed when the replacement is
  created. There is never more than one live assigned vehicle per seat.

The HUD reports pod landing, eligibility, rebuild progress and blocked space.
Placement tries at most four local terrain rays and conservative hull/foot
clearance checks. It prefers putting the hatch toward the waiting spaceling.
If all sites are blocked, progress stays at 100% and placement retries every
half-second while eligibility remains valid. Move along the surface to select
a different build site; moving fast enough resets the timer.

For a deliberate **loss drill**, hold **A + B + Down together for 3 seconds**
(P1 keyboard: Space + X + S; P2: numpad 8 + 2 + 5). The chord destroys your
assigned full ship, even when you are on foot; it never destroys a pod.
Release early to cancel. While charging, the chord consumes movement/transfer
input. Release all controls after loss or replacement before continuing.
Try it both aboard and after disembarking. The drill is an Expedition testing
affordance, not a weapon or a new ordinary-game control.

Breakup pieces remain physical and visible. For their first half-second they
cannot hit the surviving owner vehicle or spacelings, allowing initially
overlapping pieces to disperse. Terrain, debris and opponent-vehicle collisions
remain active, then normal fragment collisions resume. This exception applies
only to owner-tagged breakup fragments in the recovery-enabled fixture.

This is deliberately not a complete survival system: **pods and spacelings are
still invulnerable**, and there is no pilot death/elimination, combat, ship
swapping, remote rescue or recovery of a living full ship stranded elsewhere.
The recovery build has been deployed and smoke-checked on the Pi as described
below. The user subsequently reported that the basic recovery loop worked
full circle on the device.

### Initial Pi playtest (2026-09-07)

The earlier single-player and then two-player **outpost-based** Expedition
builds were deployed to `spacewars.local` through the normal A/B updater.
The two-player build was observed near 60 FPS / 60 UPS with no service
restarts; launcher selection, pause/restart and screenshots were checked.
The user reported successful playtesting, then requested this simpler flag
loop. That first feedback accepted the preceding travel/multiplayer work;
the flag loop was then tested separately as described below.

The flag-loop build was subsequently deployed on the same day to slot A
(`/dev/sda2`), preserving the preceding build in slot B. The installed client
checksum matched the new package; settings were unchanged. Two-player
Expedition was launched and sampled at 60.1 FPS / 60.1 UPS with zero service
restarts. Both controllers were detected, and an actual 800×480 screenshot
confirmed the new claim HUD. The user subsequently reported that the flag-loop
playtest seemed good; this is initial acceptance, not exhaustive route coverage.

The recovery expansion was subsequently built from the working tree after
`9c8d841` and deployed through the same updater to slot B (`/dev/sda3`), retaining
the accepted flag build in slot A. The installed client checksum matched the
fresh package (`ced27785fc6b72ab7022400d552accfbad464c70a3e2e2d89d770259858e91c8`).
Settings were byte-for-byte unchanged and persistent data remained mounted.
Two-player Expedition was launched with seed 0 and raster scale 2, sampled at
60.1 FPS / 60.1 UPS, and an 800×480 screenshot confirmed both landed ships,
HUDs and minimaps. Both gamepads were detected; the service stayed active with
zero restarts, including after the screenshot. This is deployment verification,
separate from the subsequent manual playtest.

The user then reported successful scuttling both in flight and while landed
aboard a full ship, followed by pod landing, disembarking, claiming a planet
and returning to a full ship. The existing rebuild percentage and "stand still"
guidance were visible; no additional UI polish was requested. This accepts the
basic occupied-ship recovery loop, not exhaustive route or multiplayer failure
coverage. Scuttling an empty ship while its pilot is already on foot remains
automatically tested but was not explicitly included in that manual report.

## Approach is not support

Approach selection uses distance to planet **surface**, with real rear-foot
contact taking priority. Two-world-unit hysteresis prevents chatter in free
space; it never extends contact or grants a landed state. Selection reads
completed Rapier terrain poses, not the next prescribed target.

Landing still needs two qualifying rear-foot contacts, the existing angle,
speed and spin limits, and 0.25 seconds of settling on the same planet.
Changing planet resets settling time. Proximity or a nose/hull collision
cannot allow a transfer.

Boarding needs a balanced, slow, nearby spaceling supported by the landed
ship's planet. On-foot diagnostics follow the spaceling's support; in flight
they use its nearest surface independently of the parked ship. No actor is
attached, transported, or given a new force by claiming.

## Ownership, attachment and cost

The canonical owner is the existing planet ownership field. Each planet has
a small claim record: optional flag attachment, current stage/claimant/time,
seat-relative eligibility and capture/neutralization counters. Infrastructure
is not a prerequisite for ownership and can be added independently later.

A flag stores the actual support point and normal in the completed planet
body's local frame. Rendering transforms those back to world space; it does
not reproject onto a nominal radius. A flag adds **no body or collider**.
Material revisions invalidate flags whose footing was removed or detached;
flags do not migrate onto loose fragments.

Each completed tick builds one surface-force snapshot, then gates every claim
from it. Work is bounded to two pilot/vehicle seats and 32 registered ground
actors, each with at most four native colliders. Approach selection
is allocation-free; the landing feet query their local Rapier contacts. There
are no all-object scans, extra physics steps or extra gravity solves. An
outside pilot adds one capsule; boarding removes only that capsule. Healthy
ships remain present while unoccupied. Loss removes or replaces the vehicle
assembly, and rebuilding reuses the assigned slot with a fresh full assembly.
Recovery adds bounded per-seat checks, not another physics step or gravity
solve. Expedition no longer spawns physical outpost terminals.

A tank is placed on the material under it, and starts moving as the planet
under it does: each of its bodies takes the planet's velocity at the tank
body's center of mass, and the planet's spin, as a rover's bodies take their
planet's. Placed over loose material, a tank takes the motion of the planet
whose surface lies nearest, never the loose body's own, which a blast may have
set spinning. So a tank placed on a planet that orbits or turns lands where it
was put, rather than having the ground run under it.

Each live tank is registered as a ground force the first time claims update
after it is placed, with its chassis body, its chassis and wheel colliders, and
its allegiance. Removing a tank takes its bodies out of the world, and the next
update drops its registration; tank IDs are never reused. Unregistering a live
tank lasts only until that next update. A tank whose armor fails leaves the
world in the step it fails, once, and `SpacewarsState::tank_losses` records it
with the hit that failed it. That step's claim update no longer counts it, with
no contact grace, so a claim it held can complete on that tick. Its wreck is
six ownerless breakup fragments in its side's color that keep its bodies'
motion and share their mass: ordinary debris, which never counts and which the
ground wears away. As with a rover's, its wheels' pieces start overlapping its
chassis's a little, and its first steps part them at about 2 u/s at most.
Nothing replaces it, and its loss touches no pilot, round rule or score. Other
ground actors use `register_ground_surface_force` with their native
body/colliders and player or government allegiance. Repeated registration does
not renew contact history. Owners must call `unregister_ground_surface_force`
on destruction/retirement if a physical wreck remains; missing native bodies
are pruned automatically. Reset starts with an empty registry; cloning
preserves its state. A restart builds a new world from its seed, and a new
match builds one from a fresh seed, so no tank, wreck or loss carries over.

The normal match has a garrison: `SurfaceSortieScenario::init_material_match`
asks for one as the match begins, with `SurfaceSortieState::enable_garrisons`,
and the first planet where no seat starts then takes one tank of the initial
government. `init_material_match_without_garrison` and
`init_material_match_layout_without_garrison` build the match and a lab layout
without one, for tests and development runs that replay or compare with
matches that had none, among them the frozen training and evaluation worlds.
A tank can be placed only while the world's material queries are settled, and
placing one leaves them stale until the next physics, so the world step places
the garrison's tank after the seats' controls and shots have made their queries
and just before its physics. Placing it there changes nothing either seat's
controls or observations read.
The garrison waits for the first step whose queries are still settled at that
point: the match's second, unless something earlier in a step leaves them stale
anywhere in the world, as a ship's hull does while its wings move or the ground
does as it is dug or blasted. Nothing limits the wait, so a seat whose wings
never rest holds the garrison off until they do. The tank's site is one of 16
evenly spaced round the planet, ranked as the match begins by how far its ground
lies from the nearer seat's ship, and the tank takes the first site in that
ranking whose ground takes it. A seed ranks its sites alike in every run, and a
garrison placed late keeps to that ranking wherever the seats have gone.
Admission's placements may spend 32,768 units of query work in all, shared by
the sites it tries, so however many refuse the tank, admission costs its step at
most about a millisecond on a workstation. Off the world's axes, placing a tank
on the smallest generated planets takes up to about 10,400 units, more than the
8192 a placement made on demand may spend, and a site that refuses one up to
about 7,200. The tank is braked and guarded, and once its wheels touch the
ground, a few steps on, the planet's claim counts it against both seats. It is
placed once: nothing replaces it once it is lost. A match where a seat starts on
every planet, whose planet takes the tank at no site, or whose world already
holds as many tanks as it may has no garrison, and
`SurfaceSortieState::garrison` says why, telling ground that can't take a tank
from admission that ran out of work.

A garrison's tank knocked off its planet is still a tank, and nothing removes it
but its armor failing. It floats in space or comes down where it lands. The
world's edge turns it back and the sun stops it, as they do a ship, and a blow
against the sun costs it what one against rock would. The planet's claim stops
counting it once it has been off the ground for a second or has moved 8 units
from where it last touched it, so a seat may then claim the planet. Its guard
fires only once the tank has stood still against the turning ground of the
planet nearest it for half a second, so it holds its fire while it flies loose,
and it drives the tank only on the planet of its post. On another planet's
ground it counts against both seats there, as any government tank does. A tank's
routes and placements keep clear of everything its bodies meet but the world's
edge, which lies far beyond any ground a tank stands on.

The tank uses [Scorched Earth's sprung chassis](scorched-earth.md#sprung-wheel-comparison).
It measures 3.7 m over the wheels, stands about 1.5 m to the chassis top, and
weighs about 33.02 t. On fixed ground it follows the same path as a control
with one quarter of the mass, spring forces and motor torques. An asteroid that
throws the control more than 19 m off the ground lifts the stock tank less
than 5 m.

In the loose dirt test we release one layer of half-meter cells onto a flat
surface and place the wheels 8 cm above the layer, checking both `x = 0`
(straddling grain crests) and `x = 0.25 m` (centered in grain valleys) against
idle controls (`drive = 0`). On angular grains the tank travels 6.31 m forward
or 6.05 m in reverse from `x = 0` (6.17 m forward or 6.30 m in reverse from
`x = 0.25 m`). On single-layer round grains, free-rolling circular spheres give
much lower, phase-sensitive traction: from `x = 0.25 m` the tank travels 0.20 m
forward or 0.73 m in reverse against a −0.01 m idle drift; from `x = 0` it
travels 0.49 m in reverse against a +0.15 m idle drift, while under forward
drive the front wheel drops into a gap between spheres, pitches the hull onto
the rear grain flank, triggers route-check braking, and slides back 2.38 m over
the rolling layer. Dropping the tank from higher up (wheel centers at 3.7 m)
also scatters the round grains and slides back 1.55 m in three seconds under
forward drive.

The following measurements used the earlier 4.4 m tank, which weighed
about 32 t and ran on a rover's chassis at four times its density.
In 200 five-minute matches with a
garrison, seeds 0 to 199, under mixed asteroids every 3 seconds, the
garrison's tank left its planet for good in 5, none into space, where one of a
rover's weight left in 14, 5 into space. In 3 of each, a planet passing close
by lifted the tank off, as it does without asteroids. The tanks left on their
planets kept 97.7 health on average, where those of a rover's weight kept
99.4, and none failed. Under heavy asteroids every second, in 80 matches,
seeds 0 to 79, the tank left its planet for good in 8, 4 into space, where one
of a rover's weight left in 21, 17 into space, and in 1 of each a planet
passing close by lifted it off. The 72 tanks left on their planets kept 83.0
health on average, against 95.7, and 5 kept less than half, one of them
failing.

Those matches predate the rule that an asteroid's chips and breakup pieces
share its mass. Before it, a breakup's pieces together weighed 2.6 times the
asteroid or more. Under that rule, with the same seeds, the garrison's tank
left its planet for good in 4 of 200 matches under mixed asteroids, 1 into
space, and in 4 of 80 under heavy ones, 2 into space. The tanks left on their
planets kept 97.7 and 82.9 health on average. Under heavy asteroids 4 kept
less than half, and the one tank that failed had left its planet first. These
counts are within chance of those before the rule.

Under the later rule that a chip or a piece also loses its share as it wears,
the tank left its planet for good in 3 of the same 200 matches under mixed
asteroids, none into space, each time lifted off by a planet passing close by,
and in 7 of the 80 under heavy ones, 1 into space. The tanks left on their
planets kept 97.7 and 83.6 health on average. Under heavy asteroids 5 kept
less than half, and none failed. These counts too are within chance of those
before the rule.

All three surveys predate the rules that the world's edge turns a tank back
and the sun stops it. A tank that went into space could then fly on out of the
world or through the sun.

The hand-written mission bots attack a garrison. A bot that has no planet it can
take for now, where it would otherwise hunt its opponent or wait to retry a
planet, attacks the nearest hostile tank that holds one. It flies to a post 160
units from the tank's barrel, beyond the guard's reach of 120. The post lies off
the tank's up by as much as 0.6 radians, on the side the bot comes from, so that
a bot coming from the side need not work round above the tank. Near the planet
the bot works round it at the post's height, the way round that keeps out of the
sun's heat, and closes on its post along the line from the barrel through it,
braking over the planet whenever it closes too fast to stop by then. Nearer the
barrel than 140 units, it flies straight away from it against the planet's
turning ground, and low over a planet it slides round that planet rather than
into its ground. Within 25 units of the ground, and higher while it falls too
fast to stop by then, it flies on as it otherwise would and leaves once it is
higher, as near any other tank. At its post it holds on its brake, turns its
nose on the tank, and fires its laser whenever the tank is in sight and within
0.04 radians of its aim. A fresh tank lasts about 15 seconds of continuous
hits at that distance in the [stationary test](design/material-sources.md#spacewars-bodies).
The bot holds its cannon fire there. A few hits could knock the tank off
the smallest planets, and misses would crater the ground the bot means
to claim. The brake works against the ground of the planet below the
ship, so near the tank's planet the bot holds only while over that planet. Over
another planet passing close by, the brake would carry it along toward the tank,
so there the bot brakes only to slow a fall toward the ground too fast to stop
once its nose comes round, since the brake works whatever the ship's heading.
Low over such a planet, it climbs clear of the planet's ground without climbing
toward the tank, but should the planet carry it toward the tank, it holds its
height rather than sink toward the ground. Once the tank is destroyed the planet
is open, and the bot claims it as it claims any other.

An attack gives way to the sun's heat and to a chase of the opponent, which
begin as they would at any other time, and to a planet that comes open, unless
the bot has already fired on its tank and the tank is down to half its health.
A bot gives an attack up after two minutes, once its tank has stayed hidden for
10 seconds while it held its post, once its hull has fallen below 60% of what
it was when the attack began, or once its ship is hit, and then waits 30
seconds before it attacks again. It waits as long after the sun's heat turns it
away, since the planet may have to move on first, and it starts no attack while
it is under fire. Every mission bot attacks this way, whatever its policy,
among them the learned flight bot, whose missions are hand-written.

Aboard its ship, a mission bot keeps it at least 140 units from the barrel of
every hostile tank that holds a planet, 20 beyond the guard's reach, but for the
one it attacks, from which the attack keeps its own distance. Its routes go
round a tank's reach as they go round a planet, 160 units from the barrel, and
no entry above a destination that it gives a learned flight host lies nearer. A
learned host, which flies straight, is given no leg whose line passes nearer
either, and while it would be, the bot flies its own route. To claim a planet,
it chooses no site to land at that would come within 160 units of a barrel in
the next 15 seconds, should the site and the tank go on as they move now, and
gives up a chosen site once the site would. Such give-ups have a budget of eight
of their own, beyond the four retries a landing has.

It follows no opponent into a tank's reach. It starts no chase of an opponent
within 170 units of a barrel, or that would come within 170 in the next 2
seconds on its present course, and gives a chase up once the opponent comes
within 160. A hunt hands its ship to combat only while the line to the opponent
keeps 160 units from every barrel, and otherwise flies to wait beside the reach.
A ship waiting to try another landing fights only across such a line too, and
otherwise patrols as if no opponent were in sight. While either goes on holding
back, tick after tick, it fights only when the line keeps 170 units from every
barrel, and gives a chase up once the opponent comes within 170.

Should its course bring it within 140 units of a barrel in the next 2 seconds
all the same, it leaves the tank's reach as an attack does, before anything else
but an escape from the sun's heat, and goes on until it is 160 units off. Of
several tanks, it leaves the one whose limit it would come farthest within: 160
units for a tank it is already leaving and 140 for any other. Within 110 units
of the sun's surface, it slides round the sun as it leaves rather than fly
toward it, so that the heat doesn't turn it back into the reach. A chase it was
on ends and waits 12 seconds to start again, and a landing it was making starts
afresh the times in which it must make progress. Within 25 units of the ground,
and higher while it falls too fast to stop by then, it flies on as it otherwise
would, since a turn there could set its ship down on its side, and it leaves
once it is higher. A launch whose climb straight up would pass within 160 units
of a barrel, with another planet close by, climbs out of the gap between the two
planets instead, as a chase's climb does, and keeps on out of the gap for the
rest of the launch. It lifts off straight up, and turns out of the gap as it
rises, fully by 35 units up or the middle of the gap. Should the first 160 units
of its way out pass within 160 units of a barrel while the ship is still well
between the two planets, their centers more than 134 degrees apart as seen from
it, it goes back across the gap and out by the other side instead, if that way
keeps farther from every barrel. A chase's climb, and the climb a learned host
is given, keep their usual way out. Its view shows when it is leaving a tank's
reach. An escape pod's flight is left to its recovery, though a pod leaving a
defended planet routes round a tank's reach as a ship does.

`MissionObservationV1.tanks` lists the live tanks in id order, as the minimap
and each tank's health bar show them to a player: whether a tank opposes the
seat, the planet whose claim counts it, its chassis's motion, its barrel's
pivot and its health as a share of a full tank's. It also tells whether the
first solid along the line from the seat's ship to the tank is the tank, which
is asked only while the world's material queries are settled and the seat is
aboard its ship within 260 units of the tank, a little beyond the 250 within
which the bots fire their lasers.

In 60 ten-minute matches between two bots, seeds 1 to 60, one bot or the other
destroyed the garrison's tank in 31 and claimed its planet in 29. Before, the
bots kept off the planet, and neither claimed it in any of seeds 1 to 20.
Neither the tank nor the opponent hit an attacking ship. Attacking ships spent
about 7 seconds in all within the guard's reach, all but a third of a second of
it in three attacks that began there after a chase had brought the ship in.
Those matches predate the bots' keeping out of a tank's reach. In seeds 1 to 20
then, ships spent about 4.5 minutes in all within the guard's reach while
launching, traveling, landing, chasing and recovering, against about 7 before
the bots attacked.

In 240 ten-minute matches between two bots that keep out, seeds 1 to 240, the
seats' ships and escape pods spent 8.8 minutes in all within the guard's reach,
whatever their pilots were doing, against 56.7 for bots that didn't, and in
seeds 1 to 20, 0.6 minutes against 4.5. They came within reach in 60 matches
rather than 160, for at most 38 seconds in a match rather than 91. Nearly half
of what was left came while a pilot was out on foot, its ship or pod standing on
the ground, almost a third aboard an escape pod, and a quarter aboard a ship,
two fifths of that while already leaving. Four fifths of it came over another
planet than the tank's, as the tank's planet passed close by. One bot or the
other destroyed the tank in 98 matches and claimed its planet in 92, against 105
and 102. The bots owned 549 planets at the end against 570, and a pilot's death
ended 151 matches against 138, though pilots died about as often for each time
they went out on foot. A match follows its course without the keep-out only
until a bot first flies differently, and seed by seed these differences are
within chance.

### Garrison acceptance

[#232](https://github.com/aortez/space-wars/issues/232) asks for a repeatable
normal match that shows the garrison through a whole sequence in both dirt
shapes, a survey of seeds, and the garrison's cost on the device.

`scenarios/spacewars/src/surface_sortie/tests/match_tests/garrison_match.rs`
plays a normal match with its garrison through the sequence once in each dirt
shape: seed 2 with round grains, whose garrison holds a planet of radius 68, and
seed 4 with angular grains, whose planet's radius is 20. Its seats are scripted
rather than bots, so no bot's choices steer the match, and it checks only what
small differences between hosts leave alone. The test sets the ships down, or
flies them, where the sequence needs them, and plays the pilots' claims with the
ordinary controls. It charges the tank's damage itself, to the first seat's
laser. In order:

1. Before play the match plans its garrison for planet 1, where no seat starts.
   Its second step admits the tank, whole and the government's, at the first of
   its sites. A few steps on, both seats count the tank against planet 1 and
   list it in their observations, and planets 0 and 2 hold no ground units.
2. The second seat claims planet 2, which no tank holds.
3. The first seat lands on the far side of planet 1 and goes on foot. On seed 2
   that is beyond the guard's reach. On seed 4 the ground hides the pilot from
   the tank, about 42.6 units from its barrel, a little beyond the 40 within
   which the guard sets out for an opponent it can't see. After 5 seconds the
   claim is still blocked by the one ground unit, with no progress and no flag,
   and the tank has fired at neither the pilot nor its ship.
4. The first seat lands 27 units round the planet from the tank, which fires on
   its ship unprovoked. On seed 2 it fires from where it stands. On seed 4 the
   ground hides the ship, and the tank drives about 7 units before it fires.
   There a landing 22 units round already needs a drive, and one 30 units round
   a drive of 10, near its 12-unit leash. The first seat then lands on the far
   side again.
5. The test charges a quarter of the tank's health to the first seat's laser,
   then cuts the ground under planet 2's flag. Planet 2 goes neutral. The tank
   keeps its side, its damage and its guard, and both seats still count it
   against planet 1.
6. The second seat's ship flies past 50 units above the tank's barrel, 0.6
   radians round the planet either side of it, and the tank fires on it. The
   first seat's claim makes no progress and counts the tank alone against it,
   not the ship.
7. The test charges the rest of the tank's health to the first seat's laser,
   and the tank is destroyed. Nothing replaces it, and the match goes on. The
   first seat's claim completes with the second seat's ship flying about 20
   units above the ground beside its pilot.
8. At the time limit the first seat wins by planet 1, one planet to none. A
   rematch on the seed admits a fresh tank, whole, with the same id at the same
   site, and planet 1 is unowned.

After every step the test checks that the match holds one tank at most, that
its guard plans at most once, looks along at most 8 sight lines and has one
round in flight at most, and that it drives its tank only as far and as often
as it may.

The host doesn't step a paused match at all, which
`normal_spacewars_host_pause_and_restart_keep_both_selected_controllers` checks
on the normal match. In the client,
`a_pause_holds_the_garrison_and_a_rematch_admits_it_afresh` plays the normal
match for 2 seconds, then steps it 600 times with no time passing. Nothing in
the match's observation or its tank changes, and once it plays on, it matches a
copy that never paused, tank and all. A rematch starts again at tick 0 with the
garrison planned, and admits the same tank at the same site in its second step.

| #232 asks for | Where it's shown |
| --- | --- |
| A visible government tank admitted before play, with a defended planet and undefended ones | Step 1, `a_seed_places_its_garrison_alike_in_every_run`, `a_seat_sees_each_tank_as_its_minimap_and_health_bar_show_it`, `a_tank_health_bar_shows_what_is_left_above_it_even_on_its_back`, `the_minimap_marks_each_tank_above_where_it_stands_until_it_is_destroyed` |
| Proactive fire at either player's nearby ground and air units | Steps 4 and 6, `a_guard_strikes_a_landed_ship`, `a_guard_strikes_a_spaceling`, `a_guard_fires_at_a_ship_that_passes_and_goes` |
| Only bounded local moves | The checks after each step, step 4 on seed 4, `a_guard_drives_no_farther_than_its_leash_and_its_travel`, `a_guard_makes_no_more_moves_than_it_may`, `a_guard_drives_only_on_the_planet_of_its_post` |
| An undefended claim | Step 2 |
| A claim blocked by a far-side or immobile live tank | Step 3, `an_overturned_tank_on_the_far_side_still_blocks_capture` |
| Removing the last surface opponent, and ordinary claims again | Step 7, `clearing_the_last_hostile_tank_lets_the_claim_finish_beside_a_flying_ship`, `a_claim_completes_on_the_tick_its_last_defender_dies` |
| Flag footing lost with a defender alive | Step 5, `losing_the_flag_footing_keeps_every_tank_with_its_allegiance_and_damage` |
| Nearby flying ships alone don't block a claim | Steps 6 and 7 |
| A passing airborne combat target | Step 6 |
| Unsafe or unsupported placement | `a_site_that_cant_take_the_tank_passes_it_to_the_next`, `a_planet_without_ground_for_a_tank_has_no_garrison`, `a_garrison_waits_out_a_step_that_changes_the_ground`, `a_garrison_whose_placements_run_out_of_work_says_so`, `a_world_full_of_tanks_has_no_garrison` |
| Destruction without replacement | Steps 7 and 8, `a_lost_garrison_is_never_replaced` |
| Pause and rematch | Step 8, and the host and client tests above |
| Bots that neither bypass the gate nor stay stuck at a defended flag | `bots_keep_off_a_garrisoned_planet`, `a_bot_destroys_a_garrison_from_beyond_its_reach_and_claims_its_planet`, the survey below |

The survey ran 40 ten-minute matches between two `MaterialMissionPilot` bots,
before they kept out of a tank's reach, on their default Legacy policy
(`material_mission_v9`) and combat breaks, seeds 1 to 20 in each dirt shape,
with asteroids off:

- Every match admitted its garrison on planet 1, at its first site, in its
  second step. The garrisons' planets ran from 15.8 to 140.4 in radius.
  Rerunning seeds 1 to 4 in each shape ended each match with the same
  observation hash.
- No match held more than one tank. In any one step the guard planned at most
  once, looked along at most 2 sight lines and had at most one round in flight.
  Over 826,109 steps it planned 108,890 times and looked along 6,794 sight
  lines. While the tank drove, it checked the ground ahead with up to 6
  queries a step, which spent at most 5,136 of their 8,192 units of work.
- The guard had a target in 24 matches and fired in 21: 88 rounds at ships and
  2 at pilots on foot. Six struck their targets, all ships, and took 45.6 health
  from them in all.
- The guard drove its tank in 6 matches, at most twice in one match and 11.1
  units in all. That match, seed 18 with angular grains, also took the tank
  farthest from its post, 12.6 units: the guard finds its tank at its 12-unit
  leash only at its next plan, up to 6 ticks late, the tank brakes from there,
  and pushes had moved it too. Where the tank never drove, pushes moved it 2.4
  units at most, but for one. On seed 16 with angular grains, a fragment of a
  ship destroyed 27 seconds before, still flying at about 73 units a second,
  struck the tank, which took no damage, and lodged under its chassis. The claim
  stops counting a unit at once while anything but its planet's ground holds it
  up, so it didn't count the tank for the 80 ticks the blow slid it 25 units
  along the ground. No ship was within 500 units.
- A bot destroyed the tank with its laser in 11 matches, 7 with round grains
  and 4 with angular, and the planet was claimed in each of those 11, from 20
  to 128 seconds after the tank's loss. No one claimed it while its tank lived,
  and no match ended when its tank was lost. Each ended by a pilot's death or
  the time limit. In the 60-match survey above, whose matches had no loose
  dirt, the bots destroyed the tank in 10 of seeds 1 to 20.

On the Picade, a Raspberry Pi 4, `picade_physics_probe` played seeds 1 to 6 for
up to 5 minutes each, with and without the garrison, at nice 10 beside the
running kiosk, which never restarted. Its matches load the device more than a
normal match does: two bots, round loose dirt and a heavy asteroid every second.
A seed's two runs differ only by the tank until the bots, which see it, first
act differently, 4 to 10 seconds in. Over those ticks a frame, the bots'
decisions and the match's step together, took 1.20 ms on average with the
garrison and 0.87 ms without, and more with it in every seed. Of the 0.33 ms,
0.18 was in Rapier's step, which simulates the tank's bodies, 0.05 in the bots'
decisions, and the rest in the step's other phases, none more than about 0.03.
The step that admits the tank took 0.4 to 1.5 ms longer than the same step
without it. Past those first seconds the runs are different matches. Over the
whole runs, frames took 7.4 ms on average with the garrison and 8.3 without, and
41 and 42 ms at the 99th percentile. Seed by seed the two differed by up to 5 ms
either way.

The probe ran each seed with the garrison again, now counting the tank's work,
and each run played the same actions as before. The guard planned on 15,365
ticks, never more than once a step. Its plans took 0.05 ms on average, 0.64 ms
at the 99th percentile and 1.26 ms at most, and it looked along at most 2 sight
lines a step. The tank drove on 251 ticks, all on seed 2, checking the ground
ahead with up to 6 queries a step, which spent at most 5,640 of their 8,192
units of work. Those steps took about 0.6 ms more than the steps around them. It
fired 11 rounds.

That survey used one government tank, before [outpost production](spacewars-match.md#let-your-base-build-a-tank).
Its guard had a target in 24 of the 40 matches and held its planet to the
end in 29. With the armor of that build it took about 23 seconds of laser
fire from 160 m to destroy it. On the Picade it cost about a third of a
millisecond a frame early in a match and about 0.6 ms more on driving steps.

To replay the scripted sequence, run
`cargo test --locked -p scenario-spacewars --lib garrison_match`. To play a
surveyed seed, see the
[match guide](spacewars-match.md#the-government-garrison).

## Observations and verification

Claim-enabled scenario observations are version **12**, with a top-level `version` and
`players` array in seat order. Each view retains stable pilot/owner/vehicle IDs,
input/transfer gates, landing and motion metrics, `travel_enabled`,
`ship_support_planet` and `pilot_support_planet`.

`planet_claim` is the active actor's focused planet view; `planet_claims` is
the complete inventory. Each reports owner, claimant, phase, progress, required
seconds/range, eligibility status, flag world position/normal/raised fraction
and capture/neutralization counters. Nonempty claimant-relative `opposition`
reports pilot, ship and ground-unit counts; `opposing_surface_forces` explains
a blocked eligible attempt. The session's `surface_forces` list exposes stable
IDs, allegiance, planet and elapsed contact gap, in stable ID order. Polling
observations does not update membership or grant progress. `outpost` is optional:
null in Expedition, populated in pinned fixtures. Expedition's `outposts` list is
empty; those older fixtures retain their inventory and repair telemetry.

`landing.planet` is the ship's approach/contact frame; `motion.planet` is the
active actor's diagnostic frame. `generated_case` identifies the starting
fixture, not the current destination. Planet indices are zero-based.
Surface action V2 addresses a player explicitly; malformed/inactive seats
are ignored and continuous input persists separately per seat. These
observations do not add a live IPC telemetry endpoint.

Version 10 adds `vehicle_form` and optional `recovery` per player (null in
the pinned non-recovery fixtures). `ship_available` still means an intact full
ship, not a pod; a live pod remains accessible through the usual landed transfer
gate. Recovery reports status, build planet, required/progress times, ships
lost, pod ejections, completed rebuilds, interrupted rebuilds and blocked
placement attempts. Stable vehicle IDs identify the assigned slot, not a
particular hull generation; the counters distinguish losses and replacements.

```sh
cargo test --locked --release -p scenario-spacewars surface_sortie::claim::tests
cargo test --locked --release -p scenario-spacewars travel_tests -- --nocapture
cargo test --locked --release -p scenario-spacewars multiplayer_tests
cargo test --locked --release -p scenario-spacewars recovery_tests

# Real landed opponent -> blocked flag -> takeoff -> capture, both dirt shapes
cargo run --locked --release -p scenario-spacewars --example surface_opposition -- --replay

# Retained comparison: unchanged criteria and pinned outpost fixtures
cargo run --locked --release -p scenario-spacewars --example surface_compatibility -- \
  --profile both --seeds 4

# Real client workflows on an existing X display
cargo test --locked -p engine-client --test ui_control_functional surface_expedition -- \
  --ignored --test-threads=1
```

Flag regressions cover neutral raising, nearby-only enemy lowering, a full
fresh replacement timer, interruptions, local contests, order independence,
wrong-planet and unrelated-platform support, walking/jumping/knockdown,
exact attachment through translation/rotation, and real physical land/exit/
claim/reboard cycles at twelve motion/bearing combinations. A second pilot
landing on the far side cannot lower the flag until physically supported
near it.

Surface-opposition regressions cover both flag stages at their completion
boundary, normal cancellation while opposed, a distant landed defender,
unbalanced and dead pilots, empty ships and boarding, actual hops and takeoff,
government forces without another player seat, friendly/unowned allegiance,
retirement with a retained wreck, bounded contact continuity, registration
limits, and clone/replay equality. Destroying the flag footing in both dirt
shapes neutralizes ownership while retaining the hostile force and conserving
material. The workflow example uses the main match host on a controlled
one-planet start; it never writes ownership or fabricates contacts.

Tank regressions place real government and player-owned tanks on a material
planet. They cover opposition from each seat, with readable allegiance and
color and no third seat; an overturned tank on the far side; a hop against a
departure that ends the block at the departure distance, with clone/replay
equality; a hop by a tank carrying another on its back, which keeps its block;
a tank riding a detached fragment while the claim completes around it; clearing
the last tank beside a flying ship; a lost flag footing that keeps every tank
with its allegiance and damage; a health bar that stays above a tank on its
back; a claim that completes on the tick its last defender dies, while the
defender's wreck never counts; and a world rebuilt from its seed after tanks
fought, as a restart rebuilds it, which holds nothing of them. A tank placed
and braked on a match planet, which orbits the sun as it turns, holds on its
wheels where it was put. Firing regressions cover the barrel's aim on the
planet's top and flank, a held trigger against the reload and both limits, a
round's exit and launch velocity, its clearance, gravity and expiry, the credit
for each side, and a burst on terrain.

The driving fixture and the driving and firing regressions run on the tanks'
proving ground, `SpacewarsScenario::init_tank_proving_ground`, or on a planet
of their own weighed the same way. The proving ground is the terrain
fixture's world with its planet weighing what the planet of Surface Sortie
and `spacewars-terrain` does, so tanks are tried under the pull they fight
under. The terrain fixture's own planet keeps the arcade game's pull, about
39 times as strong, under which a full-power round came down about 8 units
from its tank. The surface games' pull is named once, as
`engine_rapier::SURFACE_GRAVITY`, which Scorched Earth, the labs and this
game's planets read.

Shot record regressions fire real tanks on the material planet, where the
ground pulls about 18, and in the rounds' weightless fixture above it. They
cover a record's launch against the round and the hull as it fired; a blocked
barrel, and its round's burst on what blocks it; a body that left the game in
the step before, which stands in no barrel; a new id for each shot, and no
record for a refused trigger; a target's motion as the tank fired and after
each step, and the round's closest approach to where a flying ship really was;
a target that the shot destroys, one that left the game in the step before, one
that a host moved, and targets that the world holds no body for; a burst on the
ground and direct hits on a tank, a ship, a pod and a pilot on foot, against
what each lost, and ejection protection; a burst among eleven rocks, which
lists the eight it cost most; two rounds that end in one step; expiry, and the
steps that advance nothing; a round that a laser destroys in flight, one whose
shell leaves the game, one whose shell comes back, and one that a host kills on
its last tick; a round that outlives the tank that fired it; the last four
ended shots, kept by when they ended; removal, clearing and a rebuilt world; a
named target that changes nothing but its shots' records and blocks no claim;
and the same records from a second run and from a clone taken with rounds in
flight. A round that stops on a rover is covered in the arcade world, beside
the shots' own tests.

The firing fixture is the tank fixture's third case, `FixtureCase::Fire`, on
the same proving ground, whose planet turns and is carried along. A government
tank on the planet's top is commanded by a pinned script, `FIRE_SCRIPT`: one
shot each reload, each with an elevation, a facing, a power and the target it
is meant for. The launcher runs it as `planetary-tank-fire` and
`planetary-tank-fire-angular`. `planetary_tank_lab --case fire --tanks 3` runs
it headless, and its result lists the cannon's settings, the cast's places and
the script. The script fires:

- a 45° lob at power 13.2 onto player 1's tank, 14 units clockwise along the
  surface, and one at power 18.3 onto player 2's, 26.5 units clockwise. They
  land after 93 and 137 steps and cost the tanks 32.0 and 32.9 health, which
  name the government as their source.
- its flattest shot, 5° at power 20, at seat 0's ship, which has come down 52
  units the other way and stands there on its tail, held by nothing but the
  ordinary rules. It is never quite at rest: it turns 9° against the ground
  over the run and slides half a unit. The ship is beyond the tank's horizon:
  the straight line from the muzzle to it passes through the planet, more than
  a unit under its surface. The round bursts on the ground half way there, 26
  units from its tank, and digs the run's one crater.
- a 40° lob at power 24 over that horizon onto the same ship, which it strikes
  after 235 steps for 9.63 life with round grains or 9.66 with angular grains.
- a 33° shot at power 35 at seat 1's ship, which the script carries round the
  planet at 8 units a second, its hull about 24 units up. The round meets it
  after 65 steps for 8.6 life.

These are the seed 42 results for `planetary-tank-237-v7`. Both dirt shapes
replay all five shots. The proving ground's rover drives behind the landed
ship and no burst reaches it. The fixture's checks, which its unit test,
the lab example and the launcher entries all run, hold for both dirt shapes:

- every shot ended as its record tells, its target lost in that step what the
  record tells, and it harmed nothing else; the flat shot harmed nothing;
- each round had fallen more than a unit and a half toward the planet half a
  second after it left, and the long lob's fall turned with it round the
  planet;
- each round left with the hull's motion, about 2 units a second on this
  planet, on top of the cannon's;
- after every step the tank's records were those of its rounds in flight and
  of the last four of its shots to end, and two rounds flew at once at most,
  of the four a cannon may have;
- a step cast along a barrel once for each shot it fired, and not otherwise;
- each round carried one payload, and the ground burst dug one crater;
- material is conserved, and the crater's dirt is released in the configured
  shape;
- and the tanks' control work stays within the driving cases' bound for each
  tank.

A second fixture built from the seed replays every sample, the rounds' motion
included. No check counts what the weapons do for a payload in flight: by
reading, they look at every body once a step while one flies, however many fly.

Positive AI flight/capture fixtures now let their otherwise idle opponent
depart through real controls only when its landing feet support it on the
planet being claimed, releasing thrust as soon as that contact clears.
Captures elsewhere leave it idle, preserving the target for later combat.
Their subject controllers and physics remain unchanged. A separate tactical
test holds the defender in place for three seconds, requires no reported
capture, then verifies completion after departure. Recovery retains its
existing timeout and identifies surface opposition without extending its
clock or treating the changing reason as progress. Destination selection and
attacking defenders remain separate AI work.

The [#234 validation receipt](data/surface-opposition-234.json) records the local
source identities, 599 scenario tests, 589 AI tests, 41 client tests and both
workflow replay hashes. The AI CI Clippy command passes. Strict Clippy across
the entire scenario still reports existing lints outside this change. Native
test/build logs and the local UI captures are retained in the receipt's artifact
directory. The HUD workflow renders at 800×480, 1024×768 and 480×800; it is a
desktop check, not a new Pi deployment or a performance benchmark.

The receipt also records the CI follow-up on Ubuntu 24.04: repeated thrust
in the original fixture destroyed the seed-7 opponent at tick 6,246 before
combat began. Restricting thrust to blocking contact preserves the native
target; the capture-then-combat test now diagnoses premature target loss
directly. The failure was reproduced with the original source and runtime
before validating the corrected fixture. All 589 AI tests pass on both the
development host and Ubuntu 24.04 after the correction.

A controlled two-planet journey uses only player actions after fixture setup:
claim A, board, launch, coast, brake/turn, land on B, claim, reboard and depart.
It runs with stationary and translating centers and spinning surfaces,
preserving both flags, identities and body counts, with four transfers and no
ship damage. The original outpost/capture/repair journey remains a separate
reference test. The scripted test pilot is not a gameplay autopilot.

Client checks cover one/two-player input, disconnect, cameras, minimap
footprints, ownership colors and actual flag raster pixels at desktop,
portrait and 800×480 Pi-sized resolutions. Real UI workflows exercise both
renderer choices, launcher, settings persistence, pause, restart and relaunch.
See [Functional UI tests](functional-tests.md) for software-backend vector
limitations. Hardware/controller feel remains a manual check.

Validation of the multiplayer + flag loop (2026-09-07, Rust 1.89): **844**
workspace/all-target tests and all **14** real UI workflows pass. Frozen
ordinary-game `navigation-v1` (6 episodes) and `strategy-v1` (12 episodes)
baselines match. Windows client and ARM64 scenario compile checks pass.
Clippy completes with pre-existing warnings outside the surface changes.
The separate Pi deployment smoke check is recorded above; it does not replace
manual controller and flag-loop playtesting.

Recovery regressions add an input-only pod → landing → disembark → neutral
claim → rebuild → board → takeoff journey, pod landings at twelve controlled
motion/bearing combinations, empty-ship loss, preserved identity/velocity/spin,
independent two-seat loss gates and repeated/replayed rebuilding. Policy checks
cover lost ownership/support/balance, relative speed, blocked placement/retries,
surface-frame spawn velocity, neutral input gates and read-only rendering.
Client tests use the minimal gamepad mapping and check pod/rebuild/replacement
HUDs and both renderers at desktop, Pi-sized and portrait resolutions.

Validation including recovery (2026-09-07, Rust 1.89): **861** workspace/all-target
tests and all **14** real UI workflows pass. Both frozen ordinary-game suites
still match; Windows client and ARM64 scenario compile checks pass. Clippy
reports only the existing warnings outside the changed surface paths. Device
playtesting subsequently accepted the basic occupied-ship recovery loop above.
All **16** recovery tests also pass in the optimized release build.

## Remaining integration

Pilot survival/remote rescue and versioned bot surface intents remain separate
work. There is no combat, ship swapping, economy or ordinary-game docking
change here. An unreachable living ship or stranded airborne spaceling can
still require a restart. Surface V1's
passive-approach failures, mutual-field mismatch, arbitrary generated routes
and long-idle support drift remain known limits. Ownership is now deliberately
simpler than future outposts, resources and services.
