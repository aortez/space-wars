# Garden Lab

Select **Garden Lab** in the ordinary launcher or use `--scenario garden-lab`.
This is the P4 visible grass testbed. It composes shared Plants, grass policy
`0x6772617373000002`, real dirt contact and canonical directional visibility.
No hidden feeding or random spawning is added.

Up/down selects the displayed control; Space or the gamepad bottom button
activates it. Left/right moves the opaque shade. Esc/Start opens host pause;
R or the host Restart action creates a fresh world. The in-scene reset control
also replaces all owned physics, light publication, tissue IDs, reserves,
accumulation and diagnostics with a repeatable finite seed.

## Clipping trial

From the initial grass control press **Up three times**, then **Space**.
The trial opens paused with the roots visible. Press **Space** again to
run it. For a closer look, stay paused, press **Down twice** and use
**Space** to advance 0.2 physical seconds at a time. **Single step** goes
to the next plant tick. The bottom gamepad button also activates a control.

The trial grows a patch for 24 plant ticks with a three-tissue limit.
It imports five copies of that finite patch, then cuts them differently.
The pink ring marks the tissue whose stores and accepted soil intake
appear below the bed. Blue progress measures settling. A dotted gold tip
shows the proposed root. The solid root appears when the clipping pays
for it. Cyan links show the actual connections.

| Piece | What to watch at 1× with seed 42 |
| --- | --- |
| Root and shoot | The old root absorbs during settling. A new root appears at 2 seconds. A runner grows at 3 seconds and a second blade at 5. |
| Runner | The cut leaves 9 nutrients, 8 water and 9 energy. Upkeep and the new root leave 1, 0 and 1 respectively at 2 seconds. The new root absorbs on tick 3. By then the runner has spent its energy and cannot afford a blade. |
| Shoot | It receives light on the same bed, but cannot start a root or absorb water. |
| Dead root | Its stores are gone. It stays grey until removal after five dead ticks. |
| Intact turf | It moves with its original dirt and grows normally. Its establishment count stays zero. |

### Try the controls

- Select **Move soil** before resuming. The flat bed translates and turns
  between flights. The two viable cuttings still settle relative to the
  soil. **Lift clippings again** interrupts a candidate or releases a paid
  root for another attempt. **Sweep loose pieces away** slides them along
  the bed at 9 m/s until their points leave its edge.
- **Inspect next tissue** moves the ring. **Show / hide roots** changes
  the view. **Cut shoots** removes the blades and their shares. **Crush
  selected tissue** deals 100 damage through the usual plant runtime.
- Change water, nutrients and light independently. Toggle shade over the
  left patch and move it with left/right. Its blades suffer local shade
  even when the other patch stays in full sun. Lower the tissue limit to
  the starting count of eight to refuse all new sites. Increasing the
  limit gives the survivors another chance at their own expense.
- **Faster** and **Slower** change biology from 1× to 16×. An accelerated
  runner may exhaust its reserves during the same physical wait. Only a
  reset or a fresh trial restores the starting patch.

