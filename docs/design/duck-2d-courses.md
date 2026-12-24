# 2D Duck Courses, Magic Portals, and Progressive Curriculum

Stage 1 of moving Clock duck training from 1D heightfield execution to genuine
2D spatial navigation, while keeping Clock as the mini-arena at Spacewars'
[world scale](world-scale.md) (`1.364 m` duck radius, `18 m/s²` surface gravity).

## Goals and constraints

1. **No gameplay cheats.** The duck keeps its ordinary moveset, controls
   (`move`, `jump`, `run`, `dive`, ledge catch/climb/release, strict
   Transformice-style `Away + Jump` wall-jumps and ledge wall-kicks, and
   wall-slide damping while pushing into a vertical wall), and unified
   regenerating organism energy (`energy_fraction` in `CreatureBody`:
   standing refills in 2 s at `+0.50/s`, full walking recovers gently at
   `+0.15/s`, sprinting and ledge hanging drain at `-0.25/s`, ground jumping
   spends `0.12` takeoff + `0.19/s` ascent hold with soft `0.65x` low-energy
   velocity fatigue below `0.20`, and wall-jumping spends `0.17` takeoff +
   `0.19/s` ascent hold with a hard `0.08` energy minimum so wall climbs stay
   bounded) identically for brains and human players (`PlayerControl` path; the
   scripted baseline runs the older planned-jump driver without wall kicks or
   wall slides).
2. **Unified polar vision, water sensing, tactile somatosensation, and recurrent working memory.**
   Courses stay inside Clock's `PhysicsWorld` and use `creature_polar_v4` (43
   self features: the 31 original motion/body/`prev_ctrl` fields, the 8-sector
   gravity-upright body-touch ring `touch_e..touch_se` and signed `ledge_grip`,
   plus live post-step `submerged_fraction`, pace-adjusted `dive_reserve_fraction`,
   and `dive_recharging`, together with an optional `water_coverage` layer over
   swimmable pools on the `23 × 64` polar grid) alongside near-field
   inverse-proximity ray and nearest-surface scaling
   (`1 / (1 + d_body_lengths / 2)`) inside `CompiledCreatureEncoder`.
   The v8 `19,836`-parameter `C3Genome` (`polar-conv8x8-rayconv-nearfield-diagrec48-hybrid16mgu16-topdown-water-v8`)
   encodes the 128 polar rays with a 2-layer 1D circular conv + 16-sector max pool
   (replacing the `16,416`-parameter dense `rays_fc`), conditions object-attention
   `query` (`59->32`) on `[self_goal(43), prev_latch(16)]` so multi-second memory
   can steer which objects win softmax attention, and runs all senses and
   `prev_ctrl` through a 48-unit diagonal leaky sensory-fusion layer (`h1`) into
   a 32-unit hybrid recurrent decision trunk (`h2`: 16 fast leaky units for
   reactive motor timing plus 16 input-gated MGU latches initialized with
   closed-by-default multi-second hold biases) with no stateless bypass around
   recurrence, keeping every recurrent and spatial pathway compact enough for
   50-genome ES to sculpt while supporting multi-second branch memory.
3. **Path to physical clock digits.** Clock's `800×480` room is `136.4 m` wide
   (`100r`) and `68.7 m` tall (`50.4r`) from `floor_y` to `canopy_y`. Keeping
   digits dimmed in the background during Stage 1 training keeps courses
   independent of clock reading, while representing courses as 2D axis-aligned
   slabs (`4 m` digit bars are `~2.93r` cells) lets physical clock digits drop
   into the same collider, ledge, and reachability-graph machinery later.
4. **Path to modular navigation.** Training a 60 Hz brain to chase arbitrary
   reachable 2D waypoints `(x, y)` builds the reusable lower-level locomotion
   module that a future higher-level goal-seeking network can steer.

## 2D slab geometry

Legacy 1D courses (`Platforms`, `Terraces`, `TwoJump`, `Shortcut`, `Parkour`)
remain unchanged: each `Surface` has `bottom: None` and extrudes down to
`bounds_min.y`, preserving Rain, Soil, and all existing tests.

2D courses use slabs with an explicit `bottom: Some(height_above_floor)`:

