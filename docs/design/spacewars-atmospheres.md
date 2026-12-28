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
launcher places the choice beside Wind. Restart, Play Again, New Match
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

## Prevailing wind (#436)

The separate `spacewars_match.wind` setting defaults to true. It takes
effect when a normal match starts with Atmospheres on. The preference
survives turning Atmospheres off. Airless planets always have zero wind.
Status reports `match_wind` and, when active, signed `planet_wind_m_s` values
in the same order as the profiles.

The match seed XOR `0x57494e4400000001` selects the first direction.
Planets with air alternate directions in index order. Each draws its
own speed of 2, 4 or 6 m/s from this private stream. Positive means
counterclockwise. Rematches repeat the pattern. The values stay fixed
through changes of ownership, excavations and pauses.

Each player view draws short white arrows along the wind, with longer
tails at higher speeds. The arrows follow the completed planet pose and
the simulation tick. There are at most 24 per shell and four line segments
per arrow. The minimap omits the arrows. Living blades on a planet
lean with the wind and sway at their tips. Their feet, damage geometry
and growth rules stay fixed. Moisture can change as the wind carries
[clouds and rain](water.md#clouds-and-rain-1147) across the ground.

## Storms (#1148)

The normal match reads `spacewars_match.storms` at startup. It defaults
to true. Status reports `match_storms=on` when Storms, Wind and Atmospheres
are enabled, even between fronts. Airless worlds always stay calm.

Each planet gets a schedule from a separate random stream. The first
front starts 6–34 seconds into play, then another starts every 92–140
seconds. Each lasts 36 seconds including five seconds each to build and
fade. The center moves downwind at the prevailing speed plus 3 m/s along
the nominal surface. Each front starts farther around that same path.
The simulation tick drives both timing and position, so pausing freezes
the front and a rematch repeats it.

In the center the gust adds 4–6 m/s at full strength. It tapers smoothly
to zero over 32 m of arc on either side, with the half-angle limited to
0.4–0.95 radians. Combined wind peaks at 12 m/s before the usual reduction
near the ground. Ship and projectile drag, aiming and flight predictions
use the same rotating field. The gust also changes cloud drift and the
velocity of newly released rain. Storms do not create water.

A pale band on the map shows the affected arc. Player views add a rolling
blue-grey cloud bank, longer wind arrows and up to 24 dust or spray patches
per active front. Dust follows dry exposed terrain. Water and damp soil
suppress it. White streaks depend on the actual [surface current](water.md#storm-waves-1148).
Dust, streaks and grass motion are visual. The waves and flight effects
run independently of the camera.

To compare the same rotating lake with steady wind and storms, use seed
18 with Water and Mild climate. On the second planet the front crosses
the lake about 14 seconds into play. The replay exports paired views
from orbit, over the lake and above dry ground.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib storm
cargo test --locked --profile ci -p engine-water --lib gust
cargo test --locked --profile ci -p engine-client --bin engine-client -- --ignored paired_storm_matches --nocapture
out=$(mktemp -d)
SPACEWARS_STORM_FRAMES="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- --ignored storm_crosses_a_lake_and_dry_ground
```

In the orbit fixture a ship descending through a gust of 5.87 m/s
on top of a 6 m/s prevailing wind touched down 0.63 m farther downwind
than it did in steady air. Both approaches ended without damage.
In the paired seed 18 lake check, the largest measured rise above the
steady run was 0.52 m and the peak current reached 1.43 m/s. The water
total stayed within 0.000001 m² of its starting value. This comparison
isolates the wind with evaporation and rain off.

The five pilot pairs all took off and landed with storms both on and off.
Three pairs landed within a minute. Seeds 2 and 42 needed the longer
three-minute run in both conditions. A separate desktop check ran seed 18
at 800×600 with the software renderer, water and plants. Across 24 samples
per setting after the first two seconds, median frame rates were 59.9 fps
in steady wind and 59.4 fps with storms. Both runs held about 60 simulation
steps per second. This check covers the desktop only.

For live comparisons, generate settings with
`python3 tools/atmosphere-presets.py --storms "$out/presets"`.
The `weather-quiet-on` and `weather-quiet-off` presets change only
Storms. The `weather-shots` pair exercises weapons. As in the wind
checks, the middle word in `weather-storm-on` and `weather-storm-off`
refers to heavy asteroid arrivals. The original `--wind` presets
explicitly disable weather fronts.

## Motion and sampling

Build one `AtmosphereField` per frame. For the upcoming step use
`SpacewarsState::atmosphere_field(dt)` after scheduling kinematic poses.
Observers use zero for the completed frame. Each layer follows the actual
Rapier body. At point `p` the calm air velocity is the body's center-of-mass
velocity plus angular velocity times the perpendicular to `p − COM`.
This distinction matters when carving a lake moves the center of mass.

Wind circulates around the geometric center. Multiply the signed speed
by the unit tangent and by `t² × (3 − 2t)`, where `t` is altitude in
meters divided by 8 and clamped to [0, 1]. Wind is zero at and below the
nominal surface, half strength at 4 m and full strength from 8 m up.
This keeps surface work sheltered while pilots feel crosswinds as
they approach. Both cloud bases sit above the transition. Density still
fades to zero at the outer edge. Live physics, cannon aiming, pilot
observations and flight forecasts sample this velocity through the same
field. The jetpack route cache also checks the signed wind.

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
a workstation measurement. Pi qualification remains open in #435.

A single center sample misses variations across a large hull and within a
fast boundary crossing. A body starting outside feels air at the first
step that starts inside. V1 omits lift, torque, angular drag, sheltering
between bodies, wakes, heating and pressure forces.

## Pilot guidance and forecasts (#434)

The normal match gives Legacy, Planner, Destination, Value and Recovery
pilots the same optional atmosphere reading. It includes the V1 profiles
in planet order, density, velocity relative to the air and the change in
velocity per second predicted at the occupied body's center of mass.
Off omits this field. Leaving the ship switches the sensor to the pilot's
capsule. Boarding a tank switches it to the chassis.

The pilot compensates for measured drag alongside gravity during climb,
travel, braking, landing and pod recovery. The local stopping estimate
weights current drag by half to allow for falling airspeed. The staged
transfer estimate checks lift at the ordinary 18 m/s climb speed. If the
estimate lacks enough lift, it returns an unknown cost. The ship still
uses the player's ordinary controls, landing tests and engine limits.

Free-flight forecasts project the current solid outlines, including feet,
through the same cross-flow calculation and quadratic impulse as the live
step. They update the swept hull when the wings move. Kinematic planet
frames move the air with the predicted orbit. Jetpack crossings use the
upright capsule. Opponent branches assume a standard open ship initially
and have no access to private controls or damage. Forecasts retain their
existing horizons, work charges and terrain query limits.

For a visible target in cannon range, a single trial ray follows the
spinning round through up to 60 air samples. It starts at the ship origin
and assumes constant target velocity and coasting planet centers. The
pilot corrects the lead for the predicted miss and holds fire if the round
falls short within one second. Rail offsets, future turns and contacts can
still spoil a shot. Laser tracing, supply and recoil use the usual rules.

### Reproducing the V1 pilot checks

Run these from the repository root on an optimized workstation build.

```sh
cargo test --locked --profile ci -p engine-client --bin engine-client paired_atmosphere_matches -- --ignored --nocapture --test-threads=1
cargo test --locked --profile ci -p spacewars-ai --features terrain-recovery --lib atmosphere -- --nocapture
cargo test --locked --profile ci -p scenario-spacewars --features terrain-recovery --lib atmosphere
```

The first command uses the normal two-seat registration, default terrain
and match settings, and the named controllers and time limits below.
The Off reference is `819650e7`. The On measurements use the #434 pilot
code, the V1 profile bag and a drag coefficient of 1. The fixture samples
every 15 ticks. A departure clears 40 m above the current nominal surface.
A landing requires a subsequent `Landed` reading. The five-second traces,
replan counts and finishing states for all five one-minute Off runs matched
the reference. Every run ended at its time limit.

| Seed | Seats 1 and 2 | Profiles by planet | Landed by 60 s, Off / On | Replans by 60 s, On by seat |
| ---: | --- | --- | --- | --- |
| 7 | Legacy, Planner | Thin, Airless, Thick | 2 / 2 | 0, 0 |
| 11 | Planner, Destination | Thick, Thin, Airless | 2 / 2 | 1, 1 |
| 42 | Destination, Value | Thick, Airless, Thin | 0 / 1 | 2, 2 |
| 2 | Value, Recovery | Thin, Thick, Airless | 0 / 0 | 1, 2 |
| 0 | Recovery, Legacy | Airless, Thin, Thick | 2 / 2 | 0, 0 |

All ten seats departed with either setting. The earlier pilots on
`819650e7` also recorded seven landings with air on. The clearest
improvement was in prediction. Over 24 single-tick comparisons with live
braking, steering and wing changes in Thick air, mean velocity error
fell from 0.442 m/s for a vacuum forecast to 0.003 m/s with drag.

For the five one-minute pairs, the 95th percentile time for both seats
together ranged from 73 to 129 µs per tick with air off and 77 to 126 µs
with air on. This includes sensing, decisions and advancing the planners.
These are local measurements under variable workstation load. They exclude
the physics step and rendering.

On seeds 42 and 2, both seats landed with each setting in the three-minute
runs. With air on, both players owned a planet at the end of each run.
Seed 42 ended with a capture attempt and an attack on a defender. On seed
2 the Value pilot reported no reachable standing site with hatch access in
both settings. With air on, it replanned three times and the Recovery pilot
five times. The latter was attempting capture at timeout.

The separate impact fixture uses material flight seed 42, a 100 m start
and assignment seeds 0, 7 and 11. After losing its ship, the solo recovery
pilot took off again and cleared 55 m at 26.8 s on Airless, 29.7 s on Thin
and 29.2 s on Thick. A second crew on the same planet prevented capture in
all three cases. The action-only control fixture also landed the pod,
rebuilt, reboarded and took off on each profile. These results kept the
V1 densities and ordinary thrust unchanged.

## Checking wind

In thick air, the same unpowered approach toward an orbiting planet
landed without damage in calm air and with either sign of 6 m/s wind.
Reversing that crosswind moved touchdown by 2.72 m along the ground.
In a separate thick-air trial, the ship fired from rest. After seven
ticks the round had traveled 10.61 m from the ship's starting position
into a headwind, 11.24 m in calm air and 11.86 m with a tailwind.

Five bot pairs flew one-minute matches in calm and windy air. Both
pilots landed in the first minute on seeds 0, 7 and 11. On seeds 2 and
42, both landed within three minutes under each setting. Wind changed
some outcomes. For example, on seed 2 the Recovery pilot finished with
two planets in the windy trial. In the calm trial the pilots held one
each. None of the 14 matches rejected a drag calculation.

A paired replay uses a Humid planet in seed 18. The first rain falls
over the lake with Wind off. With Wind on the cloud travels clockwise
at 4 m/s and rain reaches the other side of the planet. The grass view
uses seed 94 with a 6 m/s counterclockwise wind. To repeat the flight
checks and optionally export the paired replay, run

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib wind
cargo test --locked --profile ci -p engine-client --bin engine-client -- --ignored paired_wind_matches --nocapture
out=$(mktemp -d)
SPACEWARS_WIND_FRAMES="$out" cargo test --locked --profile ci -p engine-client --bin engine-client -- --ignored prevailing_winds_over_lake_and_grass
```

Use `python3 tools/atmosphere-presets.py --wind "$out/presets"` for the
[displayed matches](spacewars-atmosphere-qualification.md). Each pair
holds air and vegetation on and changes only Wind. Existing atmosphere
and plant presets keep wind off for comparison with their original runs.

### Wind on Raspberry Pi (#436)

On December 27, 2026 the Pi 4 Picade (1024×768) and the Pi 5 HyperPixel
(800×480, rotated 90°) ran the same temporary ARM64 build from
`f10b298b20d3`. The client used the GPU kiosk features, plant diagnostics,
thin LTO and four codegen units. Both used the normal simulation worker,
two player views and the hardware renderer. Kiosks returned to their
installed software after each run. The installed client and settings
checksums stayed unchanged.

To repeat the comparison, generate presets with
`python3 tools/atmosphere-presets.py --wind "$out"`. Use
[match-live-capture.sh](../../tools/match-live-capture.sh) with
`MATCH_CAPTURE_BACKEND=linuxkms-femtovg`, worker mode and seed 7.
Set `MATCH_CAPTURE_PRESET` to `wind-quiet`, `wind-storm` or `wind-shots` with each
of the `-off` and `-on` suffixes. Water, plants and air stay on.
The wind speeds are +4, 0 and −2 m/s. Quiet runs last 27 seconds,
storm runs cover a full minute with heavy arrivals every second, and
shots runs exercise both seats, pause and resume over 16 seconds.

Each cell shows **Wind off / Wind on**. Frame and update rates are
medians of live status readings from tick 120. The last column is the
highest rolling 95th percentile of frame intervals. Each setting ran
once. Flight paths and debris counts can differ.

| Device | Run | FPS | Updates/s | Frame interval (ms) |
| --- | --- | ---: | ---: | ---: |
| Pi 4 | Quiet flight | 60.0 / 60.0 | 60.0 / 60.0 | 16.83 / 16.90 |
| Pi 4 | Heavy arrivals | 60.0 / 60.0 | 60.0 / 60.0 | 28.06 / 27.25 |
| Pi 4 | Firing | 54.5 / 55.1 | 60.0 / 60.0 | 33.55 / 33.59 |
| Pi 5 | Quiet flight | 60.1 / 60.1 | 60.1 / 60.1 | 16.79 / 16.72 |
| Pi 5 | Heavy arrivals | 59.5 / 59.8 | 60.1 / 60.2 | 16.77 / 16.78 |
| Pi 5 | Firing | 59.7 / 60.1 | 60.1 / 60.1 | 16.72 / 16.89 |

The Pi 4 had slower frames during firing with either setting. Quiet
flight stayed near 60 FPS on both displays. All twelve runs reported
zero dropped simulation backlogs and no rejected drag calculations.
Generating the atmosphere bands and arrows together took about 38 µs
per submitted frame on the Pi 4 in quiet flight, compared with 28 µs
for the bands alone. On the Pi 5 those figures were 10 µs and 7 µs.
These CPU timers exclude drawing on the GPU.

## Qualification (#435)

See the [normal match checks, captures and timings](spacewars-atmosphere-qualification.md).