The [shared recovery rules](plants.md#recovery-of-uprooted-grass-349)
describe prices, relative motion, support continuity and intake. This
fixture uses a 25 by 8 metre bed, one-metre cells, 18 m/s² downward
gravity and a controlled vertical launch at 4.5 m/s. Flight takes 0.5 s.
The first settled window ends at 1 s. Each one-second biological tick
allows the ordinary size-two root purchase at a cost of [6, 6, 6].
Recovery uses grass traits version 2 with a one-cell spread radius and
32 tissues across the bed by default. The runtime bounds work at 16
intents per tick, 80 physical samples per second at steady speed, eight
plant ticks per update and 480 ticks per run.

The client's `garden_lab` status includes `clippings` with physical time,
patch age, sample counts, current attempts, uptake, cumulative swept
stores and attachment counts. The existing tissue and ledger fields
track the same five organisms. `garden_lab_clippings_show_contact_and_paid_growth`
drives the launcher, pauses, steps and inspects the bed in both desktop
backends (Winit software and FemtoVG). Both now use the raster scene on
desktop. The former vector setting has been removed.

### Measurement

On the development workstation the moving trial used seed 42, full light
and both supplies, 1× speed, and the optimized Cargo `ci` profile. The
source was based on `d207bb7d` with Git blobs `6262daeb` for the shared
rule and `e1338a60` for the lab driver. Each of ten 30-second runs of
`measured_moving_trial_is_bounded_and_replayable` sampled 2,720 loose
points and peaked at 21 tissues. The busiest light publication used seven
rays, 91 footprint tests and seven collider records. Median elapsed time
for 30 steps and their observations was 21.7 ms (18.6 to 35.8 ms).
Timing excludes setup and rendering. The desktop checks make no prediction
about Pi frame rates or the three gameplay integrations.

## Grass seed trial

From the initial control press **Up twice**, then **Space** or the bottom
gamepad button. **Grass seed trial** starts a fresh bed at 4× with the
runner radius set to one cell. The parent has room to send seeds beyond
its runners. The trial leaves **Water on/off** selected.

- Watch one shoot lift a green head that ripens to gold. It can shed two
  seeds before the stalk browns, bends and gives way to new growth. Look
  for the white root and mint shoot of each new plant. No cyan link joins
  them to the parent.
- Start the trial again. Press **Space** as the first seed falls to turn
  water off. The seed can outlast the stem. Restore water to watch the
  seed soak for three ticks and sprout, or leave it dry until it expires.
- Try shading the landing spot. The seed can send out a root on its own
  reserves. The new shoot needs light to survive.

With world seed 42 the head appears at lab second 37. Seeds fall at 42
and 48, taking root at 46 and 52 in wet soil. The first stem retires at
58. If you turn water off at 42 and back on at 61, the first seed takes
root at 64. If the bed stays dry, the seed expires at 138.

The trial shows the head's stage, seed status and sprout and expiry counts.
**Reset** returns to the ordinary bed. The [seed rules](plants.md#grass-seeds-218)
also run in Clock and in Spacewars matches with plants.

## Grass controls

The control row supplies pause/resume, single step, faster/slower, light,
independent nutrients and water, shade on/off and movement, underground
inspection, cutting, fresh planting and tissue selection. Light cycles through
full sun (1000), dim room (50), 250 and 500. Soil toggles each availability
between 0 and 1000 independently. Cutting removes actual shoots and their
resource shares; roots/runners survive and must pay for replacement. Full death
cannot recover without deliberate reset/planting.

Living shoots are green, stressed tissue amber, dead tissue grey. Underground
roots/runners are white, connected by cyan lines from the actual topology.
Inspection toggles underground tissue and lines. A pink outline identifies the
selected tissue in the scene; **Inspect next tissue** moves the outline and
its diagnostics together. Underground selections are visible with inspection
enabled. The selected tissue shows
organism/tissue identity, role, health, reserves, exposure, root contact and
accepted/offered intake, maintenance costs and wait reason. Exposure/contact
are the last pre-physiology sample; new tissue has no sample until the next
boundary. Aggregate intake/upkeep/growth and grass plan reason are displayed.

Physiology always advances in 1000 ms ticks with unchanged authoritative
coefficients. Viewing defaults to 1x, adjustable from 1x to 16x. Fractional
nanoseconds carry between host updates. Lab pause freezes accumulated time;
step runs exactly one tick while paused. Host pause does not call scenario
updates. At most eight ticks run per update; excess elapsed time is discarded
and reported rather than charging a partial or enlarged tick. A run stops
aging at 480 ticks. Reset starts another bounded run.

Fixtures use seed 42, origin [8,3], 16x8 cells, dirt at y<=3, initial reserves
[30,30,30], radius four, at most 32 tissues and one growth proposal per tick.
Roots/runners establish multiple shoots by simulation second nine (nine wall
seconds at default speed with no dropped time). This is a viewing configuration,
not a biological realism or device performance claim. Each light publication is
bounded by 256 rays, 65,536 footprint tests and 524,288 collider records; actual
last-tick counts appear in the scene and deterministic fixture output.

The `garden_lab_contract` tests cover replay/topology/accounting, paired
sun/dim and isolated supplies, connected shade death/recovery, paid regrowth
and permanent death, pause/step/reset/equal-time playback/work bounds, and exact rendered-workflow
milestones.
The `garden_lab::` functional selection drives real launcher, gameplay input,
pause, restart and return, retaining growth,
connectivity, shade failure, cutting/regrowth and dim/shortage captures. Image
review and complete host verification are required before acceptance; writing
a fixture or capturing an image does not itself establish a passing workflow.


Tissue, connection and shade silhouettes are filled world-space polygons. The
shared rendering contract measures stroke widths in pixels; using subpixel
widths for these silhouettes made the first host capture effectively invisible.
Filled geometry projects its thickness in both renderers without changing the
physiology or weakening the green-pixel visibility assertion.

The existing `status` endpoint includes a `garden_lab=` JSON line with the last
published state, including tissue identities, connections, reserves, health,
resource ledger and control settings. Like other host diagnostics, publication
may lag by a performance sampling interval. The functional test waits for the
expected state, and runs exact tick milestones while lab-paused. Each retained
PNG is accompanied by a JSON state record and the controller history.

The rendered workflow asserts frozen pause accounting and one-tick stepping,
multiple shoots and runners with visible underground connections at second 10,
connected sunlit/shaded tissue at second 14, recovery at second 18, and local
shade death at second 30. It also checks shade movement/removal, hides actual
connections when inspection is off, and verifies cutting preserves survivor
identity and pays for new shoots at second 11 with a conserved resource ledger.
Separate dim, nutrient-only and water-only fixtures assert unmet costs and
health loss at second 10 and full death at second 40. Speed changes and host
restart/return have state assertions. The full UI selection covers both raster
and vector modes; no screenshot substitutes for a state assertion.

A window-free client regression named `garden_render_contract` also exports
production raster PNGs and vector-adapter SVGs at 1280x720 and 800x480 when
`SPACEWARS_GARDEN_RENDER_ARTIFACTS` is set. These inspectable geometry previews
do not include the window/text overlay and do not replace real UI captures.


Playback contracts compare complete plant state/accounting, grass plan, exposure
and work diagnostics, fractional phase, light publication tags/counters, host
controls and canonical physics snapshots at equal simulated duration. They
exercise 999,999,999ns + 1ns crossing a tick, 60 × 16,666,667ns retaining 20ns,
zero elapsed time, and a 4x→8x change with 500,000,012ns already pending.
Reset tests first modify light, soil supplies, shade position, inspection,
selection, speed, pause and pending time, then require fresh defaults, no stale
light/exposure diagnostics, restored physics and a repeatable subsequent tick.

The UI workflow retains a Garden Lab launcher capture in each renderer's run.
It also selects the next tissue while paused, compares the selected diagnostic
record to that tissue's identity/health/stores, and asserts the pink marker's
pixels lie at that tissue's projected cell before retaining its PNG/JSON pair.

## Live growth limits

The last four controls raise/lower the tissue ceiling (1–128, one tissue per
activation) and spread radius (0–8, one cell per activation). Defaults remain
32 tissues and radius four. Changes edit the existing policy in place, including
while paused: they preserve biological state, IDs, connections, stores, health,
ledgers, elapsed time and fractional playback phase. Lowering below the current
patch retains every tissue and blocks new expansion until eligible. Explicit
fresh planting and host restart restore defaults.

Spread uses Chebyshev distance from the original seed: both cell-coordinate
axis differences must be at most the radius. Cells are one world unit. This
square bound is further restricted by the finite 16×8 habitat, solid dirt for
roots/runners, empty shoot space, valid support and occupied sites. Routine
limits are below the policy's 256-tissue/128-cell ceilings and the runtime's
256-tissue ceiling. Radius eight covers the finite lab width from seed [8,3];
128 tissues is no larger than its total cell count. Lighting retains its
256-ray/65,536-footprint/524,288-collider budgets, candidate work remains at most
four sites per tissue, and only one growth intent is proposed per tick.

Current explanations summarize only the checks actually reached, in their
original candidate order, with duplicate reasons collapsed. Each candidate
records its first refusal; masked later checks are not proven blockers. A
proposal ends enumeration early and still requires runtime admission. Missing
nutrients, water and energy refer to component reserves at planning time; full
soil/light settings do not guarantee affordability. Runtime admission is shown
separately with its ledger tick because intake and upkeep precede final growth
spending. Idle tissue still pays maintenance. No eligible candidates is not a
resource or tissue-cap diagnosis. Current explanations are recomputed without
advancing physiology. Growth limits, lab PAUSED, host pause and the COMPLETE
480-second run are distinct; raising limits never extends a completed run.


## Paid maturation profile v2

Actual soil/contact and directional-light fixtures with seed 42 first produce a
small shoot at second 1 and three living size-three blades at second **186**.
They reach eight mature blades before cutting at second 240. Cutting preserves
24 underground tissue identities and removes blade resource shares without
refunding their investment. Small, newly constructed replacements appear at
second **241**; the first three mature at **403**, with eight mature survivors
through the bounded second-480 stop. Every healthy fixture tick requires full
health, checks conservation and enforces a single proposed growth operation.

The named profile retains root size 2, runner size 1, initial blade size 1 and
finite seed stores [30,30,30]. Root uptake is [8,8,0] resource units per size per
second. Construction costs per size remain root [3,3,3], runner [2,2,2], blade
[4,4,4]. Development pays at most [1,1,1] each admitted second toward [10,10,10]
per size increment: two increments cost [20,20,20] per mature blade. Selection
is by least lifetime investment then ID, after provisioning new root/shoot/runner
sites; no elapsed-age timer earns growth. Canonical upkeep and photosynthesis
rates are unchanged. These coefficients are abstract resource units, not
biological measurements.

The healthy connected patch contains 12 size-two roots, 12 size-one runners
and 8 size-three blades. Its mature offered intake is [192,192,192] per second,
and actual paid upkeep is [60,84,84]. At size one, the same blade population
produces only 64 energy per second and pays [44,52,52] total upkeep. Immediately
after cutting, underground upkeep is [36,36,36] and energy intake is zero; stored
energy must pay upkeep and fresh blade construction until photosynthesis resumes.
Added capacity creates no reserves. The 480-second fixture spends [474,474,474]
on construction plus development, with per-tick and cumulative resource
reconciliation including overflow and simultaneous cut losses.

Both production renderer paths use the same filled blade geometry. Length grows
with authoritative size and paid progress. The selected diagnostic displays size,
paid balance, increment target, lifetime investment and next payment. Exported
state includes these fields, complete config/profile/seed and actual admission
outcomes. Playback contracts compare full biology at 1x, 4x and 16x through a
240-second cut and the 480-second stop; fractional phase and catch-up tests remain.

The real UI workflow now requests emergence, intermediate development,
establishment, pre/post-cut, small replacement and mature-regrowth PNG/state pairs
in both renderers, in addition to shortage/recovery and control histories.
Window-free render exports include a corresponding milestone sequence and matching
state records, explicitly labeled preview-only. They do not establish real UI
acceptance. This worker's Xvfb attempt failed creating `/tmp/.tX100-lock` under
the restricted sandbox; launcher host verification and inspection of real UI
sequences remain required.

The retained deterministic run reconciles initial [30,30,30] plus offered intake
[89216,89216,56192] against final stores [1020,996,996], paid upkeep
[23732,30756,30756], construction/development [474,474,474] and recorded losses
[64020,57020,23996]. Losses include discarded capacity overflow as well as cuts;
o offered intake is silently omitted from this equation.

## Moss on dirt and a movable rock

Five controls follow the grass controls, so existing control positions are
unchanged; Light now also cycles to dark (0) after 500.

| Control | Effect |
| --- | --- |
| Place moss on dirt and rock | Deliberately places one moss cell with `[24,24,24]` reserves at bed cell [1,4], at the left end of the soil surface outside the grass spread, if no bed patch exists. If no rock stands, inserts a free-standing rock body and places a patch on its rounded top face. Repeating changes nothing; it never revives or tops up moss. |
| Turn rock 90 degrees | Turns the rock about its frame origin. Its moss keeps its support-local cells, contact and reserves; only its light changes. |
| Break rock edge | Removes the rock's right column, refreshes and synchronizes the body, then detaches moss that lost its surface and discards its shares. Exposed rock is ordinary surface for paid regrowth. |
| Remove rock | Removes the rock body and detaches its whole patch. Placing moss again inserts a new body incarnation and a new organism. |
| Scrape moss strip | Removes moss in bed column 2 and rock column 3, with their shares. Remnants may pay to grow back. |

The rock is a separate support with its own runtime, light publisher and light
namespace, because the runtime's occupancy and space checks carry no support.
Each boundary ticks the bed (grass and dirt moss together) and then the rock;
each publication receives the other support's opaque tissue as `WorldOccluders`.
Moss declares no disks, so today this matters only for grass shoots. Grass-only
runs publish exactly as before.

Moss draws as low olive domes resting on the surface it touches, oriented by
the actual solid neighbors, and turning with the rock. Stressed and dead moss
share the amber and grey colors; the rock is slate. With inspection enabled,
moss links run through the middle of its domes. Selection walks bed tissue,
then standing rock tissue. Selected moss shows its last light sample, surface
contact flag, current contact reason and offered/accepted surface supply. A
moss line summarizes both patches and their current plan; once moss is placed,
the grass line labels its intake, upkeep and growth as the shared bed ledger.
The `status`
`garden_lab=` record adds the same moss fields to moss tissue entries and a
`moss` object with the bed plan and the rock's pose, turns, break/removal state,
tissue (with world points), ledger, plan and light work.

`garden_lab_contract_moss` covers deliberate placement that leaves the grass
patch and its 32-tissue limit unchanged; dim-room growth on dirt and rock while
the same light kills the grass, then total death in darkness; the nutrient and
water toggles each cutting only that surface supply on both supports; the rock turned
upside down, with the old top face measured at zero light and dying back while
other moss lives; breakage, removal and a fresh placement on a new body; scraping
with exact shares lost and only new, paid tissue refilling the strips; and replay,
reset and equal-time playback at 1x, 4x and 16x with the rock. In those fixtures
a patch placed at second 0 under the dim room has 8 living dirt cells and 17 of
17 rock cells alive at second 200. The window-free `garden_render_contract_moss_*`
check exports labelled preview-only PNG/SVG frames when
`SPACEWARS_GARDEN_RENDER_ARTIFACTS` is set.

The full-only functional case
`garden_lab_moss_surfaces_light_motion_and_support_loss_in_both_renderers` drives
the real launcher in vector and raster modes: placement, a 90-second dim run,
the rock turned over and stepped once, then until the inverted face has died
beside living moss while the dim room has killed the grass, breakage, removal and
a scraped strip regrown by new tissue, retaining a PNG/JSON pair at each stage. Rock pixel checks
count only the rock's own screen region, because anti-aliased HUD text produces
the same slate grey. It took 258 seconds under local Xvfb; there is no hosted
runner measurement yet.

## Tree bed (#743)

The last control, **Tree bed: a conifer beside grass**, shows a second bed, in
which the hand-written conifer from [Plants](plants.md#tree-743) grows beside a
grass patch. Grown, it drops seeds that sprout into trees of their own where
they land in the open (#760). The lab shows one bed at a time. Each bed keeps its own world,
plants, clock, control cursor and settings, and only the bed shown runs, so
the grass bed, its control positions and its tests are unchanged. **Back to
grass bed** returns to it, and showing the tree bed again finds it as it was,
even after the grass bed's reset. The host's restart starts the whole lab
again, on its grass bed.

The bed is 32 cells wide and 26 tall, with dirt up to row 7: eight rows of dirt
where the grass bed has four, and air for a tree 14 cells tall. The tree's seed
is at [12,7] and the grass's at [20,7], each with its finite reserves, under
the grass physiology and the grass bed's grass traits. The sun shines at the
chosen intensity from 15 degrees off vertical on the left, so the tree's
shadow falls toward the grass, and is drawn up that direction from the tree's
seed. The tree's wood lets three quarters of the light crossing it through and
its needles three fifths ([Plants](plants.md#tree-743)), so the crown shades
what lies under it without darkening it; blades stay opaque. At each boundary
the bed measures light at every blade and needle and at up to 64 cells the
trees ask about, and the runtime admits the trees' winning bids and the
grass's plan together, up to 32 intents a tick; the grass plans first, and the
trees share what it leaves. After the tick, the bed's
[grove](plants.md#seeds-and-the-grove-760) takes in each seed that landed as a
tree and clears away each tree that has died. The bed holds at most 256
tissues, as many as its light measures, and once it is full a seed that lands
cannot sprout until something is cleared.

Playback starts at 16x and goes from 1x to 64x, with the grass bed's 1000 ms
ticks, catch-up limit and fractional carry. A run stops aging at 2000 ticks.

| Control | Effect |
| --- | --- |
| Pause / resume, single step, faster, slower | As in the grass bed, from 1x to 64x. While the wood is physical, a single step moves its bodies a sixtieth of a second instead of growing a tick. Above 8x the bodies move faster too ([Physical wood](#physical-wood-224)). |
| Light | Cycles full sun (1000), dim room (50), 250, 500 and dark (0). |
| Sun | Cycles the sun 15 degrees from the left, overhead, and 15 degrees from the right. |
| Nutrients, water | Each toggles its soil supply between 1000 and 0. |
| Shade, shade left, shade right | A bar high above the bed, first over the grass's seed. Left and right also move it. |
| Underground inspection | Shows or hides roots and the links between tissues. |
| Inspect next tissue | Moves the pink selection through the bed's tissue in ID order. |
| Bids on/off | Shows or hides each point's last bid. |
| Cut a branch or root | Cuts the selected wood and everything beyond it, if it is off its tree's trunk, or the selected root of a tree and every root that grew from it, unless it is the tree's seed; otherwise the planted tree's lowest branch, on the grass's side first. Cut roots, and wood at rest, are lost with their shares of the stores. Physical wood falls where it was cut and lives on its share until it dies ([Physical wood](#physical-wood-224)), and a cut root no longer holds its tree. |
| Physical wood on/off | Hangs the trees' wood on hinges under gravity while they grow; off, the living wood leaves the world and the trees grow on as their cells stand. See [Physical wood](#physical-wood-224). |
| Light snow, heavy snow | Lays snow on the selected wood, else the tip of the planted tree's lowest branch, on the grass's side first, making the wood physical; the same control again clears it. |
| Wind | Cycles calm, a breeze and a gale that blow toward the grass, making the wood physical. See [Roots that hold](#roots-that-hold-225). |
| Dig a trench | Digs a column of the dirt from the soil surface to the bottom: the selected root's column, else the first column beside the roots of the selected tissue's tree, or of the eldest tree, that still has dirt, on the windward side first. It makes the wood physical. See [Trenches and loose dirt](#trenches-and-loose-dirt-225). |
| Fill the trenches | Puts back the dirt the trenches took wherever no tissue above ground stands and no wood, snow or loose dirt lies, making the wood physical. |
| Plant a tree seed in the grass | Lifts the grass from column 22, two cells right of the grass's seed, with its shares, and plants a tree seed in its top cell of dirt. Nothing happens if a tree holds that cell or the one above it. |
| Plant fresh tree and grass | Replaces every plant with fresh seeds of the tree and grass, under the same settings. |
| Back to grass bed | Shows the grass bed. |

Wood is brown, drawn from its parent with a width that grows with the square
root of its size, so the trunk tapers. A needle cell is a spray of five thin
green needles from the wood it grows on, leaning away from the trunk, which
lengthen as it matures; the one on top of the leader stands upright. A cone
is a rust oval hanging from the branch tip above it, longer as it ripens. A
seed that has not sprouted is a tan oval lying on the soil, drawn whether or
not the bed shows what is underground. Blades, runners and roots draw as in
the grass bed, and stressed and dead tissue share its amber and grey. With bids shown, each
point that bid anything but a wait carries a dot: yellow when its bid won, red
when the world refused it, and grey when higher bids spent the decision's
budget first. A winning growth bid also draws a yellow line to the cell it
grows into. The text lists the planted tree (its living wood, needles, cones
and roots, dead tissue, height, depth, cuts, and energy intake and upkeep);
the grove (its trees, its unsprouted seeds, the seeds dropped and trees
cleared so far, and the bed's tissues against its limit); the grass; every
tree's last decision's bids by outcome with refusals by reason; the light work
and probes; and the selected tissue, with its organism and the organism whose
seed it grew from. A selected point of a tree also shows its kind, its place
in its tree's frame, its bid, priority and outcome, and the readings it has:
light for a needle, and for wood what it carries and the headroom back to the
seed.

The `garden_lab=` status record adds `view` (`grass` or `tree`) and a
`tree_bed` object, null until the bed is first shown. It holds the bed's clock
and settings, with the sun's direction in `sun`, the four summaries, its
ledger, light work and probe count, and every tissue. `trees` lists the
grove's trees, each with its `organism`, its seed's cell in `origin`, the
`parent` organism whose cone dropped it (null when planted) and whether it has
`sprouted`. `dropped` and `cleared` count the seeds dropped and trees cleared
away since planting. Each tissue entry adds its last light reading, null where
it takes none. The trees' entries add the point's kind, bid, priority and
outcome; a point born since the last decision has not bid yet.

With seed 42 in full sun from the left, the conifer reaches its full 14 cells
at tick 313. At tick 600 its branch tiers reach 6, 5, 4, 3 and 2 cells to each
side, and it carries 36 needles and 28 roots down to depth 6. Needles cover
both sides of the top tiers and the whole sunny side of the lower ones; on the
shaded side of the lowest two, only the last two cells are lit enough to keep
them. It takes in 555 energy a tick and pays 383 in upkeep, 1 of it for a young
cone: its wood pays only for its living outer layer
([Plants](plants.md#wood-743)). The grass fills its 32 tissues. Its two nearest
blades die in the crown's shadow, at ticks 346 and 591, and the six beyond
live. Cut at tick 600, the lowest branch on the grass's side grows back only as
a one-cell stub under the tiers above, which the tree keeps. A top branch, in
the light, grows back to its full two cells within 200 ticks. Under the
overhead sun the conifer reaches its full height too, by tick 1000.

From tick 328 the grown tree hangs cones below the tips of its lowest branches,
the only tips with an open cell beneath them. The first ripens and drops at
tick 355, and its seed lands under the crown at column 14. It never sprouts,
and it is cleared away 180 ticks later. The next lands beyond the crown, at the
bed's left edge, at tick 364, and sprouts at its first decision. Of the four
after it, the two that land under the crown's shaded side, at columns 15 and
16, are cleared away in turn. The one that lands at tick 536 at column 6, under
the tip of the lowest branch on the sunny side, and the one that lands at tick
822 beyond the grass, at column 26, each sprout at their first decision. At
tick 967 the bed reaches its 256 tissues, and no cone grows after that. By tick
1000 the tree has dropped 6 seeds: the three that sprouted, which stand 12, 2
and 9 cells tall, and three cleared away. At tick 2000 the young trees are no
taller.

A seed planted in the grass at tick 100 lies between two blades and sprouts at
its first decision. Hemmed in, it climbs a cell before its first needles, which
stand above the blades by tick 104. The grass does not shade it, since blades
are one cell tall, but its roots and runners fill the soil around the seed and
grow back into the lifted column beneath it, so the seedling grows no root of
its own. It grows to 4 cells of wood and 4 needles by tick 134, but its one
root brings in 16 water a tick, and at tick 200 it pays 26. At tick 304 it runs
dry: 2 cells of wood and 3 needles die of thirst, and it sheds them the next
tick. From then on it regrows a cell of wood and a needle and loses them again
about every 180 ticks: a sapling held down by the grass, which lives on.

| | Growing, with its bids | Grown, beside grass in its shadow | The lowest branch cut | Its stub, 200 ticks on |
| --- | --- | --- | --- | --- |
| 1280×720 | ![A young conifer thirteen cells tall with five tiers of branches and young needles along them, three yellow dots at its lowest tier where bids won, beside an amber blade of grass and seven green ones, with the sun up to its left](screenshots/garden-lab/tree-growing-1280x720-raster.png) | ![The grown conifer, fourteen cells tall, five tiers of branches shortening toward the top, needles along every left branch and the top tiers but only at the ends of the lowest two right ones, with a young cone below its lowest right branch, beside two grey blades of grass and six green ones; at the bed's left edge a young conifer branches only to its right, and a smaller one stands under the lowest left branch](screenshots/garden-lab/tree-grown-1280x720-raster.png) | ![The same conifer with its lowest right branch and that branch's cone gone](screenshots/garden-lab/tree-cut-1280x720-raster.png) | ![The same conifer with a one-cell stub where its lowest right branch was, a young cone below it, among three young conifers grown from its seeds: one at the bed's left edge, a small one under the lowest left branch and one beyond the grass](screenshots/garden-lab/tree-stub-1280x720-raster.png) |
| 800×480 | ![A young conifer thirteen cells tall with five tiers of branches and young needles along them, three yellow dots at its lowest tier where bids won, beside an amber blade of grass and seven green ones, with the sun up to its left](screenshots/garden-lab/tree-growing-800x480-raster.png) | ![The grown conifer, fourteen cells tall, five tiers of branches shortening toward the top, needles along every left branch and the top tiers but only at the ends of the lowest two right ones, with a young cone below its lowest right branch, beside two grey blades of grass and six green ones; at the bed's left edge a young conifer branches only to its right, and a smaller one stands under the lowest left branch](screenshots/garden-lab/tree-grown-800x480-raster.png) | ![The same conifer with its lowest right branch and that branch's cone gone](screenshots/garden-lab/tree-cut-800x480-raster.png) | ![The same conifer with a one-cell stub where its lowest right branch was, a young cone below it, among three young conifers grown from its seeds: one at the bed's left edge, a small one under the lowest left branch and one beyond the grass](screenshots/garden-lab/tree-stub-800x480-raster.png) |

At tick 200 the tree is 13 cells tall with five tiers. That tick three of its
points' bids won, at its lowest tier, and none was refused. At tick 600 it is
grown, with a young cone below its lowest right branch, and the grass's two
nearest blades are grey. Two young trees from its seeds stand to its left. Cut,
the lowest right branch goes with its two needles and its cone, and by tick 800
a one-cell stub stands in its place with a young cone below it, among three
young trees grown from its seeds.

| | A ripe cone, and a seed under the crown | Young trees from its seeds | A seedling in the grass | The sapling it stays |
| --- | --- | --- | --- | --- |
| 1280×720 | ![The grown conifer with a ripe rust-colored cone hanging below the tip of its lowest left branch and a smaller one below its lowest right branch, and a tan seed lying on the soil under the crown's right side](screenshots/garden-lab/tree-cones-1280x720-raster.png) | ![The grown conifer among three young conifers from its seeds: one twelve cells tall at the bed's left edge, branching only to its right, one two cells tall under its lowest left branch, and one nine cells tall beyond the grass, with red dots at its branch tips](screenshots/garden-lab/tree-seedlings-1280x720-raster.png) | ![The planted conifer, still young, beside the grass, and among the grass's blades a seedling two cells of wood tall with needles above the blades on either side](screenshots/garden-lab/tree-seedling-in-grass-1280x720-raster.png) | ![The grown conifer beside the grass, among whose blades stands a sapling three cells of wood tall, its top cell and its left needles amber with drought; under the conifer's lowest left branch stand a young conifer two cells tall and a tan seed](screenshots/garden-lab/tree-sapling-in-grass-1280x720-raster.png) |
| 800×480 | ![The grown conifer with a ripe rust-colored cone hanging below the tip of its lowest left branch and a smaller one below its lowest right branch, and a tan seed lying on the soil under the crown's right side](screenshots/garden-lab/tree-cones-800x480-raster.png) | ![The grown conifer among three young conifers from its seeds: one twelve cells tall at the bed's left edge, branching only to its right, one two cells tall under its lowest left branch, and one nine cells tall beyond the grass, with red dots at its branch tips](screenshots/garden-lab/tree-seedlings-800x480-raster.png) | ![The planted conifer, still young, beside the grass, and among the grass's blades a seedling two cells of wood tall with needles above the blades on either side](screenshots/garden-lab/tree-seedling-in-grass-800x480-raster.png) | ![The grown conifer beside the grass, among whose blades stands a sapling three cells of wood tall, its top cell and its left needles amber with drought; under the conifer's lowest left branch stand a young conifer two cells tall and a tan seed](screenshots/garden-lab/tree-sapling-in-grass-800x480-raster.png) |

Planted fresh, at tick 362 the tree's left cone is ripe, the right one is
young, and its first seed lies on the soil under the crown. By tick 1000 three
of its seeds have grown into young trees: one at the bed's left edge, one under
its lowest left branch and one beyond the grass. Planted in the grass at tick
100, a seed has sprouted between two blades by tick 110, its needles above
them. By tick 600 it is a sapling, its top and its left needles amber with
drought. The pictures come from the window-free renderer, without the text.
`SPACEWARS_GARDEN_RENDER_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client garden_render_contract_tree_bed` regenerates all sixteen, and the
eight of [physical wood](#physical-wood-224).

`tree_bed_contract` covers that growth with an exact replay; light reaching the
blades, and the shade's shadow falling along the sun from the left and straight
beneath it overhead; showing the bed from the grass controls with its own
cursor, clock and settings while the grass bed waits, the 64x limit, pause,
step and the 2000-tick stop; both cuts; and fresh planting under the same
settings. It follows every seed the tree drops to tick 1000: none lands on the
grass; those in the sun, beyond the crown or under the tip of its lowest branch
on the sunny side, sprout at their first decision and grow needles; those in
its shade never sprout and are cleared away, the first refused for shade alone;
the bed fills to its 256 tissues; and the run replays. It plants a seed in the
grass, lifting the grass from its column with its shares, and checks that the
seedling climbs above the blades, grows no root of its own, takes in less water
than it pays and stays a living sapling, and that planting again there does
nothing. A seed still goes in beneath the young tree that reaches over that
column by tick 1000. The window-free
`garden_render_contract_tree_bed_draws_wood_needles_bids_grass_cones_and_seeds`
counts wood, needle, blade, winning-bid, cone and seed pixels at 1280x720 and
800x480. It checks that hidden bids draw nothing, that a cut removes wood and
needles from the picture, that cones and a seed show at tick 362, and that the
young trees add wood by tick 1000, and exports preview-only PNG, SVG and state
files when `SPACEWARS_GARDEN_RENDER_ARTIFACTS` is set.

The full-only functional case
`garden_lab_tree_bed_grows_cuts_and_returns_in_both_renderers` drives the real
launcher in vector and raster modes. It shows the tree bed from the grass
controls, runs it at 64x, checks every tree point's bid in the status, the
grown tree with needles lit through the tree above them and the dead blades in
its shadow, and cuts the lowest branch. It plants a seed in the grass and finds
it in the status as an unsprouted tree with no parent, with the grass gone from
its column but not from either side, makes the wood physical as described
[below](#physical-wood-224), and returns to the grass bed, retaining a PNG/JSON
pair at each stage. It took 136 seconds under local Xvfb.

### Physical wood (#224)

**Physical wood on/off** hangs every tree's wood on hinges under gravity while
the trees grow. Each wood tissue becomes a body: a box from the tissue it grew
from to its own cell, as wide as the wood is drawn. A hinge joins it where it
grew from, to the wood it grew on or, at a trunk's foot, to its tree's roots,
which hold the tree in the dirt ([Roots that hold](#roots-that-hold-225)). The
hinge is a beam of wood with a square section as wide as the segment, as long
as it, with wood's bending stiffness, strength and damping ([connection
loads](design/material-connection-loads.md)). The segment weighs wood's 0.6 per
cubic cell, and each needle and cone tissue adds 0.02 and 0.05 per size to the
wood it grows on. Gravity is the world's, `engine_rapier::SURFACE_GRAVITY`: 18
cells per second squared, a cell being a meter, as in Spacewars' surface games
and Scorched Earth. The bodies move in real time up to 8x, a step for each of
the lab's sixty updates a second. Faster, they move faster too, so that the
trees decide at most eight times in each second of motion: at 16x the bed steps
them twice in each update, and at 64x eight times. A decision that saw less of
the wood's sway could catch a young tree's load on the low swing, and the tree
would grow more wood than its hinges hold. So 4 s of the lab's updates at 16x,
or 1 s at 64x, leave the bed as 8 s at 8x do, body for body. An air drag of 1
per second settles a branch within seconds, about four times as fast as wood's
own damping would. The world's solver takes eight iterations, where
engine-rapier's default is four, with four passes without bias in each, where
its default is one. The passes take out the speed it gives overlapping bodies
to push them apart. With four iterations, cut branches piled on the dirt jolt
now and then and never sleep, and wood bends nearly a third further than with
32. With eight, a pile of dead wood comes to rest, wood bends about a hundredth
less than with 32, and a minute of the bed costs about as much processor time
as with four, since its wood sleeps once it rests. Living wood is solid to all
but living wood: dead wood and loose snow land on it, and it lands on the dirt.
Living wood passes living wood, since its segments overlap where they join, and
the two bodies of a hinge never touch. A trunk's foot stands half in the dirt,
and passes through it. Light passes living wood's bodies, since its tissues
shade at their cells, and the bodies of wood that fell from its tree and lives
on, since its tissues shade where they lie: the bed names them to the light as
transparent. Turned off, the living wood, its roots' bodies and any snow leave
the world, the wind drops, and the trees grow on as their cells stand.

The trees' cells stay the shape their wood rests in. Growth and light work on
them as they do at rest, and the bodies and the drawing carry the sag. At each
boundary, before the next step, the bodies take in what growth did. New wood
gets a segment where the wood it grew on now hangs, moving as that wood moves
there, and is hinged to it at rest. Wood that thickened gets a wider box, the
mass of it and a hinge as wide, and wood whose needles and cones grew, dropped
or were shed takes their new weight. Its hinge keeps the rest it was joined at
rather than the turn it has, and the work it has absorbed stays absorbed
(`reshape_connection` in [connections that
bend](design/material-connection-loads.md#connections-that-bend)), so nothing
sets a tree back upright and nothing makes its sag creep.

Wood beyond a break or a cut, and wood a tree sheds, becomes dead wood: the
same bodies, moving as they were. Shed wood is drawn grey with what grew on it,
and the tree loses those tissues and their shares of the stores, as in any cut.
Wood beyond a break or a cut lives on where it lies as a plant of its own: a
fragment of its tree with no seed, which no brain grows. It takes its share of
the stores with it, as severing any plant shares them out, and pays its tissues'
upkeep from that share. With no roots, it draws no water. It is drawn where it
lies as living wood is, its wood brown and its needles green, or amber when
short of water or light, and its needles shade and take in light there, letting
light through as its tree's do. Once the last of its tissue has died, it is
drawn grey with what grew on it, and the plants let its tissue go. Until then
its tissue holds its cells, so its tree grows nothing into them, and counts
among the bed's 256 tissues. If the bed already holds 64 plants, as many as it
may, the wood dies as it falls. Wood hinged
to living wood comes away from it, and keeps its other hinges, so a tree that
dies stands on them, its foot still on its roots, which die with it and hold
on, until it breaks or is uprooted. Dead wood, and snow that slid off it, lands
on the dirt, on living wood and on dead wood, and shades where it lies. So cut
branches land on one another, and a tree that dies holds what lay on it. Dead
wood passes only through the dead wood it lies in: its own piece, the wood that
died together and still hangs together on its hinges, which overlaps where it
joins as living wood does; dead wood it died in; and the piece it broke from.
Pieces that lie in one another pass through one another as one tangle, and the
tangle comes apart into the pieces that still lie in one another as soon as a
step finds any clear of the rest, so no piece lies half in another and pushes
against it. The world knows a tangle's segments as parts of one piece
(`join_piece` in engine-rapier), whose colliders pass through one another's and
meet everything else. Wood that dies lies in the living wood it came away from,
as a branch's first segment starts inside its trunk. So it passes through
living wood until a step finds it clear, and is never thrown out of it, and a
cut branch whose first segment hangs in the trunk lies in the next branch's
first segment there too. Snow that slid off passes through all wood until it is
clear. Dead wood that living wood grows into, or is built over when the wood is
made physical again, passes through living wood the same way. A box ends at
the cells its wood spans, so a thick trunk's lowest segments, which a capsule's
rounded ends would push into the soil, stand clear of it. The bed keeps at most
256 segments of dead wood, as many as it has tissues, counting wood that fell
and lives on, and past that clears away the wood that died or fell first, with
all that died or fell with it, its roots among it and any of its tissue that
still lives. Dead wood, wood that lives on, and roots that fall out of the bed
are cleared away too. Resting the wood leaves dead wood where it is, and
replanting the bed removes it.

**Light snow** and **Heavy snow** lay a block of snow of mass 1 or 5 on top of
the selected wood, or else on the tip of the planted tree's lowest branch, on
the grass's side first, and make the wood physical if it is not. The snow's
weight builds up over a second, so that it bends the branch rather than
striking it. The same control again clears it, and the other replaces it,
building up from the weight already there if it lands on the same wood. A load
that exhausts a hinge breaks it, and the wood beyond falls, to live on where it
lies. A cut while the wood is physical drops the branch the same way. Snow on
wood that dies or falls slides off. Resting the wood clears the snow.

With seed 42 at tick 600, held there, the grown conifer's most loaded hinge is
the root of its lowest branch toward the grass, six cells of wood, five of size
two and a tip of size one. Its own weight holds that hinge at 0.29 of its safe
load, after a first swing to 0.59, and its tip droops 0.16 cells, after a first
swing to 0.33. The tip settles within 0.01 cells in 4.7 s, and without the
air's drag it would take 18 s. The thicker lowest branch on the other side
droops 0.10. Each droop includes the 0.013 cells the whole tree sinks on its
roots. Light snow on the first branch's tip more than doubles its droop, to
0.38 cells, at 0.64 of the root's safe load, after swinging it to 0.39; laid at
its full weight at once, it would swing it a third further. Cleared, the branch
springs back, and its swing all but spent, it falls asleep 4.8 s later 0.02
cells below where it hung. Heavy snow bends it to 0.75 cells at its tip and
breaks its root 0.72 s after it is laid, at 1.24 times the safe load. The
broken branch first touches the dirt 0.37 s later, and the snow lands by its
tip. The same light snow adds 0.10 cells to the thicker branch's tip against
0.21 to the thinner one's, and laid by the trunk on the thinner branch's first
segment, it adds 0.02, a twelfth as much, to that branch's tip. With the clock
running, the conifer answers the light snow on the tip ([Wood and roots that
answer strain](#wood-and-roots-that-answer-strain-214)).

A branch that falls lands on the branch below. On the grass's side the second
tier's branch, five cells of wood, hangs two cells above the lowest. Cut away,
it lands on the lowest branch with a blow that loads its root past its safe
load, to 1.21, without breaking it, and then lies on it, 3 cells above the
dirt: the root carries 0.51 where it carried 0.29, and its tip droops 0.25
cells where it drooped 0.16. The third tier's branch, four cells of wood, cut
away instead, lands on the second's, whose root then carries 0.35 where it
carried 0.20. Cut away in turn, the second tier's branch drops with what it
carried onto the lowest, which breaks 0.53 s later at 1.13 of its safe load,
and the three branches lie on the dirt. Under light snow on its tip the lowest
branch carries 0.64, and the second tier's branch alone, cut onto it, breaks it
0.6 s later. Light snow on the tip of the third tier's branch away from the
grass slides off when that branch is cut, and comes to rest with it on the
second's, which holds both at 0.33. On the grass's side, the second tier's
branch breaks under them.

Cut away at tick 600, the lowest branch toward the grass, six segments with two
needles and a cone, takes 332 nutrients and 324 each of water and energy with
it, and none is lost or made. Its needles took in 450 and 1000 of full sun on
the tree, and lying on the dirt they take in 72 and 270. With the clock running
at 16x it pays its upkeep from what it took. With no roots, it has used all its
water 14 ticks after the cut, and its tissues, short of water and its needles of
light too, lose health until the last dies 174 ticks after the cut, about 11 s
at 16x. It then lies grey, and its tissue leaves the plants.

Made physical at tick 600 and held there 8 s while it settles, then growing on
at 16x, the conifer and the young trees from its seeds gain 25 segments in a
minute, to tick 1560, and segments are reshaped 129 times. No hinge is refused
or breaks. Checked every 5 s, none carries more than 0.29 of its safe load, and
no segment lies more than 0.003 cells from the wood it hangs from. No hinge is
strained, so through the minute the trees grow exactly as at rest: a bed whose
wood rests reaches the same tissues, stores and ledger at the same tick. The
minute of the lab's updates takes 17% more processor time than at rest, 5.56 s
against 4.73 s at the best of five runs each on a busy machine, where with one
pass without bias it takes 28% more. It ends with 110 bodies, four of them the
trees' roots. The light's work counts each living segment and root plate it
passes as a collider record, 14,740 against 134 at rest, with the same rays and
footprints. Growing on at once instead, the trees decide during the first
swing, which strains the lowest branch's root, and from tick 602 they grow
otherwise ([Wood and roots that answer
strain](#wood-and-roots-that-answer-strain-214)), though in the minute the bed
gains the same 25 segments and ends with the same 110 bodies. Heavy snow laid
after 8 s of that growth breaks the whole lowest branch from the trunk 0.37 s
later, at tick 733, before the snow's weight has built up. Made physical at
tick 30 and run at 64x, the grove reaches 105 segments by tick 2000 without a
break. Without water at 64x from tick 600, the conifer dies at tick 777, and
its 54 segments stand as dead wood without a break.

Shed wood is the brain's to avoid. With a young tree planted at x 26 at tick
550, then the functional case's cut at tick 650 and its seed in the grass, the
young tree grows a branch tip into [23, 10] at tick 687, over the grass. The
seedling's needles lie above and below it and its trunk beyond, so the tip is
bare and has nowhere to reach. A bare tip under another plant waits for the
plant to give way (#214), since its cell stays as open and lit as when it grew
there: shed, it would grow back at once. It grows there once. The seedling's
top dies back and is shed by tick 855, and the tip grows a needle above it the
next tick. Physical, the only dead wood by then is that top, two segments.

| | Under its own weight | Heavy snow, about to break | Broken, on the dirt | Dead, standing |
| --- | --- | --- | --- | --- |
| 1280×720 | ![The conifer beside two young trees to its left, one at the bed's left edge and a small one under its lowest left branch, its lowest right branch tilted slightly down from the trunk](screenshots/garden-lab/tree-wood-settled-1280x720-raster.png) | ![The conifer with a block of snow on the tip of its lowest right branch, which bends down toward the grass, with bids to thicken on its two segments nearest the trunk](screenshots/garden-lab/tree-wood-heavy-snow-1280x720-raster.png) | ![The conifer without its lowest right branch, which lies on the dirt between the trunk and the grass with the snow at its tip, all of it amber, alive but short of water](screenshots/garden-lab/tree-wood-fallen-1280x720-raster.png) | ![Three conifers standing grey and dead on their grey roots over dead grass, the broken branch lying grey by the big one's trunk](screenshots/garden-lab/tree-wood-dead-tree-1280x720-raster.png) |
| 800×480 | ![The conifer beside two young trees to its left, one at the bed's left edge and a small one under its lowest left branch, its lowest right branch tilted slightly down from the trunk](screenshots/garden-lab/tree-wood-settled-800x480-raster.png) | ![The conifer with a block of snow on the tip of its lowest right branch, which bends down toward the grass, with bids to thicken on its two segments nearest the trunk](screenshots/garden-lab/tree-wood-heavy-snow-800x480-raster.png) | ![The conifer without its lowest right branch, which lies on the dirt between the trunk and the grass with the snow at its tip, all of it amber, alive but short of water](screenshots/garden-lab/tree-wood-fallen-800x480-raster.png) | ![Three conifers standing grey and dead on their grey roots over dead grass, the broken branch lying grey by the big one's trunk](screenshots/garden-lab/tree-wood-dead-tree-800x480-raster.png) |

| | Caught by the branch below | Broken under two |
| --- | --- | --- |
| 1280×720 | ![The conifer with its third right branch lying along the second, which holds it, the cut branch still brown with green needles](screenshots/garden-lab/tree-wood-caught-1280x720-raster.png) | ![The conifer without its three lowest right branches, which lie in a heap on the dirt by its trunk, still brown with green needles](screenshots/garden-lab/tree-wood-broke-under-1280x720-raster.png) |
| 800×480 | ![The conifer with its third right branch lying along the second, which holds it, the cut branch still brown with green needles](screenshots/garden-lab/tree-wood-caught-800x480-raster.png) | ![The conifer without its three lowest right branches, which lie in a heap on the dirt by its trunk, still brown with green needles](screenshots/garden-lab/tree-wood-broke-under-800x480-raster.png) |

The pictures are from the window-free renderer without the text. The first four
have the trees growing at 16x: 8 s after the wood became physical at tick 600,
0.3 s after heavy snow was laid, 3 s after that, and at tick 1100, 2 s after
the conifer died of the drought that turning the water off at 64x began. The
last two hold the trees' clock at tick 600, so the branches cut away live on as
they lie: 8 s after the third tier's branch on the grass's side was cut away,
and 10 s after the second tier's was cut in turn. The render contract's command
above regenerates them with the others. The light's line gives the wood after
it while the wood is physical or any is dead: its hinges with the most loaded
one, the snow, the dead segments against the cap, with how many of them still
live, and the breaks. A selected wood tissue shows its hinge's load and turn.
The status's `tree_bed` adds `wood`: whether it is `physical`; each living wood
tissue's hinge, with its `utilization`, its `turn` in radians from the rest it
was joined at and how far its wood's end hangs below its cell, in `droop`; the
`snow`, with its `mass`, the wood it is `on`, whether it is still `fastened`
there, whether, slid off, it is `parting` from living wood it lies in, and the
`share` of its weight built up; the `dead` segments and the cap, `max_dead`,
with how many of them are `parting`; the dead wood's `tangles`, each with its
name, `tangle`, its `pieces`, its `segments` and how high above the dirt its
`lowest` segment lies at its middle, in cells; the wood among it that fell and
lives on, in `fallen`, each with its `organism`, its `segments`, its `tissues`,
how many of them are `living` and the `stores` it has left; the `breaks`; the
`work` of keeping the bodies in step with growth, in segments `grown`,
`reshaped`, `died` and `cleared`, with the hinges `refused` a new beam and the
last `refusal`; the world's `bodies` and `colliders`; and the `summary`.

`wood_tests` checks, with the trees' clock held, that the grown tree made
physical is first drawn where it was, then sags and settles near the droop and
load above; that light snow bends the lowest branch and that it springs back
when cleared; that the same snow bends the thicker branch and one nearer the
trunk less; that heavy snow breaks the branch within 2 s, takes its tissue from
the tree as a plant of its own and leaves it and the snow at rest on the dirt,
not drawn grey while it lives, and that
while it builds up no line of the bed's text is longer than a window 1280
pixels wide can show; and that a cut drops physical wood, resting the wood lets
the tree grow again with the dead wood still lying there, and replanting leaves
only the bodies the bed had before. With the clock running, it checks over 30 s
at 16x, once the wood has settled, that each new segment starts where its
parent ends, at rest on its hinge and moving as its parent moves there; that
every wood tissue has a segment as wide as its wood and as heavy as it and what
grows on it, on a hinge as wide, with no other joint and nothing stale in the
world; that no hinge was refused, broke or set the lowest branch upright; and
that the trees grew exactly as a bed at rest. It checks that under light snow
on the lowest branch's tip, the conifer thickens the two segments nearest the
trunk within 5 s at 16x, until no hinge is strained, where a conifer that no
load strains leaves them as they grew, and that heavy snow then breaks the
branch beyond them. It checks that thickened wood keeps its hinge's turn and
settles no lower; that wood shed at a boundary comes away from the trunk with
the motion it had, drawn grey with its needles, and lands on the lowest branch,
which holds it; that the trees killed by drought stand as dead wood on their
hinges for 5 s, and replanting removes them; that the second tier's branch
toward the grass, cut beyond its first two segments, lies on the lowest branch
and stays there when the grove dies standing; that past a cap of ten, the first
branch cut is cleared with its hinges and its living tissue when the second
falls, which lives on; and that the lowest branch toward the grass, cut away,
takes its share of the stores, lies where it fell with its needles lit there,
and lives on that share until it dies 174 ticks later, when it turns grey and
its tissue leaves the plants. With the
clock held again, it checks that the third tier's branch, cut away, lies on the
second's, which carries more for it, and that the second's, cut in turn, breaks
the lowest under the two, leaving all three on the dirt as one tangle, since
each lay in the next where it died, with one hinge gone for each cut and the
break; that the three lowest branches toward the grass, cut from the lowest up,
land on one another on the dirt, each a piece and a tangle of its own, and rest
there, none of their segments moving in 20 s; that a cut branch's first segment
alone goes on passing through living wood, that none is thrown, that at rest all
of it falls to the dirt, and that physical again the segment lying in the
rebuilt trunk passes through it without moving; and that snow on the tip of the
third tier's branch away from the grass slides off when the branch is cut and
comes to rest on it, on the branch below. With a young tree planted at x 26 at
tick 550, the cut at tick 650 and the seed in the grass, at rest and physical,
it checks that the young tree's bare tip under the seedling grows into its cell
once and waits there, that it grows a needle above it once the seedling's top is
gone, and that physical, only that top, two segments, falls as dead wood. The
window-free
`garden_render_contract_tree_bed_physical_wood_bends_breaks_falls_and_dies_standing`
counts living wood, grey wood and snow pixels at both viewports, and checks that
the broken branch, living on, is not drawn grey, and
`garden_render_contract_tree_bed_living_wood_catches_a_cut_branch_and_breaks_under_two`
counts the pixels of living tissue drawn three pixels or more from any drawn
before the cuts, where the cut wood lies, caught and then fallen. The full-only
functional case above makes the wood physical and lays light snow on the tip of
the lowest branch left after its earlier cut while the bed waits. It checks that
the branch droops as the trees grow on, then, with the bed waiting again, slows
it to 16x and checks that a cut moves the lowest branch's segments from the
hinges to the dead wood, where all of its tissue lives on in `fallen`, and that
the snow stays fastened unless its branch was cut. It
runs the dead wood down to the dirt, and checks that resting the wood leaves it
there. Left at 64x, the bed's run, which ends at tick 2000, would end before
the case does on a machine that keeps up.

### Roots that hold (#225)

While the wood is physical, its roots hold each tree. A tree's roots are one
body, its root plate. Each root tissue weighs 0.15 per size at its cell, a
cell's length of wood as wide as wood of that size, and the body touches
nothing and shades nothing. The trunk's foot is hinged to it. Every root that
lies in dirt anchors the plate there
([anchors](design/material-connection-loads.md#anchors)): springs hold the
plate at the root's cell, and hold its turn, with the stiffness of a beam of
the root's own section, a cell long, made of the dirt's grip. The grip has a
hundredth of wood's stiffness and a twelfth of its strength, 3,700 and 440, so
a root gives an eighth of a cell before the dirt lets go of it, and pulls out
long before it would snap. An anchor carries its stiffness times how far its
own cell has moved. So the anchors share the tree's weight evenly, and share
whatever turns the tree by where they hold: roots that reach wide and deep
carry the most of it, at the longest arms. The anchors' springs do not damp, so
that they share a load by where they hold, whatever order they joined in. The
dirt soaks up the plate's motion instead: its speed and its turn die away at 30
per second for each root that grips the bed's dirt, over the plate's mass, 100
per second for the grown conifer, whose 28 roots weigh 8.4, besides the air's
drag. Loose dirt moves with what it holds, and soaks up nothing. Grass keeps
its roots as they were, with no bodies.

A load the grip cannot hold safely charges the same connection law as an
overloaded hinge, and an anchor it exhausts lets go for good: its root grips
nothing again, at rest or physical, for as long as its tree has it. What it
carried passes to the anchors that are left. A tree whose last anchor lets go
is uprooted: it leaves the bed's plants, as in a cut at its seed, and its wood
and roots die where they are and fall. Wood that broke from it before then lives
on, as wood that breaks off does. A tree that dies standing keeps its
roots as it keeps its wood: they die with it and hold it by the anchors they
had.

The plates keep step with growth as the wood does. At each boundary, before the
next step, a root that grew is anchored where its tree's plate has carried its
cell, a root the tree shed or lost to a cut gives up its anchor, and the plate
weighs what its roots now weigh. A tree gets its plate with its first wood: a
seed that has not sprouted holds nothing up. **Cut a branch or root** cuts the
selected root of a tree with every root that grew from it, as it cuts a branch,
and the roots that are left hold the tree.

A new root takes hold of the bed's dirt over 4 s. Its anchor joins where the
plate has carried it, so at first it carries only what a root that held there
would, and then its hold in the dirt moves at an even pace to where its cell
lies, along the way it grew
([moving a hold](design/material-connection-loads.md#anchors)). So a root that
grows while its tree leans takes up its share of the load without snatching it,
and once the load is gone it holds the tree as if it had grown with the tree
upright. Loose dirt lies wherever it fell, and a root grips it where it lies; a
root that a trench hands to a loose block as it takes hold grips the block
where it then lies. A tree that loose dirt holds takes hold no further, since
it can rest away from where it grew ([Trenches and loose
dirt](#trenches-and-loose-dirt-225)).

With its root toward the grass cut away, and the six beyond it, the conifer at
tick 600 leans 0.50 degrees in the breeze on the 21 anchors left, the most
loaded at 0.41. Its clock running at 1x, it grows four roots back at tick 601,
the most loaded of them carrying 0.01 at its first step. Once they hold, the
most loaded of them carries 0.31, the old anchors 0.23 at most, and the tree
leans 0.27 degrees. In the calm again it stands at 0.029 degrees, where the
tree that grew the same four roots back in the calm stands at 0.035, and every
anchor carries within 0.005 of what it carries in that tree: the bodies come to
rest and sleep a little short of where that tree's do. Had the roots held where
they joined, they would have carried 0.01 at most in the breeze, and in the
calm they would have held the tree 0.27 degrees over, over nine times as far,
toward the lean they grew under. Had they taken hold in a single step, the most
loaded would have carried 0.43 at once before it settled to 0.31.

**Wind** is the bed's sideways load, toward the grass: calm, a breeze and a
gale in turn, of 3.7 and 11 per unit of sail. It makes the wood physical if it
is not, and rises and drops by the gale's push in 3 s, so that it leans on a
tree rather than striking it. A segment's sail is the face it turns to the
wind, as deep as it is wide: its length where it stands and its width where it
points along the wind, with 0.15 per size for each needle tissue on it and 0.05
for each cone. The wind is still at the dirt and full from 4 cells above it. It
pushes living wood, and dead wood while it still stands: joined, through the
wood it grew on, to roots that have not turned 45 degrees from where they grew.
Fallen wood lies where it fell. Resting the wood drops the wind.

With seed 42 at tick 600, held there, the grown conifer's wood weighs 29.4 and
its 28 roots 8.4. Its anchors carry that weight between them, the most loaded
at 0.12 of its safe load, and the tree sinks 0.013 cells on them. The breeze
pushes it with 157, under a quarter of its weight, and its anchors carry 153 of
that toward the grass: it leans 0.31 degrees on its roots, its top moves 0.32
cells toward the grass, and the most loaded anchor carries 0.26. That anchor is
the root that reaches farthest toward the grass and deepest, at [14, 1]. The
gale pushes the tree with 484, nearly three quarters of its weight, and its
anchors carry 471 of that: it leans 0.91 degrees and its top moves 0.99 cells.
The root beside its foot to lee, at [13, 7], now carries the most, 0.61, and
the one at [14, 1] 0.58; the trunk's foot carries 0.46 and its most loaded
hinge, on the thin trunk at [12, 17], 0.53. The dirt holds its windward roots
down and its lee roots up: the column of roots farthest to windward, which
pressed on the dirt in the calm, now pulls up on it. Nothing lets go, and in
the calm again the tree stands as it stood.

Roots cut away leave the rest to carry more. The root that leaves the seed
toward the grass has six more beyond it, and the one on the other side five.
With either cut, the conifer still stands in the gale, its most loaded anchor
carrying up to 0.93 of its safe load either way. With both cut, 15 anchors hold
it in the calm, at 0.20 at most. The same gale then pulls them out: the first
lets go 2.35 s after the wind begins to rise, as the gale's push nears its full
strength, with the tree leaning 1.7 degrees, and the other 14 follow within 0.7
s. Uprooted, the tree goes over toward the grass and comes to rest within 9.7 s
of the wind beginning to rise. It lies on its branches, reaching 15.0 cells
from where it stood, with its root plate turned 90 degrees out of the dirt.
Fourteen of its dead hinges break in the fall, and all 54 segments stay in the
bed.

At tick 1200 the conifer, on 28 roots, and the three young trees from its
seeds, on 12, 4 and 11, stand in the gale with their most loaded anchors at
0.61, 0.69, 0.05 and 0.35. Made physical at tick 600 and held 8 s, then growing
on at 16x for a minute, the trees end on 55 anchors with none above 0.12 when
checked every 5 s, none let go, and they grow exactly as at rest. The conifer
killed by drought stands on its dead roots' 28 anchors, and leans in the gale
as it did alive.

A root plate is rigid, and the dirt's grip is the same in every direction and
at every depth. A root's intake does not depend on its anchor: a root that
pulled out still feeds its tree. The plates and the trunks' feet pass through
the dirt, so a fallen tree's roots are drawn through it. A tree lives or dies
whole when its roots let go: its cells cannot lie down. A trench can dig the
dirt away from roots ([Trenches and loose dirt](#trenches-and-loose-dirt-225)).
The trees' brains sense what their roots and wood carry
([The trees' sense of balance](#the-trees-sense-of-balance-225)).

| | Held in the gale | Uprooted |
| --- | --- | --- |
| 1280×720 | ![The conifer bent toward the grass from its foot to its top, every branch still on it, and the young tree at the bed's left edge bent the same way](screenshots/garden-lab/tree-roots-gale-1280x720-raster.png) | ![The conifer lying grey across the grass on its branches, its roots turned up out of the dirt where it stood, while the two young trees to its left stand](screenshots/garden-lab/tree-roots-uprooted-1280x720-raster.png) |
| 800×480 | ![The conifer bent toward the grass from its foot to its top, every branch still on it, and the young tree at the bed's left edge bent the same way](screenshots/garden-lab/tree-roots-gale-800x480-raster.png) | ![The conifer lying grey across the grass on its branches, its roots turned up out of the dirt where it stood, while the two young trees to its left stand](screenshots/garden-lab/tree-roots-uprooted-800x480-raster.png) |

The pictures are from the window-free renderer without the text, with the
trees' clock held at tick 600: 12 s into the gale on all its roots, and 14 s
into the gale that followed the cutting of both side roots in the calm. While
the wood is physical the grove's line gives the roots after it: the living
trees' anchors with the most loaded one, the wind, with its push while that
rises or drops, and the anchors pulled out and trees uprooted since planting. A
selected root shows what its anchor carries, or that it pulled out of the dirt.
A dead tree's roots are drawn under inspection, and wherever no anchor holds
them. A bid's marks now go with a point the bed has lost, where they stayed in
the air until the next decision. The status's `wood` adds `roots`: each
gripping root's anchor in `anchors`, with its `utilization` and the force it
carries along its root and across it, in `pull`; how far each living tree's
root plate has turned, in radians, in `leans`; the roots now `pulled` out; the
anchors the load has broken, in `pulls`; the trees `uprooted`; the
`dead_plates`, with each of their anchors' `cell` and the `dirt` it grips in
`dead_anchors`; and the `summary`. It adds `wind`, with its `name`, its `level`
and its `push` now.

`roots_tests` checks, with the trees' clock held, that the grown conifer and
the two young trees from its seeds made physical each have one body for their
roots, anchored at each root, the conifer's 28 among them, with each trunk's
foot hinged to it, and that the conifer's anchors together carry its weight
straight down; that a breeze and a gale lean it further each, load its roots to
lee most in the gale, the one beside its foot and the one that reaches farthest
and deepest, hold the windward roots down and the lee roots up, carry the
wind's push, and leave it as it stood when the wind drops, with no line of the
bed's text longer than the window; that with both side roots cut the same gale
pulls every anchor out, a few at a time, and the tree leaves the bed's plants,
falls toward the grass with its roots turned over and comes to rest there, the
same bodies as it stood on; that with either side root cut it holds; and that a
root made to let go grips nothing again through rest and growth and says so
when selected. With the clock running, it checks that the conifer killed by
drought stands on the anchors its roots had and leans in the gale; that from
tick 300 every root the trees grow is anchored before the next step, with the
plate as heavy as its roots; and that with its root toward the grass cut in the
breeze, the four roots the conifer grows back carry less than 0.05 at their
first step, where taking hold at once would load them to 0.43, are still taking
hold 3.5 s after they join and hold by 4 s, carry over 0.25 while the old
anchors carry less and the tree leans less, and leave it in the calm as the
tree that grew them back in the calm stands, within 0.01 of each anchor's load
and a hundredth of a degree of its lean. It checks that an anchor that gives
way in the step that moving the shade takes lets go there, even one whose root
is still taking hold. It checks that resting takes the living roots' bodies and
the wind, and that roots and a trunk's foot cut loose by hand fall out of the
bed and are cleared. `wood_tests` now measures a trunk's foot against where its
roots have carried it, and counts an anchor for every root of a sprouted tree.
The window-free
`garden_render_contract_tree_bed_roots_hold_a_tree_in_a_gale_until_they_are_cut`
draws the two pictures and counts the fallen tree's grey. The full-only
functional case above, once its snow has built up and while the bed runs, turns
the wind to a breeze and checks that a tree leans and that the eldest's roots
hold. The seed planted in the grass stands on a single root, which the breeze
pulls out within a few seconds of the bodies' motion at any speed, so the case
allows that one tree uprooted. Then it brings the calm back.

### Trenches and loose dirt (#225)

**Dig a trench** takes one column of the bed's dirt, from the soil surface to
its bottom row. It digs through the selected root, or else beside the roots of
the selected tissue's tree, or of the eldest tree: to windward first, then to
lee, wherever that column still has dirt. Nothing happens where the column has
none left. Like the wind, it makes the wood physical first. Before the next
step, every root in the trench lets go of the dirt for good, as a root the load
pulled out does, and so does any other anchor held there. A trench that cuts
the bed's dirt in two leaves the larger side in the bed, fixed. The rest comes
loose where it lay, a block of its own, on a floor laid under the bed with the
first trench. The anchors held in that dirt are handed to the block where they
hold ([anchors](design/material-connection-loads.md#anchors)). The block takes
whatever its roots put on it, so a tree rooted there stands no more firmly than
the block lies. A trunk's foot passes through the dirt its seed grips, the
bed's or a block's.

**Fill the trenches** puts back the dirt the trenches took, each cell as it
was, wherever no tissue above ground stands in it and no wood, snow or loose
dirt lies across it. It too makes the wood physical first. A root grips the
dirt put back only if it never let go: a root laid bare stays bare, and a loose
block stays loose. Roots that grow into the dirt grip it, as anywhere in the
bed. Resting the wood takes the living roots' anchors and leaves the loose
dirt where it lies. Made physical again, the roots grip the dirt they lie in,
the bed's or a block's. A block that falls out of the bed is cleared away, and
the roots that gripped it grip nothing again. Planting fresh brings the whole
bed back.

With seed 42 at tick 600, held there, the conifer's 28 roots fill columns 10 to
13 from the surface down to row 3, and columns 11 to 14 in rows 1 and 2, the
two above the bottom one. Its trunk stands in column 12. A trench through the
root at [13, 4] lays bare the seven roots in column 13, and they let go. The
dirt to windward of it comes loose: 104 cells in 13 columns, with the anchors
of the conifer's 19 roots in columns 10 to 12 and the young trees' 13. The two
roots that reach past the trench to lee still grip the bed. The block lies
where it was, and the tree leans 0.07 degrees toward the trench. Dug from
windward a column at a time instead, each through the column's lowest root,
trenches through columns 10, 11 and 12 leave 23, 16 and 9 anchors, and the tree
leans 0.06, 0.21 and 0.86 degrees toward them. The next, through column 13,
leaves only the two roots past it. The tree's weight pulls them out within a
fifth of a second, at up to 1.5 times their safe load, and the tree is
uprooted.

Beside the roots, the first trench goes to windward, through column 9. It cuts
loose the 72 cells beyond it, with the anchors of the young trees' 13 roots and
none of the conifer's. The second goes to lee, through column 15, and cuts
loose the conifer's root ball: the five columns its roots fill, 40 cells, with
all 28 anchors. In the calm the tree stands on it as it stood on fixed ground.
On fixed ground the gale leans the conifer 0.91 degrees. Here it tips the root
ball into the trench to lee, until 2.9 s after the wind begins to rise the
ball's top corner meets the trench's far wall, one cell across and eight deep,
with the ball turned 7.2 degrees and the tree leaning 8.3. Every root holds
until then. The wall stops the ball short, and the tree lurches on to 9.3
degrees, loading its anchors to 1.3 times their safe load. The first lets go at
3.03 s and the rest follow, and at 3.55 s the tree is uprooted and goes over
dead toward the grass. Six of its hinges break, the first at 3.08 s and the
last by 4.4 s, and its wood comes to rest 0.2 to 13.2 cells past where its
trunk stood. The three pieces that broke from it before it was uprooted, of
nine segments, two and two, live on as plants of their own. Its weight off it,
the ball rights itself by 5.5 s, back where it came loose, as the gale blows
on. With the gale starting up to eleven steps later, all 28 roots pull out and
six hinges break each time; with the trees' clock held at tick 598 or 599
instead, nine break. Filling then closes both trenches but for the top cell of
the one to lee, which the dead tree lies across.

A tree that loose dirt holds can rest away from where it grew, so no root of it
takes hold toward where its cell lies in the bed; each holds where it joins.
With its root ball cut loose and both trenches filled, the conifer in dirt that
supplies three quarters of the water it did runs short of water, and at 1x
grows 12 roots into the bed's dirt within 30 s. They hold where they join, and
none pulls out.

A tree's root feeds from the dirt it lies in (#804), as it would grip it: the
bed's where the bed has dirt at its cell, else a loose block's where its plate
has carried it. It feeds whether or not its anchor still holds, and at rest
from the block where it lies. A loose block gives what the bed's dirt would,
and never dries out. A root laid bare lies in no dirt and takes nothing until
filling puts the dirt back around it. Then it feeds again, though it grips
nothing. The conifer drops a bared root tip that has lain out of the dirt more
than 5 ticks, so filling saves only what it keeps: a tip filled in sooner, and
a bared root that joins roots still in the dirt to the tree ([Roots out of the
dirt](#roots-out-of-the-dirt-214)). Roots grow only into the bed's dirt, and
the grass's roots feed only from it. With its root ball cut loose, each of the
conifer's 28 roots takes in at the next decision exactly what it would in a bed
with no trench, and the young trees' 13 feed from the dirt cut loose to
windward. With the clock running at 16x, none of the conifer's tissue goes
short over the next 400 ticks, and it ends them with 118 tissues, as it does
with no trench. After the trench through column 13, the conifer's 19 roots in
the block it cuts loose feed from the block, and the two past the trench from
the bed's dirt, while the seven it lays bare take nothing. With the clock
running the tree lives on, keeping the seven, since each joins roots still in
the dirt to it, and within 100 ticks it grows eight roots in the bed's dirt
past the trench. Filling puts the dirt back around six of the seven bared
roots, and those feed again. The top cell, which the trunk's foot lies across,
stays open.

A trench cuts only the bed's dirt, never a loose block, and the larger side of
the bed always stays. A block is rigid: it neither crumbles nor settles, and
stops harder than soil would. The floor comes with the first trench, so a bed
that has none is as it was, in its bodies and its pictures.

| | Root ball cut loose | Tipped in the gale | Uprooted |
| --- | --- | --- | --- |
| 1280×720 | ![The conifer standing on a block of dirt between two open trenches, its roots inside the block](screenshots/garden-lab/tree-dirt-loose-1280x720-raster.png) | ![The root ball tipped into the trench toward the grass and wedged against its far wall, the conifer leaning with it and farther, every branch still on it](screenshots/garden-lab/tree-dirt-tipped-1280x720-raster.png) | ![The conifer lying grey at a slant across the grass, the foot of its trunk on the root ball between the open trenches and its roots, pulled out of the ball, lying across it into the trench beyond, and under it, still brown with green needles, the branches that broke from it before it was uprooted](screenshots/garden-lab/tree-dirt-uprooted-1280x720-raster.png) |
| 800×480 | ![The conifer standing on a block of dirt between two open trenches, its roots inside the block](screenshots/garden-lab/tree-dirt-loose-800x480-raster.png) | ![The root ball tipped into the trench toward the grass and wedged against its far wall, the conifer leaning with it and farther, every branch still on it](screenshots/garden-lab/tree-dirt-tipped-800x480-raster.png) | ![The conifer lying grey at a slant across the grass, the foot of its trunk on the root ball between the open trenches and its roots, pulled out of the ball, lying across it into the trench beyond, and under it, still brown with green needles, the branches that broke from it before it was uprooted](screenshots/garden-lab/tree-dirt-uprooted-800x480-raster.png) |

The pictures are from the window-free renderer without the text, with the
trees' clock held at tick 600: 4 s after the two trenches beside the conifer's
roots, and 3.3 s and 12 s into the gale that followed. Once a trench has cut
the dirt, the dirt has a line of its own after the grove's. It gives the
trenches, the cells they hold open and those filled back in, and the anchors
they laid bare. Then come the loose blocks, with their cells, the anchors that
grip them, the roots they fed at the last decision and the most any has turned.
The text's twelve lines then sit a little closer, so that the lowest stays
above the sun. A selected root laid bare by a trench says so, and one that
grips a loose block says its anchor is in loose dirt. In the status, each
anchor adds the entity of the `dirt` it grips, the bed's (1) or a block's.
`tree_bed` adds `dirt`: the `trenches`, the cells `open` and `filled`, the
anchors `bared`, the `blocks`, each with its `entity`, `cells`, `position`,
`angle` in radians, `anchors` and the `roots` it fed at the last decision, and
the `summary`.

`dirt_tests` checks, with the trees' clock held, that a trench through a root
takes its whole column and lays bare the seven roots in it, which let go before
the next step. It checks that the trench cuts the trunk's side loose with the
anchors in it, the conifer's 19 and the young trees' 13, the same anchors, now
held by the block, and that the block rests where it lay while the tree stands
as it stood, its foot touching nothing. It checks the text: why each root holds
what it holds, no line longer than the window, and the lowest above the sun. It
checks that two roots the conifer grows back, still taking hold of the bed's
dirt when a trench cuts it loose, hold the block where they then lie, that none
of the tree's roots goes on taking hold, and that the tree stands on the 18
roots left. It checks that trenches to windward and then to lee cut the root
ball loose with all 28 anchors, and that the gale tips the ball into the trench
until it wedges against the far wall, every root holding, then pulls all 28 out
of it, so that the tree is uprooted and its 54 segments fall, while the ball,
its weight off it, rights itself back where it came loose. Three pieces, of
nine segments, two and two, broke from it before its last root let go and live
on; the rest dies as it is uprooted. The tree breaks into eight pieces as it
lands: six still lie in one another as one tangle, two come clear of the rest,
and none lies in another tangle. Filling then closes both trenches but for the
top cell to lee, which the dead tree lies across. With the clock running, the
ball cut loose and the trenches filled, the 12 roots the conifer grows into the
bed's dirt, short of water in dirt that supplies three quarters of it, hold
where they join: none pulls out. It checks that filling puts back every cell
but those the trunk's foot lies across, and that a root that lost its dirt
grips none as the tree grows on. It checks that trenches a column at a time
leave fewer anchors and a greater lean, until the tree's weight pulls the last
two out, and that filling then grips none of them. It checks that digging at
rest, resting, a block lost out of the bed and planting fresh leave no anchor
or joint behind. It checks that the root ball cut loose feeds each of the
conifer's roots at the next decision just as the bed's dirt does in a bed with
no trench, and that with the clock running none of the tree's tissue goes short
over 200 decisions, and the ball still feeds each root, even one then pulled
out of it. It checks that after the trench through column 13 the roots in the
block and past the trench feed and the seven it laid bare take nothing, that at
rest the roots feed from the block where they lie, and that once the trench is
filled the bared roots under the dirt feed again but grip nothing. Throughout,
the dirt keeps all 256 of its cells, and each anchor holds the dirt its root
grips. `world::tests::anchor` adds moving and loose supports, turned gravity
and an anchor handed to another support
([qualification](design/material-connection-loads.md#qualification)). The
window-free
`garden_render_contract_tree_bed_a_root_ball_cut_loose_tips_into_its_trench_in_a_gale`
draws the three pictures. It checks that the trenches take about a sixteenth of
the dirt's brown, and counts the fallen tree's grey. The full-only functional
case, after resting the wood, digs a trench beside the eldest tree's roots,
which makes the wood physical, and then a second. It checks that each loose
block counts the anchors that grip it, that some anchor grips loose dirt and
that at the next decision some block feeds roots, and then fills the trenches
back in.

### The trees' sense of balance (#225)

While the wood is physical, each living tree's brain senses its balance at
every decision ([Balance](plants.md#balance-225)). Before the trees bid, the bed
measures each tree that stands on a root plate: how far the plate has turned
from upright against gravity, where the weight of its wood lies from the
trunk's foot, with its needles and cones and any snow fastened on it, and the
load on each hinge and anchor over its safe load, with the capacity it has
left. Its roots pulled out of the dirt or laid bare by a trench count as lost.
The bed measures once a decision, a tick of its clock at its playback speed,
while its bodies step sixty times a second up to 8x and more often above it, so
that it measures at most eight times in each second of their motion. Paused,
the trees make no decisions, and their brains keep the balance of the last one.
At rest the bed measures nothing, and the brains see no balance. The conifer's
rules read what the hinges and anchors carry ([Wood and roots that answer
strain](#wood-and-roots-that-answer-strain-214)), and a decision moves no body.

With seed 42 at tick 600, held there, the grown conifer stands straight in the
calm. Its weight, 29.4, lies 4.81 cells over its foot and 0.05 to the left, on
28 anchors with all their capacity. The most loaded anchor carries 0.12 of its
safe load, and the most loaded hinge 0.29. Twelve seconds into the gale it
leans 0.9 degrees toward the grass, its weight lies 0.14 cells that way, the
most loaded anchor carries 0.61 and the most loaded hinge 0.53. Light snow on
the tip of the lowest branch toward the grass adds its 1.0 to the weight as it
builds up, draws the weight 0.19 cells toward it, and the most loaded hinge
carries 0.64. Cleared, the weight lies where it did. A trench through column 13
leaves 21 anchors, and the seven roots it laid bare count as lost.

With both side roots cut, 15 anchors hold the conifer in the calm, the most
loaded at 0.20. In the gale that follows, the first anchor reaches its safe
load 2.0 s after the wind begins to rise, with the tree leaning 1.5 degrees and
its weight 0.14 cells toward the grass. The anchors past their safe load spend
their capacity, and at 2.35 s the first lets go, at a lean of 1.7 degrees. The
rest follow within 0.7 s while the lean grows to 10 degrees and the weight to
0.79 cells past the foot, until the last lets go and the tree is uprooted.

Those times are with the trees' clock held. With it running, the conifer grows
back the roots it lost, four at a decision: cut in the calm, it has 27 anchors
again within three decisions, so a gale that rises from calm finds them
regrown. Cut while the gale blows, it goes over within 1.25 s at 2x or slower,
before the roots it grows back can hold it: at 1x before it makes a decision.
At 4x, with the next decision a quarter of one away, it grows them back four at
a decision, but as it leans they carry past their safe load and let go one
after another, and after 22 decisions, 5.5 s, the gale uproots it. At 8x the
roots it grows back take hold, each its share of the load by where it holds.
Six let go before they have, and it stands through half a minute of the gale,
ending on 34 anchors with the most loaded at 0.50 of its safe load. Faster, it
does the same, since the bodies then move faster too. A conifer that no load
strains does the same, though at 4x it stands 0.28 s longer.

While the wood is physical, the tree's line ends with what its brain saw at the
last decision: its lean and where its weight lies, right toward the grass or
left. A selected point's bid line adds what held it then: `hold 0.10 of safe,
capacity left 1.00`. In the status, each of the grove's `trees` adds its
`balance`, null at rest, with its `lean` in milliradians, its `center` up and
across in thousandths of a cell, its `mass` in thousandths, its `anchors`,
`anchor_load` and `hinge_load` in thousandths of the safe load, its `capacity`,
`failing` and `lost`. Each tissue that bid adds its `hold`, null where nothing
held it, with its `load` and `integrity` in thousandths.

`balance_tests` checks, with the trees' clock held, that at rest no point sees
a balance or a hold; that standing, every point sees what the bed measured just
before the decision, each hold reads as the bed's inspection shows it, and the
tree's line says what its brain saw; that a gale leans the tree and its weight
toward the grass and loads its roots and wood, while a decision leaves the
bodies where they were; that with both side roots cut, 15 anchors carry more,
and in the gale one reads failing before any lets go, their capacity only
drains, and each that lets go is counted lost while the tree leans further,
until it is uprooted and nothing is measured; that light snow weighs what it
has built up, draws the tree's weight toward it and, cleared, gives it back;
and that a trench's bared roots count as lost. With the clock running a frame
at a time, as the lab runs it, it checks that the conifer grows cut roots back
four at a decision to 27 anchors, and that cut while the gale blows, it goes
over within two seconds at 1x and at 4x once more than 15 roots have let go,
while at 8x the roots it grows back hold it: three roots past their safe load
let go before they take hold, and through half a minute of the gale the rest
hold and the tree leans less and less. It checks that in the gale, 8 s of the
lab's updates at 8x, 4 s at 16x and 1 s at 64x leave the trees deciding the
same and their wood as loaded and turned, bit for bit. The full-only functional
case checks that in the breeze some tree's brain sees it lean toward the grass,
with its anchors and what holds each point, and that at rest no brain sees
either.

### Wood and roots that answer strain (#214)

The conifer answers what its hinges and anchors carry ([The hand-written
conifer](plants.md#the-hand-written-conifer)). A hinge or anchor that carries
half its safe load or more is strained. Wood whose own hinge is strained bids to
thicken ahead of every needle, branch and cone, and while any of its hinges or
anchors is strained the tree's leader, tiers and tips grow no wood, though a
seedling hemmed in before its first needle still climbs past the blades. While
an anchor is strained, the tree drops no root, living or dead, since a dead root
still anchors it, but for a living root tip kept out of the dirt, which anchors
nothing ([Roots out of the dirt](#roots-out-of-the-dirt-214)). A root whose own
anchor is strained grows another root beside it, and the two share what it
carried: while the tree has the surplus of energy a branch grows from, whether
or not it is short of water or nutrients, after strained wood thickens and
ahead of every needle, branch and cone. Wood a size
thicker is wider by the square root of its size, and its hinge holds as the cube
of its width, so wood of size 2 thickened to 3 holds 1.8 times the load. At rest
nothing is measured and nothing is strained, so the resting bed grows as it did.

With seed 42 at tick 600, made physical and held 8 s, light snow on the lowest
branch's tip holds the branch's root at 0.64 of its safe load. Growing on at
16x, the conifer thickens the segment by the trunk to size 3 at tick 606, six
decisions later, and the next at tick 618. At tick 680, 5 s in, the root
carries 0.35 and no hinge in the tree is strained. With the light snow cleared
and heavy snow laid in its place, the clock held, the branch breaks 0.98 s
later beyond the two segments that thickened, and four segments fall. A conifer
that no load strains leaves the branch as it grew: after the same 5 s its root
carries 0.60, and heavy snow breaks the whole branch at its root 0.72 s after
it is laid.

Made physical while the bed runs, the wood swings as it first takes its weight,
and the lowest branch's root carries 0.61 at the decision of tick 602 and 0.52
at that of tick 606. The conifer bids to thicken it, so from tick 602 the bed
grows otherwise than one whose wood rests, though in the minute to tick 1560 it
gains the same 25 segments and ends with the same 110 bodies. The physical wood
pictures show it: under heavy snow laid at tick 728, the two segments of the
lowest branch nearest the trunk bid to thicken, and the snow breaks the whole
branch from the trunk, which grows a new first segment.

Twelve seconds into the gale, the conifer's most loaded hinge is on the thin
trunk at [12, 17], at 0.53, and its most loaded anchor, beside its foot at [13,
7], carries 0.61. Growing on at 16x, the conifer thickens that segment to size
3, where after 30 s it carries 0.29, and its strained roots grow four more
beside them, 32 in all. After 30 s no hinge or anchor of it carries half its
safe load: the trunk's foot, already as thick as wood grows, size 16, still
carries 0.46, and the most loaded anchor 0.48. A conifer whose wood answers no
strain carries 0.54 at the trunk's foot by then.

Across twelve bed seeds, the 12 s of the gale before the minute broke 17
hinges, in the beds of seeds 8 and 34. Then a minute at 16x from tick 600 broke
21 more without the response. With the canopy held but no root grown for strain
it broke none, and with roots grown for strain but the canopy not held, 22.
With both it broke none. Each way, the gales of seeds 8 and 34 uprooted a young
tree, pulling out its 12 roots. The conifer planted at the start lost none of
its 28 roots. Without roots grown for strain it grew no more, and with them it
grew three to ten more, with the canopy held or not: at the end of the minute
its most loaded anchor carried 0.45 to 0.53 of its safe load, against 0.60 to
0.61 without them. A young tree's anchors can be strained in the gale while
none of its hinges is, and then its canopy spreads no further. Which young
trees grow depends on where each seed lands, and the response changes when
cones drop, so a seed's minute can go either way. With seed 42, three hinges
break without the response, three with roots grown for strain alone, and none
with the canopy held, alone or with roots grown for strain. Twelve seconds
after the wind drops, every tree still standing in the 48 beds leans less than
0.2 degrees.

With seed 42, the conifer grows four roots beside its strained anchors in the
minute, 32 in all, and ends it with its most loaded anchor under half its safe
load, where without them it grows none and ends at 0.61. The young tree at the
bed's left edge, grown from its seed before the gale, grows seven beside its
own, 16 in all. No root lets go and no wood breaks either way. With seed 42,
then, roots grown for strain hold up no tree that would fall without them: they
leave its anchors more to spare.

Losing two of its roots leaves the conifer short of water. At tick 600 its 28
roots take up 448, 16 each, against a water upkeep of 383, and two roots fewer
cannot cover upkeep with an eighth and two to spare. A tree short of water or
nutrients grows roots for them from the margin, 101 for the conifer then, and
it has 172 to spare. Roots cut away take their upkeep with them, 2 each. Roots
a trench lays bare cost theirs until the conifer drops them, and some it keeps
([Roots out of the dirt](#roots-out-of-the-dirt-214)). In dim light it can be
short without the margin, and from less than the margin it grows roots only
once its store of what runs short is under half ([Roots from less than the
margin](#roots-from-less-than-the-margin-214)). So a root grows for strain
whether or not the tree is short. In the gale with seed 42, a trench at column
10 lays bare the five roots there and leaves the conifer taking up 368 water
against an upkeep of 383. In a minute at 16x, two of its roots each grow a root
beside a strained anchor at its first decision, while it takes up less water
than its upkeep, and two more at its third. It drops the five bared roots in
ticks 607 to 611 and grows six short of water, and its most loaded anchor ends
the minute at 0.44 of its safe load, on 33 roots. Without roots grown for
strain it grows eight short of water and ends at 0.49, on 31. At 4x it ends the
same way. The two young trees left of the trench stand in the dirt it cuts
loose, where no root grows, and stand through the minute. With a side root cut,
both cut, or a trench at column 11, 13 or 14, at 10 and 11 or at 13 and 14, at
16x and at 4x, the conifer grows up to 30 roots for strain in the minute, the
most after both side roots are cut. Its most loaded anchor ends the minute as
loaded as without them, within 0.003, or less, by up to 0.20. Both side roots
cut, or trenches at columns 10 and 11 or at 13 and 14, leave it too few roots
at 4x: the gale uproots it within 2.3 s, with roots grown for strain or
without. At 16x it stands through the minute after the trenches either way, and
after both side roots are cut only with roots grown for strain: without them
the gale uproots it within 0.6 s, and with them 28 of its 54 roots pull out.

A new root takes hold of the dirt over 4 s and carries little of the load until
it has, so it grows no root for strain of its own while it takes hold. When
these rules were chosen, before only wood's sapwood paid upkeep, before the
bodies moved faster above 8x and before the bed took the world's gravity, roots
grown instead beside every anchor that was not strained, while any of the
tree's anchors was, broke six hinges across the twelve seeds and uprooted one
young tree, but they set one another off, since a root still taking hold
carries little: in the gale while it grows, the conifer grew 26 roots in 12
decisions at 16x, 54 in all. Leaving out roots still taking hold stopped that,
but then the twelve seeds broke 29 hinges and uprooted two young trees.

The threshold for roots, `brace`, is apart from `strain`. With the canopy held
from 0.4 of the safe load, the twelve seeds broke no hinge in the minute,
whether roots grew for strain from 0.4 of the safe load, from half of it or not
at all. Each way the gales of seeds 8 and 34 uprooted a young tree.

`tree_policy_contract` checks the rules
([Verification](plants.md#verification)), `wood_tests` the snow, and
`balance_tests` that in the gale a young tree whose anchors are strained, and
none of its hinges, spreads its canopy no further, that the conifer grows roots
beside its strained anchors and ends the gale with its most loaded anchor under
half its safe load, and that after a trench at column 10 it grows them short of
water.

### Roots out of the dirt (#214)

A root a trench lays bare lies in no dirt. It takes nothing up and anchors
nothing, yet costs its upkeep. The plants count each living root's ticks out of
the dirt, which do it no harm, and the conifer drops a living root tip once it
has lain out of the dirt more than `root_bare_ticks`, 5 ticks, as it drops a
needle kept in shade, and even while an anchor is strained ([The hand-written
conifer](plants.md#the-hand-written-conifer)). A root goes with everything
beyond it, so the conifer drops only tips: a trench's bared roots go from the
tips in, and a bared root that joins roots still in the dirt to the tree stays.
Without a trench no root lies out of the dirt, so the twelve bed seeds' minute
of the gale comes out the same, tissue for tissue, whether or not the conifer
drops roots, with the canopy held or not and roots grown for strain or not.

Trenches at columns 10 and 11, dug 12 s into the gale with the trees' clock
held at tick 600, lay bare all 12 of the conifer's roots on the side the gale
blows from, and leave it short of water and nutrients, with 172 to spare
against a margin of 101. In a minute at 16x it drops the 12 bared roots from
the tips in, from tick 607 to 612, under a second after the trenches, each once
it has lain out of the dirt more than five ticks. It grows 19 roots, short of
water and beside its strained anchors, and its water store never falls under
half. The gale pulls four of its roots out, and it stands through the minute on
the other 31, its most loaded anchor at 0.48 of its safe load, though in the
minute it carries up to 1.22. Without roots grown for strain it grows 16 and
ends on 28 of its 32 roots at 0.56, the gale pulling out four. At 4x the gale
uproots it within 2.3 s, with roots grown for strain or without. The two young
trees left of the trenches, which stand in the dirt they cut loose, stand
through the minute. The minute starts as a tick of the bed's clock begins.
Started at any of 32 points through a tick, it leaves every tree standing
through its first 15 s, though the gale pulls two or four roots out in them.
When the gale rose instead for 13 ticks at 1x, the trees' clock running, and
the trenches came at tick 613, it uprooted no tree and pulled no root out
within 15 s of the minute, wherever the rise began in a tick, at any of 60
points a sixtieth of a second apart.

Kept, with `root_bare_ticks` at its most, the 12 bared roots stay out of the
dirt through the minute, holding nothing and taking nothing up, and cost their
upkeep: at its end the conifer pays more of each resource than when it drops
them. In full light it has energy to spare all the same, so it grows the same
19 roots and stands on the same 31 in the dirt, its most loaded anchor at 0.46.
Without roots grown for strain it ends on 28 in the dirt at 0.53, and at 4x the
gale uproots it with them or without. With `root_soil` at its most too, so that
it grows no root from less than the margin, nothing changes: in full light it
never has less.

Trenches at columns 13 and 14 lay bare nine roots, the seven in column 13 and
the two at their tips in column 14. In the gale the conifer keeps them all. In
dim light it drops them, and is left with no root from which to grow one into
the bed's dirt ([Roots from less than the
margin](#roots-from-less-than-the-margin-214)).

`plants::tests` checks that a root out of the dirt counts its ticks there and
takes no damage from them, `tree_policy_contract` the rule
([Verification](plants.md#verification)), and `balance_tests` that after
trenches at columns 10 and 11 the conifer drops the 12 bared roots from the
tips in within a second, grows roots short of water and beside its strained
anchors, and stands through the minute on all of them, and that kept, they cost
it more upkeep, while it grows the same roots and
stands on the same.

### Roots from less than the margin (#214)

A tree short of water or nutrients grows roots for them from the margin the
leader climbs from, 6 plus a quarter of its energy upkeep, into dirt that
supplies some of what runs short ([The hand-written
conifer](plants.md#the-hand-written-conifer)). A tree in dim light, or paying
for roots that take up nothing, can be short without the margin. So once its
store of what runs short is under half, a root grows another from a surplus of
3, as a branch does, where a root grown from the margin would and at the same
priority, though only into dirt that supplies at least `root_soil`, 500
thousandths, of what runs short. Under the default physiology a new root takes
up at least half again what it costs there. The tree bed's dirt supplies all
its water while the water is on, and none in a drought, when the tree grows no
root for water either way.

In full light the grown conifer has the margin even so: it takes in 555 energy
against an upkeep of 383, 172 to spare against a margin of 101. In light at
three quarters of full it takes in 415, 32 to spare. Trenches at columns 10 and
11 then lay bare 12 of its roots, with no wind blowing, and leave it short of
water. In a minute at 16x it drops the 12 from tick 607 to 612. Its water store
falls under half by tick 626, to 3026 of 6710, and from then it grows 12 roots
from less than the margin into the bed's dirt, which supplies water. Its store
holds 2852 of 6580 at the least, it never runs dry, none of its tissue is
damaged, and it stands through the minute on all 28 of its roots, its most
loaded anchor at 0.31 of its safe load at most and 0.22 at the end. At 4x it
carries as much.

Growing none from less than the margin, with `root_soil` at its most, the
conifer grows no root short of water. At 16x its water store is empty within 4
s, its tissue is damaged from 7 s, and it dies standing at 34 s. At 4x it runs
dry at 14 s, its tissue is damaged from 29 s, and it ends the minute alive on 8
roots.

A single trench at column 11 or 13 does the same in that light. After the one
at column 11 the conifer drops six of the seven bared roots, and once its store
is under half grows eight roots from less than the margin, the store keeping at
least 3253. After the one at column 13 it keeps the seven, which join its roots
past the trench to it, and grows eight, the store keeping at least 3319. With
`root_soil` at its most it grows none, runs dry within 11 s or 9 s, and dies
standing at 51 s either way. In the gale, after trenches at columns 10 and 11,
the conifer's strained roots grow others beside them first ([Wood and roots
that answer strain](#wood-and-roots-that-answer-strain-214)): it grows 18 for
strain at 16x and none from less, and growing roots from less changes nothing.
In full light, in the twelve bed seeds' minute of the gale, it changes two of
the 48 beds: those of seeds 3 and 13 with the canopy held and no root grown for
strain.

Trenches at columns 13 and 14 lay bare nine roots and leave the conifer's other
roots in the dirt they cut loose to windward, into which no root grows. In that
light it drops the nine, and has no root left from which to grow one into the
bed's dirt: it grows none, runs dry within 6 s, its tissue is damaged from 10
s, and it is uprooted at 38 s, with `root_soil` at its default or at its most.
In the gale it is uprooted within a second.

`tree_policy_contract` checks the rule
([Verification](plants.md#verification)), and `balance_tests` that in light at
three quarters of full, after trenches at columns 10 and 11, the conifer grows
12 roots from less than the margin once its water store is under half, never
runs out of water and stands through the minute on all its roots, where growing
none from less than the margin, it runs out within 4 s and dies standing.

### A conifer's life (#214)

One bed from seed 42 takes the conifer from its seed to dead wood, its wood
physical from the first segment. Each step is one of the bed's controls, and
between them the bed runs at 16x, its bodies moving two seconds in each second
of the run, so what follows each step is the conifer's own growth and the
bodies' physics. `life_tests` runs the same steps and checks the counts and
ticks below exactly, and the loads, droops, angles and times within bounds. The
controls, by the tick they are pressed at:

- Tick 0: physical wood.
- Tick 480: the wind to the gale, and at tick 608 back to the calm.
- Ticks 704 and 752: dig, twice.
- Tick 800: light snow, cleared at tick 880.
- Tick 960: heavy snow, cleared at tick 1008.
- Tick 1040: water off, and on again at tick 1180.
- Tick 1220: shade on, moved left to column 15, and off at tick 1260.
- Tick 1300: water off, and on again at tick 1479, once the conifer has died.
- Tick 1543: the wind to the gale, and at tick 1735 back to the calm.
- Tick 1863: a fresh tree and grass.

Made physical at tick 0, the bed grows as a resting bed does, tissue for
tissue, until tick 185, when the hinge where the conifer's lowest branch away
from the grass meets the trunk, at [11, 10], carries half its safe load. At its
next decision, at tick 186, the conifer bids to thicken that segment, as a
conifer at rest, which no load strains, does not, and from then on the two beds
differ. To tick 480 no hinge carries more than 0.72 of its safe load and no
anchor more than 0.16. By then it has grown as much wood as the resting bed's
conifer, and as many roots, 28, at the same ticks: each of its 54 segments of
wood is a body hinged to what it grew from, and each of its roots anchors its
roots' body in the dirt.

The gale rises at tick 480, once the conifer has grown its wood. Its most
loaded anchor first carries half its safe load at tick 502, and roots whose own
anchors carry half grow more beside them, one at a time from tick 504: by tick
608 it has 33 roots to the resting bed's conifer's 28. Its anchors carry at
most 0.57 of their safe load. None of its wood grows, and no wood breaks and no
root pulls out, the young trees' either. By tick 704 it has 36 needles, as many
as the resting bed's conifer.

Trenches beside its roots, to windward at column 8 and then to lee at column
19, cut its root ball loose: 80 cells of dirt holding all 33 of its anchors.
The dirt cut loose to windward holds the 15 roots of the young tree at column 0
and the two of a seedling at column 6. In the calm the conifer stands on the
ball as it stood on fixed ground.

Light snow on the lowest branch's tip on the grass's side bends the branch, and
the tip droops 0.25 cells where it drooped 0.16. The branch's three segments
nearest the trunk carry more than half their safe load, and no other hinge
does. The conifer thickens the one by the trunk from size 2 to 3, the only wood
that grows in those 5 s. Cleared, the thicker branch springs back to 0.13
cells, higher than it hung before the snow. Heavy snow in its place breaks the
branch at tick 968 beyond its segment nearest the trunk, and its five outer
segments fall, to live on what they took with them. The stub at [13, 10]
waits for a bright enough reading at [14, 10]. The bed has more empty
cells than it can measure in a tick. The conifer used to grow a tip when
the light probes skipped that cell and shed it again when they found
shade. Now only the original branch falls. At tick 1040, two seconds after
the snow clears, the conifer has 49 wood segments.

Then 140 ticks without water. A tissue short of water for 60 ticks loses a
point of health a tick, and the conifer's lowest falls to 37. Watered, each
recovers 10 points a tick, and 7 ticks later all are whole and none is short.
The fallen branch, with no roots, has long since used the water it took, and
the last of its tissue dies at tick 1140. It then lies grey, and its cells are
free.

Shade over the crown's grass side kills the seven needles under it in 40 ticks.
The rest of the crown still feeds the tree. The conifer drops nine bare
segments and grows none back in the shade. It ends with 40 wood segments,
all 20 needles on the other side and all 33 roots. The bed is full when
the shade lifts at tick 1260. In the next 40 ticks the bed refuses all
56 bids to grow. None of the seven needles grows back.

Without water again, the conifer dies. Its tissues start to lose health 79
ticks after the water stops, and the last of them dies 100 ticks later, at tick
1479. It dies standing. All 40 segments of its wood stay hinged where they
grew, and the root ball holds the dead roots at all 33 anchors. The young trees
die with it, and the bed then holds 119 segments of dead wood. The plants hold
none of the conifer's tissue, so it pays no upkeep, and watered again, neither
it nor the young trees grow.

The gale then blows against the dead tree. The root ball, ten cells across and
eight deep, turns less than a tenth of a degree. All 33 anchors hold, the
tree leans about 0.43 degrees and no dead wood breaks. In the calm the
dead tree stands up again. A fresh tree and grass leave the world with the
dirt's body alone, and no joint.

The snow controls load only living wood, and snow slides off wood that dies,
so the dead tree bears the gale rather than snow. A trench beside the roots
goes by a living tree's roots, so the trenches are dug while the conifer
lives.

### The saved conifer (#229)

A host that cannot wait for a tree to grow takes in one that grew here. The
bed's conifer, grown at rest from seed 42 to tick 600, the tree in the
pictures above, is saved in `crates/engine-core/assets/grown-conifer.json`
as an [established organism](plants.md#established-organisms-229): each of its
tissues on a line of its own, at its cell relative to its seed's, then each
tissue's link to the one it grew from. It has 119 tissues, all at full health:
54 segments of wood with sizes summing to 183, 36 needles summing to 96, 28
roots summing to 56, and a cone of size one. It stands 15 cells above its seed
and spans 13 columns, and its roots reach 6 cells below the seed and 2 to
either side. It brings reserves of 6,422 nutrients, 6,326 water and 6,326
energy.

Clock and Garden Lab use the [same growth and low-light rules](plants.md#rest-in-low-light).
To watch the tree spend reserves, switch Light to dark at tick 600 and
leave the roots supplied. At tick 1,024 the conifer pays a full round of
upkeep. Switch Light back to full sun to see its stores recover. The lab's
playback speed remains independent of Clock's six-second plant step.

`grown_conifer` reads the file, and `grow_conifer` grows the conifer again in
a fresh bed. A test checks that the two agree, line for line. A change to the
plants or the bed that grows a different conifer fails it. To save the new one,
run the test with `SPACEWARS_SAVE_GROWN_CONIFER` naming the file:

```sh
SPACEWARS_SAVE_GROWN_CONIFER=$PWD/crates/engine-core/assets/grown-conifer.json \
  cargo test --locked --profile ci -p scenario-garden-lab --lib -- the_saved_conifer
```