- **Floating platforms** (`thickness 1.4r`, `end - start > 3.0r`) can
  overlap horizontally at different heights, creating overhangs, bridges,
  stacked stories, and headroom corridors underneath.
- **Vertical divider walls** (`end - start < 3.0r`, `bottom: Some(...)`) block
  passage and rays while automatically failing `Surface::inside(radius)` and
  `ledge::edges`'s `3.0r` minimum width, so they never register as climbable
  ledges or landing surfaces.
- `MAX_SURFACES` expands from `7` to `64` (with `MAX_EDGES = 130` and updated
  `Owner::Visit` / canonical `COURSE` and `ARENA_FLOOR` ID budgets in
  `scenarios/clock/src/arena.rs`) so full physical clock faces across every
  Clock font (`Classic`, `Matrix`, `Sans`, `Serif`, up to 40 disjoint glyph
  rectangles plus minimal wooden access scaffolding) fit cleanly inside the
  existing collider and ledge budgets.
- 2D portal courses keep physical left and right room boundary walls (`x = 0`
  and `x = width`) so neither brains nor players leave the room outside an open
  portal.

## Magic door portals

Legacy 1D courses keep their hinged side-wall door flaps. 2D courses use
flexible **magic door portals** (`Portal { surface, x }`) placed on any
walkable surface anywhere in the room (floor, mid-tier shelf, or upper story):

- **Placement.** `x` lies inside `surface.inside(radius)` so there is always
  solid footing around the doorway (`3.0r` wide, `4.25r` tall). Mirroring a
  case (`entrance_right: true`) mirrors all slabs, portals, and waypoints
  horizontally (`x -> width - x`), keeping the symmetric worse-door evaluation.
- **Lifecycle.** During `Opening`, the entrance portal opens and spawns the
  duck at `(entrance.x, floor_y + surface.height + radius)`, then fades shut
  after the ordinary door hold/swing window. Once all of the visit's waypoints
  are claimed (same rule for brains, people, and the scripted duck), the exit
  portal opens as a visible glowing doorway.
- **No blocking collider.** Magic portals have no solid collision box so the
  duck can enter from either side or drop onto the portal's slab. While open,
  their world positions and radii are exposed in `CreatureObservation.objects`
  as `ObjectKind::ClockEntrance` and `ObjectKind::ClockExit` without adding
  phantom solid walls to `PolarSensor` rays.
- **Same-side exit check.** Leaving requires `exit_visible()`, horizontal
  overlap (`|duck.x - exit.x| <= 1.8r`), and top-side height on the exit slab
  (`slab_top - 0.1r <= duck.y <= slab_top + 4.25r`), preventing underside
  ceiling-bonks from triggering an exit.

## Shared 2D reachability graph

One directed graph `planner::Graph` over walkable slabs serves course
generation, the scripted duck, and evolutionary scoring:

- **Edges (`u -> v`).** Every candidate edge is validated with 2D AABB-aware
  `clear_arc` (checking `[start, end] × [bottom, top]` for ceiling and wall
  clearance) using conservative **player/brain `push_delta`** envelopes:
  - `Walk`: direct step or seam between adjacent equal-height slabs.
  - `Drop`: controlled walk/roll off an edge of `u` onto lower `v`
    (`v.height < u.height`), checking takeoff speeds up to `0.85 * speed` for a
    clear ballistic landing inside `v.inside(radius)`.
  - `Jump`: standing jump (`plan`) with overhead clearance, falling back to
    early-release short-hop arcs (`cut_time` applying `JUMP_CUT_VELOCITY_SCALE`)
    when an overhead slab clips the full-height arc.
  - `EdgeJump`: running/sprint edge jump (`edge_jump`) with overhead clearance,
    early-release short-hop fallback under low ceilings, and run-up/stop margins.
  - `Climb`: ledge-catch and climb (`climb`) with overhead and landing
    clearance.
- **Generation validation.** Dijkstra/BFS guarantees `entrance -> wp[0] -> ... -> exit`
  is reachable from the entrance platform.
- **Scripted duck upgrade.** Instead of assuming `target = source ± 1`,
  `Controller::decide_course` queries the shortest path in the graph toward the
  active waypoint (then the exit portal) and executes `Walk`, `Drop`, `Jump`,
  `EdgeJump`, or `Climb`.
