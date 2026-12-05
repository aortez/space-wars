# Material Lab: loading, recovery, collapse, splits, welds, hinges and weapons (#327, #328, #329, #224)

`material-lab` is the first application scenario using the bounded native
[impact-to-support path](material-impact-support.md), its
[changing-load extension](material-changing-load.md) and the
[paired-material path](material-paired-compression.md). Four cases instead
use ordinary steps: one with the [native response](material-native-response.md)
to show a [region split](material-region-split.md), two with a
[connection load](material-connection-loads.md), a weld that gives way and a
hinge that bends, and one with a [weapon source](material-sources.md), a shell
fired through moss into a plate. Select
**Show all scenarios** in the launcher, choose **Material Lab**, then start.
Direct launch:

```sh
cargo run -p engine-client --profile ci -- --scenario material-lab
```

The lab starts paused. Up/down selects a control; Space or the gamepad bottom
face activates it. The controls are Run/Pause, Single step, Restart case, Next
case, Save, Load, Release load (0), Apply light load (1850) and Apply heavy load
(14800). Esc/Start opens the ordinary host pause menu. R restarts
the lab with its default case. The scene renders through both vector and raster
paths. It uses a labelled schematic with normal displacement magnified 20x;
the displayed time, velocity, work, remaining capacity and permanent indentation
come from the physical history.

