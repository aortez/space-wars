# Shared plant foundation

`engine_core::plants` implements P1 (#208): a headless tissue lifecycle and
observation/intent contract for the later soil/light adapters, grass policy and
Garden Lab. It creates no physics world. Lightweight tissue occupies an integer
host cell; `Support` refers to a body and generation in the host's canonical
world. `Environment` must check actual space and support liveness/attachment.
Attachment validation makes no stability guarantee under physical loads.

A host owns `Plants`. A brain receives an owned `Observation` and returns
`Intent`s; it cannot mutate authoritative state. The host submits those intents
with the observation's tick. Old ticks reject atomically. `Allocate` sets a
relative maintenance priority for subsequent ticks; `Grow` purchases one adjacent
cell from the parent's living component; `Shed` drops a tissue and what grew
from it (see Wood below). The runtime checks size, living parent,
Manhattan adjacency, occupied cells, host space/support, total tissue limit and
all three costs before changing stores or biomass. Requests execute in supplied
order; one rejection does not undo earlier valid requests. Batch work-limit
rejection happens before any mutation. Initial `seed` is a trusted host operation
with an explicit bounded endowment and a fresh organism ID, never resurrection.

## Units and tunable defaults

One call with `elapsed_ticks = 1` advances one fixed physiology tick. The host
chooses the tick's real simulation duration, records it with its scenario config,
and dispatches each tick exactly once. Render frames never advance physiology.
Pause and zero ticks are exact no-ops, including intents. Values other than zero
or one reject; accelerated playback loops over the same ticks. Tick is a monotonic
sequence number, not wall time. No fractional-duration accumulation occurs here.

Resources are integer abstract nutrient, water and chemical-energy units, in that
order. Health is 0..100. Light and root nutrient/water availability are integer
fractions 0..1000. These values are tuning defaults, not measured biology.

| Quantity | Root | Runner | Shoot |
| --- | --- | --- | --- |
| Capacity per size, each resource | 20 | 10 | 20 |
| Maintenance per size per tick (N,W,E) | 1,1,1 | 1,1,1 | 1,2,2 |
| Growth cost per size (N,W,E) | 3,3,3 | 2,2,2 | 4,4,4 |

Roots contacting dirt collect at most 4 nutrients and 3 water per size per tick,
scaled independently by host availability. Shoots collect at most 8 energy per
size per tick, scaled by local light. Products round down. Runners collect none.
Roots and runners have no local light requirement and can live underground on
pooled energy. Shoots require local light >=250 regardless of pooled stores.
Shortage and local shade have separate consecutive-tick counters. The first 3
consecutive deficit ticks have grace; later ticks subtract 20 health. Both
conditions together still charge damage only once. Sufficient resources AND
local light reset counters and recover 10 health per tick, capped at 100.
Restoring supply during grace stops the deficit; surviving damaged tissue can
recover. Dead tissue has no intake, upkeep or growth and cannot recover. A
living root also counts its consecutive ticks without dirt contact, its bare
ticks, which reset once it has contact again. They do no damage: a root out of
the dirt simply takes nothing up, and a policy may drop it.

`Config` names every rate, threshold and limit and carries a caller-assigned
configuration identity. Observations include the complete config, seed, policy
identity, health, size, stores, allocation, local deficit counters, connections,
and ledger. The engine makes no stochastic decisions; policies can use the
existing `seeded_rng` and recorded seed. Policy identity is fixed at seeding and
inherited by every descendant, including disconnected components. Split
components retain their original organism lineage; they are not new seeds.

## Tick order and conservation

1. Reject invalid ticks, excessive intent counts and out-of-range host samples
   before mutation. Sample each living tissue exactly once.
2. Reset the tick ledger and normalize component stores.
3. Collect passive intake into each connected living component, then clamp to its
   aggregate capacity. Record discarded overflow before paying maintenance.
4. Charge every living element's role/size upkeep, in descending allocation
   priority then ascending tissue ID. Pay available resources independently;
   unmet amounts are recorded and mark that element short of resources.
5. Update local shade, shortage, a root's bare ticks, health and recovery.
   Partition remaining stores using the pre-death capacities; discard each
   newly dead element's share. Recompute living components without
   transferring across dead bridges.
6. Validate and commit growth/allocation intents in order. New tissue first
   collects resources and pays maintenance on the NEXT tick. Growth into shade
   is permitted and starts its own deficit counter next tick.

A component's bounded pool is represented by canonical shares on its tissues.
Each resource is partitioned proportional to living role/size capacity, rounding
down, then assigning the remainder in ascending ID order without exceeding any
capacity. This avoids duplicating stores when connections disappear. `sever`
normalizes before disconnecting and preserves those shares exactly. `detach`
severs the same way and makes the side cut away an organism of its own, a
fragment of the same policy with no lineage. It keeps its shares and pays its
own upkeep from them, and no brain that keeps to its own organism grows it. With
no roots, it lives until its stores run out. `remove`
discards the removed share. `resize_storage` only permits shrinkage, normalizes
before shrinking, then clamps the remaining component pool to the smaller
capacity and records overflow loss. It cannot create free larger tissue.
These host topology operations occur between ticks, and their losses appear
immediately in the current ledger; consume that observation before the next
ledger reset. Dead tissue retains its cell until explicitly removed.

On a tick without external topology operations, count the reserves of a
pending grass seed in stores on both sides of the balance.

`stores_before + intake = stores_after + paid_maintenance + growth + loss`.

`unmet` is diagnostic demand, not spent resources. The ledger exposes aggregate
intake, paid upkeep, unmet costs, growth, loss, per-intent outcomes and per-tissue
idle/shortage/shade/dead reasons. Costs per element are its config rate × size,
but for wood's upkeep, its rate × its living size ([Wood](#wood-743)).

## Bounds and verification

Defaults permit 256 tissues (including dead ones), 64 organism lineages, 16
intents per tick and size <=16. Hard ceilings allow at most 1024 tissues/intents;
resource parameters are bounded at one million units and size is a `u16`.
Grace must be below `u32::MAX` so saturating counters eventually exceed it.
IDs monotonically increase and are not reused. Each growth adds one edge, so
there are fewer than N edges, no cycles or hidden unbounded graph inputs.
A tick performs at most N exposure queries and I space/support checks. Graph
walks and normalization cost O((I+1)N²), storage is O(N+I). The configured count
and batch limits bound the entire synchronous step; work cannot defer upkeep.
Adapters must themselves bound each query's work. No wall-clock deadlines or
frame-dependent decisions are used.

Non-ignored `plants::` fixtures cover:

- `maintenance_without_growth_and_sustainable_paid_growth`: idle upkeep, paid
  growth, delayed first upkeep and ledger conservation.
- `each_resource_independently_limits_and_recovers_before_death`: independent
  nutrient/water/energy shortage, progressive damage and recovery.
- `a_root_out_of_the_dirt_counts_its_bare_ticks_and_takes_no_damage_from_them`:
  a root without dirt contact takes nothing up and counts bare ticks past the
  grace with no damage, a shoot counts none, and back in the dirt the root
  counts from zero.
- `underground_roots_survive_but_attached_local_shade_dies_and_can_recover` and
  `shade_extension_is_allowed_and_whole_darkness_has_bounded_survival`: roots,
  attached shade, recovery, permitted shade extension, total death/no revival.
- `rejection_is_atomic_*`, `tick_rejections_*`: full-state rejection comparisons,
  conflicting growth, space/support/cost/size/adjacency validation.
- `severing_*`, `unequal_capacity_*`, `death_of_bridge_*`: partition, policy
  preservation, overflow/removal/death conservation and disconnected intake.
- `a_detached_fragment_is_an_organism_of_its_own_that_lives_on_its_share`:
  `detach`'s new organism, conserved shares, death on them alone, and atomic
  rejection of a missing edge and of the organism limit.
- `work_counts_*`, `role_size_*`, `brain_observation_*`: bounds, per-element bills,
  immutable brain contract and bounded host queries.
- `paused_zero_duplicate_and_seeded_replay_ignore_render_schedule`: pause,
  zero-duration, duplicate tick rejection and complete seeded lifecycle/ledger
  replay across ordinary and accelerated batches.

The foundation fixtures use controlled host inputs. Soil/raycast integration,
a concrete grass brain, visible lab, ShipBrain and tree stability remain separate
issues. Candidate acceptance also requires the registered foundation regression,
formatting, whitespace and nextest plants-contract checks and independent review.

## Renewable dirt contact adapter (#209)

`engine_rapier::root_uptake::RootUptake` is a borrowed environmental view of one
canonical `TerrainAssembly`, terrain, derived geometry and `PhysicsWorld`.
A plant instance uses that support's local integer cell frame. Absorbing roots
are lightweight points at terrain cell centers, independent of tissue size
(size scales physiological capacity and intake, not geometric radius). The
point must lie in canonical solid geometry whose source material equals the
explicit `dirt` material ID. Air, proximity, other materials and VOID do not
qualify. No neighbouring-cell search or face count multiplies intake.

Use `TerrainAssembly::plant_support()` when seeding or growing attached tissue.
It includes the canonical rigid body's slot and generation, so removing and
replacing a body under the same scenario ID invalidates old attachments. The
adapter checks that identity, body liveness, current terrain geometry, surface
mode and synchronized assembly revisions on every query. Refresh geometry and
synchronize colliders after edits before the next tick. An unsynchronized edit
fails closed. Translation and rotation preserve support-local contact; removed
support, material or tissue affects the next physiology boundary. Growth first
samples on the following tick. Hosts must not reuse an attachment across worlds.

Rates and availability are independently configurable 0..1000 fractions for
nutrients and water. `Config::root_intake_per_size` specifies the maximum units
per size per simulation second for this adapter. A fixed `tick_ms` of 1..1000
specifies physiology duration. Effective fraction is
`floor(rate * availability * tick_ms / 1_000_000)`; the runtime then floors
`maximum * size * fraction / 1000`. There is no fractional carry: choose a
fixed duration and rates large enough for the intended integer supply. The
1000 ms default gives the foundation's 4 nutrient / 3 water allowance. Retune
maintenance and grace if selecting another duration. Render schedules never
choose duration or issue extra ticks; acceleration batches the same fixed ticks.
Invalid controls reject atomically. Pause and zero elapsed ticks are no-ops.
Queries are observational and the runtime samples each living root once; stale
tick submissions reject before mutation. The substrate is renewable and never
loses material or gains unused ecology fields.

`contact()` distinguishes eligible, dead, non-root, missing/mismatched support,
stale geometry, air and ineligible material. Ledger `roots` records each living
root's eligible contact, offered intake, accepted storage and overflow in tissue
ID order. Zero accepted intake distinguishes no contact, supply/rounding and
capacity. The existing aggregate `intake` remains offered intake; discarded
amounts remain in `loss`, preserving the original conservation equation.
Acceptance is into the connected component before maintenance. No energy is
supplied by this adapter; hosts compose shoot lighting separately. Dead roots
are absent from intake ledgers and remain inspectable through `contact()`.

Non-ignored `root_uptake_contract` fixtures exercise actual terrain assemblies:
positive/air/non-dirt/dead contacts, transformed and replaced supports, terrain
removal and stale synchronization, query/tick duplication, pause, independent
shortage damage/recovery/death, growth timing, invalid controls, duration scaling
and 1000-second renewable bounded accounting across ordinary/accelerated batches.
Long runs provide a finite energy endowment sufficient for the test duration.
This adapter advances the environment milestone toward Garden Lab; plant light
integration, grass policy, lab presentation and ordinary gameplay remain later
issues.

## Directional light adapter (#210)

`engine_rapier::plant_light::PlantLight::publish` composes measured overhead
illumination with `RootUptake`, without changing the tissue ledger or physiology.
This supplies the light input for the environment milestone toward Garden Lab;
it does not wire Garden/Clock, implement grass policy or add localized lamps.
`full_sun(direction)` supplies 1000; `dim_room(direction)` supplies 50 on the
same linear scale. Direction is a unit world-space vector toward the source,
provided independently of gravity and camera. Both presets use identical
geometry and accounting. Incident exposure is floored to the runtime's integer
0..1000 scale without multiplying by tick duration. Shade compares that measured
intensity with `local_light_threshold`, so full sun remains 1000 at subsecond
ticks and the shade threshold needs no duration adjustment.

Shoot energy retains the foundation's per-logical-tick units:
`floor(shoot_energy_per_size * size * light / 1000)` abstract chemical-energy
units offered each completed plant tick. The coefficient is not a per-second
rate and the adapter applies no additional duration multiplier. With the default
coefficient 8 and size 1, full sun offers 8 and dim room floors to 0 units per
tick. Hosts choosing a different fixed physiology duration must tune per-tick
energy, maintenance and grace coherently for their intended simulation speed;
incident intensity and shade classification remain unchanged. Root nutrient and
water supply retain their independent per-second controls and `tick_ms` scaling
from #209; this adapter does not change those inputs or ledger accounting.

Pass the complete tissue set for one support, across all its organisms, to one
publication and one publisher per simulation boundary. Use
`publish_with_occluders` to also supply `WorldOccluders`: world-space disks from
all other relevant supports, tagged with this exact tick and geometry revision,
and any colliders of this support's world that light passes.
`publish` is the convenience form for scenes with no external lightweight
occluders. At most 256 local tissues plus external disks combined (including
local roots and dead elements) are admitted atomically, before allocation or
query work. External disks do not add receivers or root supply. Shoot, runner
and wood elements declare opaque world-space disks:
center = support pose applied to terrain cell center; radius =
`cell_size * 0.25 * sqrt(size)`. Roots have no optical footprint. These declared
disks are the initial blade/leaf/structural approximation, not colliders or a
second physics world. Dead above-ground tissue keeps shading until removed.
`publish_with_probes` also takes the share of the light each tissue's disk
lets through. A share of 0, which `publish` and `publish_with_occluders` give
every tissue, keeps a disk opaque; one below 1 lets that much through, and a
ray keeps the product of the shares it crosses
([translucent disks](lighting.md#translucent-disks)). A share of 1 or more,
below 0 or not a number is invalid input. It also takes where a tissue lies that
no longer lies at its cell, such as wood that fell from its plant: its disk is
centered there, shades there, and samples its light there. A place that is not
finite is invalid input.
All attached elements must name the assembly's current generational support.
A caller-reserved surface namespace plus never-reused tissue ID identifies each
disk; reserve that namespace from physical entity IDs and other tissue sets.

Each living Shoot samples once at its disk's source-facing boundary. Only its
own local boundary contact is exempt under the shared 0.001-world-unit endpoint
policy. Neighboring tissue, even in the same organism, blocks. Coincident disks
with distinct identities block one another. A receiver embedded in an ordinary
solid remains blocked; no organism-wide exclusion exists. Sensors are ignored;
all other canonical solids (including terrain) block, except the colliders a
host names in `WorldOccluders::transparent`, at most 256 of this support's
world. Garden Lab's tree bed names its living wood's bodies, whose tissues
already shade at their cells, and the bodies of wood that fell from a tree and
lives on, whose tissues shade where they lie. Nothing is excluded unnamed:
physical water represented as a collider is opaque here until its host names it.

Complete terrain edits, assembly synchronization and the normal canonical step
before publishing. The adapter copies the canonical query snapshot and derives
tissue transforms from that same borrowed world. Its borrowed root view prevents
world/support/terrain mutation until the view is released. Supply a monotonic
geometry revision changing with every optical movement, source/shape change or
removal, and the completed simulation tick. Publisher tick monotonicity prevents
repeated publication through the same publisher. Do not create publishers per
batch or partition a support into independently capped sets. Each receiving
support's publication must include every relevant external lightweight disk;
external supports need no tissue colliders. The external simulation owner must
transform disk centers using those supports' authoritative canonical poses,
retain the declared radii and stable surface IDs, and rebuild the disk list
after motion, tissue removal or support replacement. Supply the matching tick
and geometry revision in `WorldOccluders`; stale tags reject before queries.
Tags assert host publication ordering, not an automatic detector of stale
caller geometry. The adapter copies the supplied disks for the query and
validates their finite centers, positive finite radii and unique identities
across local and external geometry. Never resubmit the receiving support's
own disks in the external list. Root inputs and receiver transforms remain
local to the receiving support; external tissue from any organism still blocks.

Query batches are at most 64 receivers, with at most 256 rays total, 65536 disk
tests and 524288 collider-record visits per publication; shared canonical shape
complexity admission also applies. No render work, stagger or persistent exposure
cache exists. Publish every physiology boundary after growth, removal or motion;
new growth first samples on the following tick. `environment(tick)` requires
exact tick equality (maximum exposure age zero), stricter than shared lighting's
one-tick age. Pass the returned environment to that matching plant tick only.
Repeated reads perform no new rays. Diagnostics retain intensity, blocked/ray
counts, first blocker, total work, tick and geometry revision. Changed Shoot
records reject through the existing invalid-exposure sentinel, before physiology
mutation; stale access, overflow, duplicate identity and invalid sources return
explicit `LightingError`s. Failed admission leaves the publisher unchanged.

Non-ignored `plant_light_contract` fixtures cover canonical solids/terrain,
sensors, removal, own-surface contact, same-organism and overlapping shade,
transformed support/source frames, deterministic repeated publication, aggregate
batch caps, invalid/stale inputs and actual preset energy intake with unchanged
root supply. Two-support fixtures also prove collider-free external shade,
blocker diagnostics, support translation/rotation and tissue-removal refresh,
fixed-sequence replay, aggregate local/external overflow, external identity
conflicts and publication-tag validation. These are headless adapter claims,
not visible host acceptance.

## Grass policy (#211)

`engine_core::plants::grass` adds the inspectable P3 policy toward the Garden Lab
milestone. Policy identity is `0x6772617373000001` (grass version 1). `Traits`
identity 1 defaults to a four-cell Chebyshev spread radius, 32 total tissues,
size-two absorbing roots, size-one blades/runners, one growth opportunity per
fixed tick (`growth_interval_ticks = 1`), and a finite `[30,30,30]`
planting endowment. Retain the full `Grass` value, including trait identity,
origin, support and local up, with host replay inputs. Traits select geometry
and initial planting reserves; they never replace `Config` costs or survival.
`plant()` is an explicit host planting action, not part of policy updates. It
creates one root with a finite host endowment. Grass can also pay to start a
new patch through [seed dispersal](#grass-seeds-218).

The policy consumes the shared owned `Observation` and a borrowed environment,
returning a `Plan` of shared `Intent`s. It prioritizes establishing blades, then
absorbing roots below runners, then lateral runner expansion, breaking ties in
ascending tissue ID and positive/negative tangent order. It purchases at most
one adjacent tissue per tick. All living components spend their own canonical
shares; no lineage-wide pool crosses a severed edge. Each candidate records
parent, target role/size/cell, available component resources, configured cost
and an occupied/size/spread/space/support/population/work/resource/proposed limit.
A slower configured growth cadence records `Plan::waiting = Cadence` without
skipping physiology or maintenance.
The authoritative ledger supplies the final post-maintenance outcome. Resource
estimates precede that tick's intake and upkeep, so a proposal can still be
rejected after upkeep. Each failed candidate remains inspectable. The policy
never screens candidates by light: blades can enter shade and acquire the
runtime's local deficit independently of their sunlit neighbors.

`engine_rapier::grass::GrassEnvironment` composes the measured physiology view
with stricter grass placement. Roots AND runners require actual solid dirt at
the cell center. Blades require air within the terrain domain. Tissue is still
lightweight; no per-cell rigid bodies are created. `local_up()` rotates actual
world gravity into the canonical support's frame, then selects its dominant
cardinal axis (ties choose Y). It rejects zero/nonfinite gravity. Construct or
refresh the policy's up from this input when host gravity relative to support
changes. The tangent is perpendicular to that local up, not screen horizontal.

Host boundary order is: finish canonical movement/terrain synchronization;
apply cuts/crushing via `Plants::damage` and explicit debris removal via
`remove`; call `detach_invalid` against current grass placement/support; observe
the remaining complete support-local tissue set; publish `PlantLight` once;
wrap its matching environment with `GrassEnvironment`; plan and submit one
fixed `Plants::tick`. For external lightweight occluders use the existing
`publish_with_occluders` combined admission, never separate capped publications.
The host must reserve the namespace and monotonically tag geometry revisions.
Pause/zero elapsed time skips publication and physiology entirely. Accelerated
viewing repeats these same boundaries. Fixtures use 1000 ms ticks, unchanged
foundation costs/intake coefficients, and actual root/light inputs: size-two
roots offer up to 8 nutrients/6 water per tick; size-one full-sun blades offer
8 energy, while dim-room blades offer zero after integer flooring. Starting
reserves are never topped up by the policy.

Damage accepts 0..100 health loss. Killed tissue loses its canonical resource
share and ceases intake, maintenance and growth. Its occupied cell and optical
footprint persist until explicit removal. Surviving health can recover through
ordinary physiology; removed blades can be repurchased from living remnants.
The [tissue integrity](design/material-tissue.md) adapter keeps mechanical
integrity under the material law apart from health.
`detach_invalid` removes cells whose support is lost/stale or whose current
substrate/space is invalid, discarding their existing shares. Surviving fragments
retain their original policy/lineage and component-local resources. A severed
shoot can use only its retained nutrients/water and actual light; disconnection
does not grant new soil supply. Hosts must consume the immediate topology-loss
ledger before the next tick resets it.

Planning visits at most four candidate sites per living tissue and proposes
at most one intent. Component pools are built once using bounded graph walks;
site scans cost O(N²), and storage is O(N) plus the at-most-4N decision trace.
Runtime's stricter configured population/intent limits still apply. Lighting's
256 combined local/external admission and publication-wide ray/geometry ceilings
remain unchanged and failures must propagate to the host. Do not use multiple
publishers to bypass those limits. The grass default of 32 tissues leaves room
for other admitted optical geometry but is not a reservation for it.

Non-ignored `grass_policy_contract` fixtures cover paid topology, policy identity,
exact fixed-seed replay, population/decision limits, pause/zero behavior,
inspectable resource/spread limits, sever conservation, invalid damage atomicity
and sustained no-revival after total death. `grass_growth_contract` fixtures use
canonical terrain and directional lighting for multi-shoot runner spread,
translated/rotated support equivalence, independent nutrient/water/light limits,
actual roof shade expansion and local death with healthy sunlit tissue,
restoration before death, underground shade exemption, paid cutting/regrowth,
query ceilings and support-loss accounting. These are deterministic headless
claims. Garden Lab visuals, device captures, reproduction and evolution remain
outside #211; no visible presentation or device performance is established here.

## Recovery of uprooted grass (#349)

The [clipping trial](garden-lab.md#clipping-trial),
[Clock dirt banks](clock-grass-inspection.md#recovering-a-clipping-351),
[planted Spacewars matches](#recovering-clippings-in-spacewars-352) and
[Scorched duels](scorched-earth.md#when-a-clipping-takes-root-353) use
[grass recovery](../crates/engine-core/src/plants/grass/rooting.rs).
The Orbit fixture and the [Scorched hill trial](scorched-earth.md#grass-in-flight-310)
keep loose clippings detached. A clipping
keeps its living connections, tissue and organism IDs, grass policy
`0x6772617373000002`, finite stores, health and deficit counters. A patch
that keeps a living root in its soil continues on its support. A severed
shoot has no tissue that can start a root.

### Contact and time

The [terrain adapter](../crates/engine-rapier/src/grass/rooting.rs) resolves
a loose point in the chosen assembly's current body frame. The solid
surface must own that cell and the host must identify its material as
dirt. A body alone supplies nothing. The adapter subtracts the surface
velocity at the point, including rotation, and transforms gravity into
local up. The cell one step down is the candidate for a new root.

A living root or runner must spend **0.5 physical seconds** on the same
dirt. The initial limits are 0.20 cell widths per second of relative speed
and 0.10 cell widths of drift from the first local sample. Each point
must stay in its cell. These are engineering tolerances for the comparison.
One cell is a metre in the lab. A moving clod can qualify. During a sliding
pass a surviving root can draw its share of soil supply, even though the
clipping cannot attach.

Split intervals at contact changes, edits and biological tick boundaries.
Pass the current loose points to `Recovery::advance` once per interval.
Call `interrupt` on loss, including mining and refilling the same cell
between samples. Use `remap` only for the same physical material tracked by
an authoritative transfer. Loss, a new site, sliding or a blocked root
cell discards uncommitted progress. A pause advances neither clock.

The runtime integrates soil availability over each biological second
before rounding and applying the ordinary root allowance and storage
limits. Time already in contact belongs to that root across a transfer.
A runner receives no soil intake. Light still reaches detached blades at
their current positions. Inspecting a sample or rendering it changes no
balance.

### Payment and handoff

After settling, one growth interval comes due at a time. At default traits
this takes **one biological second**. The dots in the lab show the proposed
tip. `Recovery::tick` applies ordinary intake, upkeep, deaths and the host's
attached intents. It then considers one ready parent per surviving loose
component in stable ID order. All members must fit on one current support.
An ordinary `Grow` buys one size-two root for six units each of nutrients,
water and chemical energy. The connected component pays, including when a
neighbor has a richer store. Failure leaves its reserves after upkeep
intact. A new root first draws soil supply in the following interval.

On success, the host retires the returned members' loose motion once and
keeps their current placement on the support. No new organism or physics
joint is created. Later loss goes through the ordinary grass transfer path.
A paid root can survive a second cut and grow another root below itself.
In Garden Lab the bed limit counts every loose piece. Established turf
grows first, then each new root needs a free slot. In Spacewars loose
pieces count toward the world limit. Only the landing group and its new
root need room alongside the plants already on that surface.

Each living root has at most one supply accumulator and each eligible
tissue at most one current attempt. Removed IDs leave the tracker on the
next sample. There is no contact history to replay or search.

### Recovering clippings in Spacewars (#352)

The [match adapter](../scenarios/spacewars/src/surface_sortie/grass/recovery.rs)
runs automatically with **Plants**. A clipping sweeps against its departing
surface in that body's moving frame. A glancing impact can leave enough
speed for another pass. Only complete intervals of sustained contact
count toward settling. The 60 fixed steps divide exactly one biological
second. A pause or another view adds no time.

The material tracker follows the contact and proposed tip separately.
Cutting a bank loose can preserve both points in its new local coordinates.
A lost cell, a loose grain or a tip on a different body breaks the attempt.
A deposited cell can qualify again. An already rooted plant that leaves
with its soil still uses [ordinary transfers](../crates/engine-rapier/src/grass/transfer.rs).
Roots can draw the ambient nutrient and water allowance during real
contact. Only attached roots can claim additional water from the finite
soil reservoir. Blades keep using the same physical sunlight samples.
Exposed roots and runners remain vulnerable to weapons and to pressure
from a vehicle on the same support.

The host keeps at most one point per admitted tissue and two material
samples per candidate. The 42 slots include clippings and dead tissue.
A support can hold 21 tissues across species. A ready clipping shares
the single growth turn per second with rooted grass, moss and germinating
seeds. Successful recovery keeps the original pose relative to the moving
surface. The new root starts drawing its own allowance next second.

Inspect `grass_observation().rooting` for the tissue, support, cell, phase,
settled milliseconds and growth milliseconds. `recovered` counts successful
handoffs. A clone preserves the attempt, the partial offer and the
attachment. A rebuilt match starts fresh. See the [seed 42 trial and
measurements](design/spacewars-plant-qualification.md#clipping-recovery-352).

## Grass seeds (#218)

Clock, [Scorched Earth duels](scorched-earth.md#grass-seeds-under-fire),
Spacewars matches with plants and the [Garden Lab seed trial](garden-lab.md#grass-seed-trial)
use the [same seed rules](../crates/engine-core/src/plants/grass/seeds.rs).
A runner extends a connected patch. A seed can cross a gap and start an
independent patch with its own growth origin. Both use the same fixed grass
policy, `0x6772617373000002`. The parent and offspring never share stores.

### One flowering shoot

Once every six plant ticks, a bed without a loose seed or head can choose
a healthy, lit shoot of size two or larger. It must have finished its current
size increase and still have a connection to a root in dirt. A separate
random stream keyed by the bed seed and tick picks the shoot and which side
sheds first. Weather, actors and the camera keep their own random streams.

The shoot stops growing taller. Its head rises, turns gold and can release
one seed at age five and another on the opposite side at age eleven. Each
release needs a healthy shoot, a connected root, room and sufficient stores.
Cutting the head stops further releases. After the second opportunity the
stem browns and bends. At age 21 the shoot retires and its stores count as
a loss. Surviving roots and runners can pay for a fresh shoot in its place.
After a shoot retires, the next cycle can start no sooner than 60 plant
ticks after the previous one began.

### Dispersal and survival

A seed falls for two ticks, travelling three or four cells along its original
support according to the shoot's size. In Spacewars the same wind that bends
the blades can shift that landing by up to three cells either way. The host
keeps both ends of the flight in the rotating surface's coordinates.

With the shared grass profile each release costs the parent 24 units each
of nutrients, water and energy. Six pay for the size-two root up front and
appear in `growth`. The seed holds the other 18 of each in
`Observation::grass_seeds` until it takes root, expires or a spaceling picks
it up. Losing the parent after release leaves the seed intact. A bed holds
at most one loose seed and two seed-grown organisms at once. Existing tissue
limits still apply.

A seed needs three consecutive ticks of moist dirt, space for the root and
future blade, and a valid support. A dry spell resets that count. Clock
checks its floor windows. Scorched checks the original hill or fragment,
its orientation and clearance above the dirt. Spacewars also checks local
up, actor clearance, submersion and the same climate and soil moisture
limits as runners.
Only germination takes the match's shared growth opportunity. While a seed
waits, rooted plants can continue to grow.

Stored reserves let the seed germinate in shade or nutrient-poor dirt.
The new organism gets a fresh ID and starts normal upkeep and intake on the
next tick. A shoot that never finds enough light declines and dies under
the ordinary shade rules. A loose seed that never germinates expires at age
96. Its remaining reserves go to `loss` once. These rules cover grass alone.

### Carrying a grass seed in Spacewars (#1150)

A pilot on foot can [collect a loose seed](spacewars-match.md#collect-a-grass-seed).
The hand targets the same point the player sees as the seed falls and the
planet turns. A fresh grip press tries solid material first. With a free
hand, a clear path and an empty pocket, it can take a seed within 0.65 m
in front of the suit. Releasing a grip, boarding or holding the button
through an exit cannot collect a seed. The match processes simultaneous
presses in seat order.

`Plants::take_grass_seed` removes the paid seed from its bed. Its parent ID
and remaining stores move into the pilot’s `carried_seed`. The loose seed’s
clock and moisture count end there. The pilot keeps the pocket through
vehicle transfers and a new match starts with empty pockets.

To [plant a seed](spacewars-match.md#plant-grass), a balanced pilot uses
the same button on another clear spot. The match finds the soil cell from
the live contact underfoot and derives up from local gravity. Exposed
soil, room for the blade and an unoccupied site are required. The pilot
can stand over the seed to plant it and must then clear the site. A
submerged site or a failed grip on rock leaves the seed in the pocket.

A hand-planted seed starts its own 96-tick lifetime and three-tick soak
on the new surface. It keeps the original lineage and reserves. A new
windblown seed can land elsewhere during the trip. Every seed checks its
own conditions each second. If several are ready, deliveries take turns
in planting order before the loose seed. At most one root or other growth
action is admitted per tick. The observation lists each delivery in
`sown_seeds` until it takes root or expires.

Carried and sown seeds count toward the two offspring allowed in a bed.
While a pilot is away, the established patches leave room for a root
and a shoot for each delivery within the 42-tissue limit. A lost carrier
or expired seed releases that space and records the remaining stores as
a loss. No extra sunlight or starting resources go to the new patch.

In the [paired match test](../scenarios/spacewars/src/surface_sortie/grass/tests/pocket.rs)
a ship settles beside a seed on world 6. The pilot gets out and boards again.
Leaving the seed lets it take root. Collecting it keeps all 18 units of each
reserve with the pilot through takeoff and leaves no seedling at the hatch.

The delivery test stages two approaches, lets the ship settle under
gravity and runs the match for another 24 seconds after takeoff. On
world 7 with Mild climate, the seed planted on the third planet grows
a root on the third plant tick and spreads to four shoots within 30
seconds. The same soil stays bare when the pilot keeps the seed. On world
6 the airless destination stays bare even after planting.

## Grass on a Spacewars planet (#299)

The [orbiting grass fixture](../scenarios/spacewars/src/surface_sortie/grass.rs)
starts with one root. On seed 1, seven shoots were growing after 30
simulated seconds. Digging a hole through the original root freed three
shoots. Four stayed connected to soil on the two banks. The gold lines
show the plant's actual connections in cross-section.

| After 30 seconds | One physics step after excavation |
| --- | --- |
| ![Seven tufts above the soil and their connected roots](screenshots/spacewars/grass-grown.png) | ![The three central shoots start falling between the rooted banks](screenshots/spacewars/grass-cut.png) |

Use `SurfaceSortieScenario::init_grass_fixture(seed, dirt)` to start a fresh
Orbit scene. `None`, `Some(DirtMode::Round)` and `Some(DirtMode::Angular)` all
support grass. The mode controls loose grains. Ordinary matches default to
[Plants Off](#grass-in-material-matches-303), keeping the original material
palette and skipping planting and growth.

- **Ground.** The 60 m radius fixture tries seven offsets on each of three
  faces in a seed-dependent order. The landing face stays clear. One bed
  replaces 14 ordinary rock cells in a 7 m wide, 2 m deep strip. An empty row
  above it and clearance from other bodies are required. Ore, the planet's
  shape and the ship spawn stay unchanged. If all sites fail, the constructor
  returns an error. Soil is material 4 with hardness 60. It can move as a
  damaged grain and return to the ground without earning ore credit.
- **Growth.** Each second of simulation (60 physics steps) permits one
  intent, with at most 21 tissues and three cells of spread from the seed.
  The shared grass policy starts with 30 units of each resource. A size-two
  root in soil can offer 16 nutrients and 16 water per second, limited by
  available storage. A new root costs six units of each resource, a runner
  two and a shoot four. Tests can vary water and nutrient availability
  independently. The planet's motion determines when the bed faces the sun.
- **Attachment.** Roots sample the current material at their cell centers.
  The local direction of growth comes from the shared gravity field and
  the support's completed pose. A root follows its own soil through a cut.
  A new body with the same ID cannot inherit the old roots.
  `grass_observation()` reports current contacts alongside the last completed
  second's offers, accepted intake and growth costs.

Run the simulation tests and export the five close-ups outside Git with

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- surface_sortie::grass
out=$(mktemp -d)
SPACEWARS_GRASS_ARTIFACTS="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- planetary_grass_visual_tests
```

The visual test turns the camera view by 180 degrees after simulation and
compares visible blade coverage in both views. Set `SPACEWARS_GRASS_FRAMES`
to a separate output directory for a frame every six steps up to the cut.
At 30 FPS this shows growth at three times simulation speed.

### Sunlight and survival (#300)

On seed 7 the planet spins at 0.015 radians/s and orbits at 0.065 radians/s.
One turn takes about 419 seconds, one orbit 97 seconds and one solar day
126 seconds. By 20 seconds the bed had seven shoots. They began shading
each other as the sun sank. Direct intake fell to zero at 29 seconds.
At 60 seconds the planet itself blocked every ray. At 97 seconds the first
shoot saw the sun again. By 107 seconds all seven had recovered to full
health.

Once per simulated second, after physics and terrain edits and before growth,
each living shoot gets one [direct light](lighting.md) sample. The ray runs
from the sunward edge of the shoot toward the sun's center, stopping at the
near surface of the sun. The visibility test trims up to 1 mm (at most a
quarter of the segment) only for the named shoot and sun at their respective
ends. Another surface at the same point still blocks light. Terrain, detached
fragments, other planets and solid actors can all cast shadows. Shoot and
runner disks have radius `0.25 × √size` meters. Roots, sensors and display
geometry cast no shadows.

An unobstructed shoot gets 1,000 units of light and offers eight units of
energy per size per second. A blocked shoot gets zero. This first model
omits distance falloff, indirect light and heat. Each unit of root or runner
size costs one nutrient, one water and one energy per second. Shoots cost
one nutrient, two water and two energy. A shoot below 250 light has 60 seconds
of grace, then loses one health per second. Even with six healthy neighbors
it dies after 160 consecutive seconds in shade. Surviving tissue with enough
light and paid upkeep recovers ten health per second, up to 100. Roots and
runners need upkeep but have no light requirement.

`grass_observation()` reports the sample step, sun position, per-shoot ray,
intensity and blocker ID, plus shade duration and energy intake. A new shoot
first samples on the next update. Between updates the last reading is at most
59 physics steps old. Pausing or drawing another view leaves the reading
and stores unchanged. A missing or invalid sun gives zero intake and a
diagnostic status. The fixture caps the batch at 21 tissues, 2,048 bodies
and 2,048 colliders, with the shared shape budget. Exceeding a limit or
providing invalid geometry rejects the light samples and skips growth.
Upkeep, shortage and cleanup continue with zero direct light.

To export a solar day, set `SPACEWARS_SUN_FRAMES="$out/day"` on the client
test above and append `--nocapture`. The test writes 378 pairs of orbit and
ground views at three samples per simulated second. Each `frame` line gives
the frame number, lit and sampled shoot counts, energy intake and lowest
health. Playing at 24 FPS shows the day at eight times simulation speed.

### Grass on broken ground (#301)

`split_grass_bed()` digs through the middle of the patch and undercuts
one bank. On seed 1, after 30 seconds of growth, three rooted shoots stayed
on the planet and three fell with the detached bank. The center shoot and
its root fell separately from a short runner. All 21 tissues kept their
identities, health and stores through the cut. The six remaining roots
could still offer a total of 96 nutrients and 96 water each second.

The [material transfer code](../crates/engine-rapier/src/grass/transfer.rs)
follows root and runner cells through each committed edit before physics
advances. A crop supplies its offset in the old field. A released soil grain
carries its source cell, including in Round and Angular modes. The packing
step pairs each retired grain with its accepted destination. If a solid
actor blocks that destination, the root stays with the grain. Mining a
cell ends its old contact even if another grain fills it in the same step.
With loose dirt off, coherent pieces still carry their soil.

The [plant runtime](../crates/engine-core/src/plants/grass/transfer.rs)
cuts links across supports. Each surviving tissue keeps its existing
capacity-weighted share. Crushed tissue loses its share immediately.
The patch still pays for new growth, with one intent per second shared
across all pieces. The 21-tissue limit also bounds the number of possible
clippings. Severing a link needs no new organism slot.

Each uprooted piece inherits the release point's velocity and spin. One
point per connected piece follows the same gravity field and sweeps for
solid terrain. After landing it rides the surface until that surface goes
away. In the Orbit fixture it can still receive sunlight but cannot
take up water or nutrients, grow or establish new roots. After 60 seconds of unmet upkeep, health
falls by one per second. The blades shrink and turn brown. Dead tissue
remains visible for five seconds, then only the plant records are removed.

`grass_observation()` reports each tissue's pose, support and shortage
duration, surviving connections, clipping and landing counts, cumulative
crushing losses and the last plant tick's resource losses. To capture the
split, set `SPACEWARS_CLIPPING_FRAMES="$out/split"` on the client test above
and append `--nocapture`. The capture includes every step for two seconds
and then samples every half second through 190 seconds after the cut.

### Driving and shooting through grass (#302)

On seed 1, place a tank five metres left of the bed after 30 seconds of growth.
The [client test](../crates/engine-client/src/planetary_grass_visual_tests.rs)
drives it over all seven shoots. All seven roots keep their soil.
The first new shoot appears eight seconds after placing the tank. By
11 seconds, four shoots have grown back at a cost of 16 units each of
energy, water and nutrients. Over the next four seconds the plant invests
four more units of each in shoot development. The tank occupies three
sites. Once it leaves, all seven shoots can grow again. A completely dead bed
stays dead. Set `SPACEWARS_GRASS_DRIVE_FRAMES` to a local directory and run
the client tests above with `--nocapture` to see the crossing and costs.

Each living shoot has a small [material region](../crates/engine-material/src/tissue.rs)
and a query disk centered halfway up its drawn height, capped at 0.45 m
radius. It has no collider, navigation role or allegiance. In paired trials
a spaceling walks the same path and a tank follows the same track with and
without the bed. An approaching ship applies no load in flight. Its landing
breaks two shoots. Roots and runners under the surface follow the soil
through the existing edit and transfer rules.

Spacewars, [Scorched duels](scorched-earth.md#living-hills-in-ordinary-duels-312)
and the [Scorched live fire trial](scorched-earth.md#live-fire-311)
share a [damage adapter](../crates/engine-rapier/src/grass/damage.rs).
It uses the reference soft tissue, with 0.0005 m³ per size unit and a 0.01 m
thick section deforming over 0.1 m. A new size-one shoot can absorb
0.03 tonne m²/s² of permanent work. One failed region costs the plant that
tissue's share of stores exactly once. When several tissues fail in one
physics step, each loses the share it held before the first loss. Only
then does the plant redistribute the remaining stores among survivors.

- A laser pulse shares its energy with the shoots along its traced path.
  Seven size-one shoots absorb 0.21 in total. The asteroid behind them
  still takes over 90% of the bare-ground damage at the same point.
- Shells use the [source law's weak coupling](design/material-sources.md).
  Each pass draws from one launch budget and treats the shoot as stationary
  at its sampled pose. Flight continues unchanged. The hard hit uses the
  actual relative motion of both bodies and can exceed the launch budget.
  A shell that hits terrain or a laser still sweeps its final segment. A tank
  round lobbed from six metres left of the bed deposits 0.03 in one shoot
  and another 0.18 in six from the single payload. Its burst time and
  position match the bare trial. Terrain cuts and attribution stay with
  the original shot.
- Steady contacts use the shared support charge. For arrivals and sliding
  contacts the final solve's applied normal impulse, excluding its warm
  start, gives the mean force over the step. Each patch divides its load
  by overlap at the shoot bases in the support's local frame. All points
  of one vehicle pressing one shoot make one sustained load. The shared
  plastic deformation model integrates overload over simulation time.
  Safe stress costs nothing. The support estimate inherits the roughly
  2.3% maximum overestimate observed at partition seams in #694.

The fixture’s 21-tissue ceiling bounds each footprint scan. The extra contact search
has 512 visits per step including skipped pairs, manifolds and points.
Exhaustion discards the contact sample. Shell and blast visibility checks
share 65,536 traversal visits per step. A ray which cannot finish omits
the shoot before energy allocation. `grass_observation().damage` reports
search work, rejected samples, work by source, failures and lost stores.

### Grass in material matches (#303)

See the [match qualification](design/spacewars-plant-qualification.md)
for the paired settings, a repeatable cut through a full bed and timings.

The [Spacewars Options menu](spacewars-match.md) stores one Plants choice. New and
older configurations default to Off. Only the normal material match and its
Planetary Start variant read it, once at world creation. Automatic rounds,
restarts and rematches use the same constructor. A clone keeps its clock,
stores, damage, clippings and effective choice. The Orbit fixture continues
to show a cross-section. Player views show shoots, moss and exposed clippings.

The [sparse preset](../scenarios/spacewars/src/surface_sortie/grass/planting.rs)
visits planets in a seed-dependent order after lakes, ships and structures
are in place. It uses a separate random stream. Each planet gets up to 200
attempts across four faces, 25 offsets and two possible heights. A viable
strip has 7 × 2 ordinary rock cells, a free row above and room for the plant
away from starting actors, service footings and the planned garrison. Only
the admitted strips become soil (material 4, hardness 60). The shape and
the ore stay intact.

The first two suitable planets get grass and can also host starting moss.
The same search continues on the remaining planets. Each suitable planet
gets one [bare soil strip](../scenarios/spacewars/src/surface_sortie/grass/planting.rs)
without a founding organism. Unsuitable planets keep their original terrain.
An empty strip occupies no tissue slots and receives no light samples or
plant stores. It can still absorb water, darken and release stored moisture
when excavated. A favorable climate alone never creates a plant.

In the [seed 17 comparison](../scenarios/spacewars/src/surface_sortie/grass/tests/barren.rs)
the third planet has air, a lake and an empty strip. Under Mild conditions,
placing a single root with a seed’s reserves in a copy of that match lets
the plant grow a shoot. The untouched copy stays bare. The
[delivery test](#carrying-a-grass-seed-in-spacewars-1150) covers planting
through the pilot’s controls.

Each patch starts with three size-two roots, two size-one runners and three
size-two shoots. Each tissue starts at 100 health with six units of each
reserve per unit of size, for 84 nutrients, 84 water and 84 energy per patch.
`match_planting()` records this initial biomass once. The runtime never
replants a dead patch. Roots on different bodies draw from their own soil.
Connected tissue pays for upkeep, new growth and regrowth.

The whole match has 42 tissue slots including dead and detached tissue.
Every 60 physics steps, one light batch feeds one physiology tick. Rooted
supports take turns proposing at most one paid growth action in total.
The 2,048 body and collider limits still apply. For the many polygons in
interpolated terrain, the visibility adapter permits 131,072 shape and
vertex visits during admission for batches of up to 64 footprints. A ray
can skip a whole terrain chunk when it misses the chunk bounds. If the
batch exceeds its limits, maintenance continues with zero sunlight.

Runtime diagnostics report `match_plants` and, when enabled, `plant_hash`,
`plant_policy`, the number of planted patches, planet indices with empty
strips (`plant_barren`), skipped planets and placement refusals. The hash
covers the seed, preset, policy, physiology, limits, soil, sites, starting
sizes and stores, and terrain hashes for planted and empty strips. The observation
also records live and detached tissue, intake, costs, light samples,
damage, refusals and cleanup. Run the match tests with
`cargo test --locked --profile ci -p scenario-spacewars --lib -- grass::tests::matches`.

To inspect seed 7, set `SPACEWARS_MATCH_GRASS_FRAMES` to a directory outside
the checkout and run `cargo test --locked --profile ci -p engine-client --bin engine-client -- planted_match_shares --nocapture`.
The client camera follows the first patch for 90 simulated seconds and
writes a frame every 12 steps. At 24 fps the sequence plays at 4.8× speed.

## Paid shoot development runtime (issue #472 checkpoint)

`Intent::Develop { tissue }` purchases at most one unit of each still-needed
resource toward the next shoot size. `Tissue::development` records the paid
N/W/E balance toward that increment, whose target is the configured shoot
`development_per_size`. `Tissue::invested` records lifetime development spending;
this is a diagnostic of resources already spent, not spendable stores. Both
start at zero on newly constructed tissue. Completing the target resets only
the current increment balance and atomically raises size by one, up to size
three and the configured size ceiling. Every payment appears once in the
existing growth ledger. Construction costs remain separate.

Development executes after upkeep and requires a living shoot with no current
resource or local light deficit, valid support, space for the next size and
sufficient funds in its own living component. Refused intents change neither
progress nor spending. Population/spread restrictions on new sites do not
restrict this operation. Identity, edges, health and deficit history survive
enlargement; expanded capacity receives only the unspent existing pool. Intake,
maintenance and light geometry use the new size starting at the next physiology
boundary. Work remains bounded by `max_intents`; one development intent pays
at most three resource units. No additional light sample is taken for admission.
Removal discards paid work with the tissue and does not refund it.

Grass profile v2 (`0x6772617373000002`, trait/config identity 2) uses
`grass::physiology()`: root uptake [8,8,0] per size per one-second tick and
incremental development target [10,10,10] per added shoot size. Construction
retains the default role costs. Roots remain size two, runners and new shoots
size one; finite seed reserves remain [30,30,30]. Generic runtime defaults
remain distinct from this selected grass profile.

The policy prioritizes eligible root sites, shoot sites, then runner sites.
When no new site can be proposed it develops the least-invested eligible shoot,
using ID order to break ties. One development proposal pays one unit of each
resource toward its target; 20 admitted proposals mature a blade. There is no
age or establishment timer. Tissue/spread caps restrict new sites while still
allowing development. Every candidate remains advisory until post-upkeep
runtime admission. A shoot with a previous deficit is reconsidered after its
physiology recovers; local shade cannot be funded by another shoot.

`remove_many` validates the entire removal set before mutation, normalizes once,
and records all pre-cut shares before redistributing survivor stores. It makes
cut losses independent of removal order. Surviving IDs, health, topology among
survivors and investment are retained; canonical store rounding can redistribute
individual survivor shares without altering their total.

## Moss organism (#213)

`Role::Moss` is a fourth runtime role: thin photosynthetic surface tissue with
capped passive supply from an eligible surface instead of roots. The role-ordered
`Config` tables now hold root, runner, shoot and moss entries. Moss stays in the
ordinary ledger and tick order: intake, upkeep, local deficit, growth. Defaults,
per size per fixed one-second tick, compared with the grass shoot baseline:

| Quantity | Moss | Grass shoot |
| --- | --- | --- |
| Capacity, each resource | 24 | 20 |
| Maintenance (N,W,E) | 1,1,1 | 1,2,2 |
| Construction (N,W,E) | 20,20,20 | 4,4,4 |
| Passive supply (N,W) at full availability | 2,2 from surface contact | none; roots supply 8,8 per size (profile v3) |
| Energy at the dim room (50) | 2 | 0 |
| Energy in full sun (1000) | 2 | 8 |
| Local light threshold | 25 | 250 |

Moss energy saturates: `floor(moss_energy_per_size × size × min(light, s) / s)`
with saturation `s = 50`, so the dim room already yields its full two units and
full sun yields no more. One dim-room moss cell therefore nets one unit of each
resource per tick, while a dim shoot earns nothing and accumulates a shade
deficit. Darkness remains fatal: light below 25 starts the same grace/damage
counter as grass, even while connected lit moss holds plenty of energy, and
restoring light before death allows recovery. These are tuning defaults, not
measured biology. The profile values come from `Config::default()`, which
`grass::physiology()` (identity 3) inherits, so one runtime can hold both.

`Exposure::surface_contact` carries moss eligibility; `dirt_contact` remains
root-only. `Ledger::surfaces` records each living moss tissue's contact supply
(eligibility, offered, accepted, overflow and zero reasons) separately from
`Ledger::roots`; the shared record type is now `ContactIntake`. Contact supply
never includes energy. Dead, detached or out-of-contact moss receives none.

### Surface contact and placement

`engine_rapier::moss::contact` treats a moss cell as a point at its
support-local cell center. It is in contact when that center lies outside
canonical solid geometry and any of the eight neighboring cell centers lies
inside it, of any material: dirt, rock or other solids. Corner contact lets a
patch wrap convex edges; nothing bridges a wider air gap. One check per tissue
supplies at most one intake, however many neighbors touch. A cell inside solid
reports `Enclosed`, a cell with no solid neighbor `Air`. `RootUptake::contact`
and `MaterialUptake::contact` are now role-aware: roots keep #209's dirt-only
rule (rock stays `Ineligible`), shoots and runners report `NotAbsorbing`, and
moss uses the surface rule. `moss::site` additionally requires the finite terrain
domain; `GrassEnvironment`, `RootUptake` and `MaterialUptake` all use it for
`Role::Moss` placement, so mixed grass/moss patches validate together.

Cells are support-local. Occupancy compares both support and cell. The host
binds `space_available` to the support of the proposal. Translation and
rotation preserve contact. Refresh and synchronize an edited terrain before
`detach_invalid`, which then removes moss whose surface or support is gone and
discards its shares. Removing the support body detaches the whole patch. Dead
moss keeps its cell until removed, as other dead tissue does.

### Light

Living moss samples light at its own cell center with no surface exemption and
declares no opaque disk: a thin mat shades nothing, while shoots and runners keep
their disks. Moss under its own support, an overhang or the lab shade is
blocked like any receiver. `plant_light::footprints` returns the world-space disks
a publication declares for a support's tissues, so a host can pass them to other
supports' publications as `WorldOccluders`; roots and moss contribute none.

### Policy

`moss::POLICY` is `0x6d6f737300000001`. `Traits` identity 1 defaults to one growth
opportunity per four ticks, a 24-cell patch limit (living and dead cells of this
policy on its support) and finite placement reserves `[24,24,24]`. Every element
is size one. `Moss::place` is the deliberate host action that seeds one cell with
those reserves as a new organism; the policy never plants, and dead patches are
never revived. `plan` walks living tissue in ID order. Shaded, short or damaged
tissue records a `Shade`, `Shortage` or new `Damage` limit and waits for its own
recovery instead of spending shared reserves. Healthy tissue inspects the four
side neighbors in a fixed support-frame order (+x, -x, +y, -y) and records the
first refusal: population, size, work, occupied, support, space (no free
surface-contact cell) or resource. The first affordable site becomes the single
`Grow` intent. At most four decisions per tissue are recorded. Growth and the
runtime's Manhattan adjacency keep each addition connected and paid from that
component's own pool; component pools are shared helpers with grass.
`Plan`, `Decision` and `Limit` now live in `plants`; `grass` uses them unchanged.
The grass trait population limit counts only that grass policy's tissue on its
support, so another species in the same runtime only consumes the shared
runtime ceiling.

Fixed seeds, configurations and action sequences replay exactly. Pause and zero
elapsed ticks charge nothing, as for every role.

### Measured fixture timings

`moss_surface_contract` fixtures use canonical terrain, `PlantLight`, the
`grass::physiology()` profile and 1000 ms ticks. A dim-room patch placed on a
16×8 dirt bed beside a two-by-two rock pillar fills all 18 eligible surface cells
(dirt surface, pillar side, corner and top) by second **77**, paying 17 × 20 per
resource. On the same bed with grass planted beside it, after 200 seconds:

| Light | Living grass tissue | Living moss tissue |
| --- | --- | --- |
| Full sun | 32 | 8 |
| Dim room (50) | 0 | 10 |
| Darkness | 0 | 0 |

In full sun grass claims most surface cells first; moss is space-limited, not
light-limited.

Non-ignored fixtures cover: contact reasons for dirt, rock, pillar sides and
corners, air, enclosed and dead tissue, with rock still rejected for roots;
dim-light contiguous paid spread and replay; the grass/moss light comparison;
a round rock with a smoothed contour surface, whose patch follows the curve down
both flanks;
a free-standing rock translated and turned upside down, where moss keeps its
contact while the old top face loses light to its own support and dies back;
terrain breakage with stale-geometry refusal, detachment, conserved loss and
paid recolonization of exposed rock; removal of the support body; and a killed
bridge that splits a patch, damaged parents waiting, and paid reclamation of the
cleared cell. `moss_policy_contract` covers the headless policy and runtime
accounting. Clock moss on digits (#223), succession on the retained Clock floor
(#518), spores, seeds and fragment dispersal remain separate work.

## Moss on Scorched hills (#316)

In [ordinary duels](scorched-earth.md#the-last-patch-of-moss-318) and
the [mixed trial](scorched-earth.md#grass-and-moss-trial-316), grass gets
exactly its usual starting sites. A separate seeded stream picks which
side of each patch to try first. The search checks at most 50 shelves per
patch, two to six cells to either side and up to two rows above or below.
Each pair needs two exposed faces clear of actors and plant tissue. The
search also leaves 2.5 m around each tank center and 1.5 m around each
muzzle. A failed search leaves that patch without moss.

On each dirt shape, seeds 0–63 gave 192 pairs from 518 candidates. The
tanks, grass, bodies and colliders matched the same seeds without moss.
Each pair uses the [Spacewars starter](#moss-on-a-spacewars-planet-334)
at eight ticks old, with 12 units each of nutrients, water and energy per
cushion. Only the natural hill and pieces of it can supply new sites. An exposed
rock layer needs explicit identification by the host. A sandstone fixture
checks that a registered material alone grants no uptake and that the
designated rock feeds moss even where a grass root cannot feed.

Every second one light publication covers the whole field. Each living
cushion can take two nutrients and two water from one surface, even at a
corner. It makes up to two energy at light 50 out of 1,000 and spends one
of each resource on upkeep. Light below 25 counts as shade. After 60 s
of continuous shade or shortage, health falls one point per second.
Restoring light and food before death heals up to ten points per second.
A shaded cushion died at 160 s alongside a healthy, connected neighbor.
An entirely dead patch stayed dead after the cover moved away.

The three grass patches can each propose one action per second. The
shared moss policy can propose one adjacent cushion every four seconds
across the hill, checking up to four neighbors per cushion. Each purchase
costs 20 of each resource. The first turn alternates between species at
each opportunity. The field checks occupancy again before payment, so
a root can share soil with moss above it but a shoot and a cushion cannot
both buy the same opening. The limits are 24 moss tissues and 64 total,
including dead tissue until cleanup. In the quiet trial on seed 309,
six cushions became nine by 9 s and the whole field reached its limit at
11 s. In a duel, grass seedlings and clippings also share the three grass
turns. A mat can occupy a future blade's space while a seed is soaking.
[Seed 12](scorched-earth.md#grass-seeds-under-fire) shows this interaction.

Inspect `scorched_grass` in `spacewars-cli status`. The `moss` entry gives
the placement target, skipped patches, origins, rates, candidate checks
and competing claims. Each moss tissue records its source cell, material,
light blocker, surface supply, stores and local shortage or shade. Inspection
only reads the latest sampling interval.

### Moss under fire (#317)

Each cushion keeps the material and face it grew on. A cut can move
its source to a smaller slab, even when the cushion sits just beyond
the slab's last row. A rolling grain can still supply its cushion.
When it settles, the nearest face in the receiving grid follows the
grain's rotation. The inspection fields `source`, `on_grain` and
`buried` show where the cushion went.

A split breaks connections across moving pieces. Each side keeps its
share of the original stores. Living mats on the hill and slabs take
turns within the same four-second growth schedule. Both the new air
cell and its supporting material must touch the parent's corresponding
cells. A bare gap can separate two mats even when they share a hill.
On [Round hills with seed 108](scorched-earth.md#moss-on-the-crater-rim-317),
the surviving pair spends 20 of each resource to occupy a newly exposed
site. The next sample checks that cushion's own light and soil contact.

Buried moss stays at its original depth and loses light and surface
supply. In the burial check, uncovering a pair at 61 seconds allowed it
to heal. Leaving it buried for 160 seconds killed both cushions. Removing
the cover afterward left the site bare. A cushion that loses its source
altogether carries the motion of that point on the moving ground. It
uses its remaining stores, even after landing, and cannot reattach.
Cleanup retires dead tissue after five plant ticks.

Scorched and Spacewars use the same soft target for each cushion.
Cover shields it from a shell but can transmit pressure. On both Round
and Angular hills, seed 110 let a shell cut through a pair on its way
to a distant hit. On seed 43 the blast killed a pair. Each shot had the
same single solid hit as the grass-only comparison. With room for only
one loose grain, the terrain stayed intact and the plants still took
damage. Both rigid and sprung wheels crushed moss along their path.

## Moss on a Spacewars planet (#334)

`SurfaceSortieScenario::init_moss_fixture(7, None)` puts three pairs of moss
cells on the [orbiting grass fixture](#grass-on-a-spacewars-planet-299).
Grass and moss share one planet, physics world, plant clock and sun. Gold
lines show grass connections below the surface. The low green cushions turn
teal in shadow.

| Soil with grass at 20 s | Ore at 60 s | Rock at 0 s |
| --- | --- | --- |
| ![Moss fills the left edge of the soil bed next to five grass shoots](screenshots/spacewars/moss-soil-20.png) | ![Moss spreads along the steps of an ore seam](screenshots/spacewars/moss-ore-60.png) | ![An established pair of moss cells on rock](screenshots/spacewars/moss-rock-0.png) |

The fixture starts from the existing grass bed. Adding moss left every
terrain cell, including ore durability, unchanged across seeds 0 through 20.
Seed 7 started with these solid source cells in planet-local coordinates.

| Surface | Material ID | Hardness | Source cells |
| --- | ---: | ---: | --- |
| Soil | 4 | 60 | (57, 119) and (58, 119) |
| Ore | 2 | 180 | (7, 34) and (7, 35) |
| Rock | 1 | 100 | (117, 45) and (117, 44) |

The [placement pass](../scenarios/spacewars/src/surface_sortie/grass/moss.rs)
uses its own seed stream. It can try both edges of the grass bed and 260
rim sites each for ore and rock. Each pair needs two exposed cells, local
gravity facing into the surface, dry ground and room for both tissues.
Seed 7 rejected 67 unsuitable surfaces and skipped 11 sites for clearance
or separation. A missing material stays unplanted.
`grass_observation().moss` records the starting pairs, rejections, missed
materials, current sources and the last second of surface supply.

Each connected pair starts eight ticks old with two size-one cells at
full health and 24 units of **each** resource split evenly. The shared
[moss policy](#moss-organism-213) uses trait version 1 and grass physiology
profile 3. Each cell takes at most two nutrients and two water per second
from its own surface. Grass roots still need soil. A cut that carries the
source onto a solid fragment carries the moss with it. Nearby bodies and
replacement neighbors cannot supply a missing source.

The plant clock advances once per 60 positive physics steps. Both policies
read the same occupied cells. On its four-tick cadence moss gets first choice
if it has a proposal. Only the selected proposal can spend resources.
The fixture allows four organisms, 42 tissues including clippings, and one
intent per second. The moss policy considers at most four neighbors per
cell and caps the planet at 21 moss cells. The combined sunlight pass traces
one ray per living shoot or moss cell. Blades can shade moss. Moss adds
neither opaque disks nor movement or projectile colliders.

On seed 7 the six starting cells grew to 21 at a cost of 300 units of each
resource for 15 additions. Seven grass roots survived. The soil patch saw
sun at one second, shade at 60 seconds and sunlight again at 126 seconds.
A separate stationary test held a narrow shadow over one cell beside its
lit partner. After 65 seconds the shaded cell had 95 health. Removing the
obstruction restored full health the next second. Sustained darkness killed
that cell at 160 seconds while the other remained healthy.

Run the [habitat tests](../scenarios/spacewars/src/surface_sortie/grass/tests/mixed.rs)
and export the client close-ups outside the checkout with

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- surface_sortie::grass::tests::mixed
out=$(mktemp -d)
SPACEWARS_MOSS_ARTIFACTS="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- planetary_moss_visual_tests
```

Set `SPACEWARS_MOSS_FRAMES` to another directory for synchronized orbit and
surface views every 20 physics steps. The explicit fixture leaves ordinary
matches and the default-off Plants option unchanged. The same moss policy
also runs in [opt-in matches](#moss-in-material-matches-336).

### Moss after a crater or impact (#335)

The [transfer pass](../scenarios/spacewars/src/surface_sortie/grass/transfer.rs)
follows each moss cell's source through a committed cut. Cells on different
bodies stop sharing stores. A spinning fragment can still grow moss along
its rim, including air just outside the cropped grid. The bed shares one
growth allowance across all fragments. The parent needs light at the current
step, room for a neighbor and 20 units each of nutrients, water and energy.
On the stationary seed 7 bed a patch reached the newly exposed rock at
(56, 119) after 13 seconds. A second hole across the planet stayed bare.

A loose grain of soil, ore or rock can carry existing moss in either Round
or Angular mode. It supplies only the tissue it carries. When it settles,
the closest of eight directions in the receiving grid preserves the side
the moss was facing. An occupied site releases the incoming tissue. Burial
leaves the moss on its source and cuts off light and surface intake. On
uncovering it after 65 seconds, the test cell recovered from 95 health to
100 in one second. After 160 seconds underground it was dead.

If the source disappears, the detached mat follows a swept point under
gravity and spends its remaining stores. Landing offers no new supply.
Dead tissue disappears after the usual five-second retention period.
Cleanup leaves the terrain alone.

A laser or shell can hit exposed moss up to its first hard target. The
[damage pass](../crates/engine-rapier/src/grass/damage.rs)
uses the same soft tissue material as grass. In the grazing beam test,
five cushions and five shoots absorbed 0.30 tonne m²/s² together. The
beam hit the same hard target at the same point as on bare terrain.
A shell still damaged four tissues when a full grain pool refused the
crater. A tank wheel or landing foot can press across the full base of a
cushion, including through a covering cell. Harmless pressure costs nothing.

On seed 1 the wheels crushed two grass shoots and four moss cushions.
One cushion survived and spread along the rim. The roots stayed intact.

| Before crossing, 1 s | After crossing, 5 s | New growth, 15 s |
| --- | --- | --- |
| ![Tank approaching two shoots and a mat of moss](screenshots/spacewars/moss-tank-030.png) | ![Brown shoots and crushed moss behind the wheels](screenshots/spacewars/moss-tank-150.png) | ![A new cushion beside the survivor at the edge](screenshots/spacewars/moss-tank-250.png) |

The [terrain tests](../scenarios/spacewars/src/surface_sortie/grass/tests/mixed/transitions.rs)
and [impact tests](../scenarios/spacewars/src/surface_sortie/grass/tests/mixed/impacts.rs)
run with the habitat tests above. To export the tank crossing and cleanup
from the client, run

```sh
out=$(mktemp -d)
SPACEWARS_MOSS_DAMAGE_FRAMES="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- planetary_moss_visual_tests::a_tank --nocapture
```

### Moss in material matches (#336)

**Plants (next match)** controls both grass and moss. The
[match constructor](../crates/engine-client/src/client_scenarios/surface_sortie/mission.rs)
reads that choice once. Turning it off restores the ordinary terrain on
the next build. A pending change leaves the current simulation and any
clones of it alone. Automatic matches, rematches and Planetary Start all
use this path. Garden, Clock and Scorched have their own controls.

After [grass placement](#grass-in-material-matches-303), the host looks
for **three pairs on up to two planted planets**. It tries the two free
ends of one soil bed, preferring a bed away from the landing lane. For
each of the two rock pairs it can try 260 rim positions. Its random
stream is independent of world generation and grass placement. Moss
uses the existing ground, so adding it changes no material or durability.
The checks include water, local gravity, physical clearance, flags,
ships and the planned garrison. On the same planet the first cells of
different pairs must be at least 12 m apart. A refused site leaves no
partial pair. If no grass bed fits, no plants are admitted.

Each successful pair has the same starting stores and age as in the
[Orbit fixture](#moss-on-a-spacewars-planet-334). Two grass beds and
three pairs start with 22 tissues and 240 units each of water, nutrients
and energy. Five organism IDs fit within the existing 42 tissue slots,
including clippings and dead tissue. Growth stops at 21 combined cells
per support and at 21 moss cells worldwide. A cut or deposit can move
cells without spending a growth slot. All supports share one light
batch and at most one growth action per second. Light, contact and
damage follow the [same rules as on a broken ledge](#moss-after-a-crater-or-impact-335).

The initial report includes the planet, local origin, facing, material
and reserves of each pair. Runtime status distinguishes initial
`plant_moss_patches`, current `plant_moss_cells` including clippings,
and `plant_moss_attached` including buried cells. The last physiology
tick reports surface intake and neighbor checks. Off schedules no
plant update or query. The [qualification notes](design/spacewars-moss-qualification.md)
cover the controls, measurements and replay commands.

### Planetary habitats (#1146)

For a planted material match, **Varied** shuffles Mild, Humid, Arid and
Frost with its own seed stream and assigns one climate per planet without
repeating any of the first four. A fixed choice applies to every planet.
Air and lakes keep their own assignments. A dry planet can have thick air,
and a lake can sit under thin air. The starting biomass fingerprint stays
the same across climate choices. Runtime status reports `match_climate`
and the resolved `planet_climates` in planet order.

Once per simulated second the [habitat sampler](../scenarios/spacewars/src/surface_sortie/grass/climate.rs)
reads local air density and the rotating water grid at each attached root
and moss cell. Water deeper than 5 cm helps nearby plants. A metre of
water gives the full 16 m reach. Shallower puddles have proportionally
less influence and reach, so a 10 cm puddle helps plants up to 1.6 m
away. The search covers at most 25 water columns per cell.
Soil holds more moisture than rock. Thin air gives hotter days and
colder nights. Moss uses its own sunlight ray. A root uses the nearest
living shoot within 3 m on the same support to estimate warmth.

The climate sets a local limit on water intake. Heat reduces that limit,
and freezing temperatures or a vacuum cut off the supply. Stored water
can carry a plant through a cold night. The existing plant rules still
control contact, growth, spending and death. Plant intake does not
drain a lake. In a match, [evaporation](design/water.md#lake-evaporation-1147)
can move the shoreline between samples, changing which roots are near water.

`grass_observation().habitat` records the last sample by tissue ID, with
temperature in °C, sunlight, air density relative to thick surface air,
shore influence, soil saturation and available water. The last four
quantities use thousandths. Only roots in a planet’s soil sample
`soil_moisture`. [Stored rainwater](design/water.md#soil-moisture-1147)
can supplement the climate and shore supply until the bed dries.
Moss continues to use the surface conditions at its anchor. Absent air means the Atmospheres setting is off and the
pressure penalty is disabled. An airless planet reports zero.

Try **Frost** with air, water and plants on in seed 7. A root on the first
planet starts in sunlight at 11 °C. A minute in, the same root is in shade
at −15 °C, still near the lake but unable to take up water. To replay the
habitat checks and optionally render the four climates on that ledge, run

```sh
cargo test --locked --profile ci -p scenario-spacewars --features plant-qualification --lib grass::tests::habitats
out=$(mktemp -d)
SPACEWARS_CLIMATE_FRAMES="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- --ignored climate_comparison_on_the_same_ledge --nocapture
```

### Growth on a new shoreline (#1149)

An impact can expose a new surface and open a path for lake water to
reach it. Every second the host checks proposed growth sites against
the current waterline, after terrain edits and water movement. It checks
the center and foot of each new cushion or shoot against standing water.
Moss can creep down a damp rock or ore face. Grass runners and roots
still need soil. The material and water move with the planet, so a site
that was suitable before a cut can become too wet or too dry afterward.

A new site must supply at least the water its moss or root would spend
on upkeep. Runners use the same threshold as roots in the soil they cross.
The host uses the same climate, air and shore calculation as established
plants. A moss bud uses its lit parent's daylight for the first estimate
and gets its own sunlight ray on the next plant tick. Each new cell
still needs a living neighbor, a free slot and enough stored resources.
A bare crater without a plant nearby stays bare.

In seed 79 under Mild, a crater with a 3 m radius opens an ore shelf
beside a lake. The paired test removes the water from a copy after
planting and queues the same cut in both. Both banks start with two
moss cells. After 42 seconds the wet bank has nine, including one
where there was solid ore. The dry bank still has two. Draining the
lake at 42 seconds lets the established colony spend its reserves
before it dies back. In seed 609 under Arid, moss spreads first,
then grass sends roots through the surviving soil and adds a shoot.

To check the paired cuts and export the player views locally, run

```sh
cargo test --locked --profile ci -p scenario-spacewars --features plant-qualification --lib grass::tests::shoreline
out=$(mktemp -d)
SPACEWARS_SHORE_FRAMES="$out" cargo test --locked --profile ci -p engine-client --features plant-qualification --bin engine-client -- shoreline_comparison --nocapture
```

## Wood (#743)

`Role::Wood` is a fifth runtime role, for a tree's trunk and branches, and the
role-ordered `Config` tables now hold a wood entry. Wood gathers nothing: it
takes no contact supply and no energy, and it has no local light threshold, so
it lives on its component's pool in shade or darkness. Only its living outer
layer, its sapwood, pays upkeep: the heartwood inside it holds the tree up and
pays none, as in a real trunk. Its capacity stores reserves by its whole size.
Defaults, per size per fixed one-second tick:

| Quantity | Wood | Grass shoot |
| --- | --- | --- |
| Capacity, each resource | 20 | 20 |
| Maintenance per living size (N,W,E) | 1,1,1 | 1,2,2 |
| Living size | its sapwood | all of it |
| Construction (N,W,E) | 2,2,6 | 4,4,4 |
| Intake | none | energy from light |
| Local light threshold | none | 250 |

A segment of size n is a square beam √n widths of a size-one segment across.
Its sapwood reaches `Config::sapwood` thousandths of a width in from its sides,
500 by default. Sapwood d widths deep leaves heartwood √n − 2d across, so the
segment's living size, `Config::living_size`, is n − (√n − 2d)² = 4d(√n − d),
rounded up, and all of n where √n is at most 2d. `Config::maintenance` gives
the upkeep a living tissue owes each tick, its rate times its living size: what
the runtime charges and what a tree's view of its whole counts as upkeep. At
the default, sizes 1 to 16 have living sizes 1, 2, 3, 3, 4, 4, 5, 5, 5, 6, 6,
6, 7, 7, 7 and 7. So the foot of a trunk as thick as wood grows, size 16, pays
upkeep on 7, and its full reserves, 320 of each, last 45 ticks where those of
wood of size 1 last 20. `sapwood` 0 is invalid, since wood would then cost
nothing to keep. At `u16::MAX`, every segment up to size 17,179 is all
sapwood.

Building wood costs mostly energy. Wood thickens through `Intent::Develop`, as
a blade matures: each intent pays at most one unit of each resource the step
still needs, and a completed step raises its size by one, up to `max_size`. Its
target per step is its own construction rate rather than
`development_per_size`, so a segment thickened to size n has cost what building
it at size n would have. At the defaults a step takes six intents: the first
two pay all three resources and the other four energy alone.
`Config::development_target` gives a tissue's target for its next size, or
`None` when it cannot develop: shoots and cones stop at size three, and roots,
runners and moss never develop.

Wood is placed as blades are, in air and never in solid geometry, under
`GrassEnvironment`, `RootUptake` and `MaterialUptake` alike. Root and moss
contact report it `NotAbsorbing`. In `PlantLight` it declares an opaque disk by
the shoots' and runners' rule, radius `cell_size * 0.25 * sqrt(size)`, so it
shades what lies behind it and widens as it thickens. It is not a receiver, and
its exposure carries no light. `footprints` includes it for other supports'
publications. Dead wood keeps its cell and its disk until removed, as other
dead tissue does.

`Intent::Shed` lets a brain drop a tissue, living or dead, with everything that
grew from it, as a tree drops a bare branch with its dead needles. It applies
to every role. Growth always joins a new, higher ID to its parent, so the
runtime finds what grew from a tissue by walking only to higher IDs. Shedding
removes them as `remove_many` does, and their shares of the stores are lost, in
that tick's `loss`. A tissue with no parent, such as a seed or the base of a
severed fragment, cannot be shed, so a brain can never drop its whole plant.

In the plant runtime, wood stays lightweight tissue on cells, with no bodies,
colliders or loads. Garden Lab's tree bed can hang its trees' wood on hinges as
bodies while they grow, their cells the shape the wood rests in
([Physical wood](garden-lab.md#physical-wood-224)), held in the dirt by their
roots ([Roots that hold](garden-lab.md#roots-that-hold-225)). A trench there
can lay roots bare or cut their dirt loose
([Trenches and loose dirt](garden-lab.md#trenches-and-loose-dirt-225)): a root
laid bare takes nothing, and one in loose dirt holds it and feeds from it as it
fed from the bed's.
`engine-material`'s `TissueTable` gains a wood entry in the same role order.
The grass and moss policies act only on their own tissue, so wood in a shared
runtime counts only toward the runtime's ceilings.

Non-ignored `plants::` fixtures cover wood's zero intake and its lack of a
shade deficit in darkness, its upkeep on its sapwood and how much longer full
reserves last in thicker wood, the living sizes with sapwood half a width deep,
a quarter deep and at its most, every other role's upkeep on its whole size,
`sapwood` 0 refused, thickening's payments per intent, the reset at each
completed step, the investment equal to construction at that size, the
capacity at each size and the size limit, and the development targets by role
and size. They also shed
a branch with its dead needle and check the lost share, the refusals for a seed
and for unknown tissue, and a dead needle shed in a balanced tick.
`plant_light_contract` covers a blade shaded by wood above it, wood's missing
sample, its disk radius by size and its placement in air.

## Cones and seeds (#760)

`Role::Cone` is a sixth runtime role, for a tree's seed-bearing tissue, and the
role-ordered `Config` tables hold a cone entry after wood's. A cone gathers
nothing and has no local light threshold, so it lives on its component's pool.
It ripens as a shoot matures, through `Intent::Develop` toward
`development_per_size` at each step, and a cone of size three is ripe.
Defaults, per size per tick:

| Quantity | Cone |
| --- | --- |
| Capacity, each resource | 10 |
| Maintenance (N,W,E) | 1,1,1 |
| Construction (N,W,E) | 2,2,4 |
| Intake | none |
| Local light threshold | none |

`Intent::Release` drops a ripe cone with its seed. The cone must be living and
ripe, with nothing grown from it. It leaves the plant, and its share of the
stores stays with the tissue it grew on. The seed starts a new organism of the
cone's policy at the cell the intent names: one tissue of the given role and
size, holding the given stores, which the cone's connected stores pay. Nothing
else is charged, since the cone paid for the seed's tissue as it ripened. The
runtime checks the seed's cell as it checks growth, and checks the organism
limit, that the stores fit the seed's capacity, and that the cone's pool can
pay them. A refused release changes nothing. The runtime does not trace the
seed's fall; the policy that releases it chooses the cell.

`Observation::parents` maps each organism grown from a released seed to the
tree or grass plant that produced it. An entry lasts while its organism has tissue,
living or dead, and goes with the last of it. Planted organisms have no entry.
`Plants::seed` is a host's trusted endowment from outside the plants; a release
creates nothing, since the seed's reserves leave its parent's pool, and a tick
with releases balances as any other.

Every adapter places a cone in air, as it places wood. Root and moss contact
report it `NotAbsorbing`, and `PlantLight` gives it no disk and no sample, so
it casts no shadow. The grass and moss policies act only on their own tissue.

Non-ignored `plants::` fixtures drop a ripe cone and check the refusals: for an
unripe cone, a tissue that is not a cone, an occupied cell, stores beyond the
seed's capacity or the pool, and the organism limit. They check the seed's
organism, policy, role, cell and stores; the cone gone with its links; the
tree's stores less exactly the seed's, with nothing lost; and the lineage,
which outlives no tissue, while the seed itself cannot be shed. A cone with
tissue grown from it does not drop, and a tick with a release balances.

## Established organisms (#229)

A host that cannot wait for a seed to grow takes in an organism another host
grew. `Established::of` takes an organism from an observation as it is: its
policy, the runtime's tick as its age, and each tissue with its role, size,
paid development, lifetime investment, health, counters and share of the
stores, at its cell relative to its seed's. It keeps the connections by each
tissue's place in the list. It takes only an organism of one policy, joined as
one plant grows: each tissue but the seed grown from exactly one that grew
before it.

`Plants::admit` takes it in whole as a new organism with no lineage, its seed
at the cell the host names and every tissue on the host's support. Each tissue
must be valid where it lands, as a new organism's seed must be: free of other
tissue, with space and support from the host's environment. Each must hold no
more than its capacity in stores and no more development than its next size
takes. The organism must fit the runtime's tissue and organism limits. If any
check fails it admits nothing and returns the first refusal. It touches no
tissue already in the runtime, and the tick's ledger does not change: the
organism is paid for nothing, since its material comes with it. `Admitted`
reports the new organism, its tissues' IDs in the established order, the
reserves it brought and its tissues' summed sizes by role, apart from intake
and paid growth.

Garden Lab saves the tree bed's conifer, grown from seed 42 to tick 600, in
`crates/engine-core/assets/grown-conifer.json`. `grown_conifer` reads it;
see [Garden Lab](garden-lab.md#the-saved-conifer-229).

## Tree (#743)

`engine_core::plants::tree` grows a conifer in the shared runtime, under the
rules grass lives by. Its roots gather from dirt as grass roots do, its needles
are shoots that earn energy under the same light rule and die back in shade,
its trunk and branches are wood, and every tissue pays upkeep from its
component's pool. The policy is `0x7472656500000001` (tree version 1).
`Tree::plant` seeds one size-two root at the origin with `[40,40,40]`, as a
host action; the policy never plants. Grown, the tree hangs cones that drop
seeds, and a `Grove` takes each seed in as a tree of its own ([Seeds and the
grove](#seeds-and-the-grove-760)). Garden Lab's
[tree bed](garden-lab.md#tree-bed-743) shows the conifer growing beside grass,
with each point's bid.

The tree's wood and needles let part of the light crossing them through:
`Traits::wood_transmits` and `needle_transmits`, in thousandths, default to
750 and 600, since a branch takes a little of the light and a cluster of
needles less than half. `Tree::transmits` gives a host each tissue's share for
`PlantLight::publish_with_probes`; another plant's tissue gets 0 and stays
opaque. A needle under one tier keeps 1000 × 0.75 × 0.6 = 450 of full sun,
enough to grow there, and one under two tiers 202, which is shade.

### Rest in low light

The runtime measures each connected living part separately. A crown slows
down when more than half of its needles are below the local light threshold
and its energy intake falls short of normal upkeep. It needs wood, roots
taking up both nutrients and water, and at least one full charge of stored
energy. A severed branch cannot live on its former tree's reserves.

| Light across that crown | Photosynthesis | Upkeep | Growth decisions |
| --- | --- | --- | --- |
| Some needles still lit | Every step | At the reduced rate below | On charge steps |
| All needles shaded | Paused | Every 512th step | Paused |

A partly lit crown allows time to earn twice one charge at the current
light level. It rounds the interval up to the next power of two, up to
512 steps. At 170 energy per step and 383 upkeep, that gives eight steps.
The growth policy compares income with average upkeep per step, so a
tree with enough stored energy can still ripen a cone in partial light.
The runtime takes the full charge before paying for any growth.
Charges use the runtime tick, so a change of light never resets a countdown.
One charge costs full upkeep. Between charges there is no healing. Roots
still sense soil and collect supplies, and the physical tree can still
break. The tree stops counting local shade while resting. In normal light
it sheds persistently shaded needles as before. When supplies fail or the
last charge is spent, normal upkeep and shortage damage resume.

Garden Lab can reproduce the transition in the tree bed. Grow seed 42 to
tick 600, set the sun overhead and light to zero, then return to full light
from the left after 512 ticks. The same 36 needles remain and the energy
store recovers. Clock changes the pace and the environment while using
this same physiology.

### Growth points and bids

At each decision, every tissue of the tree is a growth point and bids, living
or dead, affordable or not. A brain sees one point's `View` and returns a
`Bid`, so the hand-written `Conifer` and a later trained model use the same
interface. The view holds:

- **The whole tree:** living stores and capacity, this tick's intake and
  upkeep, counts of short tissue, shaded needles, needles, foliage (the summed
  sizes of living needles), wood, roots and dead tissue, the trait's tissue
  limit, the highest wood and deepest root, and its living cones and
  offspring with their limits. While the host holds its wood as bodies, it
  adds the tree's balance ([Balance](#balance-225)).
- **The point:** its kind (leader, trunk, branch tip, branch, root tip, root,
  needle or cone, from where it sits), whether it lives and whether it grew from
  another tissue, its height along up and offset across from the trunk's axis,
  size, health, shade and shortage ticks, a root's bare ticks, a needle's
  light, the needles, foliage and dead tissue beyond it, what wood carries and
  the headroom on the way back to the seed, and its paid development and
  target. A branch tip also sees the light one cell above its next outward
  step, where its next needle could grow. While the host holds it as a body,
  the point also reports the hinge or anchor holding it.
- **Four candidates,** its neighbors up, down and to either side in the tree's
  frame. Each says which way the step goes, what holds the cell (nothing, the
  tree's own wood, needle, root or cone, or another plant), whether the world
  would place wood, a needle, a root or a cone there now before cost, the light
  the host measured there and the supply a root would take there.

A bid is an action, `Wait`, `Grow(role)`, `Thicken`, `Shed` or `Release`, with
a priority and a ranking of the candidates. The world takes the bids from the
highest priority down, ties to the lower tissue ID, and refuses one when:

- growth or thickening comes from a dead point;
- the point cannot grow that role, or the tree, its cones, its offspring or
  the world's organisms are at their limit;
- no ranked candidate is open, or every open one was claimed earlier in the
  decision;
- a seed would sprout into a cell lit less than `sprout_light` or not
  measured, or from dirt watered less than `sprout_water`;
- a cone is unripe, or the wind would carry its seed where it cannot lie;
- a new tissue would pass the runtime's size limit, or the point cannot
  develop further;
- a thicker segment would have no room;
- the point is shaded or short, for thickening;
- the wood behind a new or maturing needle cannot carry it;
- the bid sheds the seed, or a higher bid has already shed the point;
- the component's pool, less what higher bids spent, cannot pay.

A refused bid takes nothing, and lower bids still get their turn. Each winning
bid becomes one ordinary intent, and once `bids_per_decision` (default 4) have
won, the rest are outbid. Every view, bid and outcome is recorded in the
`Round`, for inspection and training. Costs here are advisory; the runtime's
own admission after upkeep is final.

The world's rules for what grows: needles and cones grow nothing, roots grow
only roots, only the seed starts a trunk, and wood grows wood, needles and
cones. `Thicken` pays toward a wood segment's next size, matures a needle or
ripens a cone. `Shed` drops a point with everything beyond it; it costs nothing
but takes one of the decision's bids. `Release` drops a ripe cone with its
seed.

As in the pipe model, a stem's cross-section follows the foliage it feeds: each
size of wood supplies `foliage_per_wood_size` (default 6) sizes of living
needles beyond it. A new or maturing needle needs headroom in every wood
segment back to the seed, so the tree must thicken its trunk and branches to
grow its crown, and they taper toward the tips.

### Senses

Light at an empty cell and soil supply come through `Senses`, from the host.
`Tree::probes` lists the empty air cells beside living wood and roots.
For a branch it also looks one step outward and one up in the tree's frame.
Both the new wood and its needle must have room for that extra probe.
The list still fits in `MAX_PROBES` (64, one lighting query batch) and rotates
with the tick when there are more. `Grove::probes` joins every tree's in one batch:
an unsprouted seed's cells come first, so a seed always learns its light, and
the rest rotate. A candidate the host did not measure carries `None`.

In `engine-rapier`, `PlantLight::publish_with_probes` also measures those
cells. Each probe samples where a size-one blade in that cell would, adds no
disk and shades nothing, and `PlantLight::probe` reads it for that tick only.
More than 64 probes is a capacity error; a repeated cell or one off the
terrain is invalid input. `RootUptake::soil` gives a dirt cell's supply
fractions, and `None` for other material, air, cells off the terrain or invalid
controls. `TreeSenses` joins the two, and `GrassEnvironment` places the tree's
tissue and runs its physiology, as it does for grass.

### Balance (#225)

A host that holds a tree's wood as bodies measures the tree's balance once per
decision, before the tree bids, and hands it over through `Senses::balance`
by organism and `Senses::hold` by tissue. `Mechanics` carries both for one
decision. A host that holds no bodies measures none, and the view's balance
and holds are `None`. A `Balance` reads:

- **Lean:** the angle from local up, against gravity, to the tree's up, in
  milliradians, positive toward the tree's side: the quarter turn clockwise of
  its up, the way its positive across points.
- **Center:** where the weight the roots hold up lies from the trunk's foot,
  up against gravity and across it, positive on the tree's side, in
  thousandths of a cell.
- **Mass:** that weight's mass, each body's mass times its gravity scale, in
  thousandths of the host's unit.
- **Anchors and loads:** the roots whose anchors hold the tree in the dirt,
  the most loaded anchor's load and the most loaded hinge's in its wood. A
  load is in thousandths of the safe load, at most `MAX_LOAD`, ten times it.
- **Capacity:** the capacity the anchors have left, summed, in thousandths of
  one fresh anchor's.
- **Failing and lost:** the anchors loaded past their safe load now, and the
  roots that have let go of the dirt for good.

Where gravity is too weak to tell down, the lean and the center are `None` and
the rest still reads. A `Hold` gives one hinge's or anchor's load and the share
of its capacity it has left, in thousandths.

In `engine-rapier`, `tree::measure` reads a `TreeBody` as the last completed
step left it: the roots' body, with the trunk's foot and the tree's up in its
frame, each wood tissue's body and hinge, each root's anchor, the bodies
fastened on the wood, such as snow, and the roots lost. Local gravity is the
world's, times the roots' body's gravity scale, and below `MIN_GRAVITY`
(0.001) it tells no down. The lean is the roots' body's turn: the bending of
the wood above shows in where its weight lies and in its hinges' loads. The
mass and center weigh each body by its mass times its gravity scale, so snow
still building up weighs what it bears. The loads are the connections'
utilization, under the shared load law, so a hinge or anchor that failed or is
gone holds nothing. `TreeSenses` passes the host's `Mechanics` on.

A tree senses its balance at its decision interval, `decision_interval_ticks`,
not at the bodies' rate. Each measure reads one hold for each living wood
tissue and anchored root, within the tree's tissue limit. A brain answers with
growth under the bounds it always had: `bids_per_decision` and the host's
intent budget. The `Conifer` reads what its hinges and anchors carry, to
answer strain in its wood and roots ([The hand-written
conifer](#the-hand-written-conifer)).

### Encoder

`encode` turns a view into `INPUTS` (131) numbers in -1..=1 for a model.
`ENCODER` version 4 adds a pair for the light above the next branch segment.
A reading the world did not take is zero beside a zero
"known" flag, never darkness, drought or a tree standing straight. Ratios with
a zero denominator are zero. A point's place reads only as its distance
across (29), so a tree's two sides look alike to it. A lean and the center's
offset across read both as their size and toward the point's side: positive
when the tree leans, or its weight lies, toward the side the point is on,
negative away from it, and zero on the trunk's axis. The tree's mass is in the
host's units, so the encoder leaves it out; the loads it puts on the hinges
and anchors read instead. The encoder still omits a root's bare ticks, so
a trained brain cannot yet tell how long a root has been out of the dirt.

| Inputs | Meaning |
| --- | --- |
| 0–2 | Stores over capacity: nutrients, water, energy |
| 3–5 | Intake less upkeep, over upkeep |
| 6, 7 | Short over living tissue; shaded over needles |
| 8–12 | Needles, wood, roots, dead and all tissue, over the tissue limit |
| 13 | Foliage over three times the needles: how mature they are |
| 14, 15 | Height over 32; depth over 16 |
| 16, 17 | Cones over their limit; offspring over theirs |
| 18–25 | The point's kind, one-hot: leader, trunk, branch tip, branch, root tip, root, needle, cone |
| 26, 27 | Alive; attached |
| 28–31 | Height over 32; distance across over 16; size over 16; health over 100 |
| 32, 33 | Shaded; short |
| 34, 35 | Light known; light over 1000 |
| 36–38 | Needles beyond over 64; foliage beyond over three times those needles; dead beyond over 64 |
| 39, 40 | Is wood; foliage beyond over what it carries |
| 41, 42 | Headroom known; headroom over 32 |
| 43, 44 | Can develop; paid development over its target |
| 45, 46 | Light known above the next outward step, then that light over 1000 |
| 47 + 17c, for candidates c = 0–3 | Holder one-hot for empty, own wood, own needle, own root, own cone, other (6), open for wood, needle, root, cone (4), step along up and outward (2), light known and light (2), soil known, nutrients and water (3) |
| 115, 116 | Balance known, lean known where gravity tells down |
| 117, 118 | Lean over π/16, about 11 degrees, in magnitude and toward the point's side |
| 119 | Center up over 16 |
| 120, 121 | Center across over one cell, in magnitude and toward the point's side |
| 122 | Anchors over roots |
| 123, 124 | Most loaded anchor and most loaded hinge, over twice the safe load |
| 125, 126 | Failing over anchors, lost over roots |
| 127 | Capacity over a fresh anchor's for every root |
| 128–130 | Hold known, load over twice the safe load, capacity left |

### The hand-written conifer

`Conifer` bids from fixed rules, with its shape in its fields: the first tier
at height 3, a tier every 2 cells, a leader that stops at 14, roots no deeper
than 6, new needles only where the light is at least 400, shaded needles
dropped after 5 ticks, roots grown for what runs short only into dirt that
supplies some of it, and from less than the margin only into dirt that
supplies at least half, root tips dropped after 5 ticks out of the dirt, a
hinge or anchor strained from half its safe load, and a root grown beside an
anchor that carries as much.

- **Start.** The seed starts the trunk straight up, and the trunk grows the
  first needle beside it. Hemmed in on both sides, as among grass blades, the
  leader first climbs a cell, so the first needles stand above the blades.
- **Needles** go into the brightest candidate lit enough, beside the leader
  away from tier heights, above branch wood, and on top of the leader at full
  height, while the wood can carry them. They bid higher when energy runs
  short, and they mature while lit.
- **The leader** climbs only once the needles beside it have matured and the
  energy surplus is at least 6 plus a quarter of upkeep, because climbing adds
  no light and the next leader's needles shade the ones below. At full height
  it tops itself with a needle.
- **Branches.** A tier sprouts branches once the leader is a tier above it
  and energy has a surplus of 3. A branch reaches one cell, plus one for
  each tier spacing of trunk above it. Lower tiers extend first. Each
  outward step needs a reading of at least half the needle threshold at
  the wood site. An intermediate segment can cross shade in search of
  light. For the last step the tip waits for the full needle threshold
  one cell above the proposed wood. A missing reading leaves the
  opportunity open for the next decision.
- **Wood** thickens when the foliage beyond it fills what it carries.
- **Strain** (#214). While the host holds the wood as bodies, a hinge or anchor
  that carries at least `strain`, half its safe load, is strained: a factor of
  safety of two. Wood whose own hinge is strained bids to thicken above every
  needle, branch and cone, since a thicker hinge is stronger, unless it is as
  thick as wood grows. While any hinge or anchor is strained, the leader does
  not climb, no tier sprouts a branch and no tip extends, so the canopy spreads
  no further, though a seedling hemmed in before its first needle still climbs
  past the blades. A root whose own anchor carries at least `brace`, also half
  its safe load, grows another root beside it, so that the two share what it
  carried: while energy has a surplus of 3, short of water or nutrients or not,
  after strained wood thickens and ahead of every needle, branch and cone: a
  tree that has lost roots can be short without the margin a root short of
  water grows from. Needles and cones grow as before ([Wood and roots that
  answer strain](garden-lab.md#wood-and-roots-that-answer-strain-214)). At rest
  nothing is strained.
- **Roots** grow down or sideways, richest soil first, when water or nutrients
  run short and energy can keep another root, and beside a strained anchor. A
  root grown for what runs short goes only into dirt that supplies some of it:
  in a drought the dirt supplies no water, and a new root there would take up
  none. Energy keeps another root from a surplus of 6 plus a quarter of upkeep,
  the margin the leader climbs from. A tree paying for roots that take up
  nothing can be short without it, so once its store of what runs short is
  under half, a root grows another from a surplus of 3, as a branch does,
  though only into dirt that supplies at least `root_soil`, 500, of what runs
  short. Under the default physiology a new root there takes up at least half
  again the water and nutrients it costs, and a tree short of what the dirt has
  little of, as in a drought, grows no root that way. Without that, a seedling
  held to water at 300, as under Limits and recovery below, grows roots there
  that take up less water than they cost, and builds no wood once water returns
  ([Roots from less than the
  margin](garden-lab.md#roots-from-less-than-the-margin-214)). When both are
  plentiful and energy is tight, root tips are dropped, but none while an
  anchor is strained. A living root tip out of the dirt for more than
  `root_bare_ticks`, 5, is dropped, as a shaded needle is, even while an anchor
  is strained: it takes nothing up and holds nothing, yet costs its upkeep.
  Since a dropped root takes what grew from it, only a tip goes, so a trench's
  bared roots go from the tips in, and one that joins roots still in the dirt
  to the tree stays.
- **Shedding.** Shaded needles, root tips out of the dirt, dead tissue and bare
  branch tips with nowhere to reach, under shade or the tree's own tissue, are
  shed, but no dead root while an anchor is strained, since it can still anchor
  the tree. A bare stub
  beside the trunk waits instead: shed, it would sprout again into the same
  shade. A bare tip under another plant waits for the plant to give way: its
  cell stays as open and lit as when it grew there, so shed, it would grow
  back at once. A healthy tip at full reach can also wait through a
  [dim spell](#rest-in-low-light) if every store is at least half full
  and the needle site is open. As soon as the crown is active again,
  the tree judges the local shade and can shed the tip.
- **Cones.** At full height, while energy comes in beyond upkeep and every
  store is at least half full, a branch tip hangs a cone in the open cell
  below it, the highest tip first, while the tree has fewer cones and
  offspring than its limits. A cone ripens while that plenty lasts and drops
  once ripe. Cones do not wait for the surplus the leader waits for, 6 plus a
  quarter of upkeep. Before only wood's sapwood paid upkeep, a grown tree under
  real light kept less: at #761's tick 600 it took in 521 and paid 425, a
  surplus of 96 against the 112 it would have waited for. Now it takes in 555
  and pays 383, a surplus of 172 against 101.

In `tree_policy_contract`'s bed, light falls straight down and a cell is lit
only when nothing lies above it, so the needles that live are the ones on the
cone's outer edge, and the shaded ones inside are shed as the tiers above
extend over them. In that 25-cell bed in full sun, the seed reaches full height
at tick 377. By tick 600 it has a trunk 14 cells tall, thickened from size 7 at
its base to 2 at the top, branch tiers reaching 6, 5, 4, 3 and 2 cells to each
side, 13 mature needles and 19 roots down to depth 5, after 36 sheds. It takes
in 312 energy a tick and pays 202.

With `PlantLight` and the tree's shares, the crown lets part of the light
through, and the tree grows fuller. Under a sun 15 degrees off vertical from the
left, as in Garden Lab's tree bed, it reaches full height at tick 313. At tick
600 it has the same tiers and 36 needles: along both sides of the top tiers and
the whole sunny side of the lower ones, and on the shaded side of the lowest two
only at their ends. It takes in 555 energy a tick and pays 383. Under an
overhead sun it reaches full height at tick 546, with 25 needles: along the
whole of the top two tiers, and on the lower three only at their outer two
cells, where at most one tier lies above them. It takes in 416 and pays 337.
Before only wood's sapwood paid upkeep, the conifer stopped at 11 cells there:
each needle under a tier kept 450 of the sun, which paid little more than its
own upkeep and that of the wood carrying it, and the leader never saw the
surplus it waits for.

### Seeds and the grove (#760)

A ripe cone's seed holds the tree's `starting_reserves`, `[40,40,40]`, paid
from the tree's stores. The wind carries it up to `seed_drift` (8) cells to
either side, by a fixed hash of the runtime's seed, the tick and the cone, so a
run replays exactly. It falls straight down through air and plants alike to the
first cell that is not air, and lands only on free dirt; `Tree::landing` gives
the cell. A seed that would land on another plant, a root or anything but dirt
stays in its cone, refused for space, and the next gust tries again. A tree
carries at most `max_cones` (2) living cones, and at most `max_offspring` (3)
organisms from its seeds hold tissue at once; one cleared away no longer counts.

A dropped seed sprouts as a planted one does, by starting its trunk straight
up, but only into a cell lit at least `sprout_light` (400) and from dirt watered
at least `sprout_water` (250). A cell the host did not measure counts as shade.
A seed that cannot sprout lives on its reserves. Its root takes in water and
nutrients but no energy, so its energy runs out in 20 ticks; after the grace of
60 it loses a point of health a tick, and it dies 180 ticks after landing.

A `Grove` holds the trees of this policy on one support: those a host planted,
and those grown from their seeds. `Grove::tend`, after each tick, takes in each
seed a grove tree's cone dropped as a tree with its parent's traits, and clears
away each tree whose tissue has all died, with its tissue. It reports the
organisms it took in and cleared. `Grove::plan` asks every tree in turn, with
one brain, and shares the host's intent budget: each tree gets at most what the
trees before it left. `Grove::owners` maps organisms to their trees, so a host
can give each tissue its tree's share of the light.

In `tree_policy_contract`'s bed, the first cone grows at tick 408. The first
seed lands at tick 443 in column 18, under the lowest tier's tip, and never
sprouts. The next lands at tick 444 in column 4, beyond the crown, and sprouts
the next tick, as does one that lands in column 21 at tick 465. Those that land
under the crown are cleared 180 ticks after landing. From tick 803 the tree
grown from the seed in column 4 drops seeds of its own, and by tick 1400 three
trees stand.

### Verification

`tree_policy_contract`, in `engine-core`, uses a bed with straight-down light,
in which a cell is dark when wood, a blade or a runner lies above it. Its
tests:

- **The conifer:** the trunk, its taper, the tiers on both sides, the shaded
  needles inside the crown shed (34 of its 36 sheds), every needle left lit and
  nothing dead, the budget per decision, foliage within what wood carries, and
  an exact replay.
- **Limits and recovery:** light at 400, water at 300 or nutrients at 300 for
  300 ticks each hold the seedling to at most a quarter of the wood a tree in
  full supply has by then, and in as many ticks after full supply returns it
  builds at least three quarters of that. Each limit holds it to one segment
  against 40, and it reaches 40 by tick 600.
- **Grass:** a grass patch beside the tree grows in light under the coming
  crown, then dies back in its shade, while grass beyond the crown lives.
- **Cuts:** a top branch cut away in the light grows back to its full reach
  within 200 ticks. The lowest, cut under the crown, comes back as a one-cell
  stub, the only wood the tree grows or sheds in the next 300 ticks.
- **Bare tips** wait under another plant and can ride out a dim spell at
  full reach. The tests lower each reserve in turn, injure the tip and
  bring back daylight. A tip still in local shade can then be shed.
- **Branch extensions** wait for a wood reading and, at full reach, enough
  light above the proposed wood for a needle. Intermediate wood can cross
  shade to reach a brighter spot.
- **Strain:** the leader climbing, a tier's first branch and a tip reaching
  out bid as they would at rest while the most loaded hinge carries just short
  of the strain, and grow no wood once it carries the strain. Wood whose own
  hinge is strained bids to thicken above every needle, branch and cone the
  tree grew, unless it can grow no thicker. The same growth waits while the
  most loaded anchor carries the strain, and a root tip or dead root dropped
  just short of it is kept at it, while dead wood is dropped either way. A root
  that waits while its own anchor carries just short of `brace`, though another
  carries `brace`, grows another root once its own does, into the soil a root
  short of water would take, above every needle, branch and cone the tree grew
  and below strained wood's thickening. Short of water, with a surplus of 3,
  under the margin a root short of water grows from, it grows the same root.
  With a surplus under 3, or `brace` at its most, it waits.
- **Roots out of the dirt:** while an anchor is strained, a living root tip
  out of the dirt for `root_bare_ticks` bids as it would in the dirt, and one
  out a tick longer is dropped, bidding as a needle kept in shade does. A root
  that another grew from is kept however long it is out, and a dead root while
  an anchor is strained.
- **Roots from less than the margin:** a root that waits beside open dirt,
  short of water with a surplus of 3, under the margin, waits while the tree's
  store of water is at least half full. Under half, it grows the root it would
  grow from the margin, and with a surplus under 3 it waits. Where no dirt
  beside it supplies `root_soil` of water it waits, though from the margin it
  grows into that dirt, and with `root_soil` at its most it waits.
- **Roots in dirt that supplies none:** from the margin, a root short of water
  grows another into dirt that supplies any water, and waits where the dirt
  supplies none, as in a drought. Short of nutrients instead, it grows one into
  that dirt, which supplies them.
- **Seeds:** over 1000 ticks the bed's ledger balances every tick while cones
  drop seeds; cones grow only below the branch tips of a grown tree; no tree
  passes its cone or offspring limit; and each seed is a root in the top row
  of dirt, holding the seed's reserves, within the wind's reach of its cone.
  Every seed that sprouts had light enough, and every one refused had too
  little. In dry dirt or dim light the planted seed never sprouts and is
  cleared by tick 300. A grove grown from one seed replays exactly.
- **The interface:** every point bids even when broke, the cadence, priority
  order with claims and the budget, each refusal, the role and foliage rules,
  the views' frame and counts, the probes, and the encoder's layout, ranges
  and unknowns. A host's measure of the body reaches every view, the balance
  for the whole tree and each hold for its own point, and the encoder reads a
  lean and an offset toward a point's side on the right, away from it on the
  left and neither way on the axis.

`tree_growth_contract`, in `engine-rapier`, grows a grove beside grass on a
terrain support through `PlantLight` with probes, each tree's shares and
`RootUptake`, under a sun 15 degrees from the left. It checks the full cone;
probes read in full sun and through the crown; every kept needle is lit, at
least ten of them through tissue above, and more stand on the sunny side; a
blade dies in the crown's shadow; and the run replays. Its second test follows
the seeds over 1000 ticks: they land only in the top row of free dirt, and the
wind sometimes leaves one in its cone. Those in the sun, right of the grass or
on the crown's sunny left out to below its lowest tier's tip, sprout at their
first decision and grow needles, and one under the crown is refused for shade
at every decision, dies and is cleared. `plant_light_contract`
and `root_uptake_contract` cover probes, translucent tissue and soil readings.

`tree_balance_contract`, in `engine-rapier`, measures a trunk two cells tall,
hinged to a root plate that two roots anchor in the ground a cell to either
side. Standing straight, it leans none, its weight lies a cell over its foot
and its roots share that weight alike, as near as a brain reads a load. Under
gravity turned 0.3 radians it leans 300 milliradians toward its side, with its
weight 0.296 cells that way; upside down it leans half a turn; and without
gravity it has no lean or center, while its mass and holds read as ever. Snow as
heavy as the trunk, fastened a cell to its side, draws the center half a cell
toward it, or a third of a cell while gravity draws it half as hard, and leans
the tree that way, loading the root under it most. A grip too weak for the
tree's weight reads both anchors failing, and an anchor removed holds nothing.