- **Geodesic progress.** Given the duck's current surface (or nearest reachable
  surface) and `x`, the graph computes shortest-path distance in meters to the
  active target `(target_surface, target_x)`. Walking *away* from `goal.x`
  toward a staircase or overhang opening strictly reduces remaining geodesic
  distance, eliminating the ceiling local minimum that horizontal progress
  creates.

## Episode flow and geodesic scoring

On 2D portal courses, each visit runs:

1. Spawn from the entrance portal.
2. Point `CreatureContext.goal` at each `Waypoint { surface, x }` in sequence.
   Claiming a waypoint requires `|duck.x - wp.x| <= 2.2r` and top-side presence
   above that slab (`slab_top - 0.1r <= duck.y <= slab_top + 3.5r`, or support
   on `wp.surface`), preventing ceiling-underside tagging.
3. After the final waypoint, open the exit portal and point `goal` at it.

Scoring preserves the six-term lexicographic `Score` layout (`clock_duck_arrival_v18`)
so the existing UI plot, score table, and both-doors fitness ranking work across
both legacy 1D and new 2D courses:

| Term | 1D courses | 2D portal courses |
| --- | --- | --- |
| 1 · `exits` | 0 or 1 | 0 or 1 (entered open exit portal) |
| 2 · `crossings` | Completed wall crossings on non-exited visits (0 on exit so mixed 1D/2D batches never ratchet) | Completed waypoints on non-exited visits (0 on exit so mixed-tier counts never ratchet promotion) |
| 3 · `gaps` | Gaps cleared on active crossing | Surface-level minimum graph hops closed toward current target (0 on exit) |
| 4 · `gap_reached` | Reached edge of gap ahead | Advanced at least `2r` along the hop's geodesic and reached its takeoff edge (or advanced halfway on the target surface; 0 on exit) |
| 5 · `progress` | Horizontal `0..1000` on active crossing | Monotonic geodesic `0..1000` on active leg (0 on exit) |
| 6 · `ticks` | Ticks alive, or `VISIT_TICKS + spare` on exit | Same |

## Progressive difficulty curriculum

Six 2D patterns scale verticality, routing complexity, pit hazard, and live
clock-face traversal cleanly without altering duck physics:

| Tier | Pattern | Geometry & Verticality | Pits | Waypoints → Exit |
| --- | --- | --- | --- | --- |
| 0 | `steps` | Solid floor + low stepped tiers (`1.6–3r`), 1–2 levels | None | 1 elevated ahead → round-trip portal exit |
| 1 | `overhangs` | Solid floor + 2-story floating slabs (`~15r`), `5.5–6.5r` climbs | None | 2 (forced switchback + drop) → portal exit |
| 2 | `forks` | 2 stories, high/low branches (~50% vertical divider wall, ~50% low-headroom `3.9–4.4r` bridge over a `5.5–8r` floor pit favoring short hops) | ~50% (short) | 2 → portal exit |
| 3 | `parkour-2d` | 2–3 stories + overhangs + forks + sprint long gaps + tighter island landings & drops over pits | Common | 2 → portal exit |
| 4 | `dense-2d` | Staggered `7–13.5r` bar/pillar grid across 4 stories (`~24–28r` tall) | Mixed | 3 → portal exit |
| 5 | `digits` | Exact physical Classic 7-segment colliders for the live `clock_second` reading + minimal wooden approach steps, staggered colon elevator, and crown stepping stones (`~38r` top bar on 5:3) | None | 2 climbing to elevated digit portal (or reversed descending on paired `entrance_right: true`) |

### Stage 2A physical clock digits (`digits`, Tier 5)

`ClockDuckCoursePattern::Digits` promotes the lit clock face itself into
physical `Surface::digit_slab` colliders (omitting brown wooden fill in
`render_arena` / `shared_course` so the glowing face reads directly as solid
terrain):

- **Exact geometry across all Clock fonts (`Classic`, `Matrix`, `Sans`, `Serif`).**
  For `Classic`, lit 7-segment horizontal bars (`Bottom`, `Middle`, `Top`,
  `11.15r × 2.35r`) are walkable, ledge-grabbable, and eligible portal/waypoint
  hosts while vertical bars (`2.35r × 8.21r`, `< 3.0r` wide) act as solid walls
  and `3.52r` inter-digit wall-jump chimneys without registering as ledges.
  For `Matrix`, `Sans`, and `Serif` (and `--:--` unknown time),
  `decompose_exposed_first` partitions each slot's `fonts::glyph` `6×9` cell
  bitmask into pairwise-disjoint axis-aligned slabs, extracting exposed
  walkable horizontal tops first so digit shelves stay continuous and every
  lit glyph cell matches its collider 1-to-1.
