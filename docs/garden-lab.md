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
pause, restart and return in vector and raster modes, retaining growth,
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
| Pause / resume, single step, faster, slower | As in the grass bed, from 1x to 64x. While the wood is physical, a single step moves its bodies a sixtieth of a second instead of growing a tick. |
| Light | Cycles full sun (1000), dim room (50), 250, 500 and dark (0). |
| Sun | Cycles the sun 15 degrees from the left, overhead, and 15 degrees from the right. |
| Nutrients, water | Each toggles its soil supply between 1000 and 0. |
| Shade, shade left, shade right | A bar high above the bed, first over the grass's seed. Left and right also move it. |
| Underground inspection | Shows or hides roots and the links between tissues. |
| Inspect next tissue | Moves the pink selection through the bed's tissue in ID order. |
| Bids on/off | Shows or hides each point's last bid. |
| Cut a branch or root | Cuts the selected wood and everything beyond it, if it is off its tree's trunk, or the selected root of a tree and every root that grew from it, unless it is the tree's seed; otherwise the planted tree's lowest branch, on the grass's side first. The cut tissue's shares are lost. Physical wood falls where it was cut, and a cut root no longer holds its tree. |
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
at tick 570. At tick 600 its branch tiers reach 6, 5, 4, 3 and 2 cells to each
side, and it carries 36 needles and 32 roots down to depth 6. Needles cover
both sides of the top tiers and the whole sunny side of the lower ones; on the
shaded side of the lowest two, only the last two cells are lit enough to keep
them. It takes in 521 energy a tick and pays 429 in upkeep, 4 of it for two
young cones. The grass fills its 32 tissues. Its nearest blade dies in the crown's shadow at tick 513 and the
next by tick 900, and the six beyond live. Cut at tick 600, the lowest branch
on the grass's side grows back only as a one-cell stub under the tiers above,
which the tree keeps. A top branch, in the light, grows back to its full two
cells within 200 ticks. Under the overhead sun the hand-written conifer stops
at 11 cells: each needle under a tier keeps 450 of the sun, which pays little
more than its upkeep and the wood carrying it, and the leader waits for a
surplus it never reaches.

