# Spacewars From-Scratch Launch Pad Construction (`spacewars-scratch-pad`)

Opt-in Spacewars surface-sortie trial that removes the final pre-built
structure from the Tier-2 crewed orbital rescue chain: **zero pre-built
gantry**, **zero pre-staged propellant blocks**, and **zero terrain edits** on
Spacewars' rotating, destructible 60 m planet (`18 m/s²` surface gravity).

## Starting state

- Both rail sills (`LEFT_SILL`, `RIGHT_SILL`) rest unbolted on intact curved
  bedrock directly beside a natural exposed golden **`ORE`** (`MaterialId(2)`,
  hardness `180`) outcrop.
- The `130 kg` `CrawlerSled` + unliftable `135 kg` heavy booster sit parked on
  `RIGHT_SILL` (`+1.35 m`), while `LEFT_SILL` is completely bare.
- Out on bare planetary rock to the left lie four carriable modular salvage
  components (every single piece respects the suit's `2.2 kN` grip limit and
  real `18 m/s²` mass):
  - **Front gantry crib pier** (`0.57 m × 0.57 m` square symmetry, `72.0 kg`)
  - **Rear gantry crib pier** (`0.57 m × 0.57 m` square symmetry, `72.0 kg`)
  - **Cantilevered hollow steel truss deck** (`3.10 m × 0.178 m`, `72.0 kg`)
  - **Dry heavy propellant tank** (`0.56 m × 0.48 m`, `45.0 kg`)

## Physical construction and escape chain

1. **Anchor rail sills (`RB / J`, `1.0 s` each):** Bolt `LEFT_SILL` and
   `RIGHT_SILL` into surviving solid planetary bedrock.
2. **Erect & bolt front pier (`72 kg`):** Carry and lift the square crib pier
   onto `LEFT_SILL` near `x = -0.969 m` (its right face near `-0.684 m` becomes
   the physical mechanical bumper that centers the `265 kg` crawler sled over
   the exhaust throat; its `0.57 m` height also compensates for ~9 mm of real
   Rapier contact compression across the stacked sill-pier-deck assembly) and
   bolt it with a real `HULL` structural connection.
3. **Erect & bolt rear pier (`72 kg`):** Carry and lift the second square crib
   pier onto `LEFT_SILL` near `x = -2.88 m` and bolt it, leaving a `~1.34 m`
   open bay between piers.
4. **Incrementally launch & bolt the `3.10 m` alloy truss deck (`72 kg`):**
   Grip the right end of the truss girder, drag it onto `LEFT_SILL`, hop over
   the rear pier to rest the span across `y = 0.77 m`, walk it through the open
   bay, hop over the front pier onto intact rock, index its cantilevered right
   lip cleanly to the bolted front pier (`front_x - 0.85 m`, right lip flush
   beside the booster nose), release flat across both piers, and bolt it to
   both piers (`1.0 s`). Every pier and deck joint enforces real contact,
   upright/level alignment, low relative slip, and anchored underlying
   supports.
5. **Canonical ISRU rescue & orbital boarding:** Hand straight off to
   `IsruRescueLauncher` → `RendezvousLauncher` → `CrewLauncher` (zero changes
   to `engine-rapier`): excavate the `2.2 m` blast trench, airlift the `45 kg`
   tank onto the hand-built gantry, quarry natural golden `ORE` into two
   `75.0 kg` faceted mineral boulders, airlift both onto the gantry, roll the
   booster into the hand-built front pier stop, lock the sled, clamp the tank,
   press `150 kg` of ore propellant, latch the crew harness, launch into orbit,
   separate, fly microgravity EVA, board the live orbiting Spacewars starship,
   and fly away.

## Try it

```sh
# Autonomous end-to-end showcase (any manual input takes over; R restarts)
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-scratch-pad-auto

# Full manual control from tick 0
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-scratch-pad
```

### Controls

- **A / D** (left stick): walk, slide gripped hardware, gimbal-steer booster,
  or fire tangential EVA RCS.
- **Space / A**: jump, jetpack-lift hardware, or fire radial outward EVA RCS.
- **Down / S**: tap to grip or release loose piers, truss deck, tank, crawler
  sled, or ore boulders; unlatch crew harness in flight.
- **J / RB**: hold `1.0 s` grounded & steady to bolt rail sills, gantry piers,
  truss deck, sled lock, tank clamp, fuel press, or crew harness.
- **E / RT**: aim & fire mining beam (`T / Y` cycles cut width).
- **K / X**: fire main engine when harnessed and ready.
- **X / B**: board the orbiting Spacewars starship within `5 m` and `6 m/s`.
- **R**: restart the trial.
