# Spacewars Field Foundry & In-Situ Hardware Fabrication (`spacewars-foundry`)

Opt-in Spacewars surface-sortie trial that removes **every** pre-existing
gantry part and dry propellant vessel from the Tier-2 orbital rescue chain,
laying the reusable `FieldFoundry` foundation for a future **"Spaceling
Planetary"** start option in Spacewars.

## Starting state

- Intact rotating 60 m planetary rock (`removed_cells == 0`), **zero**
  pre-built gantry parts (`GANTRY_PIER`, `GANTRY_PIER_REAR`, and `GANTRY_DECK`
  do not exist in the physics world), **zero** dry propellant tank
  (`HEAVY_TANK` does not exist), and **zero** pre-staged propellant blocks.
- Only the stranded unbolted rail sills, the unliftable `265 kg` crawler sled
  + dry heavy booster, and an unbolted **Field Foundry** hearth sit beside a
  natural exposed golden **`ORE`** (`MaterialId(2)`, hardness `180`) vein.

## Physically honest fabrication & escape chain

1. **Bedrock anchoring (`RB / J`, `1.0 s` each):** Anchor the Field Foundry
   hearth (`x = -5.50 m`) and both rail sills into surviving solid planetary
   bedrock (`HULL` structural connections). Cratering bedrock beneath the
   foundry snaps its footing via canonical terrain release and halts smelting.
2. **Quarry → Smelt → Erect (strict mass conservation):**
   - Aim the surgical mining beam (`RT / E`, `radius = 0`) into exposed golden
     `ORE` (`x <= -7.5 m`) to calve real `75.0 kg` faceted mineral ore boulders
     (`2` ore cells per boulder).
   - Carry each `75.0 kg` boulder onto the foundry hearth, step clear onto
     `LEFT_SILL` (`current_cuboid_is_clear` verifies the casting bed is
     unobstructed), and hold `RB / J` for `1.5 s` (drawing real induction power
     from the suit's unified energy pool) to consume the `75.0 kg` ore boulder
     and pour a real physical rigid body (`output_mass <= input_mass`,
     remainder slag):
     1. **Front Crib Pier** (`72.0 kg`, `0.57 × 0.57 m`) → carry onto `LEFT_SILL` and bolt (`-0.97 m`)
     2. **Rear Crib Pier** (`72.0 kg`, `0.57 × 0.57 m`) → carry onto `LEFT_SILL` and bolt (`-2.88 m`)
     3. **Alloy Truss Deck** (`72.0 kg`, `3.10 × 0.178 m`) → incrementally launch across both hand-forged piers and bolt
     4. **Heavy Propellant Tank** (`45.0 kg`, `0.56 × 0.48 m`) → cast upright onto the foundry hearth
3. **Canonical ISRU rescue & orbital boarding:** Hand straight off to
   `IsruRescueLauncher` → `RendezvousLauncher` → `CrewLauncher` (zero changes
   to `engine-rapier`): dig the `2.2 m` blast trench, airlift the freshly cast
   `45 kg` tank onto the hand-forged truss gantry, quarry **2 more** `75.0 kg`
   golden `ORE` boulders (`6` boulders / `450 kg` of planet quarried in total),
   press `150 kg` of live propellant, latch the crew harness, launch into orbit,
   separate, fly microgravity EVA, board the live orbiting Spacewars starship,
   and fly away.

## Try it

```sh
# Autonomous end-to-end showcase (any manual input takes over; R restarts)
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-foundry-auto

# Full manual control from tick 0
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-foundry
```

### Controls

- **A / D** (left stick): walk, slide gripped hardware, gimbal-steer booster,
  or fire tangential EVA RCS.
- **Space / A**: jump, jetpack-lift hardware, or fire radial outward EVA RCS.
- **Down / S**: tap to grip or release ore boulders, cast piers, truss deck,
  tank, or crawler sled; unlatch crew harness in flight.
- **J / RB**: hold `1.0 s` grounded & steady to bolt the foundry, rail sills,
  gantry piers, truss deck, sled lock, tank clamp, fuel press, or crew harness;
  hold `1.5 s` beside the anchored foundry with a `75 kg` ore boulder staged on
  the hearth to smelt and cast the next hardware mold.
- **E / RT**: aim & fire mining beam (`T / Y` cycles cut width).
- **K / X**: fire main engine when harnessed and ready.
- **X / B**: board the orbiting Spacewars starship within `5 m` and `8 m/s`.
- **R**: restart the trial.
