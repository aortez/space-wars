# Planetary atmospheres

The normal material match assigns atmospheres when the client creates the
world. Air resistance affects the ordinary physics step. Classic, labs and
historical comparisons still start in vacuum.

## Profiles (#430)

Each planet keeps its profile at its stable `PlanetId` index in
`SpacewarsState`. The V1 defaults are simulation values for flight trials.

| Profile | Height above nominal radius (m) | Surface density (t/m³) | Display color |
| --- | ---: | ---: | --- |
| Airless | 0 | 0 | transparent |
| Thin | 23 | 0.02045 | `#8bbfff` |
| Thick | 39 | 0.0625 | `#ffc17e` |

A private generator seeded with the match seed XOR `0x4149525f42414701`
shuffles a bag of all three profiles and repeats with fresh bags as needed.
A small system takes a prefix. A rematch repeats the assignment. Clones
carry the profile array. Off leaves the array empty. Layout, spawns and
water use their own streams. Color and ownership never enter the calculation.

## Match settings and drawing (#433)

The normal match reads `spacewars_match.atmospheres` once at creation.
The default is true, including for older saves without this key. The
launcher labels the choice “next match”. Restart, Play Again, New Match
and unattended repeats create a new world with the selected setting.
The live worker and direct host both receive the same configured state.
Runtime status gives `match_atmospheres=on` or `off` and, when enabled,
`planet_atmospheres` lists the profiles in planet index order.

Both player views and their minimaps draw the completed physics field
behind terrain, capture markings and actors. Each shell fades from its
nominal radius to its physical top. A stack of 20 translucent disks
encodes the quadratic fade for ordinary circle renderers. The rasterizer
recognizes complete stacks and blends each covered pixel once using the
continuous curve. Incomplete stacks fall back to the original circles.
This tint provides no light, water or nutrients.

## Motion and sampling

Build one `AtmosphereField` per frame. For the upcoming step use
`SpacewarsState::atmosphere_field(dt)` after scheduling kinematic poses.
Observers use zero for the completed frame. Each layer follows the actual
Rapier body. At point `p` the air velocity is the body's center-of-mass
velocity plus angular velocity times the perpendicular to `p − COM`.
This distinction matters when carving a lake moves the center of mass.
Calm air has no extra wind.

For altitude `h = |p − center| − radius`, set
`u = clamp(1 − h / height, 0, 1)`. Density is
`surface_density × u² × (3 − 2u)`. This reaches zero with zero slope at
the outer edge. The floor stays at surface density even in excavations and
sealed cavities. There is no gas flow through terrain. Airless contributes
nothing. In overlaps we add densities and take the density-weighted mean
velocity, so each object receives one sample and one response.

The field stores at most 99 layers. Sampling scans them in planet order
without allocation, rejects distant layers by squared distance and records
positive contributors in a 128-bit mask. A vacuum sample has zero density,
zero velocity and no sources. Invalid steps, missing bodies, invalid planet
frames or nonfinite query points return a field error.

## Translational drag (#431)

