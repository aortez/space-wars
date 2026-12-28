# Spacewars Terrain

`spacewars-terrain` now runs the shared Expedition gameplay loop on one
radius-60 destructible material planet. It replaces the old launcher fixture's
external landing pad, berth capture and repair service. Select it in the launcher
or run:

```sh
cargo run -p engine-client -- --scenario spacewars-terrain --seed 42
```

Choose **1 or 2 players** in Settings. Each seat has its own ship, spaceling,
controls, camera and minimap. The first integration uses a controlled spinning
planet with the accepted surface gravity tuning; generated-world expansion and
ordinary-game bot adaptation remain separate work.

## Playing

Land rear-first on both feet, exit, then stand still for three seconds to raise
a flag at the spaceling's ground contact and claim the planet. To replace an
opponent's flag, approach within three world units, lower it for three seconds,
then raise yours for another three. A distant defender cannot contest an
existing flag. The shared [Expedition rules](surface-expedition.md) govern
movement, contests, loss and recovery.

| Action | Modern gamepad (Xbox labels) | Player 1 keyboard | Player 2 keyboard |
| --- | --- | --- | --- |
| Turn aboard / walk on foot | Left stick or d-pad left/right | A / D | Numpad 4 / 6 |
| Thrust aboard / jump or get up on foot | A (bottom face) | Space | Numpad 8 |
| Exit / board the landed assigned vehicle | B (east face) | X | Numpad 2 |
| Brake aboard / tap to grip, release, [collect](spacewars-match.md#collect-a-grass-seed) or [plant a seed](spacewars-match.md#plant-grass) on foot | D-pad down | S | Numpad 5 |
| Lift a tipped, grounded pod | A + d-pad down | Space + S | Numpad 8 + 5 |
| Swept-wing cruise (release to open) | Hold RB | J | PageDown aboard |
| Aim mining beam on foot | Right stick | Arrows (left/right also walk) | Facing direction |
| Mine | RT or LB | E | End |
| Cycle cut size | Y (top face) | T | PageDown |
| Deliberate ship-loss drill | Hold A+B+Down for 3s | Space+X+S | Numpad 8+2+5 |
| Light asteroid strike | X (west face) | K | Home |
| Heavy asteroid strike | RB + X | J + K | PageDown + Home |
| Pause / restart menu | Start | Esc | Esc |

Mining has three cut sizes: one cell, radius one (up to five cells), and radius
three (up to 29 cells). Cells are one world unit wide. Each pulse applies 100
work, at most once every eight ticks, over an eight-unit beam range. Rock breaks
in one pulse; intact ore takes two. The first physical obstruction stops the
beam, including ships, other pilots and detached material. Mining removes
material without adding inventory or economic credit in this slice. Ship
weapons remain disabled in this Expedition mode.

Release controls after transfers. Mining has its own release gate, so holding
its trigger while exiting cannot immediately excavate under the spaceling.
The small two-button controller can still fly, walk, board and recover; mining
uses the additional controls of a modern pad or keyboard.

Impact controls spawn a real asteroid toward the assigned full ship, including
an empty parked ship. One press calls one rock, with a three-second cooldown.
See [damage and recovery AI](material-recovery-ai.md) for the controlled tuning
and the `spacewars-terrain-recovery` demonstration, where P2 handles ship loss,
pod landing, rebuilding and departure autonomously.

Choose `spacewars-terrain-combat` for P1 versus the combat bot, or
`spacewars-terrain-duel` to watch two bots. These enable forward laser and cannon
weapons aboard and reuse the same on-foot mining and recovery loop. See
[Material combat V4](material-combat-ai.md) for controls and validation. Launcher
Settings also offers **Bot mission: Capture** for a
[cover-aware landing, claim and departure attempt](tactical-surface-sorties.md).
**Asteroid arrivals** and **Asteroid strength** add a seeded stream of natural
impacts, with Off retaining the previous setup. See
[pod recovery and asteroid pressure](asteroid-pressure.md) for the settings and
validation. The pod recovery lift lasts at most 1.5 seconds; release the chord
before trying again and use normal turning to stand the pod upright.

The existing combat, travel, arena and main Space-Wars settings now include an
optional [Loose dirt trial](shared-loose-terrain.md): cannon and natural asteroid
impacts transfer broken cells into conserved physical grains. It defaults to
Off while settling/deposition and the population fallback are developed.

## Clear a blocked hatch

Enable **Show all** in the launcher and choose **Space-Wars Grip**. Or start
the single-player exercise directly.

```sh
cargo run -p engine-client -- --scenario spacewars-grip --seed 42
```

A 75 kg beam lies across the near entrance of a landed ship. Try boarding
first. The other entrance is open, but too far away.

1. Face the amber dot on the end of the beam. Tap **D-pad Down** or **S**.
2. Give the beam a short tug to the right. A quarter second on the D-pad
   or keyboard is enough. The pilot backs up, keeping hold of the same
   end. Stop when the cyan chevron appears.
3. When **Ready to board** appears, press **B** or **X**. Boarding opens
   the hand, so the pilot can hold the entrance clear until the last moment.
   To set the beam down first, tap **D-pad Down** or **S** again. If you're
   out of reach, step toward the chevron and stand still before boarding.
4. Hold **A** or **Space** to lift off. The beam stays on the planet.

| Take hold of one end | Hold the entrance open |
| --- | --- |
| ![The pilot grips the beam across the boarding site.](screenshots/spacewars/hatch-grip.png) | ![A cyan chevron marks the clear floor between the ship and the beam.](screenshots/spacewars/hatch-clear.png) |

The exercise has a close camera, no flag capture and its own prompts.
Matches keep their usual starts. On foot, either player can grip loose
grains or detached terrain within reach. Attached ground, ships and other
pilots are out of bounds for the hand. Player 1's down arrow still aims
the mining beam.

If the load stalls, try approaching from another side. If the pilot
loses footing, get back on the ground before trying again. A slip opens
the hand, as does a knockdown or the removal of a loose piece. Release
the button and tap again for another attempt. See
[how the hand measures progress](design/spaceling-scavenging.md#can-the-pilot-move-it).

## Watch a pilot find a way back

Choose **Show all** and **Space-Wars Return** in the launcher. In each
trial the pilot has to get back aboard the ship and take off.

```sh
cargo run -p engine-client -- --scenario spacewars-return --seed 42
```

Watch the amber dot when the first pull stalls. The pilot lets go, turns
toward the short log and pushes it aside. Then it comes back for the same
beam. With the heavy rock, the pilot tries a pull and uses the jetpack to
reach the far hatch. With a free entrance it leaves the wood alone.

| Making room to pull the beam | Reaching the far hatch |
| --- | --- |
| ![The pilot turns right to push the short log away from the beam.](screenshots/spacewars/return-log.png) | ![The pilot flies over the ship toward the cyan marker on the left. The rock stays on the right.](screenshots/spacewars/return-crossing.png) |

The four trials repeat. Use **A/D** or **D-pad left/right** to change
trials, **Space** or **gamepad A** to replay one, and **Esc** or **Start**
to pause. Hand work plays at one-third speed so you can see the changes
of grip. The physics and the pilot still take one step together at 60 Hz
of simulation time.

To try the single beam yourself, choose [Space-Wars Grip](#clear-a-blocked-hatch).
See [how the pilot decides what to move](design/spaceling-scavenging.md#one-job-four-starts)
for the match comparison.

## Destruction, flags and recovery

The flag is currently the only owned object on a planet. Removing or detaching
its supporting material removes the flag and neutralizes the retained planet.
It never awards ownership to the attacker. An owner can also lose their claim
by mining beneath their own flag. Claiming again requires the ordinary on-foot
hold, and loss of ownership interrupts unfinished rebuilding. A detached flag
footing cannot carry ownership onto a fragment.

Flags follow their actual planet-local contact point and normal. Unchanged
material footing survives harmless collider remeshing. Shape-identical,
durability-only edits preserve collider handles and physical contacts. After a
structural edit, hatch/placement queries wait until the normal physics step has
updated spatial indexing. Previously earned landing time survives only when
both sampled foot contacts still have material support; fresh solver contacts
must then pass the normal landing gates. There is no extra physics step or
gravity solve.

A ship or pod must genuinely settle before transfer. The hatch queries surviving
ground beside the real hull, checking one cell either side of a missed central
probe, and checks capsule clearance; a mined-out floor or
blocked hatch can make exit unavailable. Jump can request the existing physical
get-up maneuver when prone. A fresh get-up request during a structural edit waits
for valid clearance queries while the button remains held; releasing cancels it.
Already-held buttons never become new presses because terrain changes.

Occupied ship loss leaves the same pilot in an escape pod. Empty ship loss
preserves the on-foot pilot. Stand supported and still on owned material for
eight seconds to rebuild. Nearby placement uses bounded ground rays and hull
clearance, and the replacement must settle before boarding. The combined mode
has no repair terminal, rover construction or legacy pad services.

## Combined verification

The dedicated action-driven runner performs land → exit → claim → excavate the
flag footing → reclaim → lose ship → rebuild → board → depart, then continues
sampling material conservation, finite motion and body/collider health for up
to three minutes. It writes phase transitions, per-second audits and full-step
wall timings in `report.json`; timings exclude report generation and rendering.

```sh
cargo test --locked -p scenario-spacewars surface_sortie::material
cargo run --locked --release -p scenario-spacewars --example surface_material_soak -- \
  --seconds 180 --players 2 --seat 1 --seed 42 --out /tmp/surface-material-soak
```

`--seat` selects the scripted pilot; the other ship remains independently
simulated. This runner exercises gameplay through actions, without teleporting
actors or directly setting ownership. Separate regression tests cover same-tick
support removal, detached footing, contested players, paused edits, held input,
recovery interruption, and cloned continuation through queued damage.

## Physical bases in the material match

### Construction, capture and rebuilding (#244)

In a normal match, claim a planet to start a base. The flag must finish
rising after the last opposing surface force has cleared. A contested or
abandoned attempt starts nothing. The first clear site gets a physical
scaffold. It needs 30 seconds of usable support while the planet is owned.
There is no build command or resource cost. The HUD shows the local planet's
base owner, progress or reason for waiting. The amber bar follows the
scaffold roof as the frame moves. The number above the structure and the
HUD's **Integrity** line show structural health, including during construction.

The planet keeps one slot. Lowering a flag leaves the old owner in charge
until the flag is down. The neutral interval that follows pauses work and
services. Losing the flag's footing also makes the planet neutral. A new
claim gives the survivor to the claimant with its original ID, pose, elapsed
work and damage. A finished base can operate immediately for the new owner
if it still has usable support. An overturned base keeps its slot even if
it never rights itself.

Each advancing step follows the same order.

1. Apply queued terrain edits and check flag footings. Resolve transfers
   and set the door contacts for each pilot. Step the physical world,
   including support, damage, destruction and wreckage. Pilot death ends
   the round before new claims or construction can proceed.
2. Free the places of destroyed ground actors, then advance existing
   tank assemblies. A tank that finishes joins the planet-wide surface
   force check before claims resolve. Run ship recovery and mining.
   Neither uses the base as a prerequisite.
3. Record losses and ownership changes. Transfer surviving unfinished
   tanks with the committed flag. A destroyed base leaves its slot
   empty for the rest of the tick. Only an owned planet can request another
   site. A surviving scaffold gains the step's duration only when ownership
   was continuous and support is usable at the end of the step.
4. At full time, check the six existing solids for intrusions, allowing
   1 cm of contact skin. An obstruction holds the scaffold at full time
   until clear. A pilot standing in the open room can stay there. Completion
   changes only the finish and operating eligibility.
5. Advance pending site searches. A new body starts with full integrity,
   zero progress and empty stores.
6. Credit local production. Check the pilot's final position and spend
   local energy for healing. In matches with tank production enabled,
   check for new purchases now. Time-limit scoring comes last.

Read `state.base_project(planet)` or the corresponding claim's `base` field
for ownership, ID, progress, support, integrity and phase.
`operational_for(player)` requires a completed, usable base and that player
as its current owner. `state.base_events()` reports starts, ownership changes,
completions and losses on the last advancing step. A pause preserves that
step. A fresh match clears all projects, searches, elapsed time and events.

The normal match and its garrisoned layout enable base construction and
[paid tank production](#normal-match-tank-production-233) at setup.
Historical trials and frozen comparison worlds keep explicit placement.
An eligible material match can opt in at setup with
`enable_base_construction(duration)`. Only manual fixtures may call
`request_base`, `cancel_base_request`, `complete_base` and `retire_base`.
The old three-cell berth below and the circular outpost have separate rules.

Run the construction tests and the two garrison matches together with

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib tests::bases::construction garrison_match
```

In the seed 2 match the first pilot disembarks and claims the starting
planet. The same scaffold becomes operational on its 1,800th eligible
step at 60 Hz. In seed 42 the direction of gravity changes enough for the
frame to exceed the tilt limit after 15.15 seconds of work. The clock
stops and the original frame keeps the slot. Separate fixtures remove
the ground, remove the flag footing or destroy the scaffold on the step
when construction would otherwise finish.

### Local energy and minerals (#245)

Each physical base carries two stores. A working base supplies one unit of
energy and one unit of minerals per simulated second. Each store holds 100
units. These are gameplay quantities. The defaults live in
`scenarios/spacewars/src/bases/stores.rs`. The generator works in darkness
without fuel. Mineral income costs no energy and leaves the material field,
ore and loose grains alone. Physical mining remains separate.

The HUD shows whole units available, capacity and income for the local
planet. A full store stops independently. Spending opens room for future
income at the normal rate. An unfinished, neutral, tilted or unsupported
structure earns nothing. It keeps what it had. Construction and capture
finish at a step boundary, so the interval that ended there earns nothing.
A base regaining usable support resumes on the first eligible step. Paused
and full intervals never build up credit.

The claim's `base.stores` reports the precise balances, capacities, current
rates and lifetime credits and spending. Read the base phase for the reason
both stores have paused. A consumer calls
`state.spend_base_resource(id, player, resource, requested)` with the live
ID from this match. It may use only the amount returned. An empty store
pays zero. An invalid request, stale ID, wrong owner, inactive base or
finished match returns `None`. Ship and pod rebuilding remain free.

Claims preserve the same ledger. Destruction discards it once and records
the final balances in `BaseLoss::lost`. There is no transfer to debris or
to a new base. For each resource, all credits equal spending plus the amount
still stored, or spending plus the final loss after destruction.

The ledger counts billionths of a unit. At the default rates, one simulated
nanosecond adds one increment up to capacity. Debits truncate to whole
increments. The tests allow 10⁻⁸ units for accounting through floating-point
observations. At 60 Hz, 600 steps of 16,666,667 ns give 10.0000002 units.
Both stores reach 100 after 6,000 steps. A separate fixture spends from just
one full store and checks the very next credit.

### Owner entry and pilot healing (#246)

Walk up either ramp into your finished base. Once the whole pilot is
inside, healing starts automatically. Walk out either way. The HUD shows
the owner, entry or service status, the pilot's health and the local
energy balance. Each player's planet claim includes a `service` field
for a live base. It reports `can_enter`, `inside`, `status` and the health
restored in the last advancing step.

The ramps bridge the 24 cm step from the pads to the floor. Both ramps and
both door contacts ride on the same moving frame. They only interact with
pilots and add no mass. The floor, roof and lintels stay solid for everyone.
A pilot inside a grounded room continues to count against an opposing
claim. The room grants no right to work the flag. A change of ownership or
loss of support can end service while someone is still inside. The doors
allow that pilot to leave and close behind the trailing edge of the capsule.

The room test transforms both ends of the pilot's capsule into the current
base frame. It allows 2.5 cm of resting penetration into the floor. A pilot
on the roof or partly through a door receives no healing. A living owner
inside an operational base recovers up to 5 health per simulated second,
at 1 local energy per health point. The last payment is limited by missing
health and available energy. A generator feeding an empty battery can
sustain 1 health per second. Partial structural damage does not interrupt
service. A nonlethal hit can be followed by paid healing on the same step.
Death ends the round before any payment.

Healing preserves the pilot's identity and uses the existing 100-point
health pool. It never spends minerals or repairs the base or ship. The
historical outpost trials retain their independent landed-ship repair rules.

### Physical placement and support (#242)

Read `state.base_search(planet)` while placement waits. Once the scaffold
appears, `state.base(planet)` reports the live pose, velocity, ID, finish,
support, settling time, elapsed construction time and integrity.

Each request tries four bearings per tick, starting beside the current flag
and alternating sides. With no flag it starts around the planet's local +X
axis. After 128 attempts it waits 60 ticks. A changed flag or field revision
restarts the search. For each candidate, fresh rays fit the pads to retained
material and check the full width at 0.225 m intervals. A final clearance
test checks the proposed footings, room, roof and 0.1 m
above the roof against current solids. Admission leaves 0.025 m under the
pads for settling. It never edits the site or moves an occupant.

One dynamic body carries six rectangles at 2.4 tonnes per square metre.
The 2.7 m by 1.8 m shell is three pilot heights wide and two high. Openings
at both ends leave 1.16 m for the 0.9 m pilot. The floor, roof, lintels and
pads use the same rectangles for collision and drawing. The cutaway shows
a dim truss behind the walkable room. Amber stripes mark the scaffold.
The support test is the same throughout construction and after completion.

Gravity and the contact solver move the base after it inherits ground motion
at its center of mass. Both pads must have bottom contacts on retained home
material spanning that center along the local horizontal. Each step allows
64 contact pairs, manifolds and points in total. Exhaustion fails closed.
The upright limit is 20° from local up. Speed relative to the ground at each
contact must stay at or below 0.45 m/s and relative spin at or below 10°/s.
After 0.5 continuous seconds the base is usable. Losing a condition clears
the timer on that step.

The seed 42 block fixture cuts a one-metre layer out from under both pads
four times. The same body falls and settles again after each cut. A deeper
cut under one pad flips it onto its roof. A cut across the planet behind the
pads leaves the building resting on a real detached slab, physically supported
but ineligible for services. Run the fixtures and the separate timing check with

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::tests::bases
cargo test --locked --profile ci -p scenario-spacewars --lib paired_base_cost -- --ignored --nocapture
```

The #242 comparison predates material damage. It used Rust 1.89.0 on
a Ryzen 7 9800X3D. Each run
alternated two copies of the ordinary seed 42 match with idle seats, one with
a scaffold on planet 0. After 120 warmup ticks it measured 600 steps and
construction of the first player's 1024 × 768 view. The table gives the
median of ten runs for each statistic, in microseconds for timings.

| Measure | Empty | One scaffold |
| --- | ---: | ---: |
| Bodies / colliders at end | 10 / 144 | 11 / 150 |
| Step median | 185 | 234 |
| Step p95 | 296 | 373 |
| Step plus frame median | 253 | 304 |
| Step plus frame p95 | 399 | 483 |

Workstation load varied. Within each pair the increase in median step plus
frame time ranged from 47 to 86 µs, with a median increase of 55 µs.
Support consumed at most 19 of the 64 work units in these samples. The
comparison excludes admission, rasterization and display. It measures one
workstation fixture. Pi frame pacing remains unmeasured.

### Base integrity and destruction (#243)

All six solids share one material region and contact patch. The two
2.7 × 0.12 m beams, two 0.30 × 0.12 m pads and two 0.12 × 0.28 m lintels
cover 0.7872 m². At 1 m represented depth and 2.4 t/m³ the region and
physics body both weigh 1.88928 t. The cutaway adds no mass. The frame uses
the game's ductile hull response with stiffness 700,000 and strength 6,000,
a 0.12 m deformation depth and 0.06 m corner radius. Toughness of 225 kJ/m³
gives 177.12 kJ of capacity. This tuning lets a base survive a moderate
fall while a deep cut can destroy it.

The percentage above a live base rounds remaining integrity up to the next
whole percent. The region keeps the precise balance. Finishing a scaffold,
changing the planet's owner, losing support and settling again all preserve
it. A damaged structure can still be usable. A fall takes it out of service
immediately, even before its first impact.

The seed 42 fixture completes the settled base, waits 36 ticks and removes
successive one-metre layers together under both pads. Each row starts from
that same state. The two pads meet the ground in one episode spanning
0.600 m. Incoming work uses half the effective contact mass times the square
of the relative closing speed. Peak stress is relative to the frame's strength.

| Cut | Closing speed | Effective mass | Incoming | Peak stress | Frame work spent | Integrity |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 m | 6.26 m/s | 1.889 t | 37.02 kJ | 109% | 33.30 kJ | 81.2% |
| 4 m | 12.02 m/s | 1.889 t | 136.50 kJ | 131% | 131.10 kJ | 26.0% |
| 8 m | 16.62 m/s | 1.889 t | 260.81 kJ | 154% | 177.12 kJ | 0% |

Run the series and print the three contact records with

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib finished_base_drop_series -- --nocapture
```

Both survivors regain usable support. The initial 0.025 m clearance,
480 ticks on an orbiting and spinning
planet and five small upward bumps of 0.85 m/s cost no integrity. Steady
overload can do damage too. In the roof fixture a 30 t rock exerted 540.8 kN
across 0.0283 m, about 318% of the strength limit, costing 2.97 kJ on that tick.

The [contact adapter](design/material-contact-charges.md#spacewars-host-330)
prices incoming motion. The game applies beams, rounds and their bursts,
then contact work against the remaining balance. The ordinary ship laser
destroyed a neutral base in three consecutive hits in the 40 m fixture.
Both scaffolds and completed bases are vulnerable. The drop heights and hit
count describe these fixtures only.

`state.base_damage()` reports the work actually spent, in order, with the
base ID, tick, source and remaining integrity. At zero, `state.base_losses()`
reports the final hit, home, motion and piece count exactly once. Both lists
describe the last advancing step. The live body and its bindings go away.
A pilot inside keeps their own body and health. The wreck has no inventory
or capture role.

Up to eight triangular fragments start inside the former solids with the
frame's motion at their individual centers. Existing non-shell debris takes
priority under the material arena's 24-piece admission limit. Base wreckage
also counts against incoming asteroid slots. It can wear away or leave the
world earlier than its 30-second limit. Reconstruction needs a clear footprint
and a fresh ID. It never clears wreckage or displaces an occupant.

Repeating the paired workstation check above with damage enabled gave a
median step plus frame time of 219 µs empty and 279 µs with one settled
scaffold. In ten pairs the extra time ranged from 59 to 62 µs, with a median
of 60 µs. This includes support checks and the integrity label. Workstation
load differed between runs, so compare the two cases within each pair.

### Normal match checks (#4)

The [player guide](spacewars-match.md#build-a-base-and-heal) describes
the normal launcher entry. The HUD test starts that entry with seed 2,
two humans and the ordinary garrison. The first pilot exits the landed
ship, raises the flag and waits for the full build. Both stores start
empty and reach 2 units after another two seconds. A short jetpack flight
ends in a hard landing. The pilot walks through the right door, heals,
leaves through the left door, crosses the room again and boards the same
ship. The test uses keyboard input throughout and checks that the pilot
keeps the same identity and pays only for the health restored. It pauses
during construction and treatment, then checks a fresh start on the same
seed. The two rendering paths get the same frames at 1024 × 768, 800 × 480
and 480 × 800. At each size, the test also checks that the last word
of the match instructions is visible in the launcher and pause menu.

Run the checks from the repository root. Set `SPACEWARS_HUD_ARTIFACTS`
to a directory outside the checkout to save the pictures.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-client --bin engine-client \
  hud_visual_fixture_captures_production_ui_at_device_sizes
cargo test --locked --profile ci -p scenario-spacewars --lib -- \
  surface_sortie::tests::bases ship_recovery_keeps
cargo test --locked --profile ci -p scenario-spacewars --lib \
  paired_base_rollout_cost -- --ignored --nocapture --test-threads=1
```

The material tests also cover the following situations.

- On stepped, sloped and rounded ground, a ship on the far shore blocks
  the claim until takeoff. No site search runs during the contest.
- A captured damaged frame keeps its ID, integrity and elapsed work.
  A finished one also carries over its partial balances. An unfinished
  one has earned nothing.
- Removing a layer under the flag and both pads together drops the
  frame. The impact costs integrity even while neutral. A settled frame
  waits for the next successful claim before work or income resumes.
- A fatal landing on the final construction step ends the round before
  completion. A survivor can heal from the first income on the next step.
  A destroyed stocked base loses both balances once. A new frame can
  coexist with surviving debris and takes all 1,800 eligible steps.
- With and without a scaffold, ship recovery takes eight seconds to
  try placement. Seed 7 has room. Seed 2 needs a different spot.

### Workstation cost of two automatic bases

On a Ryzen 7 9800X3D with Rust 1.89.0 and the `ci` profile, the paired
test alternated two seed 2 matches each tick. The control kept the same
garrison, physics, flag rules and inputs with base construction disabled.
Both sides of this comparison leave tank production disabled to isolate
the cost of the bases.
Both pilots exited once both ships had settled. Each timing window covers
600 steps at 60 Hz. The first spans ticks 301–900 during construction.
The second spans ticks 2,101–2,700 with both bases generating resources
and nobody inside.

The table gives the median / p95 in microseconds. Each column reports
the median of each statistic over ten paired runs. The first set ran
alongside other builds and tests. The second used the same binary under
lighter load. The views include both 512 × 768 world frames, both
minimaps and both HUD readouts. Timing excludes site admission,
rasterization, display and bot planning.

| Period | Work | Busy control | Busy with bases | Lighter control | Lighter with bases |
| --- | --- | ---: | ---: | ---: | ---: |
| Building | Step | 295 / 459 | 518 / 3,530 | 162 / 221 | 297 / 403 |
| Building | Step and views | 563 / 3,080 | 823 / 3,955 | 317 / 424 | 474 / 613 |
| Operating | Step | 305 / 771 | 524 / 2,015 | 170 / 218 | 302 / 359 |
| Operating | Step and views | 578 / 2,040 | 825 / 2,592 | 328 / 381 | 475 / 544 |

Under lighter load, adding two bases increased the median time for a
step and both views by 157 µs during construction (range 155–162 µs)
and 147 µs during operation (145–149 µs), measured within each pair.
The busier runs gave increases of 261 µs (182–272 µs) and 244 µs
(177–257 µs). **Pi timing is deferred.** Workstation timings cannot
establish device frame pacing.

Both planets admitted a frame on tick 217 and finished on tick 2,048
in all twenty runs. Each search can test at most four bearings per step,
eight across this pair. The control had 12 bodies and 47 colliders at
both window ends. The two bases raised those counts to 14 and 67.
Each added one body, six structural colliders, two gates, two ramps and
one ledger holding two balances. Support work peaked at 28 of the 64
allowed units per base per tick. At most two base events arrived in a
step.

### Physical tank assembly (#247)

With automatic production off, a fixture with an operational base can call
`state.try_assemble_tank(base_id, owner, duration)`. Success returns a
single tank ID. It identifies the build, the finished tank and any eventual
loss. A failed attempt leaves no body, joint, reservation or queued request.
The call does no accounting. It refuses requests in matches that use
[paid production](#automatic-paid-tank-jobs-248).

The [shared tank](tank-boarding.md) enters the world at full mass with its
usual armor, three bodies, three colliders and two suspension joints. Each
body inherits the ground's velocity at its center of mass and the ground's
spin once. The bare chassis holds its parking brake. Amber braces give way
to colored panels as the work strip fills. The separate health bar shows
remaining armor. Damage persists through pauses and completion.

`state.tank_snapshot(id)` exposes the phase. During assembly it includes
the original base and home planet, elapsed and required work, settling
time, support status, distance and contact work. The chassis can fall and
take hits. Pilots cannot board it. It takes no drive, aim or firing commands,
has no guard and cannot block a claim. On completion the same tank takes
the current owner's side and gets its normal guard before the shared
surface-force check. No body moves or changes shape in that transition.
A finished tank counts on its roof too. Destruction is reported once in
`state.tank_losses()` and leaves up to six ownerless pieces within the
outpost wreckage limit.

**Placement and work limits**

- Try up to eight pairs of sites, alternating sides from the nearest
  outward. Keep a pilot diameter plus 10 cm beyond the end of each ramp.
  Reach is 6.4 m, twice the 3.2 m hull length, measured from the chassis
  center to the nearest point on the base's bottom edge. The full span
  across the tires is 3.7 m.
- Fit both wheel bearings to retained ground in local gravity. Verify the
  fitted wheel positions within suspension travel and sample 13 points
  across the footprint using the tank's 60 cm step limit. Each candidate
  uses at most 17 ground rays and one occupied-space check. The usual hull
  and tire clearance checks share 131,072 traversal units across the pass.
  Fresh wreckage waits for its first physics update before a placement
  check can run.
- `state.tank_search(home)` records the last pass. Allow another pass only
  after half a second of eligible simulation time. Recompute from the
  current base, material and occupants every time.
- Require both wheels on retained home ground, an operational base and
  half a second of continuous settling in reach. Use the tank's ordinary
  support normal, 5 cm contact tolerance and stillness limits of 0.5 m/s
  and 0.2 rad/s relative to the ground. Loss of support or reach resets
  settling and preserves work. Contact traversal is capped at 128 units
  across the two wheels per step.

**Workstation checks**

The assembly tests run a claim, hit an unfinished tank with a round, push
it out of reach and bring it down hard. A second run with a longer build
compares the entire tank snapshot at activation. Only the phase differs.
A separate case cuts a slab free under both wheels. Work stops even as the
slab carries the tank. The HUD test now captures these stages during
the paid visit below.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib bases::construction::assembly
cargo test --locked --profile ci -p scenario-spacewars --lib adjacent_tank_site_survey \
  -- --ignored --nocapture --test-threads=1
```

The 90-second survey used seeds 1, 2, 7, 11, 13, 17, 31 and 42 with both
round and angular dirt. Both pilots exited once landed. Each operational
base got an explicit request for a 20-second build. Of 32 outposts, 30
admitted a tank and 26 finished. The second base on seed 17 never became
operational. On seeds 1 and 42, four unfinished tanks went down with
their original bases. The replacement bases started empty.
Successful placements took one to five candidates, 17 to 85 ground rays
and 2,121 to 4,020 clearance units. Peak support work was 27 of 128 units.

### Automatic paid tank jobs (#248)

Normal matches call `state.enable_tank_production(TankRecipe::default())`
at setup. The pilot only needs to claim a planet. Once its base is
operational, the outpost automatically saves for one tank.

- The default price is 50 minerals and 25 energy. Each base uses its own
  ledger. A living owner inside gets treatment first, even if the battery
  is empty. On the step the owner leaves or reaches full health, a purchase
  can use the remaining balances.
- A vacant outpost checks both balances before looking for a site. The
  scheduler prepares a debit in integer units of the ledger and commits it
  only when the full physical chassis enters the world. A blocked site or
  full world leaves both balances intact. The search limits above still
  apply. There is one slot per planet and no queue.
- The purchase step contributes zero work. Both wheels must settle, then
  the tank needs 20 seconds of eligible work. The base can spend its last
  energy healing a pilot during construction. No further payment is due.
  A pause preserves work and damage. Work at 100% can wait for a defender
  slot if the host has overcommitted its registry.
- The tank ID identifies the job through activation and loss. A live tank
  keeps its slot even on its roof or away from home. Removal of the actor
  releases the slot once. The earliest replacement check is the next step.
  A replacement needs a fresh payment, site and full build time. Retuning
  the recipe changes only future purchases.

Read `state.tank_production(home)` or the claim's `production` field for the
waiting reason, paid work, readiness, assigned tank or a one-step loss
report. The receipt records the original payer, base, price, duration and
start tick. The HUD shows shortages in whole units, the current obstruction
or the job's progress. `M` means minerals and `E` means energy. The ledger's
`expenses` shows how much of total spending went to healing and tank starts.
`BaseLoss::lost` includes the same breakdown and only the unspent balances
are lost with the base.

**Workstation checks**

Run the shared-world cases with the following command. The HUD test under
[normal match checks](#normal-match-checks-4) also runs a separate paid
visit on seed 36. The pilot boards the finished tank with the ordinary
interact button. The outpost keeps its assignment. The test saves
`tank-saving`, `tank-frame`, `tank-half`, `tank-active` and `tank-boarded`
views at each display size.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib \
  bases::construction::production -- --nocapture
```

- On the flat test site at 60 Hz the base saved for 3,000 steps. It paid
  on tick 3,219, first worked on tick 3,258 and activated the same tank
  on tick 4,458. Each store had credited 70.65 units. The base held 20.65
  minerals and 45.65 energy. The three bodies, three colliders and two
  joints stayed the same through activation. Saving another 50 minerals
  caused no new search.
- One ledger increment short in either store prevented any purchase or
  site search. In the treatment case, a final heal used 0.0625 energy on
  the step income brought the battery to 25. Four more steps of income
  covered the difference. With more energy, treatment and purchase
  finished on the same step. In a separate run the pilot emptied the
  battery after payment and the tank still finished while healing continued.
- After the first tank was destroyed, the second full payment brought total
  spending to 100 minerals and 50 energy. The base moved out of tolerance
  for 102 steps during the replacement. With settling and interruption the
  replacement took 1,371 steps for 20 seconds of work. Replaying the first
  loss left the second job untouched.
- In two copies of seed 2 with angular dirt, both pilots exited after
  landing. The two bases in the enabled match paid on ticks 5,050 and
  6,314. Each searched once. Tanks 2 and 3 activated on ticks 6,290 and
  7,554. The control kept its savings and had two fewer tanks.

### Tank ownership and loss (#249)

The outpost is the planet's production slot. A base body can be replaced.
The slot keeps the original receipt until the tank leaves the simulation.

| Event | Result |
| --- | --- |
| A pilot starts lowering a flag | The current owner keeps the build. A newly finished defender can still stop the last step of lowering. |
| The flag comes down or loses its footing | Work pauses immediately. The chassis keeps moving and taking damage. Its last side still colors the frame. |
| A pilot finishes raising the flag | The new owner gets the surviving unfinished chassis in place, with its damage, paid recipe and elapsed work. Settling starts from zero. |
| The base or wheels lose support, or the tank moves out of reach | Work pauses until the base is usable and the tank settles on retained home ground in reach. The same checks apply at 100% while waiting to activate. |
| The original base is destroyed before activation | Its unfinished tank breaks up where it is. The investment is lost. The next base must save for a new build. |
| A finished tank survives a base loss or a legal takeover | It keeps its allegiance and its slot, even after leaving the planet. Only the tank's own destruction or retirement frees the slot. |

The `owner` in the production observation follows the actor. It is null
during a neutral build. The receipt's `payer` never changes. A loss reports
`base_destroyed`, `tank_destroyed` or `retired` for one step. If both actors
take lethal hits together, the direct tank hit keeps its cause. Each actor
breaks up once. Outpost tanks share the base wreckage budget of 24 live
pieces and a 30-second lifetime. Wreckage can obstruct another site. It
has no mineral or energy value.

**Workstation checks**

The production command above also runs these cases at 60 Hz. The short
recipes exercise specific transitions. The normal match checks below
use the default recipe.

- In both player orders a seven-second build changed hands on tick 780
  with four seconds of work and 55.28 health. Its body motion matched a
  run where the claimant stepped away. It finished on tick 990 with the
  same damage and one payment.
- On tick 555 an activating tank held lowering at 179 of 180 steps.
  With a longer recipe the same chassis let the flag come down. A
  separate full-registry case freed the last place through a tank death
  on that very step and the waiting defender stopped the claim.
- One displaced chassis broke up on tick 452. In the clear run the new
  base paid on tick 605 and finished the three-second recipe on tick 824.
  In the other run the falling pieces tipped the new base and work paused.
- On seed 42, with a one-mineral, one-energy test price and the usual
  20-second build, the second outpost paid on tick 2,108 and lost the base
  and unfinished tank on tick 3,562. On both round and angular dirt the
  replacement was still building with empty stores at 90 seconds. The
  other outpost had finished its own tank.

### Normal match tank production (#233)

The [player guide](spacewars-match.md#let-your-base-build-a-tank) covers
the automatic sequence. The normal launcher match and material arena use
the default recipe. Training and evaluation layouts that omit the garrison
still omit the outpost economy. The government's first tank has no base,
receipt or replacement.

The local readout shows the price and required time while saving. A site
failure stays visible until the next probe. During assembly the readout
shows progress or the reason for a pause, plus the current side and armor.
When the tank finishes, its status distinguishes guarding, waiting for a
pilot to board and piloted play. A loss stays on screen for two seconds
of play, even if the next purchase is already under way. The simulation
reports that loss only on the step when it happened.

**Checks on generated planets**

In the [launcher visit](#normal-match-checks-4) on seed 36, P1 exits a
landed ship with the keyboard. The base takes one payment, the tank
passes halfway and the game pauses. It resumes with the same progress.
The guard activates before the pilot presses the transfer key again.
Boarding keeps the same pilot, tank and payment. A fresh match on that
seed starts with empty slots. The screenshots cover both seats, including
the controller name above each pilot's meters.

On seed 7 both players exit once and give no further commands. Both home
planets orbit and turn. P2 pays on tick 5,044 and P1 on 5,237. During
the overlap only the government tank appears in the bots' defender list.
P2's guard activates on tick 6,284 and P1's on 6,477. Both plan on their
own, exclude friendly pilots and ships, and block the other side's claims.
At two minutes both pilots are alive. One planet apiece gives a draw on
both dirt shapes.

The longer survey ran 10,800 steps each on seeds 2, 7, 13, 31, 11, 42,
1 and 17 with round and angular dirt. The same single exit per seat led
to **24 paid tanks in 16 matches**. All 24 finished. Eight matches
produced both tanks, six with overlapping construction. At three minutes
the other eight outposts had three bases building, two sites blocked,
one base without support and two still saving. A second run reproduced
all purchase and activation ticks, final outpost states and peak counts.
None of these visits lost a paid tank. The [loss cases](#tank-ownership-and-loss-249)
cover that path.

Across these matches the peaks were two occupied slots, three tanks
including the garrison, 11 pieces of debris, 77 bodies, 216 colliders
and six joints. At most one placement pass ran in a step in this sample.
The largest pass counts were seven candidates, 119 ground rays and 4,011
clearance work units. An unfinished chassis used at most 26 of its 128
contact checks per step. The guards made at most one plan and three sight
casts in a step. These are observed peaks. The admission, contact and
guard budgets still apply when more work coincides.

**A capture during a scripted match**

The normal launcher and the arena agreed at all 1,080 one-second samples
on seeds 0, 7 and 42, with asteroid arrivals off and at three seconds.
On seed 7 without asteroids, the three-minute score changed from 2–1
with bases alone to 1–1 with production. Both pilots were alive. P1's
first guard activated on tick 8,467. One step later P2 switched from
looking for a landing on that planet to visiting the former government
planet. P1 was still claiming it at three minutes and took it on tick
10,965, about three seconds later.

Continuing this match with both scripted players gave two different
ways to acquire a guard. P1's new outpost bought a tank on tick 15,794.
P2 lowered the flag on 16,429 and claimed the planet on 16,609. The
same tank kept its 9.97 seconds of work throughout neutrality and
finished for P2 on 17,241. That base spent 50 minerals and 25 energy
in total. Elsewhere, P2's first guard fell on 15,967. Its replacement
started on 15,968 and activated on 17,207. That base spent 100 minerals
and 50 energy. The round ended on 22,167 when P1's pilot died on impact.
The visit tests the payments and capture without prescribing a winner.

**Workstation timing**

The paired test alternates the order of two seed 7 games on each tick.
Both have the garrison, bases, income, healing and round dirt. Only the
second buys tanks. Each window covers 600 steps at 60 Hz. The table gives
the median and 95th percentile in microseconds, taking the median of each
statistic over ten pairs on a Ryzen 7 9800X3D with Rust 1.89.0 and the
`ci` profile. Views include both 512 × 768 world frames, minimaps and
HUD readouts. The probe excludes bot planning, rasterization and display.

| Period and ticks | Work | Bases only | With production |
| --- | --- | ---: | ---: |
| Saving, 3,901–4,500 | Step | 327 / 365 | 328 / 366 |
| | Step and views | 474 / 524 | 476 / 525 |
| Two builds, 5,401–6,000 | Step | 360 / 386 | 419 / 446 |
| | Step and views | 510 / 543 | 598 / 633 |
| Two guards, 6,901–7,500 | Step | 375 / 404 | 433 / 467 |
| | Step and views | 539 / 578 | 643 / 689 |

The two purchase steps fall outside the windows. Their median additional
simulation costs were 116 and 163 microseconds respectively. Bodies,
colliders and joints went from 14, 124 and 2 to 20, 130 and 6 during
assembly. Activation kept those counts. **Pi timing is deferred** while
the devices are in use. The workstation results give no Pi frame rate.

Run the tests, scripted visits, survey and one timing pair from the repository root.
Run the last command ten times to repeat the table.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p scenario-spacewars --lib bases::rollout::tanks
cargo test --locked --profile ci -p engine-client --bin engine-client -- \
  scripted_outposts_change_hands_in_a_normal_match \
  normal_match_reproduces_the_arena_in_bounded_physical_rounds \
  --ignored --nocapture --test-threads=1
cargo test --locked --profile ci -p scenario-spacewars --lib \
  normal_tank_rollout_survey -- --ignored --nocapture --test-threads=1
cargo test --locked --profile ci -p scenario-spacewars --lib \
  paired_tank_rollout_cost -- --ignored --nocapture --test-threads=1
```

## Historical terrain stress fixtures

The following cannon/rover/base descriptions and measurements refer to the
headless `SpacewarsScenario::init_terrain_fixture` and multi-planet workloads,
which retain their established configuration for regression comparisons. They
are not the current `spacewars-terrain` launcher controls or gameplay rules.
The shared material, fragmentation and bounded-gravity implementation continues
to serve both modes.

## Terrain and weapons

Fields use one-world-unit cells, 32×32 processing chunks, rock hardness 100, and
ore hardness 180. Seeded coarse ore patches avoid the collider cost of per-cell
noise. The initial occupied radius follows Spacewars' existing 0.99 collision
radius convention. Rendering and collision use the same material rectangle
cover, including all interior holes. There is one terrain collision surface
shared by ships, rovers, shells, and fragments, with friction 0.9 and restitution
0.1. The rover-only circular traction collider is removed for an opted-in planet.

A cannon hit queues a radius-six-cell circle with 160 work per affected cell.
Intact rock breaks in one hit; intact ore retains 20 durability. Work affects
occupied cells in the circle, at most 113 cells per hit. Damage is committed at
the beginning of the next positive-duration tick, before services, motion,
queries, or the solver can consume a new terrain revision.

Contact surface points are captured in the hit body's local coordinates, so
rotation, orbital movement, and CCD do not retarget the edit. Multiple rectangle
contacts from one shell produce one edit. Up to four shells receive terrain
damage work per tick, ordered by shell identity. Every contacting shell is
consumed, including budget skips; there is no delayed damage backlog. These
limits bound cannon edit work, not connectivity scans or total simulation cost.

Lasers stop at the first surviving surface and pass through completed holes.
They also hit detached terrain. This slice gives terrain damage to the cannon;
weapon balance and laser ablation remain separate policy work. Destruction
provides no mineral credit. A later mining rig can connect extraction work to
local energy and mineral storage.

All queued edits commit against their original body IDs before any connectivity
split. The largest connected component retains the planet's kinematic identity.
Other components become cropped, dynamic terrain bodies. They preserve material,
partial durability, world placement, and the parent's point velocities. Further
cannon hits can split or completely remove those bodies. Their mass and inertia
come from remaining material geometry; CCD stays enabled. They respond to the
existing Spacewars gravity sources and do not become new gravity sources.

Each material planet supplies a finite-radius spherical gravity field. Outside its
nominal radius the existing inverse-square pull is unchanged. Inside, the pull
decreases linearly to zero at the center, meeting the exterior field continuously
at the surface. Ships, rovers, debris, particles, and detached terrain all use
this shared source. This removes the singular acceleration previously exposed
by excavation; it does not clamp body speeds. The sun and ordinary circular
planets retain their established point-source fields. Enabling material terrain
also enables the bounded field; removing its last material cell retains that field.

`engine-rapier::terrain::TerrainFragment` now supplies the common fragment
creation path to both Spacewars and Terrain Lab. Material fields, edit policy,
and lifecycle ownership remain in each scenario; rendering and Rapier shapes
are derived caches. Terrain Lab retains its mining tools and bounded fragment
impact-damage policy. Spacewars' new terrain edits currently come from cannon
hits and the fixture cut.

## Base support

Three material cells under the original planet-local berth define its footing.
All three must remain in the retained planet component. A cut that removes or
detaches any footing cell disables the base at the same lifecycle boundary:

- Remove the service sensor and release any retained ship hold.
- Clear capture, healing continuity, and pod-rebuilding progress.
- Reject further service contacts and stop new rover construction.
- Hide the berth and show `Base: OFFLINE` in the fixture HUD.

Existing rovers continue as physical actors and can fall into excavations.
Ownership and the ownership ring survive loss of the base. There is no automatic
base relocation or reconstruction in this slice. Natural ship landing, movable
infrastructure, and planet-death consequences need their own gameplay policies.

## Verification and limits

For repeatable runs up to three minutes, with visual timelines and per-second
health/performance samples, see the [terrain endurance test bed](terrain-endurance.md).

```sh
cargo test --locked -p engine-rapier -p scenario-spacewars \
  -p scenario-terrain-lab -p engine-client
cargo run --locked --release -p scenario-spacewars --example spacewars_terrain_benchmark
xvfb-run -a -s "-screen 0 1280x1024x24" \
  cargo test --locked -p engine-client --test ui_control_functional terrain \
  -- --ignored --test-threads=1
```

Integration tests exercise real cannon shots, bounded simultaneous hits, rotated
CCD contacts, laser clearance and ship traversal through a complete tunnel,
rover support loss, base hold/service invalidation, final-cell cleanup, empty
planets, pause/held controls, and clone continuation across queued damage.
The two terrain launcher scenarios share real-window lifecycle and renderer
checks. The shared fragment refactor also runs the existing Terrain Lab mining,
fragmentation, and impact regression suites.

The standalone benchmark warms up for 120 ticks and samples 1,200 subsequent
ticks. It runs ordinary Spacewars weapons and produces all four normal local-play
draw lists, even for the single-planet fixture. Each case asserts total remaining
cells plus destroyed cells equals the starting material count. Draw-list timings
exclude rasterization and presentation. The Pi runs alongside its active kiosk.

Measured 2026-09-06 with Rust 1.94.1 release builds on the Pi 5 and desktop
9800X3D. Every run also asserts that all 1,321 requested simulation ticks execute,
so a game-over pause cannot produce artificially low timings. Times are in ms.

| Workload | Pi peak fragments | Pi initial cut | Pi step P95 / max | Pi four-view draw-list P95 | Desktop step P95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| One planet, ordinary cannon fire | 2 | 0.101 | 0.390 / 0.898 | 0.140 | 0.137 |
| One planet, through-tunnel and cannon fire | 1 | 1.500 | 12.786 / 20.373 | 0.199 | 3.543 |
| One planet, grid cut and cannon fire | 90 | 2.527 | 11.855 / 37.232 | 0.182 | 4.334 |
| Six material planets and normal weapons | 2 | 2.078 | 5.172 / 8.233 | 1.115 | 1.305 |

The fixture begins with 11,069 occupied cells; the six-planet case has 192,346.
The ordinary fixture, grid cut, and six-planet runs end with matching material
removal counts on desktop and Pi: 364, 2,314, and 499. The tunnel encounter
diverges physically: desktop produces nine cannon hits and 3,781 removed cells;
Pi produces six hits and 3,758. Conservation passes on both. The stress-case
maxima exceed a 16.7 ms frame budget before rasterization, so those cuts can
visibly hitch even though the normal multi-planet run has substantial headroom.

Validation: 474 tests across the client, mechanics, Spacewars, and Terrain Lab,
plus two real-window lifecycle tests. Rust 1.89 checks and formatting pass.
Clippy completes with the existing Spacewars warnings (including older test
style and the existing particle helper's argument count).

Large connectivity scans and dense contact bursts can still hitch. There is no
automatic terrain debris deletion or fragment-count cap. Scripted orbits and
planet gravity mass and source radius remain independent of the surviving
material. The existing ship radar/AI model still describes planets with nominal radii and
berths; terrain-aware navigation and service observations are required before
enabling destructible planets throughout normal bot-controlled games. Same-build
clones are tested; cross-machine physics/cascade determinism is not established.
