# Spaceling Lab

Run the small contact-based character experiment:

```sh
cargo run -p engine-client -- --scenario spaceling-lab
```

Or enable **Show all** in the launcher and choose **spaceling-lab**.
It supports both vector and raster rendering and does not require any assets.

The creature is a **spaceling**, independent of whether a player or bot controls
it. Saved launcher selections using the old `human-lab` name migrate to
`spaceling-lab`; use the new name in command-line launches.

Use raster on software-only backends (including the Pi kiosk). Slint's software
backend does not draw vector paths; desktop vector mode needs the graphics
backend. Text diagnostics are a Slint overlay in either mode.

## Controls

- D-pad or left stick left/right: walk relative to local gravity.
- Gamepad bottom face (Xbox A / Switch B): jump or get up on press; release before repeating.
- Tap **Down** on the D-pad, **S** or **↓** to grip. Tap again to release.
- Tap **K** or the west face button to switch between the planet and
  [Rain Shelter](#rain-shelter). Each switch starts a fresh scene.
- Press **W**, **↑** or D-pad up to start or reset
  [Counterweight](#counterweight). **K** returns to the planet.
- Press **U** or the left bumper to start [Missing Counterweight](#missing-counterweight).
  Cycle through three searches, [Build a shelter](#build-a-shelter),
  [Raised floor](#raised-floor), [Spliced roof](#spliced-roof) and
  [High ground](#high-ground).
- In the building trials, face the work with an empty hand. Hold **I**
  or the **top face button** for a second to saw or fasten.
- At any bank, tap **J** or the right bumper to toggle the builder.
  Walking, jumping, gripping or fastening also returns control to you.
- Gamepad B: apply a repeatable off-center test shove; release before repeating.
- Keyboard A/D or left/right arrows: walk; Space: jump or get up when prone.
- Keyboard X: the same test shove. It pushes outward and in the facing direction.
- Start or Esc: pause. R or the pause menu: restart.

On the planet, the camera follows the spaceling horizon-up, keeping local
radial gravity straight down so walking right goes clockwise around the globe
and screen-right everywhere. The two orange slopes are real colliders. Short
surface marks rotate with the planet, making moving-ground behavior visible.
The spaceling is Spacewars' pilot, 0.9 m tall, and the camera shows 8 m of the
world's height.

Press B/X after settling, then watch the spaceling tumble, land, and stand up.
Try it facing either direction, on a slope, while jumping, or again during
recovery. The red mark/line briefly shows the shove's application point and
direction. This is a lab stimulus, not an attack or damage mechanic.

## Try the grip

Wait for the spaceling to land. A yellow ring marks a reachable point.
Try each move from a fresh start with **R**.

- Tap **S** to pick up the small stick on the right. Walk a few steps
  and release it in motion. Watch where it lands.
- Approach the long branch on the right. Grip one end, then back up.
  The other end can catch on the ground. Press **X** while holding it
  to see a knockdown release the branch.
- Walk left to the log and back up to the right with it. The log can
  slide along the ground. Watch what happens when you reach the stick.
- Jump past the wood and grip either orange slope. Try to walk away.
  The slope keeps turning with the planet and the hand eventually slips.

![The spaceling backing up with one end of a 60 kg branch off the ground](screenshots/spaceling-lab/branch.png)

The spaceling keeps facing its load while backing up. A held button
never repeats a grip, including after a miss or a slip.

Watch the motion label beside the force reading. The hand can hit full
force even on a stick that moves easily. While you walk, the pilot checks
how far the load moves relative to the ground. A stalled load, a loss
of footing and a slip are separate outcomes. Try the same hand at a
[blocked ship hatch](spacewars-terrain.md#clear-a-blocked-hatch).

## Rain Shelter

Can the spaceling keep dry with just a fallen bough and a rock ledge?
The planet opens first. Press **K** to reach the bank.

Press **J** to watch the spaceling try it. Start with the bare bank
or leave a partly built roof for the pilot to inspect. To try it by hand,
leave the builder off and follow these steps.

1. **Try the bare bank.** Jump straight up, then hold right to clear
   the wood. Once you land, walk left to the bank. Let the readings
   reset and stand still through a whole shower.
2. **Build a roof.** Tap **K** twice to start over. Wait for the yellow
   ring, tap **S** to grip and let the hand settle. Hold right for about
   half a second. Stop with roughly half a meter sticking out, let the
   bough settle, then tap **S** again to release.
3. **Walk underneath.** Jump, move right and walk back left as before.
   Compare the next full shower with the first one. Try a longer push
   to see what happens when you jump past a poorly balanced roof.

| Bare bank | With the bough overhead |
| --- | --- |
| ![Runoff hits the helmet and fills the bank tray](screenshots/spaceling-lab/bare-bank.png) | ![The same rain falls beyond the helmet and the tray stays dry](screenshots/spaceling-lab/shelter.png) |

Each ten-second cycle repeats seven seconds of rain and allows three
seconds for runoff. The gauges empty, the remaining water clears and the
suit timer resets. The wood and the spaceling stay where you left them.

- **Bank** and **Open** show how much rain reached two 40 cm trays, in
  one-milliliter drops. Water running off the bare rock can make the
  bank wetter than open ground.
- **Room to stand** checks whether an upright suit fits over the bank
  tray. A fallen bough can keep that tray dry and block the spot.
- **Suit contact** counts time steps with at least one drop inside the
  spaceling's physical capsule, including runoff after the rain stops.
  Moving through the rain counts too. The suit lets drops through so
  standing over a tray can't shelter it.

Each half of the bough is a bare, one-meter evergreen segment weighing
150 kg. The wood hinge between them can bend. The bank supports the
bough by contact alone. The water solver sees the bank and the two
moving boxes at their current poses. The rain exerts no load on the
wood and the contact timer has no effect on health.

Try a test shove just after jumping. The camera follows a high launch
and returns to the gauges when the spaceling lands. The Lab has a ceiling
12 m above the floor, well above the rain source. Repeated
shoves cannot throw the spaceling out of the scene.

### Watch the builder

The pilot first walks to the foot of the bank. **Standing test** starts
when it comes to rest there. The top line counts only the water that
reaches the suit at that spot. **Suit contact** below still includes
the trip through the rain.

If the suit gets wet, the pilot steps out, jumps onto the bough and
crosses it to reach the far end. It grips the wood, pushes it toward
the edge, lets it settle and releases it. Watch the overhang keep
growing for a moment after the pilot stops walking.

The pilot returns to the same spot. It needs ten uninterrupted seconds
without a hit, covering a full cycle of rain and runoff. A few drops in
the bank tray are fine if the suit stays dry. The pilot keeps watch and
can move the same wood again if a leak develops.

| Testing the spot | Climbing back over the bough |
| --- | --- |
| ![Runoff wets the stationary suit at the bare bank](screenshots/spaceling-lab/builder-wet.png) | ![The pilot steps on the bough to cross the bank](screenshots/spaceling-lab/builder-climb.png) |
| **Pushing from behind** | **Staying dry** |
| ![A hand grips the rear of the bough as it starts to overhang](screenshots/spaceling-lab/builder-push.png) | ![The suit stayed dry under 43 cm of cover for a whole shower](screenshots/spaceling-lab/builder-dry.png) |

The builder stops after a knockdown, a blocked exit, a stalled maneuver
or two failed attempts. Tap **J** to take over. If the pilot was holding
the wood, you still have it in hand. Tap **S** to release. Walk right to
step out into the rain. Press **K** twice for a fresh bank.

## Counterweight

Press **W** to try a bank with a step at its foot. The step forces the
spaceling to stand farther out. The branch already sticks out 76 cm and
its center is only 4 cm behind the yellow marker. How can you get more
cover without tipping it?

Tap **J** to watch the pilot solve it, or try these three visits by hand.
Press **W** between visits.

1. **Check the short roof.** Press **Space** and **D** together, hold
   right for a second to clear the branch, then walk left to the step.
   Stay still through the next full shower. Watch the runoff hit the suit.
2. **Extend the roof.** Tap **S** to grip the half log. Give the hand a
   second to settle. Hold **D** for about half a second. The log pushes
   the branch ahead as it rolls onto the back. Stop, wait a second and
   tap **S** to let go. Look for the branch center *out* beyond the lip
   and the combined center *in* over the bank. Jump right from the shelf
   as before. Landing on the far end can bring the roof down.
3. **Take it apart.** Build the same roof, stay on the shelf and grip
   the half log again. Back up with **A** for about half a second, stop
   and release. Watch the branch fall. Check **Room to stand** as well
   as the tray once the next shower starts.

| After release | With the weight pulled back |
| --- | --- |
| ![The branch center is past the lip while the combined center stays over rock](screenshots/spaceling-lab/counterweight-loaded.png) | ![The log is back on the upper shelf and the fallen branch blocks the bank](screenshots/spaceling-lab/counterweight-removed.png) |

The builder checks how far the branch must reach to cover one suit
width beyond the step. It can walk to a log out of reach, push it onto
the branch or test a roof you already built. After release the pilot
steps clear and waits for the wood to settle. It checks the support
before jumping across for the same ten-second standing test as in Rain
Shelter. If the search fails, the exit is blocked or the roof leaks, the
pilot stops. It has no safe return climb on this bank.

| Watching the runoff | After a full shower |
| --- | --- |
| ![Runoff falls just clear of the helmet during the standing test](screenshots/spaceling-lab/counterweight-dry.png) | ![Three drops reached the tray and the suit stayed dry](screenshots/spaceling-lab/counterweight-proven.png) |

### Try a diagonal brace

Push for just under half a second and release as before. If the half
log leans against the suit, step left without gripping it. Watch for
**Log braced against shelf**. The log has settled into the gap between
the rock and the branch. Both corners carry some of its weight, so the
combined center alone would tell you little about the balance.

Tap **J** from the shelf. The pilot checks that the brace holds, walks
back toward the edge if needed and jumps across without touching the log.

![The log rests diagonally on two corners while the pilot stays dry](screenshots/spaceling-lab/counterweight-braced.png)

## Missing Counterweight

Press **U** or the **left bumper**. The builder starts on its own.
Each search starts with the same short roof and no log waiting at the lip.
The cyan arrow marks the wood the pilot wants. The yellow ring shows
what the hand can reach. The first two visits take about 24 seconds each.

1. **Try the nearest piece.** The thick trunk weighs almost a tonne.
   Watch the hand strain and the red cross appear. The smaller log is
   now out of sight. The pilot remembers where it saw it and walks back.
2. **Press again to search farther away.** Both pieces start outside
   the pilot's two-meter view. It walks along the bank until it sees
   wood. Pulling the log back leaves the pilot between the log and the
   drop. Watch it let go, jump behind the log and take a fresh grip.
3. **Press a third time for a blocked path.** About four seconds in,
   the pilot backs into a trunk. Watch the cyan arrow stay on the half
   log as the pilot lets go and turns to push the trunk. It rolls into
   a notch in the rock. The pilot goes back for the same log and walks
   across on the trunk. This visit takes about 28 seconds. The next
   press starts [Build a shelter](#build-a-shelter).

Look for **Log braced against shelf** after release. The pilot steps
away so its own body cannot prop up the roof. Once it reaches the step,
watch for ten dry seconds under the branch. The open gauge keeps catching
rain while runoff from the roof lands just beyond the helmet.

| The trunk stalls | A second choice |
| --- | --- |
| ![The hand reaches 2.2 kN and the trunk stalls](screenshots/spaceling-lab/search-stall.png) | ![A red cross marks the rejected trunk and a cyan arrow points to the smaller log](screenshots/spaceling-lab/search-choice.png) |
| **A pull toward the shelf** | **After a full shower** |
| ![The pilot backs up with the half log in hand](screenshots/spaceling-lab/search-pull.png) | ![The braced log supports a meter of cover through a full standing test](screenshots/spaceling-lab/search-dry.png) |

Try taking over mid-pull with **J** or the right bumper. You keep the
grip. Tap again to hand the job back, or release with **S**. Press
**K** to return to the planet or **W** to start with a log already
lined up. The [scavenging notes](design/spaceling-scavenging.md#finding-a-missing-counterweight)
compare the first two visits with empty-handed walks. In the
[third replay](design/spaceling-scavenging.md#returning-to-the-same-log),
omitting just the grip on the trunk leaves the pilot wet.

## Build a shelter

From a fresh Lab, press **U** or the **left bumper** four times.
The fourth trial starts on a flat floor. Three pieces of wood lie
apart. Watch the gold pins appear as the builder works.

1. The pilot pegs the base to the floor, jumps over the second
   block and picks it up from the far side. Both blocks weigh 75 kg.
2. The jetpack lifts the pilot and its load. After setting the block
   down, the pilot nudges it into line and pins it to the base.
3. The pilot takes the end of a 60 kg branch. Watch it fly backward
   to lay the far end across the wall. It fits the last pin from
   inside, walks out and comes back under the roof.

The doorway test finishes about 24 seconds in. The pilot gets wet
while it works. Watch the gauges reset at 30 seconds. Over the next
full shower **Inside** and **Suit contact** should stay at zero as
**Open** fills. Lab drops drain away. [Runoff in the Clock](design/spaceling-canopy.md#three-pins)
can still flood the floor and break the joints.

To try it yourself, tap **J** or the **right bumper** to take over.
Use the grip as on the planet. Tap jump for a short hop or hold it
to fly. For a fastener, face the wood, release your grip and stand
still. Hold **I** or the **top face button** for a full second.
The hand must reach the next joint and the timber must be resting
flat. You can take over during a lift without dropping the load.
Handing control back starts a new attempt with the pieces where
you left them. The pilot can resume from a finished wall but may
stop if you have moved the stock out of position.

### Raised floor

Press **U** or the **left bumper** once more, five times from a
fresh Lab. The new piece between the wall and the long branch is a
50 cm board. The base stands a little taller to leave headroom.

Watch the pilot after the second pin goes in. It hops across the
board, then uses its boots to push it toward the wall. It leaves
about 5 cm of ground exposed at the back. The third pin goes down
through the board. Only then does the pilot fetch the roof.

Look at the open side of the shelter. The roof projects past the
edge of the board so drops can fall clear of the floor. The pilot
walks out, steps back up onto the board about 29 seconds in and
stays dry through the next two showers. The [Clock trials](design/spaceling-canopy.md#raised-floor)
measure how long the same design keeps the boots above pooled water.

To pin the floor, face the board from the open side with both boots
on the ground. Leave both ends of the board supported and hold **I**
or the **top face button** for one uninterrupted second.

### Spliced roof

Press **U** or the **left bumper** six times from a fresh Lab. Watch
the motor on the left. The pilot has a 75 kg half log on that sled
and needs a roof three times as long. The two blocks for the wall
and a spare floorboard are already lying in the yard.

1. The pilot saws three boards from the top of the log. Each one
   weighs 11.25 kg. The first pull is the longest to leave room for
   the others. The remaining 41.25 kg of wood stays on the motor.
2. The pilot crosses the yard, builds the wall and pins the spare
   floorboard. At about 31 seconds it comes back to the three cuts.
3. Look for the two gaps closing under a push from the boots. The
   pilot jumps onto the middle board and pins an end on each side.
4. At about 40 seconds the pilot takes one end and flies the whole
   33.75 kg beam to the wall. The sixth pin goes through the middle
   board. The other two boards still hang from their own joints.
5. The pilot walks out and back in. Standing on the floorboard, it
   pins the base again from inside. Look for two pins 30 cm apart
   at the foot of the wall. The pilot steps back toward the open
   end of the floorboard, keeping its helmet under cover.
6. Watch the gauges reset at 50 seconds. During each of the next
   two showers **Open** catches 94 drops, **Inside** catches none
   and the suit stays dry.

To secure the mill before sawing, take over with **J** or the
**right bumper**. Stand at the bare end, opposite the nozzle.
Face the block, free the hand and hold **I** or the **top face
button** for one second. The peg holds the block to the bank.
The motor stays clamped to the block. Release the button before
holding it again to pull the peg. Or hand control back to the
builder. It has to withdraw the peg and go around to the nozzle
before it can make the first cut.

To try the join yourself, tap **J** or the **right bumper** when the
pilot lands on the middle board. Face one end and hold **I** or
the **top face button** for a second. Turn in place with a short
tap and repeat for the other end. Each pin needs a fresh second
in reach. A slip off the middle board interrupts the work.

To brace the wall yourself, stand on the floorboard facing the
post and hold **I** again. The hand tries the wider spacing first.
If the post rocks away, the hand can start over at a spot closer
to the middle. Watch the progress indicator reset when it moves.

The Lab drains the runoff. In the
[Clock flood tests](design/spaceling-canopy.md#back-through-the-door)
the same builder has to swim clear, wait for the water to drain
and decide whether it can use the shelter in the next shower.
In a [running Clock visit](design/spaceling-house.md) the pilot
can also choose the site, gather the wall blocks and build beside
the motor. On that bank it leaves for a digit before the water
gets deep and returns to replace the ground peg.

## High ground

Press **U** or the **left bumper** seven times from a fresh Lab.
The pilot has two short boards and three open rails. The blue mark
shows where a previous flood reached, 1.35 metres above the bank.
The Lab supplies that mark and drains the rain between showers.
In the [Clock treehouse](design/spaceling-loft.md) the pilot has
to see a flood and find two branches that can carry the load.

1. Watch the pilot skip the lowest rail. It would put the floor
   under water. The pilot carries the roof to the top rail first
   and sets it a little upwind. Drops pass through the open rails.
2. The pilot lets go, drives a peg with an empty hand, recharges
   and flies back for the second board. Each load is 11.25 kg.
3. The second peg secures the floor to the middle rail. Look for
   the pilot to step onto the board. Compare **Below** and **Open**
   during the next two showers. The gauges measure runoff at the
   ground. The suit has its own check for direct hits.

To finish a fastening yourself, tap **J** or the **right bumper**
while the percentage is climbing. Hold **I** or the **top face
button** for a full second. Tap **J** again to let the pilot pick
up where you left off.

Try leaving the first board loose. Take over while the pilot is
driving the roof peg. Walk off the open end of the rail and use
short bursts of the pack to land on the bank. If the roof stayed
on the rail, try handing back control with **J** in two places.

- Beside the rack, the pilot climbs back to the roof and finishes
  the fastening before collecting the deck.
- Beside the loose deck, the pilot can
  [store it on the middle rail](design/spaceling-loft-storage.md).
  It leaves the deck loose there, climbs for the roof and comes
  back down to drive the last peg.

You can also secure the waiting deck to the bank yourself. Stand
beside the flat board nearer the rack, face it with an empty hand
and hold **I** for a second. Look for the gold peg. Release **I**
and hold it again for a full second to pull the peg. Alternatively,
leave it in and hand back control. With the roof on its rail, the
pilot can fasten the roof first, come back for the peg and fly
the original deck up to the middle rail.

Try handing back control with **J** while standing on the bank
with the roof board in hand and a partly spent pack. The pilot
keeps its grip and waits for a full charge before jumping. The
rails here are close enough for one flight. On a longer bank the
[same builder](design/spaceling-crossing.md) can land and recharge
partway across.

The boards can also trade jobs. If the roof board comes to rest
on the middle rail while the other board is still on the bank,
let go and hand the pilot control from the bank. It carries the
second board to the top rail and comes down to fit the first as
the floor. The [Clock builder](design/spaceling-loft.md#where-the-board-lands)
makes the same choice when rain interrupts the first flight.

Press **U** again to return to the first search, or **K** to return
to the planet.

## Planet diagnostics

The cyan foot marker and line show the selected physical support and its normal.
The orange indicator beside the spaceling shows gravity direction.
The yellow line names the target, shows the wood's mass and counts
involuntary releases. While holding, **Pull** shows the stronger of the
two forces along the suit axes in the last solver substep. A momentary
jerk earlier in the step can be larger than the reading.

- **Grounded/airborne:** a walkable contact beneath the body, not proximity to
  the planet or a landing sensor.
- **Support:** stable entity ID and collider part. Planet `1:0` is the circular
  surface; `1:1` and `1:2` are the two slopes.
- **Contacts:** candidate solver contacts, including ones rejected as support.
- **Relative speed:** tangential contact-point speed relative to the supporting
  body, including its rotation. In flight, this is world-frame tangential speed.
- **Gravity:** current field acceleration, which decreases with altitude.
- **Jumps/landings:** actual supported jumps and airborne-to-grounded
  transitions. The initial drop counts as a landing.
- **Air:** current airtime when airborne; previous airtime when grounded.
- **Balance:** orange is balanced, red is knocked down, yellow is recovering.
  Grounded/airborne remains independent: lying on the ground is supported, not
  necessarily balanced.
- **Recovery:** progress through the minimum supported recovery duration. At
  100%, the controller still waits for a sufficiently upright, settled pose.
- **Knockdowns/recoveries/shoves:** actual transitions and applied test impulses,
  not frames spent in a state or repeated held inputs.

## Model and scope

Each spaceling has one dynamic capsule body and collider in `engine-rapier`.
Legs, arms, and helmet are presentation. A bounded controller changes angular
velocity toward gravity-relative upright and tangential velocity toward walking
speed. Rapier alone integrates the body and resolves collisions.

Grounded movement targets speed relative to actual supporting motion. Air
control is weaker; releasing movement in flight does not brake. This is an
arcade controller, including its limited air control, not simulated limb forces.
With no gravity it retains its last up direction, but applies no upright or
movement correction; linear and angular momentum remain physical. A jump requires a fresh press
and walkable support, so walls, ceilings, and speculative distant contacts do
not allow jumps.

The hand uses a spring on each suit axis with a 2.2 kN limit per axis.
The spaceling can reach a visible point up to 0.65 m from its center,
in front of the suit. That point stays on the object as it turns. The
springs draw it toward a spot 0.40 m to the side and 0.06 m above the
suit center. Contacts remain active and rotation is free. Ground drive
eases into motion at up to 12 m/s² while gripping. The hand opens on
knockdown, loss of the target, or a reach beyond 0.76 m.

The [scavenging plan](design/spaceling-scavenging.md) describes the
load trial, the shelter results and how they apply to Clock.

## Balance and recovery

The controller compares actual velocity with the previous commanded velocity
plus the supplied gravity step. An unexpected change of at least 12 units/s,
or angular speed of at least 16 rad/s relative to support (world-frame in air),
causes knockdown. These are arcade disturbance thresholds, not measured damage
or a reconstruction of collision energy. Solver impacts are detected on the
next controller tick; a shove applied before controls is detected immediately.
Ordinary walking and jump/land cycles are regression-tested not to knock down.

While knocked down, walking, ordinary jumping, air control, and automatic upright
correction are disabled. Jump instead requests an explicit get-up attempt. The
same capsule gains ordinary contact friction (0.6, combined using
the minimum material friction) so it can physically settle. In free space,
there is no artificial angular damping or timed auto-recovery.

Recovery starts after 0.25 seconds of continuous suitable support, with
support-relative contact-point speed at most 2 units/s and relative angular
speed at most 2 rad/s. It ramps bounded upright control and ground traction over
at least 0.8 seconds, turning no faster than sqrt(g/h) rad/s, with h its
half-height: about 6.3 rad/s at 18 m/s². Faster, its center would lift off the
ground and the righting would throw it. Completion also requires upright
alignment within 0.15 radians and relative angular speed below 0.8 rad/s.
Supported movement during recovery crawls at 25% of walking speed, allowing
escape from a low roof or ledge.
Ordinary jumps remain disabled until completion; holding jump during recovery
cannot produce a buffered jump afterward.

A 0.1-second contact grace period tolerates tiny gaps while physically standing
up; progress does not advance during a gap. A valid contact handoff preserves
progress, including when mining replaces collision rectangles on the same body.
Longer gaps, removed support, loss of gravity, or another severe disturbance
interrupt automatic recovery. Removed support and loss of gravity cancel
immediately.

A fresh jump press while prone or unbalanced requests a physical get-up. It
requires gravity and real support, no severe impact, contact-relative speed at
most 4 units/s, and relative spin at most 2 rad/s. A shape sweep checks upward
clearance and a full-capsule overlap query checks the proposed upright space.
Sensors and the character's own entity are excluded; collision groups apply.
With room, a bounded lift follows the supporting body's translation and rotation
for at most 0.8 seconds while full upright correction turns the capsule. The
lift briefly counters gravity and permits the contact gap needed to stand;
upright alignment and low spin end it early. Gravity loss, support removal, or
a severe new impact cancels it. Holding the button cannot repeat it, and a
press in free flight cannot provide an extra jump. Rapier owns the entire motion
and collision response: no pose is snapped and no new collider appears.

The snapshot reports get-up attempts and the latest result (started, succeeded,
blocked, unsupported, unsettled, or no gravity). Terrain Lab displays these in
its debug HUD and shows a normal-play hint when getting up is needed.

Balanced airborne self-righting uses 15% of normal angular acceleration. The
knockdown/recovery thresholds live in `SpacelingBalanceSpec`; Rapier still owns
mass, inertia, integration, and contact response. The lab shove is a physical
impulse applied 0.3 m toward the head from the body center, sized for a
4 m/s sideways and 6 m/s outward velocity change with the default body. Rapier computes its
rotational effect from the actual lever arm and inertia.

## Fixture

The lab uses the shared gravity solver with one source-only planet and four
targets, the spaceling and three pieces of wood. The character controller
accepts any resulting gravity vector and does not know about planets.
The fixture is deterministic. The spaceling walks at 5 m/s and jumps at
8 m/s. Surface gravity is 18 m/s². The planet has a radius of 20 m and
rotates at 0.025 radians per second.

This slice does not change Spacewars ships, bots, landing, ownership, or services.
The external ship berth remains an interim mechanism; natural ship landing and
destructible terrain support are follow-ups in the
[design plan](design/spacelings.md).

## Verification

```sh
cargo test -p engine-rapier spaceling
cargo test -p scenario-spaceling-lab
cargo test -p engine-client client_scenarios::spaceling_lab
```

To retain raster geometry images for the knocked-down, recovering, and balanced
poses (HUD text is checked separately as the Slint overlay):

```sh
SPACEWARS_SPACELING_ARTIFACTS=target/spaceling-poses cargo test -p engine-client \
  knockback_frames_reach_both_renderers
```

Tests cover both walking directions and stopping, jump/release/landing,
translating and rotating support, slopes, walls/ceilings, removal of support,
zero gravity, bounded controls, malformed input, reproducible actions/restart,
and complete laps over the lab obstacles. Balance tests include mild/severe
shoves, real high-speed landings, physical tumbling and recovery, moving support,
interrupted recovery, support removal/gaps, zero-gravity momentum, and held-input
gating. The rotating-planet lab regresses shoves in both directions at multiple
locations. Get-up regressions cover both prone directions and all balance states,
strong gravity on translating/rotating support, collider replacement, low-roof
collision and crawling, held input, unsupported/zero-gravity requests, and
interruption of an active lift. Version 1 walking and jumping actions remain
readable. Version 2 adds held shove input, version 3 adds the grip button,
version 4 adds the scene switch, version 5 adds the builder toggle,
version 6 adds the counterweight button, version 7 adds the search
button and version 8 adds the fastening control. Observation version 10 includes the search layout, selected piece,
last sightings and failed attempts alongside the version 8 hand, scene,
wood, pilot and bank readings. Version 11 includes construction. During
a live visit, `spacewars-cli status` reports the layout and builder stage.
In Spliced roof, watch `shelter_planks` rise to three, then
`shelter_beam` and finally `shelter_roof` turn true.
In High ground, check `shelter_roof`, then `shelter_deck`, then
`shelter_stage=Inside`. Watch `shelter_wet_ticks` for contact
with rain in the current cycle.
During retrieval it also reports
the search step and how many pieces the pilot saw and rejected.

Shelter tests use the ordinary controls to build, enter, leave and dismantle
a shelter. They also check a collapse, the water budget across showers, and
replay after switching scenes with a grip active. A second lab replays
the builder's walk, jump, grip and fastening inputs with the builder off. The test
compares the pilot, grip, wood and contact readings at every tick.

The real-client functional workflow covers launcher selection, both renderers,
pause, restart, return, and relaunch. It captures screenshots; use an existing
display or the [Xvfb workflow](functional-tests.md):

```sh
SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 cargo test -p engine-client \
  --test ui_control_functional spaceling_lab -- --ignored --test-threads=1
```

No crowd-scale performance claim is made from this one-spaceling fixture.
Population scaling, dynamic-support reactions, stair handling, jump buffering,
coyote time, physical limbs, NPCs, and ship entry/exit need separate work.
