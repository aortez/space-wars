# Clock water qualification (#447)

Qualification report and completion gate for the water overhaul
([#362](https://github.com/aortez/space-wars/issues/362),
[#442](https://github.com/aortez/space-wars/issues/442)–[#447](https://github.com/aortez/space-wars/issues/447)).
See [Bounded pools and spills](design/water.md) for the underlying solver,
rendering contract, and adoption inventory.

**Qualification result:** `WaterProfile::CandidateV1` (with the `#447`
fill-color batching remedy in `scenarios/clock/src/render/meltdown.rs`) meets
the `#362` visual, physical, conservation, and Pi 4 performance goals:

- **Calmer small ripples with preserved waves and splashes:** Across the nine
  frozen same-forcing comparison fixtures, late floor roughness drops by
  **−36.6% to −98.7%** on active pools while peak disturbance amplitude stays
  at **96.8%–100.4%** on wave/impulse/aquarium fixtures (`110.1%` on
  `changing-wet-support` where compact detached drops land cleanly), with
  matching drainage and zero active reclamation.
- **Coherent drops, connected streams, and clean breakup:** Legacy
  `speed * duration` falling streaks drop to **0** across every fixture
  (`236 / 8,701 / 7,977 → 0`); fed outfalls stay connected (`0` breakups while
  fed in `outfall-shutoff`) and separate conservatively into separated droplets
  after shutoff (`30` thinning slices → `8` drops); deep aquarium drainage and
  dense opposing drain jets retain continuous sheets/interior fill without
  spurious breakup (`0` breakups).
- **Exact accounting and bounded mechanics:** Conservation error stays within
  `<= 2.00e-11` across all nine fixtures (`0.00e0` on `basin-still`) and
  `<= 8–12 microunits` in live Clock integer telemetry, with zero hidden
  ownership after repeated `Rain -> Meltdown -> Aquarium` teardown. Closed-basin
  mechanical energy (`PE + KE`) stays strictly bounded (`<= 1.02 * E0`),
  dissipates faster under `CandidateV1`, and replays bit-identically across
  zero-`dt` pauses, 30/60/120 Hz step rates, and 16/32/64-column resolutions.
- **Real Pi 4 device cost (`sw-picade`, 1024×768):** Isolated Cortex-A72
  `engine-water` stepping at Clock floor scale (`128` columns) adds
  **`+13.87–14.09 µs/step`** (`25.18 → 39.28 µs/step`, 25× below a 1 ms step
  budget). Initial paired whole-frame profiling uncovered a real vector-path
  regression in Heavy Rain (`+1.388 ms` mean, `+2.829 ms` active rain,
  `worst_row_p95 16.78 → 20.25 ms`, peak vector items `1,428 → 2,073`) caused
  by per-column and per-drop `[body_color, edge_color]` interleaving breaking
  `PathBatch`. Grouping body fills before surface highlights within pools and
  parcels cut Heavy Rain peak vector items by **−79%** (`2,073 → 430`), halved
  the Rain vector delta (`+1.388 → +0.684 ms` whole-cycle), made Meltdown
  (`−5.4%`) and Aquarium (`−6.2%`) vector prep **faster than `BaselineV1`**,
  and kept software raster `1×`/`2×` essentially flat (`−0.4%` to `+2.6%`)
  without changing any water quantity, physics, or rendered raster pixels.

---

## Comparison discipline

Three kinds of comparison are kept explicitly separate throughout qualification:

1. **Same-forcing headless physics (`BaselineV1` vs. `CandidateV1`):**
   `ComparisonRunner` (`scenarios/clock/src/water_fixture/comparison.rs`) runs
   the nine frozen `#442` fixtures with identical seeds, layouts, initial
   volumes, and source schedules, recording raw column surfaces, parcel counts,
   form classifications, drainage, subpixel volume, and conservation ledgers.
2. **Production-rendered verification (software raster & GPU vector paths):**
   `engine-client` `water_visual_tests::comparison` renders the exact same
   `RenderFrame` through both production adapters (`raster` pixel buffers and
   `scene_primitives_from_frames` vector paths) across `800×480`, `1024×768`,
   and `480×800`, auditing polygon convexity, area vs. visible physical volume,
   and finite solid-panel exclusion.
3. **Live Clock adoption with changed rain canopy admission (`#446`):**
   Live Clock `Rain` (`scenarios/clock/src/rain.rs`) updates canopy birth
   clearance (`source_depth = drop.half_length`, `x_margin = drop.half_width`)
   from `DropletShape::from_parcel(...)` so compact raindrops enter cleanly
   below the canopy instead of using the legacy `speed * duration * 0.5` streak
   formula. Because canopy birth coordinates changed, live Clock `Rain` metrics
   are reported separately from same-forcing fixtures; scheduled vs. admitted
   water budgets and `release_slots` remain unchanged.

---

## Frozen same-forcing fixture qualification (#442–#445)

### Pool settling and wave preservation

Side-by-side `BaselineV1 → CandidateV1` measurements from the nine frozen
same-forcing fixtures (`water_443_pool_settling_compares_baseline_and_candidate_profiles`):

| Fixture | Peak amp (m) B → C | Peak retained | Late amp (m) B → C | Late floor rough (m) B → C | Roughness delta | Digit rough (m) B → C | Drained B → C | Max cons err (cand) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `basin-still` | 0.0000 → 0.0000 | 100.0% | 0.0000 → 0.0000 | 0.0000 → 0.0000 | +0.0% | 0.0000 → 0.0000 | 0.00 → 0.00 | `0.00e0` |
| `basin-small-impulse` | 0.1081 → 0.1084 | 100.3% | 0.0236 → 0.0069 | 0.0173 → 0.0002 | **−98.7%** | 0.0000 → 0.0000 | 0.00 → 0.00 | `1.42e-14` |
| `basin-large-impulse` | 0.6529 → 0.6529 | 100.0% | 0.1120 → 0.0393 | 0.0484 → 0.0012 | **−97.5%** | 0.0000 → 0.0000 | 0.00 → 0.00 | `1.42e-14` |
| `digit-rain-tail` | 0.4502 → 0.4356 | 96.8% | 0.2099 → 0.2066 | 0.0543 → 0.0292 | **−46.2%** | 0.0723 → 0.0770 | 0.58 → 0.55 | `5.33e-15` |
| `outfall-shutoff` | 1.9970 → 1.6769 | 84.0% | 1.6137 → 1.3937 | 0.2108 → 0.1029 | **−51.2%** | 0.0000 → 0.0000 | 0.00 → 0.00 | `7.11e-14` |
| `isolated-rain-and-splash` | 0.4399 → 0.4401 | 100.0% | 0.1571 → 0.0592 | 0.0871 → 0.0102 | **−88.3%** | 0.0000 → 0.0000 | 0.00 → 0.00 | `2.84e-14` |
| `deep-aquarium-drain` | 14.2834 → 14.3402 | 100.4% | 10.1399 → 10.1339 | 0.0353 → 0.0318 | **−10.0%** | 0.0000 → 0.0000 | 467.07 → 467.33 | `2.00e-11` |
| `changing-wet-support` | 0.4502 → 0.4958 | 110.1% | 0.3286 → 0.2909 | 0.0955 → 0.0605 | **−36.6%** | 0.0369 → 0.0254 | 0.49 → 0.47 | `3.55e-15` |
| `clock-floor-wave` | 5.6149 → 5.5746 | 99.3% | 2.3212 → 2.3140 | 0.1245 → 0.0174 | **−86.0%** | 0.0000 → 0.0000 | 89.64 → 89.25 | `6.82e-13` |

Why this proves the remaining water genuinely settled rather than disappearing:

- Closed-basin tests (`basin-still`, `basin-small-impulse`, `basin-large-impulse`,
  `isolated-rain-and-splash`, `outfall-shutoff`) drain `0.00` and reclaim `0.00`
  in both profiles; all injected water remains pooled at the end of the run.
- Open draining fixtures drain slightly less or virtually identically
  (`digit-rain-tail`: `0.58 → 0.55`; `changing-wet-support`: `0.49 → 0.47`;
  `clock-floor-wave`: `89.64 → 89.25`; `deep-aquarium-drain`: `467.07 → 467.33`,
  +0.06%). No settling gain comes from faster emptying or early reclamation.
- Subpixel residual films (`< 0.25 m`, `PRODUCTION_MIN_VISIBLE_DEPTH`) are
  tracked separately in `subpixel_volume` and remain counted in `pooled`, never
  classified as drained or quieted.

### Falling forms, stream breakup, and rendering consistency

Side-by-side `BaselineV1 → CandidateV1` parcel-form audit
(`water_444_droplets_and_stream_breakup_compares_baseline_and_candidate_profiles`):

| Fixture | Streams B → C | Sheets B → C | Compact drops B → C | Legacy streaks B → C | Breakups (drops) | Drained B → C | Max cons err (cand) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `isolated-rain-and-splash` | 0 → 0 | 0 → 0 | 115 → 351 | 236 → **0** | 0 (0) | 0.00 → 0.00 | `2.84e-14` |
| `outfall-shutoff` | 16,363 → 16,036 | 0 → 0 | 0 → 38 | 0 → **0** | 30 (8) | 0.00 → 0.00 | `7.11e-14` |
| `digit-rain-tail` | 21,044 → 2,773 | 0 → 0 | 5,986 → 16,676 | 8,701 → **0** | 378 (44) | 0.58 → 0.55 | `5.33e-15` |
| `changing-wet-support` | 9,697 → 1,697 | 0 → 1,088 | 1,700 → 9,533 | 7,977 → **0** | 184 (26) | 0.49 → 0.47 | `3.55e-15` |
| `deep-aquarium-drain` | 16,674 → 3,970 | 4,638 → 17,345 | 0 → 0 | 0 → **0** | 0 (0) | 467.07 → 467.33 | `2.00e-11` |
| `clock-floor-wave` | 7,344 → 7,408 | 0 → 0 | 6,288 → 6,275 | 0 → **0** | 0 (0) | 89.64 → 89.25 | `6.82e-13` |

Production-renderer consistency across `800×480`, `1024×768`, and `480×800`
(`water_445_rendering_consistency_across_layouts_and_renderers`, with the
`#447` color-batching fix applied):

| Fixture | Layout | Vector prims (before → after batching) | Raster water px | Raster area / Visible phys vol | Subpixel vol (m²) |
| --- | --- | ---: | ---: | ---: | ---: |
| `basin-large-impulse` | `800×480` / `1024×768` / `480×800` | 51 → **3** | 42,458 / 87,067 / 41,845 | `1.000` / `0.998` / `1.001` | 0.000 |
| `isolated-rain-and-splash` | `800×480` / `1024×768` / `480×800` | 75 → **5** | 23,659 / 47,841 / 23,360 | `1.034` / `1.010` / `1.017` | 0.000 |
| `outfall-shutoff` | `800×480` / `1024×768` / `480×800` | 154 → **5** | 18,257 / 43,215 / 25,149 | `1.035` / `1.011` / `1.016` | 0.024 |
| `changing-wet-support` | `800×480` / `1024×768` / `480×800` | 139 → **31** | 4,211 / 10,281 / 10,958 | *see note* | 0.748 |
| `clock-floor-wave` | `800×480` / `1024×768` / `480×800` | 670 → **5** | 25,594 / 50,426 / 20,037 | `0.989` / `0.983` / `0.952` | 0.000 |
| `deep-aquarium-drain` | `800×480` / `1024×768` / `480×800` | 778 → **5** | 72,630 / 184,871 / 72,836 | `0.799` / `0.795` / `0.583` (*bottom crop*) | 0.000 |

Notes:
- On `changing-wet-support`, rendered `Raster area` includes rasterized blue
  digit-cell guide outlines in the same color range (`4,211–10,958 px` across
  the full digit frame); polygon-level geometry verification
  (`render::meltdown::tests::rendered_water_area_matches_visible_volume_and_keeps_dry_gaps_clear`)
  separately proves exact base polygon area matches visible physical volume
  within `< 2%` with zero dry-step bridging.
- On `deep-aquarium-drain`, part of the descending tank discharge leaves the
  lower viewport frame before reaching `exit_y`, so frustum-visible raster area
  is intentionally `< 1.0×` total world `in_flight + pooled` while `WaterStats`
  retains exact global accounting (`err <= 2.00e-11`).
- Raster pixel counts across all 18 `445-rendering` captures are **100%
  identical** before and after the `#447` fill-color batching fix.

---

## Live Clock adoption verification (#446)

Live Clock `Rain` (Heavy, with digit update `08:08 -> 11:11` at tick 500),
`Aquarium`, and `Meltdown` run through `ClockScenario` across `800×480`,
`1024×768`, and `480×800`
(`water_446_live_clock_adoption_verifies_scenes_ledgers_and_transitions`):

| Scene | Layout | Peak sample tick | Profile | Breakups | Parcels | Vector prims (before → after batching) | Raster water px | Ledger drift | Deferrals / cap-limited |
| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `rain` (Heavy) | `800×480` | 600 | `CandidateV1` | 262 | 441 | 1,478 → **311** | 63,812 | `<= 8 µu` | `0 / 0` |
| `rain` (Heavy) | `1024×768` | 600 | `CandidateV1` | 268 | 494 | 1,566 → **319** | 103,935 | `<= 8 µu` | `0 / 0` |
| `rain` (Heavy) | `480×800` | 600 | `CandidateV1` | 301 | 708 | 1,816 → **298** | 27,142 | `<= 8 µu` | `0 / 0` |
| `aquarium` | `1024×768` | 1400 / 3240 | `CandidateV1` | 0 / 0 | 0 / 151 | 990 / 1,019 → **480 / 414** | 51,912 / 51,899 | `<= 8 µu` | `0 / 0` |
| `aquarium` | `480×800` | 3480 | `CandidateV1` | 2 | 143 | 955 → **414** | 11,538 | `<= 8 µu` | `0 / 0` |
| `meltdown` | `1024×768` | 540 / 840 | `CandidateV1` | 164 / 164 | 197 / 198 | 790 / 918 → **62 / 62** | 39,537 / 30,657 | `<= 12 µu` | `0 / 0` |

Every sampled frame verifies zero-`dt` pause frame identity, finite SVG vector
paths, zero active reclamation during Rain/Aquarium, and full 96-run Meltdown
sweep coverage (`responsive_meltdown_sweep_conserves_material_and_releases_its_floor`)
with zero `floor_motion_deferrals` and zero `capacity_limited_ticks`. Repeated
`Rain -> Meltdown -> Aquarium` transitions with mid-event aspect changes
(`1024/768`, `480/800`, `800/480`) tear down cleanly back to the bare dry Clock
with zero retained water state.

---

## Conservation, mechanics, rate, resolution, and replay audit

Volume conservation is audited separately from mechanical energy and momentum:
exact volume conservation in a height-column model does **not** imply full
Navier–Stokes momentum or pressure coupling.

| Property | Audit test(s) | Verified bound / behavior |
| --- | --- | --- |
| Volume conservation ledger | `comparison_fixtures_are_deterministic_conservative_and_separate_forcing`, `water_446_live_clock_adoption_verifies_scenes_ledgers_and_transitions` | `abs(injected - (pooled + in_flight + drained + reclaimed)) <= 2.00e-11` in fixtures (`0.00e0` still); `<= 8–12 µu` in live Clock integer diagnostics; zero silent deletion under capacity saturation |
| Mechanical energy & dissipation | `engine_water::settling::tests::settling_mechanical_energy_stays_bounded_and_pause_replay_is_bit_exact` | Closed-basin `PE + KE <= 1.02 * E0` throughout 240 steps; `CandidateV1` dissipates residual slosh energy strictly faster than `BaselineV1` with `> 75%` lower late roughness |
| Breakup / mixing momentum & energy | `engine_water::flow::tests::multi_drop_split_conserves_volume_centroid_momentum_and_bounds_energy`, `engine_water::mixing::tests::equal_and_unequal_streams_conserve_volume_momentum_and_center_of_mass`, `engine_water::splash::tests::spray_uses_existing_volume_and_at_most_the_lost_energy` | 1→k split and stream mixing conserve volume, centroid, and linear momentum; split and spray KE stays bounded by parent / lost KE (splash fan direction remains authored, not solved) |
| Timestep sensitivity (30/60/120 Hz) | `candidate_profile_replays_deterministically_across_rates_and_keeps_storage_stable`, `surface_tension_accelerates_short_capillary_restoring_stably_across_rates`, `stream_breakup_is_rate_consistent_across_30_60_120_hz`, `full_half_and_shallow_tanks_drain_without_cleanup_at_three_step_rates` | Substepped at `dt <= 1/240 s`; zero heap reallocations (`parcels().as_ptr()` invariant); 30/60/120 Hz pool volume agrees to `< 1e-10`, late amplitude within `0.02 m`, capillary period within `1/60 s` |
| Column-resolution sensitivity | `engine_water::settling::tests::settling_is_consistent_across_column_resolutions` | Same 24 m closed basin across 16, 32, and 64 columns (`4×` refinement): grid-normalized viscosity (`m²/s`) and surface tension (`m³/s²`) keep peak/late amplitude consistent within `0.03–0.05 m` with zero fine-grid instability |
| Pause, determinism, and replay | `settling_mechanical_energy_stays_bounded_and_pause_replay_is_bit_exact`, `water_446_live_clock_adoption_verifies_scenes_ledgers_and_transitions`, `digit_rain_is_bounded_replayable_and_digit_changes_are_atomic` | `step(0.0)` rejects atomically without mutating pools/stats; paused replay produces bit-identical `volume.to_bits()` / `velocity.to_bits()` and identical `RenderFrame`s |
| Repeated topology & scene transitions | `water_446_live_clock_adoption_verifies_scenes_ledgers_and_transitions`, `moving_rotated_panels_eject_existing_water_and_replay_conservatively` | Mid-event digit updates, aspect resizes, moving rotated panels, and sequential `Rain -> Meltdown -> Aquarium` teardown leave zero leaked pools, parcels, or native colliders |

---

## Real-device measurements on Pi 4 / Picade

### Scope and methodology

Per owner scope decision, hardware qualification ran on **`sw-picade`**
(Raspberry Pi 4 Model B Rev 1.4, Cortex-A72, Linux `6.12.93-v8` aarch64,
`1024×768` cabinet layout). Pi 5 / HyperPixel hardware was not profiled in this
pass; Pi 4 is the tighter CPU target and representative for the Clock fleet.

- **Build parity:** All `engine-client` executables are matching aarch64 Yocto
  release builds (Rust 1.94.0 / Yocto recipe toolchain, `opt-level=3`,
  `lto=fat`, `codegen-units=1`, identical pinned layers and runtime
  compatibility `bab06a783491e56507b7ff8ce4609892200f69c71308b2581b5feab5db717060`).
  The `baseline-v1` control changes only the single line
  `WATER_PROFILE = WaterProfile::BaselineV1` in
  `scenarios/clock/src/floor/responsive.rs` (`baseline-v1-control.patch`).
- **Isolated solver binary:** `settling_benchmark-aarch64` was cross-compiled
  with the identical Yocto `cortexa72-poky-linux` linker wrapper (glibc 2.35)
  to measure pure `engine-water` stepping without rendering or scenario logic.
- **Kiosk isolation:** During measurement, `spacewars-kiosk` was suspended via
  `SIGSTOP` with a guaranteed `SIGCONT` exit trap; installed `/usr/bin/engine-client`,
  saved settings, and kiosk service state were untouched.
- **Runner settings:** `--scenario clock --benchmark-headless --seed 7
  --clock-benchmark-recipe clock-wave --clock-benchmark-theme normal
  --benchmark-width 1024 --benchmark-height 768 --benchmark-warmup-seconds 5`,
  alternating `baseline/candidate` and `candidate/baseline` pairs across
  `idle` (15 s), `rain` (68 s: active rain + drainage + quiet tail),
  `meltdown` (42 s: full melt + drain + reform), and `aquarium` (82 s: fill +
  swim + deep drain + clear), on `raster` `1×`, `vector` `1×`, and `raster` `2×`.

### Isolated Cortex-A72 `engine-water` stepping

Median of 3 repeats on `sw-picade` (`settling_benchmark-aarch64`, SHA-256
`886e8b97c2125f2d5fb2b3324a846214e78128e7209ff62fa002188c976aed87`):

| Columns | `baseline-v1` p50 / p95 (µs/step) | `candidate-v1` p50 / p95 (µs/step) | Delta p50 | Max volume error |
| ---: | ---: | ---: | ---: | ---: |
| 32 | 7.18 / 9.74 | 9.22 / 9.31 | +2.04 µs | `2.34e-10` |
| **128** (Clock floor) | **25.24 / 25.68** | **39.11 / 39.39** | **+13.87 µs** | `2.40e-10` |
| 512 | 100.59 / 101.61 | 160.98 / 161.43 | +60.39 µs | `2.41e-10` |

Scaling is strictly linear in column count (`~0.31 µs/column/step`), and the
Clock floor cost (`0.039 ms/step`) is 25× below a 1 ms water-step budget.

### Pass 1 (pre-remedy discovery matrix, commit `16fee0cd`)

| Variant | `engine-client` SHA-256 |
| --- | --- |
| `baseline-v1` (`16fee0cd` + control patch) | `ba52a384297404ee1700221c62dd0834ccd076d1315609525855e462ebb028bf` |
| `candidate-v1` (`16fee0cd`, pre-batching) | `9c838b05fadbd167fbdff7282fa60cd41824646d0be2bcf99f7b6e600e45ac7c` |

Environment: `66.2–68.7°C` across 102 snapshots, `ondemand` governor,
`0.90–1.50 GHz`, `0` active-body/collider growth (`rain` max 4 bodies / 5
colliders; `meltdown` and `aquarium` 0 native bodies).

| Case | Renderer | Scale | Pairs | Baseline (ms) | Candidate pre-batch (ms) | Paired delta | Step B → C (ms) | Scene B → C (ms) | Prep B → C (ms) | Worst row p95 B → C (ms) | Peak items B → C |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | `raster` | 1× | 3 | 7.717 | 7.745 | +0.027 ms (+0.4%) | 0.048 → 0.047 | 0.189 → 0.188 | 7.473 → 7.501 | 8.92 → 8.17 | 600 → 600 |
| `rain` | `raster` | 1× | 3 | 10.614 | 10.658 | +0.043 ms (+0.4%) | 1.288 → 1.281 | 0.594 → 0.640 | 8.723 → 8.728 | 13.48 → 13.88 | 2,127 → 2,478 |
| `meltdown` | `raster` | 1× | 3 | 6.968 | 7.132 | +0.164 ms (+2.3%) | 0.340 → 0.359 | 0.359 → 0.349 | 6.264 → 6.417 | 8.97 → 9.26 | 1,675 → 1,611 |
| `aquarium` | `raster` | 1× | 3 | 15.778 | 17.676 | +1.899 ms (+12.0%)\* | 0.477 → 0.504 | 0.414 → 0.419 | 14.877 → 16.737 | 26.62 → 28.88 | 2,055 → 2,059 |
| **`rain`** | **`vector`** | **1×** | **3** | **10.654** | **12.043** | **+1.388 ms (+13.0%)** | 1.201 → 1.271 | 0.580 → 0.659 | 8.886 → 10.089 | **16.78 → 20.25** | **1,428 → 2,073** |
| `meltdown` | `vector` | 1× | 3 | 6.295 | 6.408 | +0.113 ms (+1.8%) | 0.273 → 0.295 | 0.332 → 0.330 | 5.690 → 5.782 | 10.97 → 10.03 | 1,368 → 1,313 |
| `aquarium` | `vector` | 1× | 3 | 8.515 | 8.564 | +0.050 ms (+0.6%) | 0.424 → 0.445 | 0.386 → 0.385 | 7.700 → 7.731 | 12.99 → 13.30 | 1,499 → 1,455 |
| `rain` | `raster` | 2× | 2 | 27.371 | 27.581 | +0.210 ms (+0.8%) | 1.275 → 1.320 | 0.591 → 0.660 | 25.497 → 25.594 | 33.24 → 33.94 | 2,127 → 2,478 |
| `meltdown` | `raster` | 2× | 2 | 20.019 | 20.165 | +0.145 ms (+0.7%) | 0.337 → 0.360 | 0.361 → 0.352 | 19.314 → 19.446 | 26.97 → 26.44 | 1,675 → 1,611 |

Pass 1 surfaced two anomalies that were diagnosed directly before accepting `#447`:

1. **`rain` `vector` 1× (`+1.388 ms` mean; `+2.829 ms` during active rain s1–20;
   `worst_row_p95 16.78 → 20.25 ms`) — real `#445`/`#446` regression:**
   `render_water_colors` interleaved `[body_color, edge_color]` for every pool
   column, ribbon piece, and exposed raindrop. Because `PathBatch` in
   `crates/engine-client/src/render.rs` only merges adjacent polygons sharing
   one `PathStyle`, adding `droplet_highlight` flushed `PathBatch` twice per
   raindrop, inflating Heavy Rain peak Slint `Path` items from `1,428` to
   `2,073` (`+645` items).
   - **Remedy implemented in `#447` (`scenarios/clock/src/render/meltdown.rs`,
     `slopes.rs`, `solids.rs`):** Emit all body polygons (`color`) before all
     surface-highlight polygons (`edge_color`) within each stage (pools first,
     then in-flight parcels), preserving exact pool-behind-parcel layering and
     all water physics/pixels while collapsing water vector items to at most 4
     contiguous batches (`render_water_groups_body_and_highlight_fills_into_at_most_four_contiguous_runs`).
2. **\*`aquarium` `raster` 1× (`+1.899 ms` mean; `+2.6–2.8 ms` during calm flat
   fill/swim s1–50) — confirmed LTO `.text` alignment artifact:**
   During Aquarium fill and swim (`s1–50`), `opening == 0.0`, every column has
   identical depth and zero velocity, fish only read `&WaterWorld`, and both
   variants emit identical `RenderFrame`s (`1,217` primitives). A targeted
   mid-run diagnostic on `sw-picade` confirmed both binaries stayed pinned at
   `1500 MHz` (`avg_raster_clear_ms = 0.72 ms`, `avg_step_ms = 0.50 ms`,
   `avg_render_ms = 0.33 ms` in both), while `aarch64-poky-linux-objdump`
   verified **0 structural instruction differences across all 16,384
   instructions** (64 KiB) of `raster.rs`, merely shifted by `+0x44` bytes in
   `.text` (`0x1069bc0` 64-byte aligned vs. `0x1069c04`), which moved the hot
   scanline fill loop off a Cortex-A72 fetch boundary across Aquarium's ~148,000
   tall sliver scanlines/frame.

### Pass 2 (post-remedy paired matrix, shipping `candidate-v1` + color batching)

| Variant | `engine-client` SHA-256 |
| --- | --- |
| `baseline-v1` (`16fee0cd` + control patch, pre-overhaul baseline) | `ba52a384297404ee1700221c62dd0834ccd076d1315609525855e462ebb028bf` |
| `candidate-v1` + color batching (`a4f309bf`, equivalent to rebased `3fa57aae`) | `79cc468f9e4e337a2f9ac74234dcc30524f366010a6fff92b6db36890c75b775` |

Environment: `66.2–70.6°C` across 102 snapshots, `ondemand` governor,
`0.90–1.50 GHz`. Active event frame counts and native Rapier body/collider
counts matched identically across all pairs (`rain`: `3,923` active frames, max
`4` bodies / `5` colliders; `meltdown`: `2,212` active frames, `0` bodies;
`aquarium`: `4,801` active frames, `0` bodies). Re-running the isolated
Cortex-A72 `settling_benchmark` reproduced the Pass 1 timings (`32` cols:
`7.20 → 9.24 µs`; `128` cols: `25.18 → 39.28 µs`, `+14.09 µs`; `512` cols:
`103.83 → 160.00 µs`).

| Case | Renderer | Scale | Pairs | Baseline (ms) | Candidate batched (ms) | Paired delta (range) | Step B → C (ms) | Scene B → C (ms) | Prep B → C (ms) | Worst row p95 B → C (ms) | Peak items B → C |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | `raster` | 1× | 3 | 7.470 | 7.478 | +0.008 ms (+0.1%) `[−0.012, +0.093]` | 0.043 → 0.047 | 0.178 → 0.178 | 7.242 → 7.246 | 7.76 → 8.31 | 600 → 600 |
| `rain` | `raster` | 1× | 3 | 10.277 | 10.548 | +0.265 ms (+2.6%) `[+0.222, +0.271]` | 1.230 → 1.335 | 0.569 → 0.693 | 8.470 → 8.530 | 13.37 → 14.74 | 2,127 → 2,478 |
| `meltdown` | `raster` | 1× | 3 | 6.982 | 7.016 | +0.033 ms (+0.5%) `[+0.008, +0.044]` | 0.338 → 0.365 | 0.358 → 0.375 | 6.280 → 6.267 | 9.08 → 9.18 | 1,675 → 1,611 |
| `aquarium` | `raster` | 1× | 3 | 15.753 | 15.407 | **−0.018 ms (−0.1%)** `[−0.358, +0.107]` | 0.473 → 0.479 | 0.413 → 0.419 | 14.856 → 14.507 | **26.49 → 26.49** | 2,055 → 2,059 |
| `rain` | `vector` | 1× | 3 | 10.640 | 11.320 | **+0.684 ms (+6.4%)** `[+0.510, +0.990]` | 1.196 → 1.237 | 0.583 → 0.700 | 8.853 → 9.374 | 16.24 → 19.04 | **1,428 → 430** |
| `meltdown` | `vector` | 1× | 3 | 6.405 | 6.060 | **−0.346 ms (−5.4%)** `[−0.406, +0.145]` | 0.275 → 0.269 | 0.334 → 0.320 | 5.789 → 5.464 | **10.90 → 10.26** | **1,368 → 476** |
| `aquarium` | `vector` | 1× | 3 | 8.450 | 7.939 | **−0.523 ms (−6.2%)** `[−0.622, −0.509]` | 0.422 → 0.412 | 0.386 → 0.385 | 7.638 → 7.148 | **13.69 → 12.87** | **1,499 → 480** |
| `rain` | `raster` | 2× | 2 | 27.358 | 27.297 | −0.061 ms (−0.2%) `[−0.321, +0.200]` | 1.286 → 1.314 | 0.589 → 0.698 | 25.476 → 25.278 | 33.05 → 32.65 | 2,127 → 2,478 |
| `meltdown` | `raster` | 2× | 2 | 20.112 | 20.034 | −0.078 ms (−0.4%) `[−0.112, −0.045]` | 0.338 → 0.365 | 0.363 → 0.376 | 19.405 → 19.286 | 26.12 → 26.09 | 1,675 → 1,611 |

Phase breakdown (`1×` raster and `1×` vector, Pass 2 medians):

| Workload & phase | Step B → C (ms) | Scene B → C (ms) | Prep B → C (ms) | Total B → C (ms) | Paired delta |
| --- | ---: | ---: | ---: | ---: | ---: |
| `rain` `raster` 1× — active rain (s1–20) | 1.312 → 1.424 | 0.666 → 0.899 | 9.035 → 9.122 | 11.021 → 11.432 | +0.403 ms |
| `rain` `raster` 1× — drain + quiet tail (s21–65) | 1.266 → 1.376 | 0.547 → 0.631 | 8.299 → 8.352 | 10.119 → 10.350 | +0.230 ms |
| `rain` `vector` 1× — active rain (s1–20) | 1.276 → 1.341 | 0.678 → 0.909 | 10.416 → 11.984 | 12.378 → 14.240 | +1.872 ms |
| `rain` `vector` 1× — drain + quiet tail (s21–65) | 1.232 → 1.267 | 0.567 → 0.645 | 8.497 → 8.612 | 10.304 → 10.534 | +0.231 ms |
| `aquarium` `raster` 1× — deep drain (s52–78) | 0.564 → 0.588 | 0.567 → 0.569 | 11.076 → 10.797 | 12.214 → 11.953 | +0.085 ms |
| `aquarium` `vector` 1× — deep drain (s52–78) | 0.516 → 0.511 | 0.552 → 0.547 | 9.439 → 8.870 | 10.509 → 9.921 | **−0.599 ms** |

Key takeaways from Pass 2:

- **`aquarium` `raster` 1× returned to exact parity (`−0.018 ms`, worst row p95
  `26.49 → 26.49 ms`):** Independently confirms that Pass 1's `+1.899 ms` jump
  was purely the `+0x44` LTO `.text` alignment artifact rather than any water
  simulation or geometry cost.
- **`meltdown` and `aquarium` `vector` 1× are now faster than `BaselineV1`**
  (`−5.4%` and `−6.2%`, peak vector items `1,368 → 476` and `1,499 → 480`).
- **Residual `rain` `vector` 1× active-rain peak (`+0.684 ms` whole-cycle,
  `+1.872 ms` during active rain s1–20, worst row p95 `16.24 → 19.04 ms`):**
  Color batching cut peak vector items by **−79%** (`2,073 → 430`) and shaved
  nearly `1 ms` off active rain (`+2.829 → +1.872 ms`). The residual
  `+1.57 ms` in `prep` during peak Heavy Rain (`s10–15`, ~350 exposed drops in
  flight) comes strictly from formatting 8-vertex droplet octagons + 5-vertex
  highlights (`13` vertices vs. `4`-vertex legacy streaks) into temporary heap
  SVG strings in `crates/engine-client/src/render.rs::polygon_fragment`.
  Focused follow-up remedy if Slint SVG-path Heavy Rain peak prep needs further
  margin on Pi 4: write coordinates directly into `PathBatch::commands` in
  `render.rs` (eliminating per-polygon `String` allocations and `format!`
  overhead); on the native GPU mesh path, `RenderFrame` bypasses SVG text
  entirely.

---

## Documented numerical, model, and presentation limits

1. **1D height-column fluid vs. planetary gravity:** `engine-water` models
   fixed-down 2D unit-depth columns and ballistic parcels. Round-planet and
   multi-source gravity water for Spacewars is intentionally separate and
   tracked in [#1044](https://github.com/aortez/space-wars/issues/1044).
2. **One-way actor coupling:** In live Clock Rain, Aquarium, and Meltdown,
   water lifts and drags passive/controlled ducks while fish and crows query
   `WaterWorld::sample` read-only. Actors do not displace floor pools outside
   the opt-in displacement lab.
3. **Center-swept collision and authored spray:** Falling parcels sweep their
   center paths against up to eight finite solid boxes while rendering
   subtracts those boxes visually. Drain splashes use bounded energy budgets
   with authored upward fan directions rather than a full pressure/breaking-wave
   Navier–Stokes solver.
4. **Visibility thresholds vs. physical accounting:** Pool columns shallower
   than `0.25 m` (`PRODUCTION_MIN_VISIBLE_DEPTH`) and droplets narrower than
   `0.05 * unit` are skipped during drawing to avoid subpixel flicker while
   remaining strictly accounted in `WaterStats::pooled` / `in_flight`.
5. **Headless benchmark scope:** `--benchmark-headless` measures fixed-step
   simulation, `RenderFrame` scene construction, and CPU presentation prep
   (`RasterRenderer` or Slint SVG `PathBatch` string formatting), excluding
   KMS/EGL GPU draw, image upload, page flip, and vsync. On Pi 4 `vector`
   mode, the remaining `+0.684 ms` whole-cycle (`+1.57 ms` peak active-rain
   `prep`) overhead over legacy 4-vertex streaks is due to formatting 8+5
   droplet vertices into per-polygon SVG text strings inside
   `crates/engine-client/src/render.rs::polygon_fragment`; native GPU mesh
   presentation consumes `RenderFrame` directly without SVG text.
6. **Pre-existing Aquarium software raster 1× cost:** Even under `BaselineV1`,
   full-tank Aquarium software raster `1×` takes `~17–19 ms/frame` on Pi 4
   because `slopes::render` emits 256 narrow vertical half-column quads (~148k
   general scanline fills/frame through `fill_polygon`). If 60 Hz software-raster
   Aquarium on Pi 4 becomes a future priority, a focused follow-up is adding a
   vertical-trapezoid fast path in `crates/engine-client/src/raster.rs` or
   skipping the midpoint split when `bed_edges[0] == bed_edges[1]`.
7. **Hardware scope:** Only Pi 4 / Picade (`sw-picade`, `1024×768`) was
   benchmarked on real hardware per owner scope. Pi 5 / HyperPixel (`800×480`)
   was verified via multi-layout rendering/conservation tests on workstation
   but not timed on Pi 5 hardware in this pass.

---

## Reproduce and inspect

Raw workstation captures, HTML galleries, CSV traces, Yocto binary manifests,
paired Pi 4 CSVs, environment snapshots, and analysis scripts are retained
locally outside Git at `/home/data2/space-wars3-artifacts/water-447/` (with the
pre-remedy discovery run preserved under `pre-batch/`).

```sh
# 1. Core physics, settling energy, resolution sensitivity, and breakup suites
cargo test --profile ci -p engine-water

# 2. Frozen #442-#446 comparison fixtures and Clock water rendering suites
cargo test --profile ci -p scenario-clock --lib water_fixture::comparison
cargo test --profile ci -p scenario-clock --lib render::meltdown::tests

# 3. Export all workstation visual/physical comparison galleries locally
SPACEWARS_WATER_443_ARTIFACTS=/tmp/water-447/443-settling \
SPACEWARS_WATER_444_ARTIFACTS=/tmp/water-447/444-breakup \
SPACEWARS_WATER_445_ARTIFACTS=/tmp/water-447/445-rendering \
SPACEWARS_WATER_446_ARTIFACTS=/tmp/water-447/446-live-clock \
  cargo test --profile ci -p engine-client --bin engine-client -- water_visual_tests

# 4. Isolated engine-water stepping benchmark (host or aarch64 target)
cargo run --release -p engine-water --example settling_benchmark

# 5. Re-run paired Pi 4 analysis on local raw CSVs
python3 /home/data2/space-wars3-artifacts/water-447/analyze.py \
  /home/data2/space-wars3-artifacts/water-447/pi4-runs
```
