//! Water held under an exposed polar column is shared by its soil roots.
//! Only intake beyond the ordinary climate and shoreline supply is finite.
use super::*;
use planetary_water::live::SOIL_DEPTH;

// A plant water unit uses one litre per metre of out-of-plane depth.
const UNIT_M2: f64 = 0.001;

#[derive(Clone, Copy)]
pub(super) struct Moisture {
    planet: usize,
    column: usize,
    units: u64,
    pub saturation: u16,
}

pub(super) fn at(world: &SpacewarsState, planet: usize, cell: CellCoord) -> Option<Moisture> {
    let water = world.planetary_water.as_ref()?;
    if water.world.ledger().soil_volume <= 0. {
        return None;
    }
    let slot = water.slots.iter().find(|s| s.planet_index == planet)?;
    let field = &world.terrain.planets.get(&planet)?.field;
    if field.cell(cell)?.material != SOIL.id {
        return None;
    }
    let local = field.cell_center(cell);
    let pool = &water.world.planets()[slot.water_index];
    let column = pool.angle_to_column(libm::atan2(f64::from(local.y), f64::from(local.x)));
    let stored = pool.soil_water(column);
    let radius = pool.bed_radii()[column];
    // The bed is two cells deep. Exclude deeper seams under a new crust.
    if stored <= 0. || (radius - f64::from(local.length())).abs() > 2. {
        return None;
    }
    let capacity = radius * pool.dtheta() * SOIL_DEPTH;
    Some(Moisture {
        planet: slot.water_index,
        column,
        units: (stored / UNIT_M2).floor() as u64,
        saturation: (1000. * stored / capacity).round().min(1000.) as u16,
    })
}

impl Moisture {
    // Compute the integer offer at the same precision as the plant ledger.
    // If another root has claimed part of the supply, stop one thousandth
    // below the first fraction that would spend an unavailable unit.
    pub fn supply(self, rate: u64, water: u16, reserved: u64) -> u16 {
        let base = rate * u64::from(water) / 1000;
        let available = self.units.saturating_sub(reserved);
        let boosted = (water + self.saturation).min(1000);
        let wanted = rate * u64::from(boosted) / 1000 - base;
        if wanted == 0 || available == 0 {
            water
        } else if wanted <= available {
            boosted
        } else {
            (((base + available + 1) * 1000 - 1) / rate) as u16
        }
    }
}

struct Claim {
    tissue: u64,
    source: Moisture,
    base: u64,
    reserved: u64,
}

#[derive(Default)]
pub(super) struct Claims(Vec<Claim>);

impl Claims {
    // Reserve in stable tissue order. This lets multiple roots see the same
    // moisture without offering the last unit more than once.
    pub fn offer(&mut self, source: Moisture, tissue: u64, rate: u64, water: u16) -> u16 {
        let reserved: u64 = self
            .0
            .iter()
            .filter(|c| c.source.planet == source.planet && c.source.column == source.column)
            .map(|c| c.reserved)
            .sum();
        let base = rate * u64::from(water) / 1000;
        let supply = source.supply(rate, water, reserved);
        let extra = rate * u64::from(supply) / 1000 - base;
        if extra == 0 {
            return water;
        }
        self.0.push(Claim {
            tissue,
            source,
            base,
            reserved: extra,
        });
        supply
    }

    pub fn settle(self, world: &mut SpacewarsState, ledger: &plants::Ledger) {
        for c in self.0 {
            let Some(contact) = ledger.roots.get(&c.tissue) else {
                continue;
            };
            let taken = contact.accepted[1].saturating_sub(c.base);
            debug_assert!(taken <= c.reserved);
            if taken > 0 {
                let water = world.planetary_water.as_mut().expect("sampled water");
                water
                    .world
                    .transpire(c.source.planet, c.source.column, taken as f64 * UNIT_M2)
                    .expect("same surface throughout the physiology tick");
            }
        }
    }
}

#[test]
fn roots_share_a_finite_offer_but_only_accepted_extras_are_charged() {
    let mut game = SurfaceSortieScenario::init_material_match(94);
    game.enable_seeded_planet_water(94);
    let pool = game.world.planetary_water_mut().unwrap();
    let col = pool.planets()[0]
        .volumes()
        .iter()
        .position(|&v| v == 0.)
        .unwrap();
    pool.set_soil_columns(0, &[col]).unwrap();
    pool.add_column_volume(0, col, 4. * UNIT_M2).unwrap();
    pool.infiltrate(0, 1., 1.).unwrap();
    let source = Moisture {
        planet: 0,
        column: col,
        units: 4,
        saturation: 1000,
    };
    let mut claims = Claims::default();
    // Three units of background water per root, then three extras for
    // the first root, one for the second, and none for the third.
    let offers = [1, 2, 3].map(|id| 6 * u64::from(claims.offer(source, id, 6, 500)) / 1000);
    assert_eq!(offers, [6, 4, 3]);
    let mut ledger = plants::Ledger::default();
    for (id, offered, accepted) in [(1, 6, 4), (2, 4, 2)] {
        ledger.roots.insert(
            id,
            plants::ContactIntake {
                eligible: true,
                offered: [0, offered, 0],
                accepted: [0, accepted, 0],
                overflow: [0, offered - accepted, 0],
                zero: [None; 2],
            },
        );
    }
    claims.settle(&mut game.world, &ledger);
    let water = game.world.planetary_water().unwrap();
    assert_eq!(water.planets()[0].soil_water(col), 3. * UNIT_M2);
    assert_eq!(water.ledger().transpiration, UNIT_M2);
}