Next case walks the five load-controlled platen cases, the two
[free-pair collisions](#free-pair-collisions), then the
[collapsing support](#collapsing-support), [paired collapse](#paired-collapse),
[split and rebuild](#split-and-rebuild),
[branch gives way](#branch-gives-way),
[shell through moss](#shell-through-moss) and
[branch bends](#branch-bends), for thirteen cases in total.

## Platen cases and playback

The five load-controlled cases use a mass-37 ideal rigid platen, a fixed full-face wood layer,
section/deformation depth 1, represented volume 20 and initial remaining capacity
2200. The physical frame is turned exactly 270 degrees so gravity points down.
This is the full capacity of the reference wood material (`toughness 110 * volume 20`).
No prior damage or plastic indentation is imported.

The platen, the bodies and the loads of every wood case are 1.85 times what
they were before wood was made 1.85 times as stiff and about 1.83 times as
strong for trees at the world's gravity (#894), so each case moves and yields
as it did. The armor in Wood meets armor is unchanged, so that case keeps its
masses.

| Case | Initial weight | Initial gap | Observation window |
| --- | ---: | ---: | ---: |
| Elastic bounce | 1850 | 1/64 | 512 steps (0.125 s) |
| Yield, rebound & return (default) | 1850 | 1/16 | 716 steps (0.1748046875 s) |
| Yield & continuing support | 7400 | 1/64 | 512 steps (0.125 s) |
| Overloaded support | 14800 | 1/64 | 272 steps (0.06640625 s) |
| Load, release & return | 14800 | 1/64 | First return, or at most 768 steps (0.1875 s) |

In **Load, release & return**, choose Run. At step 128 (0.03125 s), the lab pauses
with yielded wood. Choose Release load, then Run to watch elastic recovery.
It pauses again when the platen separates. Choose Apply light load, then Run;
the case completes at the next impact on the permanently indented surface.
The on-screen prompt guides these checkpoints. Single step can inspect each
interval. Resuming without following a prompt still advances the actual chosen
force; it may reach a native limit rather than complete the guided return.

All five platen cases accept the three load controls after their first physical step.
A load command pauses playback and changes only the force; it does not add a
tick, reset velocity, repair wood or allocate a second impact budget. Subsequent
Run/Single step uses the new load. Up to 32 actual changes are allowed, including
several while paused. Selecting the current load is a no-op. Restart begins a
fresh run with its initial load; a completed or refused run cannot accept changes.

One 60 Hz display update advances physical time by exactly 1/4096 s, approximately
68 times slower than real time. Single step advances one such update. Pausing or
saving does not call the ordinary physics stepper or reset the continuation.
The demo ends visibly at the case's observation window; this is not static
settlement. A native refusal also stops playback and retains the last valid
physical state, with its reason visible. Restart explicitly creates a new run.
The underlying error allowances and supported scene restrictions are unchanged.

The cyan platen compresses the brown layer. The grey line marks its original
surface and the amber line its permanently indented surface. Both lines pass
behind the platen and show past its ends while covered. The contact history
shows Impact, Support and Separation observations. Contact numbers are local
ordinals for presentation; native episode identities remain in the physics save.
Damage work, viscous loss and recovered elastic energy remain distinct. The
display shows the applied load, change count, gravity work and gravity impulse;
the downward force arrow disappears on release. Gravity work integrates each
load over its own displacement, including negative work on upward motion.

## Free-pair collisions

Two cases put finite material on both bodies. Both bodies are free and
rotation-locked, meet along a horizontal normal with no external force, and
start 1/16 apart. Each carries its own full-face layer with section/deformation
depth 1 and represented volume 20, at the full capacity of its reference material
(`toughness * 20`: 2200 for wood, 200000 for armor).

| Case | Body A | Body B | Observation window |
| --- | --- | --- | ---: |
| Wood strikes wood | wood, mass 37, velocity +6 | wood, mass 74, at rest | 352 steps (0.0859375 s) |
| Wood meets armor | wood, mass 80, velocity +2 | armor, mass 80, velocity -2 | 512 steps (0.125 s) |

In **Wood strikes wood** the bodies touch from step 43 to step 152. Body A is
thrown back at 0.427 and body B leaves at 3.214. The two equal layers yield
equally although the masses differ: each keeps a permanent set of 0.00922 and
has 2098.54 of its 2200 capacity left, after 101.46 of damage work and 38.78 of
viscous loss.

In **Wood meets armor** the bodies touch from step 64 to step 171, and both
reverse to 1.105. Only the wood yields: it keeps a set of 0.01364 and has 2049.96
capacity left, after 150.04 of damage work and 72.28 of viscous loss. The armor
flexes, returns its elastic energy and keeps all of its capacity.

The schematic draws both bodies. Each block shortens at its contact face by its
own layer's deformation; a grey line marks the face's original position on the
body and an amber line its permanent set. The arrow over a body shows its
velocity, scaled to the fastest body at the start of the case. The phase reads
Approach, Impact, Compression, Rebound or Separated.

The table gives one column per body: velocity, momentum, motion energy, deformation,
permanent set, elastic energy, damage work, viscous loss and capacity left, with
a bar for each body's remaining share of its own capacity. Deformation is the
layer's present compression; after separation it equals the permanent set.

**Shared energy** is one ledger for the pair. A bar splits the initial motion
energy into the motion of both bodies, damage work, elastic energy and viscous
loss, with the figures beside it. The numerical defect is the energy and
capacity-charge defect the solver retains; it is never material damage. Those
five lines sum to the initial motion energy shown under them, and the momentum
of the pair stays at its initial value.

Run/Pause, Single step, Restart case, Save and Load work as in the platen cases.
The three load controls pause playback and refuse with a message, because this
solver path admits no external force.

Armor decides the masses of the second case. Its viscosity sets the solver's
internal time step, and every internal solve spends part of fixed error
allowances that nothing renews. Lighter pairs need more solves per displayed
step and run out soon after separation; some unequal masses run out before it.
Mass 80, the largest the solver admits, needs two solves per displayed step, and
the run ends with under a third of any allowance used. The wood pair uses two
thirds of one.
If a free pair reaches a numerical allowance, playback stops with “Numerical
accuracy limit reached” and retains the last valid state.

## Collapsing support

**Support gives way** demonstrates the opt-in
[support-failure path](material-support-failure.md). Its wood layer has represented
volume 2 and starts with its full capacity of 220. The mass-37 platen falls from
a gap of 1/64 under a fixed load of 14800. The case completes after 144 steps
(0.03515625 s), within the original motion and numerical limits.

Run pauses automatically when the layer collapses. Capacity is zero, the phase
reads Collapsed, and contact history records the end of support and one Collapse.
The display adds **Collapse loss**, comprising the released elastic store and
any plastic work beyond the final capacity charge. This energy is dissipated;
it does not become another impulse or additional material damage.

Run again continues the platen's fall under gravity with no supporting reaction.
The failed layer is drawn dimly at its collapse position while the platen moves
through its envelope. Permanent set, damage and the failure observation stay
fixed. Pause, Single step and Save/Load work before and after collapse. The three
load controls refuse with a message because this mode uses constant gravity.

## Paired collapse

**Wood pair gives way** uses the same initial motion as Wood strikes wood:
mass-37 body A approaches mass-74 body B at speed 6 from a gap of 1/16. Both
layers start undamaged. A has represented volume 0.5 and capacity 55; B retains
volume 20 and capacity 2200. Both keep section/deformation depth 1. The case
uses the native [paired-collapse policy](material-support-failure.md#two-finite-material-layers).

The lab pauses at step 75 (0.018310546875 s), when A exhausts its capacity.
The phase reads Collapsed, A is dimmed and labelled failed, and contact history
records Contact ended and Collapse. B retains 2144.95 capacity after 55.05 of
damage work. Both layers keep their boundary deformation and permanent set;
neither takes further damage. B remains intact even though the shared contact
path no longer carries force.

The shared energy ledger adds **Collapse loss**: 81.76 of released elastic storage
from each layer, plus about 0.05 of plastic work beyond A's final charge. The
total is about 163.57. B's elastic release counts even though B does not fail.
This dissipation adds no impulse and consumes no further surviving capacity.

Run resumes with A coasting at about +4.043 and B at +0.978. Their schematic
envelopes overlap as they move through the failed contact. The run completes at
step 192 (0.046875 s), after about 29 ms of coasting, inside the native motion
window and numerical allowances. It does not extend those limits or demonstrate
fragment motion. Save/Load and Single step preserve the failure, both materials
and exact continuation before and after collapse. The load controls remain
unavailable for a free pair; Restart restores both layers to full capacity.

## Split and rebuild

**Wood split & rebuilt** shows that splitting struck wood, moving it to another
body and striking it again all keep its damage. A split or transfer ends a
bounded run for good, like [other external edits](material-region-split.md#refusals-and-runs),
so this case steps the world normally with the opt-in native response.

A free armor striker of mass 3.7 approaches a fixed wood block, volume 20 and
capacity 2200, at speed 16 from 1/16 away. Each step moves it 1/256, farther
than the solver's contact prediction distance, so it touches the wood exactly
at step 16. A slower striker would meet a speculative contact first, which the
response refuses while the solver brakes the striker. The strike is one impulse
at first touch: it charges the wood 457.78, and the striker leaves at 2.774.
The contact ends after capture's 1/60 s separation grace, and the lab pauses at
step 86 (0.02099609375 s) with 1742.22 left.

Each Run then makes one edit at the start of the next step and pauses again:

1. **Split.** The back quarter of the volume goes to a fragment, a new fixed
   body set 0.25 behind the wood. The wood keeps 1306.67 of its new capacity of
   1650 and the fragment holds 435.56 of 550, together exactly the 1742.22: both
   parts keep the integrity the strike left. The wood's collider shrinks to its
   front three quarters, so its struck face stays where it was. Each part's
   section deforms only as deep as the part reaches behind that face: 0.75 and
   0.25.
2. **Rebuild.** The kept wood moves to a replacement body of the same shape,
   body 4. The lab binds the new collider and only then removes body 2, whose
   removal would otherwise retire the region with its balance. The balance stays
   1306.67.
3. **Strike again.** The striker returns to its start and is launched again.
   The second strike charges the damaged wood 457.50 and leaves 849.17. The run
   completes at step 174 (0.04248046875 s), when that contact ends. The fragment
   keeps its 435.56 throughout.

The schematic magnifies the striker's motion 20x and draws the wood and the
fragment to scale. One column per block gives its body, velocity, volume,
capacity and capacity left, with a bar for each block's remaining share of its
own capacity. **Wood balance** lists where the wood's capacity went: each
strike, the split's two parts and their sum, and the move. Contact history
records the split and the rebuild beside the contacts, and the status line names
the next edit at each pause. The load controls refuse with a message. Pause,
Single step and Save/Load work at every stage; Restart returns to the undamaged
wood.

## Branch gives way

**Branch gives way** shows a [connection load](material-connection-loads.md): a
weld holds a safe load for nothing, drains under an overload and severs. The
case steps the world normally under gravity 400. Ordinary steps refuse the
native response while any joint exists, so this world has no loading regions;
its material is the weld's.

A fixed trunk holds a wood branch welded by its end to the trunk's side. The
branch is four units long and half a unit high, with mass 37. A 37-mass weight
rests on it with its center 3.5 out. The load controls set the weight's gravity
scale, so Release load, Apply light load and Apply heavy load give it a weight
of 0, 1850 and 14800 without changing its mass or contacts. The weld's beam is
wood with the branch's height and length and a represented depth of 256. That
puts its safe moment at 58667, just under twice the moment of the branch's
own weight, and its capacity at 56320 (`toughness 110 * volume 512`).

The case starts under the light load. The root carries the branch's weight at
its center and the weight's at its reach, a moment of 36075 and a utilization
of 0.62. From the eighth step the weld reads that moment within 0.06% and the
shear within 0.16%, and it charges exactly nothing. The lab pauses at step 128
(0.03125 s).

Choose Apply heavy load, then Run. The moment rises to 81400 and the
utilization to 1.388. The weight takes a few steps to settle onto the branch;
from the seventh step after the change, each step charges the law's 355.21
within 0.34%. The weld severs at step 288 (0.0703125 s), 160 steps later:
158.55 steps of the steady charge, plus the settling. The lab pauses with no
capacity left, the phase reads Falling, and the history records Severed. Run
then lets the branch fall with the weight. The run completes 384 steps later,
at step 672 (0.1640625 s), when the branch has dropped 1.76, as in free
fall.

The schematic draws the trunk, the branch and the weight to scale. The weld
across the root section is cyan while it holds, amber while an overload drains
it and grey once it has severed, and an arrow over the weight shows its load.
The table gives the root moment, the safe moment, the utilization, the shear,
the capacity left, the work charged, the last step's charge, the time to
failure and the branch's drop. Bars show the moment against the safe moment
and the capacity left. Time to failure is the capacity left over the last
step's charge, in seconds. Once the weight has settled it names the severing
step to within 0.84 of a step, and while the load is safe it reads "never at
this load".

Lifting the load partway through an overload stops the drain. The capacity
spent stays spent, and the heavy load resumes the drain where it stopped. A
weld relieved after 60 overloaded steps severs after 161 in all, one more than
an unbroken overload, because the weight settles again. The load controls work
after the first step, with up to 32 changes, as in the platen cases. A severed
weld takes no more load. Pause, Single step and Save/Load work throughout, and
Restart returns to an undamaged weld. The run ends at the case's 1024-step
window if the weld never severs.

## Branch bends

**Branch bends** shows a
[connection that bends](material-connection-loads.md#connections-that-bend):
the trunk, branch and weight of Branch gives way, with the branch on a hinge
rather than a weld. The hinge's spring has the law's bending stiffness for its
beam, so the branch sags under its load and springs back when the load is
lifted, and an overload still drains the hinge until it severs.

Its steps are 1/240 s where the lab's other cases take 1/4096 s, so each
displayed update shows a quarter of real time rather than about a 68th, and the
branch's three or so swings a second play at a little under one. The finer step
also keeps the solver's give small. Under the lab's gravity of 400, the solver
leaves each joint a steady give of about the gravity times a substep squared.
Stepped in real time, at 1/60 s, the fastened weight sat 0.006 below where it
was fastened and the branch hung about 1% past its balance. At 1/240 s the
weight sits 0.0004 low, and once the swing has died down the branch hangs
within 0.02% of its balance.

The hinge's beam is the weld's with a represented depth of 320 rather than
256. That puts its safe moment at 73333, just under two and a half times the
moment of the branch's own weight, its capacity at 70400 (`toughness 110 *
volume 640`) and its stiffness at 308333 per radian. Released level, a branch swings down
to nearly twice the bend it comes to rest at, so on the weld's beam it would
swing to 97% of its safe moment. The weight is fastened to the branch's top
face by a joint far stronger than any load in the case, so it rides each
swing. Resting loose, it leaves the branch as the branch first drops, faster
than it falls, and a released weight is thrown off as the branch springs back.

The case starts level with its load released. Run swings the branch down
under its own weight. Its first swing reaches 10.6 degrees, 1.93 times the
bend it rests at, and 0.78 of the safe moment. It then rings about that bend
for many seconds: wood's damping counts only the branch's own inertia, so the
fastened weight's lets it ring longer. The lab pauses at step 480 (2 s). Over
the next six seconds, while the swing is still dying away, the bend averages
5.46 degrees, within 0.32% of the 5.48 at which the spring holds the branch's
weight at its lever arm as it lies, and the hinge's moment averages that
weight's within 0.33%. Nothing charges the hinge.

Apply light load bends it to an average of 6.69 degrees, within 0.03% of its
balance under that load, and Release load lets it spring back to an average of
5.48, within 0.02% of its balance. Apply heavy load swings it past its safe
moment. 27 steps (0.11 s) later, at 22.0 degrees and 1.6 times the safe
moment, the overload has drained the hinge and it severs. The lab pauses, the
phase reads Falling and the history records Severed. Run then lets the branch
fall with the weight still fastened on. It is already swinging down fast, so
the run completes nine steps (0.04 s) later, before the branch falls past the
trunk's foot and over the controls drawn below.

The table is the welded branch's under the heading HINGE AT THE ROOT, with a
Bend row for how far the branch droops below level. Save and Load work
throughout, mid-swing included. The run ends at its window, a minute of
physical time and four on screen, if the hinge never severs.

## Shell through moss

**Shell through moss** shows a
[weapon source](material-sources.md#in-the-physics-world) from launch to
retirement: one shell, with separate finite budgets for its motion and its
payload, charges the moss it passes, the plate it hits and what its blast
reaches. The case steps the world normally. The native response is on so the
plate's armor can be registered, but the shell is bound to no region, so the
response refuses its arrival and charges nothing; the source charges the hit.

A shell of mass 0.5 and radius 0.25 flies along +x from the origin at 200,
25/512 per step, with no gravity. Its kinetic budget is 10000, and it carries a
5000 payload whose blast reaches 6 with a front 1 high. Three tufts of moss
stand on its path at x = 1.5, 2.5 and 3.5, a fourth in the open at (4.5, 2.5)
and a fifth behind the plate at (7.5, 0). Each tuft is soft tissue of volume
0.02 and capacity 1.2, kept by the [tissue adapter](material-tissue.md). A tuft
the source cuts is lost, and nothing meets it again. The plate is fixed armor,
1 wide and 4 high with its face at x = 5.5, of volume 4 and capacity 40000.
Predicted contacts stop the shell at the plate's face within the step that
reaches it.

Run sends the shell through the moss. Its sweep reaches the first tuft at step
24 and the third at step 65, and each pass cuts its tuft with 1.2 of work. The
moss neither slows nor deflects the shell, which keeps exactly 200. The lab
pauses at step 65 (0.015869140625 s).

Run again, and the shell strikes the plate at step 108 (0.0263671875 s). The
hit is the impact law's outcome for the shell's casing against the armor at
200: the plate takes 8310.71, and the casing, of capacity 150, is spent. The
shell bursts where the solver stopped it, at x = 5.261, and the source retires.
The plate absorbs 2096.12 of the blast, and the blast cuts the tuft in the open.
The plate shadows the tuft behind it, which keeps its whole capacity. The plate
is left with 29593.16, and the run is complete.

The ledger keeps the two parts apart. The kinetic part delivers the passes'
9.43 and the hit's 10000, more than its budget: the moss is a weak coupling
that leaves the shell's motion to physics, so the hit is measured at full
speed. It absorbs 8314.31, the passes and the plate's share of the hit, and
1434.80 is excess the spent casing could not take. The payload delivers
2266.87 of its 5000, and the rest leaves through open directions. It absorbs
2097.32.

The schematic draws the shell, its path, the moss and the plate to scale.
Intact moss is green, cut moss a grey ring, and an amber star marks the burst.
The table gives the source's ledger by part (budget, delivered, absorbed and
excess) and then the work each recipient absorbed: the path moss, the plate's
hit and blast shares, the tuft in the open and the tuft behind the plate. It
ends with the plate's capacity left. A caption counts the response batches the
shell's arrival refused. The load controls refuse with a message. Pause,
Single step and Save/Load work throughout, and Restart fires a new shell at an
untouched scene. The run ends at the case's 160-step window if the shell never
bursts.

## Save slot

Save pauses the run and replaces `material-lab.bin` in the application's actual
configuration directory, including the `--config-dir` override. Load restores the
saved case and physical history **paused**, so it cannot advance before inspection.
The slot survives case changes, scenario restarts and application restarts. It is
only read when Load is activated; starting the lab begins a fresh paused run.

A single ordered worker handles storage outside the UI thread, including across
scenario restarts. While a request is pending the lab does not advance and ignores
further activation commands. Writes use a same-directory temporary file, sync and
atomic replacement. Wait for the Saved message before quitting. Failed reads or
validation leave the current physical state intact and display an error.

The versioned, size-bounded lab envelope contains the native PhysicsWorld snapshot
and bounded presentation history. Loading validates the native snapshot and
replays the selected bounded case and its ordered load commands to verify tick
count, events, completion/refusal and exact physical bytes. Commands at the saved
tick are applied before any next step, including multiple changes while paused.
This extra verification runs on the storage worker and
cannot renew numerical budgets. Lab save compatibility is deliberately tied to
this case/replay contract; an incompatible future version must reject explicitly
or supply a migration. The existing four cases without load changes retain the
`MATLAB01` layout and bytes. Changed loads and the new guided case use `MATLAB02`;
its command list is bounded to 32 entries and replay must reproduce the complete
saved envelope. The two free-pair cases use `MATLAB03`: the `MATLAB01` fields
with no command list. Their native snapshot becomes v20 on the first physical
step, when the paired history is enrolled. No layout accepts another
layout's cases. Fixed-support collapse uses `MATLAB04`, with the same bounded fields
and no command list; its native history becomes v21 on enrollment. Wrong versions,
impossible/no-op commands, reordered histories and mismatched physics refuse.
Paired collapse uses `MATLAB05`, again with those bounded fields and no command
list; its native history becomes v23 on enrollment. Split and rebuild uses
`MATLAB06` with the same fields and no command list: its edits happen at fixed
steps, so the replay repeats them. Its native snapshot keeps the
response-enabled v3 layout throughout. Branch gives way uses `MATLAB07`, with
the `MATLAB02` fields and command list even before any load change; the replay
applies its commands on ordinary steps. Its native snapshot keeps the v1
layout, with the weld in the connection section. Branch bends uses `MATLAB07`
too, with its own case tag, and its native snapshot keeps the v1 layout with
the hinge and the fastening in the connection section. Shell through moss uses
`MATLAB08`, with the `MATLAB01` fields and no command list; the replay flies
the shell again. Its native snapshot keeps the response-enabled v3 layout
throughout. Existing case tags and lab envelopes retain their layouts. Native saves retain their v1–v23 compatibility.

## Evidence and limits

Scenario tests qualify each constant-load run and the guided release/return,
pause, legacy layout, exact save/load continuation, same-tick command limits,
terminal saves and malformed envelopes. Client tests exercise all three load
controls, storage failure and exact continuation after load. A public UI workflow
uses both renderers, the yielding/separation checkpoints, load changes without
time advancement, host pause, single step, save/load, process restart and corrupt input;
like the lab's other UI workflows it runs in the full UI suite, not on PRs.

For the free pairs, scenario tests check at every step that the ledger closes
and momentum holds, then the contact events, both bodies' recoil, equal damage
in equal layers and untouched armor. They also cover exact save/load
continuation, the `MATLAB03` layout, its refusal of other envelopes and the
refused load commands. A client test saves mid-collision, steps and restores
through the storage worker. A second public UI workflow runs the wood pair in
the vector renderer with a mid-run save, step and reload, reloads that save in
the raster renderer after leaving the lab, and runs the armor case there. It is
part of the full UI suite, not the PR smoke suite. It also saves and reloads the
collapsed support, repeats a single step exactly, and checks the continued fall
with the same failure and damage. Scenario tests verify the collapse ledger,
automatic pause, completion, terminal replay and envelope restrictions.

The paired-collapse scenario test closes the shared ledger on every step and
checks the survivor, both unchanged coast velocities and frozen material state.
Save tests cover pre-contact, pre-failure, collapsed and terminal checkpoints,
wrong envelopes and forged display history. Its public UI workflow saves at the
automatic pause in the vector renderer, restores in the raster renderer, repeats
a single step exactly, checks load refusal and coasting to completion, and
restarts to full capacity. It is in the full UI suite; PR smoke selection is
unchanged.

The split-case scenario test draws every state. At each pause it checks the
wood's charge, the parts' volumes, capacities and integrities, their sum against
the split balance, the colliders' extents and the moved balance. It then checks
the events and completion. A copy of the world that skips the rebuild takes the
same second strike and is left with exactly the rebuilt wood's balance. A
striker launched at 5 meets a speculative contact, and the refusal stops the run
with the last valid world. Save tests cover every edit boundary, exact
continuation through each edit, the `MATLAB06` layout, wrong envelopes and
forged history. A client test follows the status through each edit and saves and
restores between the split and the rebuild. The public UI workflow splits in the
vector renderer, saves, rebuilds, restores in the raster renderer, repeats the
rebuild exactly, checks load refusal, runs the second strike to completion and
restarts. It is in the full UI suite.

The main branch-case scenario test draws every state. Under the light load it
checks the moment and shear against the two weights, that the weld charges
nothing and that the lab pauses at the checkpoint. Under the heavy load it
checks each step's charge against the law, each time-to-failure prediction
against the actual severing and the severing step against the law's schedule.
It then checks the pause and the history, the refused loads and the fall
against free fall. Another test lifts the overload partway and checks that the
spent capacity stays spent and that the overloaded steps in all stay within
six of the law's schedule. Save tests cover the first steps, two load changes
at the paused checkpoint, the drain, the severing and the step after, with
exact continuation, and the completed run. They also cover the `MATLAB07`
layout, wrong envelopes, forged history and forged commands. A client test
saves at the checkpoint with the heavy load applied and runs to the severing.
It checks the refused load, restores, severs again identically and runs to
completion. The public UI workflow holds the light load in the vector renderer
and saves with the heavy load applied. It runs to the severing, restores in
the raster renderer and severs again on the same step. It then checks the
refused load, runs the fall to completion and restarts. It is in the full UI
suite.

The bending-branch scenario test draws every state. It checks that the first
swing charges nothing and stays within the safe moment, and how far it
reaches. Over six seconds at a time, it checks the mean bend against the
spring's balance and the mean moment against the weights', first under the
branch's own weight, then under the light load, then released again. It then
checks that the weight stays fastened, the severing within 32 steps of the
heavy load, the pause and the history and the refused load. The branch must
fall further than it would from rest and end above the trunk's foot. Save
tests cover the start, mid-swing, the checkpoint, each load change and the
step after, and every step from the severing to the end, with exact
continuation. They also cover the `MATLAB07` layout and its case tag, the
native snapshot's v1 layout, and a save relabelled as the welded branch's,
which refuses. A client test runs the case to the checkpoint at a quarter of
real time, saves mid-swing under the light load, restores and continues
exactly, then breaks the hinge and checks the refused load.

The main shell-case scenario test draws every state. At the pause after the
last tuft on the path, it checks the cut tufts and each pass's work, the
shell's speed and course, the untouched plate and the history. At the plate it
checks the hit against the impact law, the burst, the blast's reach and the
plate's shadow, the plate's balance, both parts of the ledger with this
section's figures, and the response's single refusal. With the plate lifted
clear, another test flies the shell out to the window. A shell bound to a
region meets a refusal the case does not expect, which stops the run with the
last valid world. Save tests cover the start, the first pass, the pause and the
step after, the step before the hit and the completed run, with exact
continuation. They also cover the `MATLAB08` layout, wrong envelopes and forged
history. A client test saves at the pause, checks the refused load, runs to
the burst, restores and bursts again identically. The public UI workflow runs
to the pause in the vector renderer and saves there. It runs to the burst,
restores in the raster renderer and bursts again the same way. It then checks
the refused load and restarts. It is in the full UI suite.

These are bounded demonstrations with two or three bodies. They do not enable
material response for existing gameplay, add fracture/topology consequences, or
broaden the native solver's geometry or connection-loading support. The two
explicit collapse cases demonstrate bounded #328 failure consequences; other
cases keep their refusal on exhaustion. The split case's fragment is cut by the
lab, not by a failure, and each branch case's severing removes only its weld
or hinge.
The shell case's shell stops at its first hard contact, and its blast meets the
plate as four circles the lab admits. A moving rigid platen over one material,
and debris after failure, remain later Lab slices.
