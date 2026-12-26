# Field-engineered planetary rescue (`spacewars-field-rescue`)

The opt-in `spacewars-field-rescue` and `spacewars-field-rescue-auto` sorties
close the last pre-staged shortcut in Spacewars' ground-to-orbit arc: instead
of starting on a pre-carved blast trench with pre-bolted launch rails, the
canonical `250.7 kg` armored `SpacelingAssembly` starts stranded on **intact,
unexcavated rotating planetary rock** (`0` cells removed) with unanchored
cribbed rail sills and its live Spacewars starship orbiting overhead at
`r = 148 m`.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-field-rescue --seed 42
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-field-rescue-auto --seed 42
```

## Physical field-engineering loop

Every step runs through real Spacewars destructible terrain, rigid-body
contacts, structural connections, and ordinary 60 Hz player controls:

1. **Intact rock & cribbed unbolted sills:** `LEFT_SILL` (carrying the
   cantilevered gantry, dry `45 kg` heavy tank, and two `75 kg` timber blocks)
   and `RIGHT_SILL` (carrying the parked `130 kg` steel `CrawlerSled` + dry
   `135 kg` heavy booster at `+1.35 m`, leaving a clear standing rim beside the
   `0.42 m` blast throat) rest dead-level on the curved `60 m` planet via real
   wide-span compound timber cribbing shoes — unbolted (`sills == [None, None]`)
   and refusing `HeavyLaunchPad::pad_intact` until anchored.
2. **Structural rock anchoring (`AnchorLeftSill` -> `AnchorRightSill`):**
   Before mining, the pilot anchors both rail sills dead-level onto intact rock:
   holding `RB / J` for `1.0 s` while grounded and steady on each unbolted rail
   sill drives a real `HULL` structural `ConnectionSpec` into the rotating
   planet's rock body — checking live `material_ground_ray_excluding` rock
   support beneath both the structural footing and the pilot's boots so an
   over-mined bank honestly refuses anchoring.
3. **Autonomous & manual blast-trench excavation (`ExcavateTrench`):**
   With both abutments bolted level to the rock banks, the pilot steps onto the
   `RIGHT_SILL` rim beside the open `0.42 m` throat and fires its real aimed
   `SurfaceMiningAction` laser straight down into the rotating planet's rock —
   carving a narrow `radius = 0` single-cell throat down to `1.25 m` so neither
   rock abutment is undermined, then cycling (`Y / T`) to `radius = 1` to open
   the deep blast chamber until a real read-only
   `PhysicsWorld::current_cuboid_is_clear` check confirms `>= 2.0 m` clear
   heavy exhaust clearance (`trench_clear == true`, `trench_depth >= 2.15 m`).
4. **Canonical heavy launch, EVA, and starship boarding (`Rendezvous`):**
   Once both rail sills are bolted into solid rock and the hand-excavated
   trench is clear, `FieldRescueLauncher` stages behind the crawler sled and
   hands straight over to canonical `RendezvousLauncher` + `CrewLauncher`
   (rolling the sled over the newly dug pit, locking, clamping and pressing
   `150 kg` fuel, latching the crew harness, waiting for the orbiting
   starship's overhead window, flying the `±5°` gimbaled gravity turn to `MECO`,
   stage separating in microgravity, flying suit-RCS EVA to either cyan hull
   airlock, boarding the starship, and flying away).

## Manual controls

- **Anchor rail sills:** Hold **RB / J** for `1 s` on the open left tail of
  `LEFT_SILL`, then jetpack over the gantry to `RIGHT_SILL` behind the sled and
  hold **RB / J** for `1 s`.
- **Excavate pit:** Step onto the right rail rim beside the open throat, aim
  down with arrows / right stick, hold **RT / E** to mine (`Y / T` cycles cut
  width between single-cell throat and `radius = 1` deep chamber).
- **Assemble, launch, EVA, and board:** Identical to
  [orbital rendezvous](spacewars-rendezvous.md) (**S / Down** grip/unlatch,
  **RB / J** lock/clamp/press/harness, **X / K** ignite, **A / D** + **Space**
  EVA RCS, **B / X** board starship). **R** restarts.

## Verification commands

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- surface_sortie::heavy_launch::
cargo test --locked --profile ci -p engine-client --bin engine-client -- field_rescue_registers registry_keeps_null
```
