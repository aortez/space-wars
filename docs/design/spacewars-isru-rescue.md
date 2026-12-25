# In-Situ Propellant Mining & Salvage Rescue (`spacewars-isru-rescue`)

The opt-in `spacewars-isru-rescue` and `spacewars-isru-rescue-auto` sorties
remove the last pre-staged supply shortcut from Spacewars' planetary rescue arc:
there are **zero pre-staged timber fuel blocks** on the rocky planet and the
cantilevered gantry starts **completely bare**. Instead, the canonical
`250.7 kg` armored `SpacelingAssembly` starts out on intact, unexcavated
rotating rock beside its salvaged dry `45 kg` heavy propellant tank and a
natural exposed golden **`ORE` (`MaterialId(2)`)** mineral vein, with its live
Spacewars starship orbiting overhead at `r = 148 m`.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-isru-rescue --seed 42
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-isru-rescue-auto --seed 42
```

## Physical ISRU & salvage loop

Every stage runs through Spacewars' real destructible terrain, rigid-body
contacts, structural connections, `Carry::over_ledge` jetpack transport, and
ordinary 60 Hz player controls — with zero changes to `engine-rapier`:

1. **Natural ore-site scouting & bare starting pad (`init_isru_rescue_trial`):**
   Scans the real generated `60 m` planet for a solid `ROCK` launch shelf
   adjacent to a natural exposed golden `ORE` (`MaterialId(2)`, hardness `180`)
   outcrop (`0` cells removed, `feedstock == []`, `sills == [None, None]`). The
   dry `45 kg` heavy propellant tank rests upright out on bare planetary ground
   left of `LEFT_SILL`.
2. **Anchor rail sills & excavate blast trench (`AnchorLeftSill` -> `AnchorRightSill` -> `ExcavateTrench`):**
   Bolts both cribbed rail sills dead-level into intact rock (`RB / J`, `1.0 s`
   each), then mines a `2.2 m` blast trench straight down through the `0.42 m`
   open throat (`RT / E`). Excavating plain `ROCK` (`MaterialId(1)`) clears the
   exhaust pit honestly while yielding **zero** propellant ore boulders.
3. **Salvage & jetpack-airlift the `45 kg` heavy tank (`SalvageTank`):**
   Traverses off the pad onto bare planetary rock, grips the salvaged `45 kg`
   dry tank (`Down / S`), and airlifts it (`0.81 kN <= 1.47 kN` carry limit)
   up over the `1.6 m` gantry lip onto `GANTRY_DECK` using `Carry::over_ledge`.
4. **Quarry real golden `ORE` & airlift `75 kg` ore boulders (`MineOre` -> `HaulOre`, ×2):**
   Fires the aimed `SurfaceMiningAction` laser into the natural golden `ORE`
   vein (`hardness = 180`, requiring two `100`-damage laser pulses per cell).
   Every `2` excavated `ORE` cells physically calve one real `75.0 kg` faceted
   golden-veined mineral ore boulder (`0.42 m × 0.42 m`, exact `0.075 t` mass)
   at a clear point directly above the cut. The spaceling grips each `75 kg`
   ore boulder (`1.35 kN <= 1.47 kN`) and jetpack-airlifts it onto the gantry
   deck beside the salvaged tank.
5. **Canonical heavy launch, microgravity EVA & starship boarding (`StageBehindSled` -> `Rendezvous`):**
   Hops behind the crawler sled and hands directly off to canonical
   `RendezvousLauncher` + `CrewLauncher`: rolls the `135 kg` booster sled over
   the hand-mined trench, locks the sled, slides & clamps the salvaged tank,
   presses both self-mined `75 kg` ore boulders into `150 kg` of live rocket
   propellant, latches the crew harness, waits for the orbiting starship's
   overhead window, flies a `±5°` gimbaled gravity turn to `MECO`, stage
   separates, flies microgravity EVA to a cyan hull airlock, boards the live
   Spacewars starship, and flies away.

## Manual controls

- **Anchor rail sills:** Hold **RB / J** (`1 s`) on the left tail of `LEFT_SILL`,
  then on `RIGHT_SILL` behind the crawler sled.
- **Excavate blast trench:** Stand on the right rim beside the open throat, aim
  down, hold **RT / E** (`Y / T` cycles cut width).
- **Salvage tank & airlift ore:** Grip the `45 kg` tank or a calved `75 kg`
  mineral ore boulder with **Down / S**, hold **A / Space** to jetpack-lift it
  up over the gantry ledge, settle, and tap **Down / S** to release.
- **Quarry golden ore:** Aim into the golden-olive `ORE` vein left of the pad
  (marked with a golden target dot) and hold **RT / E** (every 2 `ORE` cells
  calves a `75 kg` ore boulder).
- **Assemble, launch, EVA, and board:** Identical to
  [field rescue](spacewars-field-rescue.md) and
  [orbital rendezvous](spacewars-rendezvous.md). **R** restarts.

## Verification commands

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- surface_sortie::heavy_launch::
cargo test --locked --profile ci -p engine-client --bin engine-client -- isru_rescue_registers field_rescue_registers registry_keeps_null
```