From tick 572 the grown tree hangs a cone below the tip of each of its lowest
branches, the only tips with an open cell beneath them. The first ripens and
drops at tick 606, and its seed lands under the crown at column 16. It never
sprouts, and it is cleared away 180 ticks later. The next two land beyond the
crown, at columns 2 and 26, at ticks 614 and 638, and each sprouts at its first
decision. At tick 787 the bed reaches its 256 tissues. The young trees then
grow only into room that shed tissue frees: by tick 850 they stand 9 and 10
cells tall, and they are no taller at tick 2000. Every seed the tree drops from
tick 787 on lands under its crown and finds no room to sprout. By tick 1000 the
tree has dropped 5 seeds, and 2 have been cleared away. By tick 2000 it has
dropped 10: the two that sprouted, seven cleared away, and one still lying
under the crown.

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
| 1280×720 | ![A young conifer eleven cells tall with four tiers of branches and sprays of needles along them, most marked with red dots, beside eight green blades of grass, with the sun up to its left](screenshots/garden-lab/tree-growing-1280x720-raster.png) | ![The grown conifer, fourteen cells tall, five tiers of branches shortening toward the top, needles along every left branch and the top tiers but only at the ends of the lowest right ones, beside a grey and an amber blade of grass and six green ones, with a young cone hanging below each of its lowest branches](screenshots/garden-lab/tree-grown-1280x720-raster.png) | ![The same conifer with its lowest right branch and that branch's cone gone](screenshots/garden-lab/tree-cut-1280x720-raster.png) | ![The same conifer with a one-cell stub where its lowest right branch was, between two young conifers grown from its seeds](screenshots/garden-lab/tree-stub-1280x720-raster.png) |
| 800×480 | ![A young conifer eleven cells tall with four tiers of branches and sprays of needles along them, most marked with red dots, beside eight green blades of grass, with the sun up to its left](screenshots/garden-lab/tree-growing-800x480-raster.png) | ![The grown conifer, fourteen cells tall, five tiers of branches shortening toward the top, needles along every left branch and the top tiers but only at the ends of the lowest right ones, beside a grey and an amber blade of grass and six green ones, with a young cone hanging below each of its lowest branches](screenshots/garden-lab/tree-grown-800x480-raster.png) | ![The same conifer with its lowest right branch and that branch's cone gone](screenshots/garden-lab/tree-cut-800x480-raster.png) | ![The same conifer with a one-cell stub where its lowest right branch was, between two young conifers grown from its seeds](screenshots/garden-lab/tree-stub-800x480-raster.png) |

At tick 200 the tree is 11 cells tall with four tiers. That tick, three of its
points' bids won, and 20 were refused (red) because the wood behind them could
not yet carry more foliage. At tick 600 it is grown, with a young cone below
each of its lowest branches, and the grass's nearest blade is grey, with the
next amber. Cut, the lowest right branch goes with its two needles and its
cone, and by tick 800 a one-cell stub stands in its place, between two young
trees grown from its seeds.

| | A ripe cone, and a seed under the crown | Young trees from its seeds | A seedling in the grass | The sapling it stays |
| --- | --- | --- | --- | --- |
| 1280×720 | ![The grown conifer with a ripe rust-colored cone hanging below the tip of its lowest left branch and a smaller one below its lowest right branch, and a tan seed lying on the soil under the crown's right side](screenshots/garden-lab/tree-cones-1280x720-raster.png) | ![The grown conifer between two young conifers nine and ten cells tall, the right one beyond the grass, with a tan seed lying under the crown](screenshots/garden-lab/tree-seedlings-1280x720-raster.png) | ![The planted conifer, still young, beside the grass, and among the grass's blades a seedling two cells of wood tall with needles above the blades on either side](screenshots/garden-lab/tree-seedling-in-grass-1280x720-raster.png) | ![The grown conifer beside the grass, among whose blades stands a sapling three cells of wood tall, its top cell and its left needles amber with drought](screenshots/garden-lab/tree-sapling-in-grass-1280x720-raster.png) |
| 800×480 | ![The grown conifer with a ripe rust-colored cone hanging below the tip of its lowest left branch and a smaller one below its lowest right branch, and a tan seed lying on the soil under the crown's right side](screenshots/garden-lab/tree-cones-800x480-raster.png) | ![The grown conifer between two young conifers nine and ten cells tall, the right one beyond the grass, with a tan seed lying under the crown](screenshots/garden-lab/tree-seedlings-800x480-raster.png) | ![The planted conifer, still young, beside the grass, and among the grass's blades a seedling two cells of wood tall with needles above the blades on either side](screenshots/garden-lab/tree-seedling-in-grass-800x480-raster.png) | ![The grown conifer beside the grass, among whose blades stands a sapling three cells of wood tall, its top cell and its left needles amber with drought](screenshots/garden-lab/tree-sapling-in-grass-800x480-raster.png) |

Planted fresh, at tick 612 the tree's left cone is ripe, the right one is
young, and its first seed lies on the soil under the crown. By tick 1000 two of
its seeds have grown into young trees beyond the crown, and another seed lies
under it. Planted in the grass at tick 100, a seed has sprouted between two
blades by tick 110, its needles above them. By tick 600 it is a sapling, its
top and one spray of needles amber with drought. The pictures come from the window-free
renderer, without the text. `SPACEWARS_GARDEN_RENDER_ARTIFACTS=<dir> cargo test
--locked --profile ci -p engine-client garden_render_contract_tree_bed`
regenerates all sixteen, and the eight of [physical wood](#physical-wood-224).

`tree_bed_contract` covers that growth with an exact replay; light reaching
the blades, and the shade's shadow falling along the sun from the left and
straight beneath it overhead; showing the bed from the grass controls with its
own cursor, clock and settings while the grass bed waits, the 64x limit, pause,
step and the 2000-tick stop; both cuts; and fresh planting under the same
settings. It follows every seed the tree drops to tick 1000: none lands on the
grass; those beyond the crown sprout at their first decision and grow needles;
those under it never sprout and are cleared away, the first refused for shade
alone; the bed fills to its 256 tissues; and the run replays. It plants a seed
in the grass, lifting the grass from its column with its shares, and checks
that the seedling climbs above the blades, grows no root of its own, takes in
less water than it pays and stays a living sapling, and that planting again
there does nothing. A seed still goes in beneath the young tree that reaches
over that column by tick 1000. The window-free
`garden_render_contract_tree_bed_draws_wood_needles_bids_grass_cones_and_seeds`
counts wood, needle, blade, winning-bid, cone and seed pixels at 1280x720 and
800x480. It checks that hidden bids draw nothing, that a cut removes wood and
needles from the picture, that cones and a seed show at tick 612, and that the
young trees add wood by tick 1000, and exports preview-only PNG, SVG and state
files when `SPACEWARS_GARDEN_RENDER_ARTIFACTS` is set.

The full-only functional case
`garden_lab_tree_bed_grows_cuts_and_returns_in_both_renderers` drives the real
launcher in vector and raster modes. It shows the tree bed from the grass
controls, runs it at 64x, checks every tree point's bid in the status, the
grown tree with needles lit through the tree above them and the dead blade in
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
wood it grows on. Gravity is 9.81 cells per second squared, a cell being a
meter. The bodies move in real time, a step for each of the lab's sixty updates
a second. An air drag of 1 per second settles a branch within seconds, rather
than the most of a minute wood's own damping would take. Living wood is solid
to all but living wood: dead wood and loose snow land on it, and it lands on
the dirt. Living wood passes living wood, since its segments overlap where they
join, and the two bodies of a hinge never touch. A trunk's foot stands half in
the dirt, and passes through it. Light passes living wood's bodies, since its
tissues shade at their cells: the bed names them to the light as transparent.
Turned off, the living wood, its roots' bodies and any snow leave the world,
the wind drops, and the trees grow on as their cells stand.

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
same bodies, moving as they were, drawn grey with what grew on them. The tree
loses those tissues and their shares of the stores, as in any cut. Wood hinged
to living wood comes away from it, and keeps its other hinges, so a tree that
dies stands on them, its foot still on its roots, which die with it and hold
on, until it breaks or is uprooted. Dead wood, and snow that slid off it, lands
on the dirt and on living wood, passes through dead wood and shades where it
lies. Wood that dies lies in the living wood it came away from, as a branch's
first segment starts inside its trunk. So it passes through all wood until a
step finds it clear of the living wood, and is never thrown out of it. Dead
wood that living wood grows into, or is built over when the wood is made
physical again, passes through it the same way. What rests on a branch falls
through it when that branch dies, since dead wood passes through dead wood. A
box ends at the cells its wood spans, so a thick trunk's lowest segments, which
a capsule's rounded ends would push into the soil, stand clear of it. The bed
keeps at most 256 segments of dead wood, as many as it has tissues, and past
that clears away the wood that died first, with all that died with it, its
roots among it. Dead wood and roots that fall out of the bed are cleared away
too. Resting the wood leaves dead wood where it is, and replanting the bed
removes it.

**Light snow** and **Heavy snow** lay a block of snow of mass 1 or 5 on top of
the selected wood, or else on the tip of the planted tree's lowest branch, on
the grass's side first, and make the wood physical if it is not. The snow's
weight builds up over a second, so that it bends the branch rather than
striking it. The same control again clears it, and the other replaces it,
building up from the weight already there if it lands on the same wood. A load
that exhausts a hinge breaks it, and the wood beyond falls as dead wood. A cut
while the wood is physical drops the branch the same way. Snow on wood that
dies slides off. Resting the wood clears the snow.

With seed 42 at tick 600, held there, the grown conifer's most loaded hinge is
the root of its lowest branch toward the grass, six cells of wood, five of size
two and a tip of size one. Its own weight holds that hinge at 0.32 of its safe
load, after a first swing to 0.58, and its tip droops 0.29 cells, after a first
swing to 0.53. The tip settles within 0.01 cells in 6 s, and without the air's
drag it would take 46 s. The thicker lowest branch on the other side droops
0.17. Each droop includes the 0.01 cells the whole tree sinks on its roots.
Light snow on the first branch's tip doubles its droop to 0.61 cells, at 0.63
of the root's safe load, after swinging it to 0.69; laid at its full weight at
once, it would swing it to 0.83. Cleared, the branch springs back to within
0.01 of where it hung. Heavy snow bends it to 1.20 cells at its tip and breaks
its root 0.98 s after it is laid, at 1.2 times the safe load. The broken branch
first touches the dirt a third of a second later, and the snow lands by its
tip. The same light snow adds 0.16 cells to the thicker branch's tip against
0.32 to the thinner one's, and laid by the trunk on the thinner branch's first
segment, it adds 0.02, a twentieth as much, to that branch's tip. With the
clock running, the conifer answers the light snow on the tip ([Wood and roots
that answer strain](#wood-and-roots-that-answer-strain-214)).

A branch that falls lands on the branch below. On the grass's side the second
tier's branch, five cells of wood, hangs two cells above the lowest. Cut away,
it lands on the lowest branch with a blow that loads its root to 0.99 of its
safe load, and then lies on it, 3 cells above the dirt: the root carries 0.55
where it carried 0.32, and its tip droops 0.43 cells where it drooped 0.29. The
third tier's branch, four cells of wood, cut away instead, lands on the
second's, whose root then carries 0.19 where it carried 0.12. Cut away in turn,
the second tier's branch drops with what it carried onto the lowest, which
breaks 0.8 s later at 1.41 of its safe load, and the three branches lie on the
dirt. Under light snow on its tip the lowest branch carries 0.63, and the
second tier's branch alone, cut onto it, breaks it 1.1 s later. Light snow on
the tip of the third tier's branch slides off when that branch is cut, and
comes to rest with it on the second's, which holds both at 0.30.

Made physical at tick 600 and held there 8 s while it settles, then growing on
at 16x, the conifer and the young trees from its seeds gain 48 segments in a
minute, to tick 1560, and segments are reshaped 219 times. No hinge is refused
or breaks. Checked every 5 s, none carries more than 0.35 of its safe load, and
no segment lies more than 0.008 cells from the wood it hangs from. No hinge is
strained, so over the first 30 s the trees grow exactly as at rest: a bed whose
wood rests reaches the same tissues, stores and ledger at the same tick.
The minute of the lab's updates takes 12% more processor time than at rest,
4.49 s against 4.01 s at the best of five runs each on a busy machine; the wood
alone, before it stood on roots, took 9% more. It ends with 106 bodies, three
of them the trees' roots. The light's work counts each living segment and root
plate it passes as a collider record, 14,204 against 134 at rest, with the same
rays and footprints. Growing on at once instead, the trees decide during the
first swing, which strains the lowest branch's root, and from tick 606 they
grow otherwise ([Wood and roots that answer
strain](#wood-and-roots-that-answer-strain-214)): in the minute the bed gains 45
segments and ends with 103 bodies. Heavy snow laid
after 8 s of that growth, at tick 728, breaks the lowest branch 1.1 s later, one
segment out from the trunk: the conifer thickens the segment by the trunk as
the snow builds up, and it holds. Made physical at tick 30 and run at 64x, the
grove reaches 102 segments by tick 2000 without a break. Without water
at 64x from tick 600, the conifer dies at tick 776, and its 54 segments stand
as dead wood without a break.

Shed wood is the brain's to avoid. After the functional case's cut at tick 650
and its seed in the grass, the young tree from the seed at x 26 grows a branch
tip into [23, 10] at tick 775, over the grass. The seedling's needles lie above
and below it and its trunk beyond, so the tip is bare and has nowhere to
reach. A bare tip under another plant waits for the plant to give way (#214),
since its cell stays as open and lit as when it grew there: shed, it would grow
back at once. Before, it was shed and grew back 25 times by tick 856, paying
for its wood each time, and physical, each tip shed fell as a segment of dead
wood, 24 by tick 854. Now it grows once. The seedling's top dies back and is
shed by tick 855, and the tip grows a needle above it the next tick. Physical,
the only dead wood by then is that top, two segments.

| | Under its own weight | Heavy snow, about to break | Broken, on the dirt | Dead, standing |
| --- | --- | --- | --- | --- |
| 1280×720 | ![The conifer between two young trees, its lowest right branch tilted slightly down from the trunk](screenshots/garden-lab/tree-wood-settled-1280x720-raster.png) | ![The conifer with a block of snow on the tip of its lowest right branch, which bends down toward the grass, with bids to thicken on its four segments nearest the trunk](screenshots/garden-lab/tree-wood-heavy-snow-1280x720-raster.png) | ![The conifer with only the first segment of its lowest right branch, the rest of which lies grey on the dirt between the trunk and the grass with the snow at its tip](screenshots/garden-lab/tree-wood-fallen-1280x720-raster.png) | ![Three conifers standing grey and dead on their grey roots over dead grass, the broken branch lying grey by the big one's trunk](screenshots/garden-lab/tree-wood-dead-tree-1280x720-raster.png) |
| 800×480 | ![The conifer between two young trees, its lowest right branch tilted slightly down from the trunk](screenshots/garden-lab/tree-wood-settled-800x480-raster.png) | ![The conifer with a block of snow on the tip of its lowest right branch, which bends down toward the grass, with bids to thicken on its four segments nearest the trunk](screenshots/garden-lab/tree-wood-heavy-snow-800x480-raster.png) | ![The conifer with only the first segment of its lowest right branch, the rest of which lies grey on the dirt between the trunk and the grass with the snow at its tip](screenshots/garden-lab/tree-wood-fallen-800x480-raster.png) | ![Three conifers standing grey and dead on their grey roots over dead grass, the broken branch lying grey by the big one's trunk](screenshots/garden-lab/tree-wood-dead-tree-800x480-raster.png) |

| | Caught by the branch below | Broken under two |
| --- | --- | --- |
| 1280×720 | ![The conifer with its third right branch lying grey along the second, which holds it](screenshots/garden-lab/tree-wood-caught-1280x720-raster.png) | ![The conifer without its three lowest right branches, which lie grey in a heap on the dirt by its trunk](screenshots/garden-lab/tree-wood-broke-under-1280x720-raster.png) |
| 800×480 | ![The conifer with its third right branch lying grey along the second, which holds it](screenshots/garden-lab/tree-wood-caught-800x480-raster.png) | ![The conifer without its three lowest right branches, which lie grey in a heap on the dirt by its trunk](screenshots/garden-lab/tree-wood-broke-under-800x480-raster.png) |

The pictures are from the window-free renderer without the text. The first four
have the trees growing at 16x: 8 s after the wood became physical at tick 600,
0.9 s after heavy snow was laid, 3 s after that, and at tick 1110, 2 s after
the conifer died of the drought that turning the water off at 64x began. The
last two hold the trees' clock at tick 600: 8 s after the third tier's branch
on the grass's side was cut away, and 10 s after the second tier's was cut in
turn. The render contract's command above regenerates them with the others. The
light's line gives the wood after it while the wood is physical or any is dead:
its hinges with the most loaded one, the snow, the dead segments against the
cap, and the breaks. A selected wood tissue shows its hinge's load and turn.
The status's `tree_bed` adds `wood`: whether it is `physical`; each living wood
tissue's hinge, with its `utilization`, its `turn` in radians from the rest it
was joined at and how far its wood's end hangs below its cell, in `droop`; the
`snow`, with its `mass`, the wood it is `on`, whether it is still `fastened`
there, whether, slid off, it is `parting` from living wood it lies in, and the
`share` of its weight built up; the `dead` segments and the cap, `max_dead`,
with how many of them are `parting`; the `breaks`; the `work` of keeping the
bodies in step with growth, in segments `grown`, `reshaped`, `died` and
`cleared`, with the hinges `refused` a new beam and the last `refusal`; the
world's `bodies` and `colliders`; and the `summary`.

`wood_tests` checks, with the trees' clock held, that the grown tree made
physical is first drawn where it was, then sags and settles near the droop and
load above; that light snow bends the lowest branch and that it springs back
when cleared; that the same snow bends the thicker branch and one nearer the
trunk less; that heavy snow breaks the branch within 2 s, takes its tissue from
the tree and leaves it and the snow at rest on the dirt, drawn grey, and that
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
which holds it; that the conifer killed by drought stands as dead wood on its
hinges for 5 s, and replanting removes it; and that past a cap of ten, the
first branch cut is cleared with its hinges when the second falls. With the
clock held again, it checks that the third tier's branch, cut away, lies on the
second's, which carries more for it, and that the second's, cut in turn, breaks
the lowest under the two, leaving all three on the dirt with one hinge gone for
each cut and the break; that a cut branch's first segment alone goes on passing
through wood, that none is thrown, that at rest all of it falls to the dirt,
and that physical again the segment lying in the rebuilt trunk passes through
it without moving; and that snow on a cut branch slides off and comes to rest
with it on the branch below. From the cut at tick 650 and the seed in the
grass, at rest and physical, it checks that the young tree's bare tip under
the seedling grows into its cell once and waits there, that it grows a needle
above it once the seedling's top is gone, and that physical, only that top,
two segments, falls as dead wood. The window-free
`garden_render_contract_tree_bed_physical_wood_bends_breaks_falls_and_dies_standing`
counts living wood, grey wood and snow pixels at both viewports, and
`garden_render_contract_tree_bed_living_wood_catches_a_cut_branch_and_breaks_under_two`
counts the grey wood caught and then fallen. The full-only functional case
above makes the wood physical and lays light snow on the tip of the lowest
branch left after its earlier cut while the bed waits. It checks that the
branch droops as the trees grow on, then, with the bed waiting again, slows it
to 16x and checks that a cut moves the lowest branch's segments from the hinges
to the dead wood and that the snow stays fastened unless its branch was cut. It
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
hundredth of wood's stiffness and a twelfth of its strength, 2,000 and 240, so
a root gives an eighth of a cell before the dirt lets go of it, and pulls out
long before it would snap. An anchor carries its stiffness times how far its
own cell has moved. So the anchors share the tree's weight evenly, and share
whatever turns the tree by where they hold: roots that reach wide and deep
carry the most of it, at the longest arms. The anchors' springs do not damp, so
that they share a load by where they hold, whatever order they joined in. The
dirt soaks up the plate's motion instead: its speed and its turn die away at 30
per second for each root that grips the bed's dirt, over the plate's mass, 100
per second for the grown conifer, whose 32 roots weigh 9.6, besides the air's
drag. Loose dirt moves with what it holds, and soaks up nothing. Grass keeps
its roots as they were, with no bodies.

A load the grip cannot hold safely charges the same connection law as an
overloaded hinge, and an anchor it exhausts lets go for good: its root grips
nothing again, at rest or physical, for as long as its tree has it. What it
carried passes to the anchors that are left. A tree whose last anchor lets go
is uprooted: it leaves the bed's plants, as in a cut at its seed, and its wood
and roots die where they are and fall. A tree that dies standing keeps its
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

With its root toward the grass cut away, and the seven beyond it, the conifer
at tick 600 leans 0.37 degrees in the breeze on the 24 anchors left, the most
loaded at 0.36. Its clock running at 1x, it grows four roots back at tick 601,
the most loaded of them carrying 0.01 at its first step. Once they hold, the
most loaded of them carries 0.32, the old anchors 0.27 at most, and the tree
leans 0.27 degrees. In the calm again it stands at 0.043 degrees, every anchor
within 0.0002 of what it carries in the tree that grew the same four roots
back in the calm. Had the roots held where they joined, they would have
carried 0.01 at most in the breeze, and in the calm they would have held the
tree more than three times as far over, toward the lean they grew under. Had
they taken hold in a single step, the most loaded would have carried 0.38 at
once before it settled to the same 0.32.

**Wind** is the bed's sideways load, toward the grass: calm, a breeze and a
gale in turn, of 2 and 6 per unit of sail. It makes the wood physical if it is
not, and rises and drops by the gale's push in 3 s, so that it leans on a tree
rather than striking it. A segment's sail is the face it turns to the wind, as
deep as it is wide: its length where it stands and its width where it points
along the wind, with 0.15 per size for each needle tissue on it and 0.05 for
each cone. The wind is still at the dirt and full from 4 cells above it. It
pushes living wood, and dead wood while it still stands: joined, through the
wood it grew on, to roots that have not turned 45 degrees from where they grew.
Fallen wood lies where it fell. Resting the wood drops the wind.

With seed 42 at tick 600, held there, the grown conifer's wood weighs 28.9 and
its 32 roots 9.6. Its anchors carry that weight between them, the most loaded
at 0.10 of its safe load, and the tree sinks 0.01 cells on them. The breeze
pushes it with 84, a fifth of its weight: it leans 0.22 degrees on its roots,
its top moves 0.6 cells toward the grass, and the most loaded anchor carries
0.22. That anchor is the root that reaches farthest toward the grass and
deepest, at [15, 1]. The gale pushes the tree with 271, seven tenths of its
weight: it leans 0.70 degrees, its top moves 1.9 cells, that anchor carries
0.50, the trunk's foot 0.48 and its most loaded hinge, on the thin trunk at
[12, 17], 0.61. The dirt holds its windward roots down and its lee roots up:
the column of roots farthest to windward, which pressed on the dirt in the
calm, now pulls up on it. Nothing lets go, and in the calm again the tree
stands as it stood.

Roots cut away leave the rest to carry more. The root that leaves the seed
toward the grass has seven more beyond it, and the one on the other side six.
With either cut, the conifer still stands in the gale, its most loaded anchor
at 0.83 or 0.74. With both cut, 17 anchors hold it in the calm, at 0.17 at
most. The same gale then pulls them out: the first lets go 3.0 s after the wind
begins to rise, as the gale's push nears its full strength, with the tree
leaning 1.6 degrees, and the other 16 follow within 0.9 s. Uprooted, the tree
goes over toward the grass and comes to rest within 12 s of the wind beginning
to rise. It lies on its branches, reaching 14.3 cells from where it stood, with
its root plate turned 74 degrees out of the dirt. Five of its dead hinges break
in the fall, and all 54 segments stay in the bed.

At tick 1200 the conifer and the two young trees from its seeds, twelve roots
each, stand in the gale with their most loaded anchors at 0.53, 0.40 and 0.59.
Made physical at tick 600 and held 8 s, then growing on at 16x for a minute,
the trees end on 56 anchors with none above 0.11 when checked every 5 s, none
let go, and they grow exactly as at rest. The conifer
killed by drought stands on its dead roots' 32 anchors, and leans in the gale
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
| 1280×720 | ![The conifer bent toward the grass from its foot to its top, every branch still on it](screenshots/garden-lab/tree-roots-gale-1280x720-raster.png) | ![The conifer lying grey across the grass on its branches, its roots turned up out of the dirt where it stood](screenshots/garden-lab/tree-roots-uprooted-1280x720-raster.png) |
| 800×480 | ![The conifer bent toward the grass from its foot to its top, every branch still on it](screenshots/garden-lab/tree-roots-gale-800x480-raster.png) | ![The conifer lying grey across the grass on its branches, its roots turned up out of the dirt where it stood](screenshots/garden-lab/tree-roots-uprooted-800x480-raster.png) |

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
`dead_plates`; and the `summary`. It adds `wind`, with its `name`, its `level`
and its `push` now.

`roots_tests` checks, with the trees' clock held, that the grown conifer made
physical has one body for its roots, anchored at each of its 32 roots, with its
trunk's foot hinged to it, and that the anchors together carry its weight
straight down; that a breeze and a gale lean it further each, load the anchor
farthest to lee and deepest most, hold the windward roots down and the lee
roots up, carry the wind's push, and leave it as it stood when the wind drops,
with no line of the bed's text longer than the window; that with both side
roots cut the same gale pulls every anchor out, a few at a time, and the tree
leaves the bed's plants, falls toward the grass with its roots turned over and
comes to rest there, the same bodies as it stood on; that with either side root
cut it holds; and that a root made to let go grips nothing again through rest
and growth and says so when selected. With the clock running, it checks that
the conifer killed by drought stands on the anchors its roots had and leans in
the gale; that from tick 300 every root the trees grow is anchored before
the next step, with the plate as heavy as its roots; and that with its root
toward the grass cut in the breeze, the four roots the conifer grows back carry
less than 0.05 at their first step, where taking hold at once would load them
to 0.38, are still taking hold 3.5 s after they join and hold by 4 s, carry
over 0.25 while the old anchors carry less and the tree leans less, and leave it
in the calm as the tree that grew them back in the calm stands, within 0.001 of
each anchor's load. It checks that an anchor that gives way in the step that
moving the shade takes lets go there, even one whose root is still taking hold.
It checks that resting takes the living roots' bodies and the wind, and that
roots and a trunk's foot cut loose by hand fall out of the bed and are cleared.
`wood_tests` now measures a trunk's foot against where its roots have carried
it, and counts an anchor for every root of a sprouted tree. The window-free
`garden_render_contract_tree_bed_roots_hold_a_tree_in_a_gale_until_they_are_cut`
draws the two pictures and counts the fallen tree's grey. The full-only
functional case above, once its snow has built up and while the bed runs, turns
the wind to a breeze, checks that a tree leans on roots that hold, and brings
the calm back.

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

With seed 42 at tick 600, held there, the conifer's 32 roots fill columns 10
to 13 from just under the surface down to the row above the bottom one, and
reach into columns 14 and 15 in the two rows above the bottom one. Its trunk
stands in column 12. A trench through the root at
[13, 4] lays bare the seven roots in column 13, and they let go. The dirt to
windward of it comes loose: 104 cells in 13 columns, with the 21 anchors of
the roots in columns 10 to 12. The four roots that reach past the trench to lee
still grip the bed. The block lies where it was, and the tree stands as it
stood. Dug from windward a column at a time instead, trenches through columns
10, 11 and 12 leave 25, 18 and 11 anchors, and the tree leans 0.07, 0.23 and
0.64 degrees toward them. The next, through column 13, leaves only the four
roots past it. The tree's weight pulls them out within a second, at up to 1.4
times their safe load, and the tree is uprooted.

Beside the roots, the first trench goes to windward, through column 9. It cuts
loose the 72 cells beyond it, which hold no root. The second goes to lee,
through column 16, and cuts loose the conifer's root ball: the six columns its
roots fill, 48 cells, with all 32 anchors. In the calm the tree stands on it as
it stood on fixed ground. On fixed ground the gale leans the conifer 0.70
degrees. Here it tips the root ball into the trench to lee, until the ball's
top corner meets the trench's far wall, one cell across and eight deep. The
ball turns 7.2 degrees and the tree leans 7.9. No root pulls out: the most
loaded anchor carries up to 1.06 of its safe load as the ball tips, and
settles at 0.52. The wall stops the ball short and the crown whips on. About
four seconds after the wind begins to rise, the trunk snaps at [12, 17], ten
cells above the dirt, and the crown above it falls dead toward the grass, nine
segments of wood, one of whose hinges breaks as it lands. That jolt comes close
to what the wood and the roots can bear. With the gale starting up to eleven
steps later, the ball tips to 7.2 degrees each time and every root holds, and
the crown breaks as it lands in half of them. With the trees' clock held at
tick 598 or 599 instead, a branch tip two segments long breaks away too, half a
second after the top.
Filling then closes the trench to windward. The one to lee stays open
where the root ball lies in it. Once the gale drops, the ball rights itself on
its own weight and the tree's, within 3 s, back where it came loose, and the
tree stands up with it. Filling again closes the trench to lee around it.

A tree that loose dirt holds can rest away from where it grew, so no root of
it takes hold toward where its cell lies in the bed; each holds where it joins.
With the ball tipped and the trench to windward filled, the conifer short of
water grows seven roots into the filled dirt within 30 s at 1x. Held where they
join, they carry 0.02 of their safe load at most and the ball stays wedged. Had
they taken hold toward where the tree grew, they would have carried up to 1.04
of it, and drawn the ball back upright against the gale.

A tree's root feeds from the dirt it lies in (#804), as it would grip it: the
bed's where the bed has dirt at its cell, else a loose block's where its plate
has carried it. It feeds whether or not its anchor still holds, and at rest
from the block where it lies. A loose block gives what the bed's dirt would,
and never dries out. A root laid bare lies in no dirt and takes nothing until
filling puts the dirt back around it. Then it feeds again, though it grips
nothing. The conifer drops a bared root tip that has lain out of the dirt more
than 5 ticks, so filling saves only what it keeps: a tip filled in sooner, and
a bared root that joins roots still in the dirt to the tree ([Roots out of the
dirt](#roots-out-of-the-dirt-214)). Roots grow only into the bed's dirt, and the
grass's roots feed only from it. With its root ball cut loose, each of the
conifer's 32 roots takes in at the next decision exactly what it would in a bed
with no trench. With the clock running at 16x, none of the conifer's tissue
goes short over the next 400 ticks, and it ends them with 124 tissues, where
with no trench it has 123. Before, its tissues went short 15 ticks after the
trenches, and it died 175 ticks after them. Tipped into the trench by a gale
200 ticks after the trenches, the ball keeps every root's anchor through the
jolt and feeds all 32. After the trench through column 13, the 21 roots in the
block it cuts loose feed from the block, and the four past the trench from the
bed's dirt, while the seven it lays bare take nothing. With the clock running
the tree lives on, keeping the seven, since each joins roots still in the dirt
to it, and within 100 ticks it grows four roots in the bed's dirt past the
trench. Filling puts the dirt back around six of the seven bared roots, and
those feed again. The top cell, which the trunk's foot lies across, stays open.

A trench cuts only the bed's dirt, never a loose block, and the larger side of
the bed always stays. A block is rigid: it neither crumbles nor settles, and
stops harder than soil would. The floor comes with the first trench, so a bed
that has none is as it was, in its bodies and its pictures.

| | Root ball cut loose | Tipped in the gale |
| --- | --- | --- |
| 1280×720 | ![The conifer standing on a block of dirt between two open trenches, its roots inside the block](screenshots/garden-lab/tree-dirt-loose-1280x720-raster.png) | ![The root ball tipped into the trench toward the grass, the conifer leaning with it and its broken crown lying grey by the grass](screenshots/garden-lab/tree-dirt-tipped-1280x720-raster.png) |
| 800×480 | ![The conifer standing on a block of dirt between two open trenches, its roots inside the block](screenshots/garden-lab/tree-dirt-loose-800x480-raster.png) | ![The root ball tipped into the trench toward the grass, the conifer leaning with it and its broken crown lying grey by the grass](screenshots/garden-lab/tree-dirt-tipped-800x480-raster.png) |

The pictures are from the window-free renderer without the text, with the
trees' clock held at tick 600: 4 s after the two trenches beside the conifer's
roots, and 12 s into the gale that followed. Once a trench has cut the dirt, the
dirt has a line of its own after the grove's. It gives the trenches, the cells
they hold open and those filled back in, and the anchors they laid bare. Then
come the loose blocks, with their cells, the anchors that grip them, the roots
they fed at the last decision and the most any has turned. The text's twelve lines then sit a little closer, so that
the lowest stays above the sun. A selected root laid bare by a trench says so,
and one that grips a loose block says its anchor is in loose dirt. In the
status, each anchor adds the entity of the `dirt` it grips, the bed's (1) or a
block's. `tree_bed` adds `dirt`: the `trenches`, the cells `open` and
`filled`, the anchors `bared`, the `blocks`, each with its `entity`, `cells`,
`position`, `angle` in radians, `anchors` and the `roots` it fed at the last
decision, and the `summary`.

`dirt_tests` checks, with the trees' clock held, that a trench through a root
takes its whole column and lays bare the seven roots in it, which let go before
the next step. It checks that the trench cuts the trunk's side loose with the
21 anchors in it, the same anchors, now held by the block, and that the block
rests where it lay while the tree stands as it stood, its foot touching
nothing. It checks the text: why each root holds what it holds, no line longer
than the window, and the lowest above the sun. It checks that two roots the
conifer grows back, still taking hold of the bed's dirt when a trench cuts it
loose, hold the block where they then lie, that none of the tree's roots goes
on taking hold, and that the tree stands on the 21 roots left. It checks that
trenches to windward and then to lee cut the root ball loose with all 32
anchors, and that the gale tips the ball into the trench until it wedges
against the far wall, every root holding, the top snapped and the fallen crown
broken once more. Filling then
closes only the trench to windward, and once the gale drops the ball rights
itself and filling closes the other. With the clock running and the ball
tipped, the seven roots the conifer grows into the filled trench hold where
they join: none pulls out, and the ball stays wedged. It checks that filling puts back every cell but those the
trunk's foot lies across, and that a root that lost its dirt grips none as the
tree grows on. It checks that trenches a column at a time leave fewer anchors
and a greater lean, until the tree's weight pulls the last four out, and that
filling then grips none of them. It checks
that digging at rest, resting, a block lost out of the bed and planting fresh
leave no anchor or joint behind. It checks that the root ball cut loose feeds
each of the conifer's roots at the next decision just as the bed's dirt does in
a bed with no trench, and that with the clock running none of the tree's tissue
goes short over 200 decisions. Tipped by a gale, the ball holds every root,
and still feeds each, even one then pulled out of it. It checks that after the
trench through column 13 the roots in the block and past the trench feed and the
seven it laid bare take nothing, that at rest the roots feed from the block
where they lie, and that once the trench is filled the bared roots under the
dirt feed again but grip nothing. Throughout, the dirt keeps all 256 of its
cells, and each anchor holds the dirt its root grips. `world::tests::anchor`
adds moving and loose supports, turned gravity and an anchor handed to another
support ([qualification](design/material-connection-loads.md#qualification)).
The window-free
`garden_render_contract_tree_bed_a_root_ball_cut_loose_tips_into_its_trench_in_a_gale`
draws the two pictures. It checks that the trenches take about a sixteenth of
the dirt's brown, and counts the broken crown's grey. The full-only functional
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
while its bodies step sixty times a second. Paused, the trees make no
decisions, and their brains keep the balance of the last one. At rest the bed
measures nothing, and the brains see no balance. The conifer's rules read what
the hinges and anchors carry ([Wood and roots that answer
strain](#wood-and-roots-that-answer-strain-214)), and a decision moves no body.

With seed 42 at tick 600, held there, the grown conifer stands straight in the
calm. Its weight, 28.9, lies 4.75 cells over its foot and 0.05 to the left, on
32 anchors with all their capacity. The most loaded anchor carries 0.10 of its
safe load, and the most loaded hinge 0.32. Twelve seconds into the gale it
leans 0.7 degrees toward the grass, its weight lies 0.29 cells that way, the
most loaded anchor carries 0.50 and the most loaded hinge 0.61. Light snow on
the tip of the lowest branch toward the grass adds its 1.0 to the weight as it
builds up, draws the weight 0.19 cells toward it, and the most loaded hinge
carries 0.63. Cleared, the weight lies where it did. A trench through column
13 leaves 25 anchors, and the seven roots it laid bare count as lost.

With both side roots cut, 17 anchors hold the conifer in the calm, the most
loaded at 0.17. In the gale that follows, the first anchor reaches its safe
load 2.7 s after the wind begins to rise, with the tree leaning 1.4 degrees and
its weight 0.31 cells toward the grass. The anchors past their safe load spend
their capacity, and at 3.0 s the first lets go, at a lean of 1.6 degrees. The
rest follow within 0.9 s while the lean grows to 11.8 degrees and the weight to
1.01 cells past the foot, until the last lets go and the tree is uprooted.

Those times are with the trees' clock held. With it running, the conifer grows
back the roots it lost, four at a decision: cut in the calm, it has 29 anchors
again within three decisions, so a gale that rises from calm finds them
regrown. Cut while the gale blows, it goes over within 1.5 s at 2x or slower,
before the roots it grows back can hold it: at 1x it makes one decision first.
At 4x and faster the roots it grows back take hold, each its share of the load
by where it holds, and it stands through two minutes of the gale. At 4x, with
the next decision a quarter of one away, it grows them back four at a decision
to 29 anchors. Before the new roots hold, the most loaded anchor carries up to
1.09 of its safe load, and one root lets go, leaving 28. At 8x with the next a
whole decision away one root lets go too, and at 16x none. A conifer that no
load strains does the same.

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
bodies where they were; that with both side roots cut, 17 anchors carry more,
and in the gale one reads failing before any lets go, their capacity only
drains, and each that lets go is counted lost while the tree leans further,
until it is uprooted and nothing is measured; that light snow weighs what it has
built up, draws the tree's weight toward it and, cleared, gives it back; and
that a trench's bared roots count as lost. With the clock running a frame at a
time, as the lab runs it, it checks that the conifer grows cut roots back four
at a decision to 29 anchors, and that cut while the gale blows, it goes over
within two seconds at 1x, while at 4x the roots it grows back hold it: one
root past its safe load lets go before they take hold, and through half a
minute of the gale the rest hold and the tree leans less and less. The
full-only functional case checks
that in the breeze some tree's brain sees it lean toward the grass, with its
anchors and what holds each point, and that at rest no brain sees either.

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
branch's tip holds the branch's root at 0.63 of its safe load. Growing on at
16x, the conifer thickens the segment by the trunk to size 3 at tick 606, six
decisions later, and the next at tick 624. At tick 679, 5 s in, the root
carries 0.37 and no hinge in the tree is strained. With the light snow cleared
and heavy snow laid in its place, the clock held, the branch breaks 1.2 s later
beyond the two segments that thickened, and four segments fall. A conifer that
no load strains leaves the branch as it grew: after the same 5 s its root
carries 0.60, and heavy snow breaks the whole branch at its root a second after
it is laid.

Made physical while the bed runs, the wood swings as it first takes its weight,
and the lowest branch's root carries up to 0.59 at the decisions of ticks 606 to
609. The conifer bids to thicken it at each, and at tick 606 that bid takes a
ripe cone's place among its four. The cone drops its seed five ticks later, and
where a seed lands is drawn from the tick it drops at, so from there the young
trees grow otherwise: in the minute to tick 1560 the bed gains 45 segments
rather than 48, and ends on 58 anchors rather than 56. The physical wood
pictures show it. A young tree on the grass's side has grown otherwise by tick
728, the four segments of the lowest branch nearest the trunk bid to thicken
under heavy snow, and the snow breaks the branch one segment out from the
trunk, since the segment by the trunk thickens as the snow builds up.

Twelve seconds into the gale, the conifer's most loaded hinge is on the thin
trunk at [12, 17], at 0.61, and its most loaded anchor carries 0.50. Growing on
at 16x, the conifer thickens that segment to size 3, where after 30 s it
carries 0.33. Its wider, heavier top loads the trunk's foot, already as thick
as wood grows, size 16, from 0.48 to 0.50, so the conifer stays strained while
the gale blows and spreads no further. Its strained roots grow more beside
them, and after 30 s its most loaded anchor carries just under half its safe
load.

Across twelve bed seeds, a minute of the gale at 16x from tick 600 broke 41
hinges and uprooted one young tree without the response. With the canopy held
but no root grown for strain it broke 38 and uprooted four young trees, and
with roots grown for strain but the canopy not held it broke 39 and uprooted
four. With both it broke 25 and uprooted none, and no root let go. The conifer
planted at the start kept all 32 of its roots each way, and with roots grown
for strain it grew five or six more on every seed: at the end of the minute its
most loaded anchor carried 0.43 to 0.48 of its safe load, against 0.53 to 0.59
without them. A young tree's anchors can be strained in the gale while none of
its hinges is, and then its canopy spreads no further. Which young trees grow
depends on where each seed lands, and the response changes when cones drop, so
a seed's minute can go either way. With seed 42 nothing breaks without the
response, four hinges break and one young tree is uprooted with the canopy held
alone, and nothing breaks with both; with seed 1, nine hinges break without the
response, two with the canopy held alone, and none with both. Twelve seconds
after the wind drops, every tree in the 48 beds stands within 0.9 degrees of
upright.

With seed 42, the conifer grows five roots beside its strained anchors in the
minute, 37 in all, and ends it with its most loaded anchor under half its safe
load, where without them it grows none and ends at 0.59. A young tree that
sprouts at column 2 as the gale blows grows six beside its own, 14 in all. The
response changes where seeds land, and without it the young tree sprouts at
column 5 instead. It grows from four segments of wood to nine in ticks 700 to
703, and in the gale its most loaded hinge climbs to 1.12 of its safe load by
tick 707, when its most loaded anchor first carries half its safe load. The
hinge breaks, and seven segments fall as dead wood. The tree then loses all its
roots but one, which the gale pulls out. With roots grown for strain from the
tick it sprouts, it falls the same way: its roots first bid to grow for strain
at tick 707, and are outbid. The young tree at column 2, with no root grown for
strain from the tick it sprouts, stands on 12 roots. With seed 42, then, roots
grown for strain hold up no tree that would fall without them: they leave its
anchors more to spare.

Losing two of its roots leaves the conifer short of water. At tick 600 its 32
roots take up 512, 16 each, against a water upkeep of 431, and two roots fewer
cannot cover upkeep with an eighth and two to spare. A tree short of water or
nutrients grows roots for them from the margin, 113 for the conifer then, and it
has 98 to spare. Roots cut away take their upkeep with them, 2 each, and six or
more cut leave it the margin. Roots a trench lays bare cost theirs until the
conifer drops them, and some it keeps ([Roots out of the
dirt](#roots-out-of-the-dirt-214)). From less than the margin it grows roots
only once its store of what runs short is under half ([Roots from less than the
margin](#roots-from-less-than-the-margin-214)). So a root grows for strain
whether or not the tree is short. In the gale with seed 42, a trench at column
10 lays bare the seven roots there and leaves the conifer taking up 400 water
against an upkeep of 431. In a minute at 16x, three of its roots grow roots
beside their strained anchors at its first decision, while it takes up less
water than its upkeep. It drops the seven bared roots in ticks 607 to 612, then
grows one more root for strain and four short of water, and its most loaded
anchor ends the minute at 0.46 of its safe load, on 33 roots. Without roots
grown for strain it grows eight short of water and ends at 0.48. At 4x it ends
at 0.49 with them and 0.48 without. With a side root cut, both cut, or a trench
at column 11, 13, 14 or 15 or at 14 and 15, at 16x and at 4x, it grows up to
nine roots for strain in the minute, and none to two by a trench at column 13 or
beyond. Its most loaded anchor ends the minute as loaded as without them or
less, by up to 0.26, but for the root at [10, 7] cut: it grows one root for
strain and four fewer short of water, and ends at 0.48 against 0.44. A trench at
column 15, or at 14 and 15, lays bare two or four roots that join no root in the
dirt to the tree. The conifer drops them within 2 s, and then grows no root
short of water; kept, they leave it short, and it grows two. With both side
roots cut it is short of nutrients too, and stands either way, though at 4x the
gale pulls out seven of its roots.

A new root takes hold of the dirt over 4 s and carries little of the load until
it has, so it grows no root for strain of its own while it takes hold. Roots
grown instead beside every anchor that was not strained, while any of the
tree's anchors was, broke six hinges across the twelve seeds and uprooted one
young tree, but they set one another off, since a root still taking hold
carries little: in the gale while it grows, the conifer grew 26 roots in 12
decisions at 16x, 54 in all. Leaving out roots still taking hold stopped that,
but then the twelve seeds broke 29 hinges and uprooted two young trees.

The threshold for roots, `brace`, is apart from `strain`. With the canopy held
from 0.4 of the safe load and no root grown for strain, the twelve seeds broke
no hinge and uprooted no tree. With roots grown for strain from 0.4 too, they
broke 18 hinges and uprooted two young trees, and with roots grown from half
the safe load, two hinges and no tree.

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

Trenches at columns 10 and 11 lay bare all 14 of the conifer's roots on the side
the gale blows from, and leave it short of water and nutrients with 98 to spare
against a margin of 113. In a minute at 16x, three of its roots grow roots
beside their strained anchors at its first decision, and one more at the next.
From tick 607 it drops the 14 bared roots, two at a decision, the last at tick
614, under a second after the trenches. Dropping them leaves it the margin, and
it grows 12 roots short of water by tick 627. Its water never runs out, none of
its tissue is damaged, and it stands through the minute on 34 roots, its most
loaded anchor at 0.39 of its safe load. Without roots grown for strain it grows
16 short of water and ends at 0.42, though in the minute its most loaded anchor
carries up to 1.04 of its safe load, and none lets go. At 4x it drops the 14
within 4 s and ends the minute at 0.41 with roots grown for strain and 0.42
without.

Kept, with `root_bare_ticks` at its most, the 14 bared roots cost their upkeep
and leave the conifer short without the margin until its water store is under
half. Then it grows roots short of water from less ([Roots from less than the
margin](#roots-from-less-than-the-margin-214)), and at 16x and at 4x, with roots
grown for strain or without, it stands through the minute on 48 roots, its most
loaded anchor at 0.36 to 0.40 of its safe load. Without roots grown for strain
it carries up to 1.07 of its safe load at 16x, and none lets go. Growing none
that way, with `root_soil` at its most too, it starves. At 16x without roots
grown for strain, its most loaded anchor carries 0.91 of its safe load 2 s in,
and its anchors let go, past their safe load: at 3.9 s the gale uproots it,
pulling out all 18. With them it grows nine beside its strained anchors in the
first 4 s, and by 8 s its most loaded anchor carries 0.46. But its water store
is empty within 5 s, its tissues are damaged from 8 s, and it is uprooted at
26 s with eight roots pulled out. At 4x without them its water store is empty
from 13 s, its tissues are damaged from 28 s, and the gale pulls out the 14
roots left at 55 s. With them it stands through the minute at 0.49, its water
store empty from 30 s and its tissues damaged from 45 s.

Trenches at columns 13 and 14 lay bare nine roots, each of which joins the two
roots in column 15, still in the dirt, to the tree, so the conifer keeps them
all, and they too leave it short without the margin ([Roots from less than the
margin](#roots-from-less-than-the-margin-214)).

`plants::tests` checks that a root out of the dirt counts its ticks there and
takes no damage from them, `tree_policy_contract` the rule
([Verification](plants.md#verification)), and `balance_tests` that after
trenches at columns 10 and 11 the conifer drops the 14 bared roots within a
second, grows roots short of water and stands through the minute, where kept,
while it grows no root from less than the margin, they starve it and the gale
uproots it.

### Roots from less than the margin (#214)

A tree short of water or nutrients grows roots for them from the margin the
leader climbs from, 6 plus a quarter of its energy upkeep ([The hand-written
conifer](plants.md#the-hand-written-conifer)). A tree paying for roots that take
up nothing can be short without the margin, as the conifer is while it keeps
roots a trench laid bare. So once its store of what runs short is under half, a
root grows another from a surplus of 3, as a branch does, where a root grown
from the margin would and at the same priority, though only into dirt that
supplies at least `root_soil`, 500 thousandths, of what runs short. Under the
default physiology a new root takes up at least half again what it costs there.
The tree bed's dirt supplies all its water while the water is on, and none in a
drought, when the tree grows no root that way.

Trenches at columns 13 and 14 lay bare nine roots, which the conifer keeps. At
its first decision after them it is short of water, with 98 to spare against a
margin of 113. In a minute at 16x it grows two roots for strain at that
decision. Its water store falls from 6287 to 3516 of 7070 by tick 656, under
half, and over that decision and the next three it grows eight roots short of
water, two at each, all out past its roots in column 15, along the two rows
above the bottom one. By tick 660 it takes up 528 water against an upkeep of 468
and is short no longer, and its store holds 3408 at the least. It stands through
the minute on 42 roots, 33 of them anchored, none of its tissue damaged and no
root let go, its most loaded anchor ending at 0.92 of its safe load, at most
0.98 in the minute. Run on to the bed's end at tick 2000, it stands the same.
Without roots grown for strain it grows 12 short of water and ends the minute at
0.97, carrying up to 1.06 of its safe load, and none lets go. At 4x it grows the
same eight, or ten without roots grown for strain, and ends at 0.97 or 0.98.

Growing none from less than the margin, with `root_soil` at its most, the
conifer grows no root short of water with roots grown for strain, and two
without. At 16x its water store is empty within 10 s, and it dies standing at
51 s, or 50 s without roots grown for strain. At 4x it stands through the
minute, its water store empty from about 30 s and its tissues damaged from about
45 s. A brain that weighed what a bared root costs against what the roots
beyond it take up could drop those instead.

A single trench at column 11 or 13 leaves the conifer short without the margin
too, while it grows roots for strain. At 16x it grows one root short of water
after the trench at column 11, and eight after the one at column 13, and its
water store keeps at least 3415. With `root_soil` at its most it grows none, and
its store falls to 1769 after the first, and runs out after the second, at 23 s,
its tissues damaged from 27 s. After the trench at column 13 it ends the minute
on 42 roots, against 28, its most loaded anchor at 0.76 of its safe load,
against 0.64. At 4x it grows eight roots after the trench at column 13 and its
store keeps 3470, against 1910 with `root_soil` at its most, and after the
trench at column 11 nothing changes. Without roots grown for strain it grows
four roots short of water from the margin after either trench, and growing roots
from less changes nothing. Nor does it change what follows cut roots, a trench
at column 10, 14 or 15, or trenches at columns 10 and 11 or 14 and 15, or the
twelve bed seeds' minute of the gale, tissue for tissue. The counts and ticks
`life_tests` checks of the conifer's life below come out the same.

`tree_policy_contract` checks the rule ([Verification](plants.md#verification)),
and `balance_tests` that after trenches at columns 13 and 14 the conifer's water
store falls under half, it grows eight roots short of water and two for strain,
all past column 15, never runs out of water and stands through the minute,
where growing none from less than the margin, it runs out within 10 s and dies
standing.

### A conifer's life (#214)

One bed from seed 42 takes the conifer from its seed to dead wood, its wood
physical from the first segment. Each step is one of the bed's controls, and
between them the bed runs at 16x, so what follows each step is the conifer's
own growth and the bodies' physics. `life_tests` runs the same steps and
checks the counts and ticks below exactly, and the loads, droops, angles and
times within bounds. The controls, by the tick they are pressed at:

- Tick 0: physical wood.
- Tick 480: the wind to the gale, and at tick 608 back to the calm.
- Ticks 704 and 752: dig, twice.
- Tick 800: light snow, cleared at tick 880.
- Tick 960: heavy snow, cleared at tick 1008.
- Tick 1040: water off, and on again at tick 1180.
- Tick 1220: shade on, moved left to column 15, and off at tick 1260.
- Tick 1300: water off, and on again at tick 1475, once the conifer has died.
- Tick 1539: the wind to the gale, and at tick 1731 back to the calm.
- Tick 1859: a fresh tree and grass.

Made physical at tick 0, the bed grows as a resting bed does, tissue for
tissue. To tick 480 no hinge carries more than 0.48 of its safe load and no
anchor more than 0.13, so nothing strains the conifer. Each of its 40 segments
of wood is a body hinged to what it grew from, and each of its 24 roots anchors
the roots' body in the dirt.

The gale rises at tick 480, as the conifer would grow its top tiers. By tick
527, when its most loaded anchor first carries half its safe load, it has grown
13 of the 14 segments the resting bed's conifer grows by tick 608. From then on,
while any anchor carries half, its leader, tiers and tips grow no wood. The root
at [13, 7], whose anchor carries most, grows another beside it at once, and by
tick 588 roots whose anchors carry half have grown five. Its anchors carry at
most 0.60, where without those roots they carry 0.63. By tick 608 it has grown
the 14th segment, and it has 33 roots to the resting bed's conifer's 32. Nothing
breaks and no root pulls out. By tick 704 it has 54 segments and 36 needles, as
many as the resting bed's conifer.

Trenches beside its roots, to windward at column 8 and then to lee at column
16, cut its root ball loose: 56 cells of dirt holding all 33 of its anchors.
The dirt cut loose to windward holds a young tree's two roots. In the calm the
conifer stands on the ball as it stood on fixed ground.

Light snow on the lowest branch's tip on the grass's side bends the branch,
and the tip droops 0.36 cells where it drooped 0.26. The branch's two segments
nearest the trunk carry more than half their safe load, and no other hinge
does. The conifer thickens both from size 2 to 3, the only wood that grows in
those 5 s.
Cleared, the thicker branch springs back to 0.17 cells, higher than it hung
before the snow. Heavy snow in its place breaks the branch from the trunk at
tick 980, and its six segments fall as dead wood. The conifer grows the
branch's first segment again, and beyond it five more, one after another, each
of which it drops as dead wood: a branch tip extends into a side cell whose
light the bed does not measure, and the new tip, bare and dark above, is shed.
By tick 1040, 2 s after the snow is cleared, it has 49 segments, and the branch
grows no further.

Then 140 ticks without water. A tissue short of water for 60 ticks loses a
point of health a tick, and the lowest falls to 34. Watered, each recovers 10
points a tick, and 7 ticks later all are whole and none is short.

Shade over the crown's grass side kills the seven needles under it in 40
ticks, though the lit needles feed the tree, and the conifer sheds the bare
tips they leave, nine segments. The 20 needles on the other side live, and so
do its 33 roots, which need no light. In 40 ticks unshaded, it grows five of
the nine segments back, 45 in all, and five of the seven needles. On that side
the tier at row 12 stays dark beyond its first segment, and the tip it grows
there is shed.

Without water again, the conifer dies. Its tissues start to lose health 75
ticks after the water stops, and the last of them dies 100 ticks later, at tick
1475. It dies standing: its roots' body has turned 0.03 degrees. All 45
segments of its wood stay, as dead bodies hinged where they grew, and the root
ball holds the dead roots at all 33 anchors. The bed then holds 140 pieces of
dead wood. The plants hold none of the conifer's tissue, so it pays no upkeep,
and watered again, it never grows.

The gale then blows against the dead tree. It tips the root ball into the
trench to lee until the ball's top corner meets the trench's far wall, 7.2
degrees over: one cell across, eight deep. All 33 of the dead roots' anchors
hold the ball, no wood breaks, and the dead tree stands on the tipped ball
through the gale, leaning 8.0 degrees. In the calm the root ball rights itself,
and the dead tree stands up with it. A fresh tree and grass leave the world
with the dirt's body alone, and no joint.

The snow controls load only living wood, and snow slides off wood that dies,
so the dead tree bears the gale rather than snow. A trench beside the roots
goes by a living tree's roots, so the trenches are dug while the conifer
lives.