Use the [world scale](world-scale.md) and the
[represented thickness convention](material-damage.md#units-and-geometry).
The default is one meter into the screen and a dimensionless blunt-body
coefficient `Cd = 1`. Both are explicit `DragModel` inputs. A body's
projected area `A` in m² is its width perpendicular to the relative flow
times this thickness. Mass `m` in tonnes comes from Rapier.

For air density `ρ` and relative velocity `v = v_body − v_air` in m/s,

```text
F = −0.5 ρ Cd A |v| v
x = 0.5 ρ Cd A |v| dt / m
J = −m v x / (1 + x)
```

`drag_impulse` computes the exact impulse `J` for fixed air and attitude
over `dt` seconds using double precision intermediates. With drag alone
the remaining relative speed is `|v| / (1 + x)`. A tailwind can increase
world speed. Dissipated relative kinetic energy never supplies damage or
an impact source.

`PhysicsWorld::apply_air_drag` samples once at the center of mass and
applies the impulse there before the solver step. It preserves accumulated
forces, constraints and locked axes. It skips sleeping, disabled and
non-dynamic bodies. The adapter checks the solver's single precision
velocity update, rounding the impulse toward zero by up to three floats
if it would cross the air velocity. Invalid inputs or an unrepresentable
response return a drag error before applying anything.

Keep one `DragGeometry` per participant. Solid collider shapes and their
local poses key a cache of points and rounding radii. Replacing the hull,
moving a foot or cutting a fragment rebuilds it. As for other fields, the
owner must refresh mass properties after editing geometry. Each query
projects the current orientation and merges one-dimensional intervals.
Overlapping parts count once, gaps stay open and sensors contribute nothing.
For C colliders, P pieces and V points the work is O(C + V + P log P).
Limits per body are 16,384 colliders, 16,384 pieces and 131,072 points.
Exceeding any limit rejects the whole query with `GeometryLimit`.

## Live material matches (#432)

The step admits fired rounds, reconciles hulls and terrain, sets up gravity
and water, and runs the pilots' controls before applying drag. Dirt impacts,
weapon hits and contact charges all read the incoming motion after drag.
Rapier solves contacts and continuous collision detection as usual. The
game never reapplies drag when it reads motion back. Like gravity, drag
first reaches a garrison tank on the step after its late admission.

Each exposed dynamic body gets one response. An empty hull still coasts.
A pilot contributes a separate capsule only on foot. A tank's chassis and
two wheels retain their own masses and joints. The live pass takes thickness
from the existing material sections, independently of health.

| Body | Thickness into the screen |
| --- | --- |
| Ship, ship round, asteroid, ship fragment, tank parts | 2 m |
| Pod and base frame | 1 m |
| Exposed pilot | Capsule diameter |
| Tank round | 0.5 m |
| Detached terrain, loose dirt and wood | 1 m |

A body's stable ID keys its geometry cache. A second registration in the
same pass is rejected. Entries absent from a pass are retired. Clones
rebuild geometry on demand. Static ground, beams, exhaust and other visual
effects never register. Turning off atmospheres clears the assignments and
cache without changing motion.

The client reports the latest step under `air_drag_*` in runtime diagnostics.
Counts cover candidate bodies, samples in air, nonzero impulses and rejected
inputs. Peak density (t/m³), peak relative speed (m/s) and the sum of impulse
magnitudes (t·m/s) describe that step. Elapsed microseconds are part of the
existing workload time and never drive the simulation.

## Reference checks and limits

The adapter test uses its default one-meter thickness, so a 31.25 t ship
with wings open presents 11 m² nose-first. Starting at 100 m/s, 60 drag
impulses over one second at constant surface density give 100.00 m/s
in vacuum, 73.53 in Thin and 47.62 in Thick. The fixture checks unrounded
speeds within 0.0001 m/s.
A moving-air ball test checks that same tolerance against the analytic
solution with 1, 30, 60, 120 and 240 steps. The fast-fragment test starts
at (1,000,000, −500,000) m/s and includes a mass of 10⁻¹⁰ t.

The material host test starts 12 m above the nominal surface on a tangent
at 100 m/s, with gravity and spin disabled. Bodies move through the real
density gradient for 60 ticks. Ships use their two-meter section here.

| Speed after one second | Airless | Thin | Thick |
| --- | ---: | ---: | ---: |
| Ship | 100.00 m/s | 91.90 m/s | 49.81 m/s |
| Pod | 100.00 m/s | 79.98 m/s | 20.63 m/s |

Two simultaneous rounds entering at 900 m/s each excavated one crater.
A 30-second heavy asteroid run on a rotating planet released and redeposited
dirt with all cells accounted for. A separate 12-step capacity test ran
two ships, 1,000 asteroids and 192 angular grains together. The local
optimized build spent about 0.2 ms per step on drag in that test. This is
a workstation measurement. Pi performance and bot flight still need
qualification.

A single center sample misses variations across a large hull and within a
fast boundary crossing. A body starting outside feels air at the first
step that starts inside. V1 omits lift, torque, angular drag, sheltering
between bodies, wakes, heating and pressure forces.
