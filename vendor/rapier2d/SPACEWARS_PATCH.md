# Local Rapier 0.34.0 corrections

This is the published `rapier2d` 0.34.0 crate. Its crates.io archive SHA-256 is
`691626cdcb70312199acd86322b57ddabea6da4f4399b4b1ddad0f2ff140dd71`.
The workspace pins this version and uses a Cargo path patch. Dependencies and
features otherwise retain the workspace lockfile's versions.

`src/dynamics/solver/velocity_solver.rs` retains the interpolated velocity of kinematic bodies even when their
own CCD is disabled. `TOIEntry::try_from_colliders` needs that velocity to reject
pairs moving too slowly relative to each other to require a CCD sweep. Zeroing
it mistakes shared transport for closing speed. A small passenger can then be
clamped against ground at its prescribed future pose and become embedded.

This does not enable CCD on kinematic bodies, alter their prescribed endpoints,
replace the CCD sweep or change solver settings. The existing adapter correction
for position-based kinematics during CCD subdivisions remains necessary.

The workspace regressions in `crates/engine-rapier/src/world/tests/compound.rs`
cover a small passenger moving with tiled ground, both kinematic modes, separate
and compound colliders, half/full walking speeds and one/four CCD substeps. A
second regression requires real impact events and velocity response when a fast
ball catches a moving wall. Run them with:

```sh
RUST_MIN_STACK=16777216 cargo +1.89.0 test --locked -p engine-rapier \
  world::tests::compound::ccd_
```

See `docs/moving-ground-ccd.md` for the gameplay reproduction, rejected sweep
experiment, acceptance results and remaining limitations. Remove this vendor
copy and Cargo patch only after an upstream version passes these checks.

Two small backend extensions support the shared compound-sweep optimization
described in `docs/compound-ccd-pruning.md`:

- `src/geometry/narrow_phase.rs` adds `set_query_dispatcher`. Snapshot loading
  restores the engine's stateless dispatcher without dropping Rapier's contact
  graph or manifold workspaces. That dispatcher delegates all persistent contact
  queries to the original implementation, so the workspaces remain compatible.
- `src/pipeline/physics_pipeline.rs` and `src/counters/ccd_counters.rs` time both
  first-impact searches and motion clamping, accumulating across all CCD
  substeps. The original aggregate CCD timer was unused; its clamping timer
  restarted on every substep. These counters are diagnostics, never simulation
  inputs. No CCD activation, stepping, solver or motion-clamping logic changes.

The pruning algorithm is in the engine adapter. The late-match CCD experiment
also changes `src/dynamics/ccd/ccd_solver.rs` and `toi_entry.rs` to reuse compound
shape thickness across a complete `PhysicsPipeline::step`. After applying user
changes, the pipeline shares one local cache across its first-impact searches,
motion clamping and CCD substeps. Poses change during the step, but collider
geometry does not; the cache is discarded before callers can edit shapes or
remove/reuse handles. Primitive shapes retain direct property queries. The
original public `CCDSolver` methods still allocate a per-call cache, and
`TOIEntry::try_from_colliders` still computes its own thickness. Their public
signatures and the serialized unit `CCDSolver` are unchanged. The same thickness
sum, comparison, cast order and response are retained; no cache enters snapshots
or persistent solver state. Private re-exports in `src/dynamics/mod.rs` and
`src/dynamics/ccd/mod.rs` expose the cache only to the pipeline.

The compound regressions also cover first-impact/clamping reuse with multiple
CCD substeps, persistence across unchanged steps, in-place shape edits,
compound/primitive transitions, reused collider arena slots and exact snapshot
continuation. Compound CCD thickness is cached lazily on each `Collider` via
an atomic bit field (`#[serde(skip)]`) cleared in `set_shape` and `shape_mut`
(and cloned in `copy_from`), so unchanged `ChunkCompound` terrain colliders
compute `ccd_thickness()` once instead of scanning hundreds of child polygons
on every CCD-active step. Run the feature-gated work-count assertions with
`--features ccd-diagnostics`.

The opt-in `ccd-diagnostics` Cargo feature enables `src/counters/ccd_probe.rs`
through `src/counters/mod.rs`, with counters around the existing TOI prefilter.
The engine adapter separately counts shape casts and compound tree visits.
These clocks and counters are absent from normal builds. Instrumented timings
include their overhead; comparison timings disable collection.

