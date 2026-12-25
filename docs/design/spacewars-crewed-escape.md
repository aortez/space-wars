# Crewed planetary escape

The opt-in `spacewars-crewed-escape` and `spacewars-crewed-escape-auto`
sorties extend [uncrewed planetary escape](spacewars-escape.md) to Tier-2
crewed spaceflight: the canonical, unmodified `250.7 kg` armored
`SpacelingAssembly` rolls an unliftable heavy booster into position on a
steel crawler sled, mounts and fuels a heavy propellant tank from two
standard `75 kg` workshop timber blocks, climbs onto the tank's crew deck,
latches a structural harness, and rides off Spacewars' rotating 60 m planet
into hyperbolic space.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-crewed-escape --seed 42
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-crewed-escape-auto --seed 42
```

## Why a Tier-2 heavy booster and crawler sled are required

Every body obeys Spacewars' world scale (`1 m`, `1 t`, `1 s`, `18 m/s²`
surface gravity on the 60 m rotating planet) with zero mass overrides and
zero ship-swap shortcuts:

- **Unmodified armored spaceling:** The canonical `SpacelingAssembly` weighs
  `250.7 kg` (`0.2507 t`, ~`4.51 kN` on the 60 m surface) — an armored EVA
  hardsuit with an integrated `2.2 kN` powered-grip ceiling and jetpack.
  The Tier-1 `1.8 kN` salvaged thruster cannot even lift the pilot off the
  pad (`TWR = 0.40`).
- **Heavy booster (`ThrusterSpec::HEAVY`):** `135.0 kg` dry (`2.43 kN`
  weight on the surface, exceeding the `2.2 kN` hand-grip limit so the
  spaceling physically cannot hoist it), producing `14.4 kN` thrust (`8×`
  Tier-1) through a `±5°` (`0.087 rad`) mechanical nozzle gimbal that
  accepts real pilot `A/D` steering on top of mechanical rate damping.
- **Steel crawler sled (`CrawlerSled`):** A `130.0 kg` open-throat steel
  frame riding on curved low-friction steel ski runners (`μ = 0.10`) over
  pegged timber rails. Because the `135 kg` booster cannot be lifted by
  hand, the pilot grips the sled's waist-height push handle and rolls the
  loaded booster horizontally across the rails until its nozzle clears the
  `2.0 m` excavated exhaust trench, then locks the sled to the pad.
- **Heavy tank & crew deck (`TankSpec::HEAVY`):** `45.0 kg` dry (`0.81 kN`
  — slideable across the cantilevered gantry deck by hand while empty),
  holding `150.0 kg` of pressed propellant (`2 × 75.0 kg` standard
  `0.5 m × 0.5 m` workshop timber blocks -> `195.0 kg` / `3.51 kN` wet,
  unliftable once fueled). Burns at `50.0 kg/s` (`v_e = 288 m/s`, `1.50 s`
  per block, `3.00 s` full) and carries a `0.56 m` wide top crew deck.
- **Structural crew harness (`SpacelingAssembly::attach_harness`):** Bolting
  the pilot onto the tank top deck creates a real Rapier `FixedJoint`
  carrying the full `250.7 kg` body mass, inertia, and gravity through
  boost and coast. While latched, on-foot boot traction and uprighting
  velocity overrides stand down cleanly without disabling physics.
- **Dead-man ignition interlock (`CrewedFlight`):** Ignition requires an
  intact pad, locked sled, clear `2.0 m` exhaust shaft, clamped fueled tank,
  and latched pilot harness. Unlatching the harness mid-burn (`S` / D-pad
  Down) or severing the tank clamp immediately shuts the valve and preserves
  remaining propellant.

## Mass budget and measured flight regimes

Total liftoff mass with two `75 kg` blocks is `580.7 kg` (`135 kg` booster
+ `45 kg` tank + `150 kg` propellant + `250.7 kg` armored spaceling) ->
`430.7 kg` burnout mass (`TWR₀ = 1.38`, ideal `Δv = 86.0 m/s`).

| Configuration | Liftoff -> burnout mass | Burn time | Outcome on rotating 60 m planet (seed 42) |
| --- | ---: | ---: | --- |
| Dry tank (`0 kg` fuel) | `430.7 -> 430.7 kg` | `0.00 s` | Refuses ignition (`!ready`), stays grounded |
| 1 block (`75 kg` fuel) | `505.7 -> 430.7 kg` | `1.50 s` | Crewed suborbital arc (`> 25 m` apogee, `E < 0`, falls back) |
| 2 blocks (`150 kg` fuel) | `580.7 -> 430.7 kg` | `3.00 s` | **Crewed planetary escape:** burnout `h = 56.94 m`, `v = 48.92 m/s` (`v_esc = 33.46 m/s`, `E = +637.1 J/kg`); coasts past `> 120 m` with the `250.7 kg` spaceling strapped in |

## Working the heavy launch complex

1. Start on the right rail beside the staged `CrawlerSled` carrying the
   `135 kg` heavy booster. Tap **S** or **D-pad Down** at the waist-height
   handle to grip the sled, walk left to roll the booster centered over the
   excavated exhaust trench, tap **S** / **Down** to release, and hold
   **J** or **RB** for one second to lock the sled to the pad.
2. Jump left onto the cantilevered gantry deck with **Space** or **pad A**.
3. Tap **S** / **Down** to grip the dry `45 kg` heavy tank, slide it flush
   against the sled's alignment stop above the booster nose, release, let it
   settle, and hold **J** / **RB** to clamp it onto the booster.
4. Walk left to the two `75 kg` workshop blocks on the gantry deck. Grip a
   block (**S** / **Down**), drag it beside the clamped tank, release, and
   stand facing the tank with an empty hand while holding **J** / **RB** to
   press the block into live propellant mass (`45 -> 120 -> 195 kg`). Load
   one block for a crewed suborbital flight or both blocks for escape.
5. Hop up onto the tank's top crew deck (**Space** / **pad A**), settle
   centered, and hold **J** / **RB** to latch the crew harness.
6. Hold **K** or **pad X** through burnout to launch. Steer the `±5°`
   nozzle gimbal during burn with **A / D** (or left stick). Tap **S** or
   **D-pad Down** mid-flight to unlatch the harness and bail out (cutting
   thrust immediately). **R** restarts.

## Autonomous `CrewLauncher` and seamless handoff

`spacewars-crewed-escape-auto` drives the exact same pad through the
canonical closed-loop `CrewLauncher` controller
(`crates/engine-rapier/src/spaceling/shelter/crew_launch.rs`) using only
ordinary 60 Hz walk, jump/jetpack, grip, tool, and valve actions:

- Completes the full assembly, fueling, boarding, harness latching, and
  burnout escape sequence autonomously (~`29.3 s` on seed 42).
- `CrewLauncher::resume` picks up cleanly from any partial manual state and
  halts safely (`CrewLaunchStage::Stopped`) if a sill is cratered or the
  exhaust trench is obstructed.
- Any human movement, grip, tool, valve, or mining input takes immediate
  manual command (including manual `A/D` gimbal steering or `S` bailout);
  **R** restarts the autonomous run.

For the next stage — launching into an orbital gravity turn, separating in
microgravity, flying an EVA approach, and boarding a live orbiting Spacewars
starship — see [orbital rendezvous and zero-g EVA](spacewars-rendezvous.md).

## Verification commands

```sh
cargo test --locked --profile ci -p engine-rapier --lib thruster::
cargo test --locked --profile ci -p engine-rapier --lib spaceling::joinery::heavy_launch::
cargo test --locked --profile ci -p engine-rapier --lib spaceling::shelter::crew_launch::
cargo test --locked --profile ci -p scenario-spacewars --lib surface_sortie::heavy_launch::
cargo test --locked --profile ci -p engine-client --bin engine-client client_scenarios::
```