- **Reachability for every reading (`00:00`–`23:59`).** `floor_connected_surfaces`
  excludes sealed interiors (`0`, `8`, bottom of `6`, top of `9`), while
  non-overlapping wooden access steps (colon-dot-clear central rungs, below-digits
  approach steps, targeted upper-flank steps for open `2`/`5`/`6` middle bars,
  and crown stepping stones) keep every reading—including `11:11`, `00:00`,
  `04:44`, and 12-hour single-digit hours—solvable. After selecting waypoints
  (preferring open `Bottom`/`Middle` lit bars alongside `Top` bars),
  `prune_redundant_wood` greedily deletes unneeded wooden slabs—attempting central
  colon rungs first in randomized order—so open digits carry the climb whenever
  possible and no single fixed wooden ladder dominates every seed.
- **Un-mirrored paired evaluation.** Physical digits always keep `direction = +1.0`
  so rendered left-to-right digits match colliders 1-to-1. Base routes randomize
  50/50 between floor-to-digit climbs and digit-to-floor descents so paired
  visits (`entrance_right: true` calling `Course::reverse_route()`) always test
  one climb and one descent without biasing left/right door telemetry, and
  `validate_2d_bidirectional` verifies both directions during generation.
- **Live minute-rollover and font-change synchronization (Stage 2B).** Static
  training episodes (`DuckEpisode`) keep `clock_second` fixed per visit for
  reproducible scoring. On live Clock, whenever `ClockState::show` or
  `apply_pending_font` changes the displayed digits (minute rollover, `--:--`
  unknown time) or font (`Classic`, `Matrix`, `Sans`, `Serif`),
  `DuckEvent::synchronize_digits` updates only the changed physical digit
  colliders in `Owner::Visit`, preserves surviving wooden planks and still-clear
  waypoints/portals flicker-free, re-homes any vanished target onto the nearest
  reachable surviving digit bar (augmenting minimal scaffolding only if needed),
  remaps or releases active ledge hangs (`SupportLost`), gently un-embeds the
  duck if a new bar lights up on top of it, and invalidates stale planner paths.

### Auto-curriculum progression

When `auto_curriculum` is enabled in `TrainerConfig` (defaulting off for legacy
Parkour runs and selectable via CLI or Training UI):

- **Anti-forgetting review mix.** `TrainerConfig::curriculum_2d()` runs six
  mirrored pairs per generation so Tier `T >= 2` always pairs four primary-tier
  courses with two stratified review slots (one guaranteed from `T - 1` and one
  from `0..T - 1`), preventing decay of prior-tier navigation (e.g. `overhangs`
  and `steps`) while training harder tiers. Smaller batches (`count < 6`) keep
  one review slot (`25%`).
- **Graduation and apples-to-apples re-baselining.** When a robust-checked
  leader (or newly re-baselined champion) reaches **≥ 75% exits from the worse
  door** (`worse.exits >= ceil(0.75 * cases_per_generation)`), the trainer runs
  a dedicated **8-pair (16-visit) pure primary-tier graduation exam** with zero
  easier review courses — even if an older mixed-draw champion held a higher
  tiebreaker. Only if the candidate achieves **≥ 6/8 (75%) worse-door exits on
  Tier `T` itself** does `curriculum_tier` advance to `T + 1`:
  1. Records the tier advance and re-baselined benchmark (`curriculum_graduation`) in `generations.jsonl`.
  2. Re-scores the incumbent champion on three fresh robust sets at Tier
     `T + 1` so future promotion checks compare on the new tier rather than
     locking behind an easier tier's score (preserving the prior-tier champion
     in the archive).
  3. Resets the stagnation `PhaseTracker` to `Normal` so mutation begins fresh
     on the new tier.
  Also, an already-pinned incumbent champion never re-runs `robust_check` against
  itself on noisy draws, preventing self-ratcheting and wasted visits.