The residual-cost follow-up extends those opt-in counters to CCD setup/search,
swept bounds, BVH updates, candidate traversal, existing-contact lookups and
compound-thickness cache misses. The counters themselves do not change CCD
filtering, cached values, shape-cast ordering or response. See the GPU-default
follow-up in the same investigation document; its timings include diagnostic
overhead and are not a new optimization result.

The Pizza cascade investigation also defers the existing-contact lookup in
`ccd_solver.rs` until `toi_entry.rs` has checked relative travel against shape
thickness alone. The original rejection threshold adds
`smallest_contact_dist.max(0.0)` to that thickness, so a candidate rejected by the
lower threshold must also fail the original test. Surviving candidates retain
the original addition, comparison, cast order and response. The public
`TOIEntry::try_from_colliders` signature is unchanged; only its private helper
takes a lazy contact-distance closure. No contact cache or new persistent state
is introduced. This applies to first-impact searches, clamping and resweeps.

The Orbital Escape debris experiment changes how the two initial searches
in `ccd_solver.rs` identify duplicate collider pairs. Each search starts with
an empty triangular bit table for slots below 1,024. The table grows on
demand to at most 65,472 bytes. Pairs involving higher slots use the original
map. Both paths use the same sorted arena indices and accept only the first
encounter, in its original orientation. No table survives a search. Resweeps,
contact hooks, casts, solver settings and snapshots are unchanged. The
`ccd_counts_each_swept_pair_once_per_search_across_slot_boundaries` test in
`world/tests/compound.rs` exercises both paths with `ccd-diagnostics`.

The contact graph follow-up in `ccd_solver.rs` uses the first repeat of a
polyline to check whether any manifold on that line holds a geometric point.
When all are empty, the existing deepest-contact lookup would yield zero
for every pair involving that handle. The rest of that search can reuse
zero, including resweeps against the same immutable narrow phase. A single
point, even one without a solver contact, keeps the normal lookups. Both
searches create fresh local state. Shape sweeps, order, public solver
signatures and snapshots are unchanged.

`ccd_probe.rs` counts the pairs scanned and the distance requests answered
by the empty-line check under `ccd-diagnostics`. The existing request count
includes those answers. The regression
`ccd_empty_polyline_proof_expires_and_never_skips_a_sweep` in
`world/tests/compound.rs` covers empty and occupied lines and a fast crossing
with one and four allowed CCD substeps.

Contact registration and the CCD searches now share the bounded table
implementation in `src/geometry/pair_bits.rs`. Each CCD search still owns
its own empty table. The narrow phase keeps a separate table for the
current contact graph. A clear bit proves that a pair is new. A set bit
or an out-of-range slot keeps the original undirected duplicate check.
The original pair order, sensor graph and collision events are preserved.

`narrow_phase.rs` clears bits on edge removal and as it visits the incident
edges of a removed collider. The key uses arena slots, so swapping graph
nodes requires no index updates. Clones copy the table. Serialization skips
it and the first contact registration after a restore rebuilds it from
the remaining graph edges. The regressions in
`crates/engine-rapier/src/world/tests/contact_pairs.rs` cover duplicate
reports after a restore, the slot limit, sensor transfers, separation and
reuse of an arena slot by a new collider.

With diagnostics enabled, contact-lookup time now nests inside TOI time; do not
sum those inclusive timers. The feature-gated
`ccd_shared_motion_rejects_before_contact_graph_lookup` regression exercises
fast bodies travelling together with one/four CCD substeps. Existing moving
ground, impact, compound, snapshot and filtering regressions cover the remaining
CCD paths. See `docs/pizza-reference-comparison.md` for measured work and replay
equivalence; instrumentation timings are separate from uninstrumented runs.

The #327 contact-batch experiment adds a default no-op
`PhysicsHooks::modify_solver_contacts_batch` in `src/pipeline/physics_hooks.rs`,
re-exported by `src/pipeline/mod.rs`. `physics_pipeline.rs` invokes it once per
actual solver substep, after kinematic velocity interpolation and before island
construction/velocity solving. The context reads the complete retained contact
set (`contact_pairs`, `contact_pair_count`, `contact_pairs_with`) and can set
bounded restitution on an existing manifold through a private,
generation-checked `NarrowPhase::contact_pair_mut` accessor. Existing local contact modifiers run first;
their tangent commands are preserved. The default does no work and introduces
no persistent state or snapshot changes. External forces are not yet integrated
at this phase. See `docs/design/material-contact-batch.md` and the real-contact
regressions in `crates/engine-material/tests/contact_batch.rs` for scope and
remaining adapter work.

The shared-energy follow-up adds the 2D-only `ContactImpulse` and checked
`SolverContactBatchContext::apply_contact_impulses` in
`src/pipeline/normal_response.rs`. The context now holds the mutable body set
privately and exposes read-only `bodies()`. The operation stages bounded velocity
records, rejects the whole request on invalid/stale/duplicate targets or
remaining approach, then applies paired normal impulses and wakes dynamic bodies.
It admits only touching frictionless contacts without tangent drives. It clears
targeted restitution and warmstarts, including tracked contact data, to avoid
reapplying the old response; contact topology and solver constraints stay active.
Default hook behavior, global solver settings and snapshot schemas are unchanged.
Injected impulses are not reported as part of the subsequent solver force events.
The host must retain its own work records and prove complete contact/constraint
admission. `tests/shared_response.rs` covers actual default-solver energy,
momentum, reversed insertion, moving supports, timestep changes, stale warmstarts
and atomic rejection. See `docs/design/material-shared-energy.md` for the pulse
allocation hypothesis and remaining production limits.

The native arrival follow-up accumulates each body's paired-impulse response in
f64 and converts to backend velocity once, before combined-response validation.
Repeated f32 updates made duplicate collider representations change low-energy
rebound on moving supports. Limits, atomic rejection, contact tolerances and
warmstart clearing are unchanged. The native arrival regressions compare exact
velocities across one/two/four representations without loosening energy checks.

`apply_contact_impulses_checked` additionally lets the host validate the final
rounded dynamic-body velocities against its work budget before any velocity,
wake state or contact-cache mutation. A false validation result is atomic.
The native material adapter uses this callback to reject numerically
unrepresentable energy responses. The original `apply_contact_impulses` remains
the low-level operation without host energy validation; its caller owns that
accounting. Shared-response tests serialize bodies and contacts around a host
veto, and native regressions cover low relative speeds at large common velocity.

The gravity/support qualification opts into corrected contact impulse accumulation in
`contact_constraints_set.rs`, `contact_with_coulomb_friction.rs` and
`generic_contact_constraint.rs`. Builders receive an accumulation flag selected
using the integer internal-step index. At the first update, the impulse is still
the previous frame's cache; it seeds warmstarting but must not be counted as an
already completed substep.
Later updates accumulate normal/tangent impulses as before. The shared,
3D-only `contact_with_twist_friction.rs` builder follows the same signature and
rule for normal/tangent/twist totals; this 2D package does not qualify 3D motion.
Existing public signatures, snapshot schemas, solver impulse updates and
warm-start writeback are unchanged. The default-false
`PhysicsHooks::report_applied_contact_impulses` selects corrected reporting for
one pipeline step, including all islands and CCD subdivisions. The pipeline
resets reused island solvers for every step. Native gravity operations and
their independent fixtures opt in; ordinary stepping and passive loading
capture preserve existing behavior. Corrected reports change force-event
thresholds and subsequent new-contact/restitution classification when a stale
positive impulse becomes zero. Applying that change globally caused gameplay
regressions, so a global migration is outside this patch.

`crates/engine-rapier/src/world/tests/contact_impulses.rs` checks normal/friction
reports against momentum for rigid and multibody contacts, varying gravity,
duration, internal subdivision, insertion order and warm-start coefficients.
It also checks unloading, a false force-event threshold crossing, and default
report preservation when alternating corrected and ordinary steps. The
gravity fixture independently checks resting force across equivalent plate
representations. See `docs/design/material-gravity-loading.md` for scope.

These Rust files and the diagnostic feature in `Cargo.toml` are the
complete source/configuration differences from the published crate. See
`docs/picade-late-match-physics.md` for the retained inputs and qualification.

The bit-exact Orbital Escape performance pass adds four 2D-only optimizations
that preserve contact pairs, cast ordering, solver impulses and snapshot bytes:

- `src/geometry/broad_phase_bvh.rs` and `src/geometry/pair_bits.rs` back
  `BroadPhaseBvh`'s active-pair tracking with a bounded `PairBits` membership
  and per-frame seen bitset plus a linear `Vec` of ordered pairs (preserving
  the exact `Vec<((ColliderHandle, ColliderHandle), u32)>` snapshot wire format
  and `AddPair`/`DeletePair` order, with overflow fallback above 1,024 slots).
  This eliminates per-pair hashing in `pairs_collector` and full `IndexMap`
  rebuilds during `retain`.
- `src/dynamics/ccd/ccd_solver.rs` partitions colliders around a sampled median
  active velocity (`ComovingPartition`) whenever at least 16 CCD-active bodies
  exist, preserving BVH depth-first leaf order for tie-breaking. Co-moving
  bodies satisfy `dt * dev < thickness` relative to the reference velocity, so
  by the triangle inequality no co-moving pair can exceed its combined
  thickness threshold; co-moving bodies test only against outliers and skip
  force integration and swept-AABB computation for centered balls strictly
  inside a static polyline's conservative clear interior disk
  (`static_polyline_clear_disk`, cached per step in `ThicknessCache`). Both
  first-impact and motion-clamping clear-disk AABB checks include the body's
  force margin so a decelerating body whose forced AABB shrinks inside the
  clear disk cannot skip a boundary impact swept along `ccd_vels`. Setup also
  computes ball swept AABBs directly without rotating around the center.
  `ccd_comoving_cluster_skips_bvh_and_preserves_outlier_hits` and
  `ccd_decelerating_fast_bodies_do_not_escape_polyline_boundary` in
  `world/tests/compound.rs` exercise the partition, outlier hits and
  decelerating boundary clamping.
- `src/geometry/narrow_phase.rs` hoists empty-joint-set and soft-CCD checks
  outside the contact-graph loop and provides opt-in non-serialized flags
  `set_fast_2d_narrow_phase` and `set_skip_empty_ball_manifolds` (both false by
  default and reset by `set_query_dispatcher`, so custom dispatchers and
  reference `DefaultQueryDispatcher` comparisons are never bypassed). When
  opted in, `compute_contacts` rejects empty separated `(Ball, Ball)` pairs
  before body/joint/group lookups when no soft-CCD body or pair filter hook is
  active, rejects shapes whose loosened AABB lies strictly inside a polyline's
  BVH leaf-AABB clear interior disk (`polyline_aabb_clear_disk`, preserving
  Parry's empty-manifold GJK/SAT warm-start `local_n1` whenever a diagonal
  segment leaf AABB overlaps the shape's AABB),
  handles `(Ball, Ball)` directly before pose inversion and virtual dispatch
  (with a coordinate-scaled separation margin to preserve exact `inv_mul`
  boundary behavior), clears composite manifolds alongside `pair.workspace` on
  `ColliderChanges::SHAPE`, dispatches compound leaves via `TypedShape` without
  `Any::type_id`, handles `(ConvexPolygon, Ball)` directly by rejecting edge-
  and corner-separated leaves before an inlined zero-`Pose`/zero-`sincosf`/
  zero-`cosf` specialization of Parry's exterior 2D polygon GJK projection
  (falling back to `contact_manifold_convex_ball` for interior points), and
  matches `(Compound, Convex)` and `(Compound, Compound)` manifolds in place on
  `pair.manifolds` without allocating per-pair `HashMap` workspaces or
  reallocating the manifold vector each step. Empty `(Polyline, Convex)` BVH
  queries also avoid workspace allocation, empty manifold lists skip
  material/dominance setup, and `contact_pairs_with` /
  `try_for_each_contact_pair_with` iterate contact edges directly without
  unused endpoint lookups.
  `custom_query_dispatcher_is_not_bypassed_by_narrow_phase_fast_paths` in
  `world/tests/compound.rs` verifies custom dispatchers are respected across
  all shape combinations.
- `src/dynamics/solver/` hoists step-constant `IntegrationParameters` scalars
  out of the 2D contact constraint loop, reserves a trailing zeroed dummy slot
  in `SolverBodies` so single-contact isotropic-mass 2D constraints
  (`Contact2dOne`, 100 bytes hot / `Contact2dOneCold` cold, with precomputed
  `dir1 * im` and hoisted `cfm_factor`) solve and warmstart branchlessly,
  fuses `update` and `warmstart` into a single pass per substep, hoists the
  `poses`/`vels` slices across `ContactConstraintsSet` loops, and specializes
  1-contact and 2-contact (block MLCP) 2D Coulomb-friction PGS loops directly
  without enum dispatch, keeping identical floating-point arithmetic, PGS order
  and warmstart writes.

Upstream metadata identifies commit
`a1ef31035613154dfb97a9e1d480c6a5eb9d0010`, with a dirty publishing tree; the
published archive is the source of truth for this copy. The Apache-2.0 `LICENSE`
was added from that commit's repository root, where the package omitted it.
Its SHA-256 is
`ceacfa4d7fa67df64ab09a56fe248c50a3bfc9bc00374d69bd74ad763b14b89c`.
The registry cache marker `.cargo-ok` is omitted.
