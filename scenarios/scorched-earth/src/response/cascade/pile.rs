//! Trace slow rock through actual upward contacts to the fixed field. Each
//! body contributes at most its own mass. An impact impulse is never weight.
use super::*;
use crate::response::stress::PointLoad;
use engine_terrain::CellCoord;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Foot {
    Rock(usize),
    Fixed(CellCoord),
}

#[derive(Clone, Copy)]
struct Seat {
    foot: Foot,
    x: f32,
}

struct Piece {
    mass: f32,
    first: f32,
    depth: usize,
    seats: Vec<Seat>,
}

impl Duel {
    pub(in crate::response) fn pile_loads(&self, world: &PhysicsWorld, loads: &mut Vec<PointLoad>) {
        let trial = self.response.as_ref().unwrap();
        let base = &self.terrain[0];
        let bodies = self
            .terrain
            .iter()
            .skip(1)
            .map(|f| f.assembly.body())
            .chain(self.loose.iter().map(|g| g.body()))
            .chain(trial.dust.packets.iter().map(|p| p.grain.body()));
        let mut index = BTreeMap::new();
        let mut pile = Vec::new();
        for body in bodies {
            let Some(pose) = world.motion(body) else {
                continue;
            };
            if pose.linear_velocity.length_squared() > 0.8 * 0.8
                || pose.angular_velocity.abs() > 0.35
            {
                continue;
            }
            let mass = world.body_mass(body).unwrap();
            index.insert(body.entity, pile.len());
            pile.push(Piece {
                mass,
                first: mass * world.center_of_mass(body).unwrap().x,
                depth: usize::MAX,
                seats: Vec::new(),
            });
        }
        if pile.is_empty() {
            return;
        }

        for id in world.collider_ids() {
            let Some(&i) = index.get(&id.entity) else {
                continue;
            };
            for c in world
                .surface_contacts(id)
                .filter(|c| c.normal.y > 0.45 && c.separation <= 0.015)
            {
                let foot = if c.collider.entity == base.id {
                    let hit = c.local_surface;
                    let Some(at) =
                        base.geometry
                            .contact_cell(&base.terrain, hit.position, hit.normal)
                    else {
                        continue;
                    };
                    Foot::Fixed(at)
                } else if let Some(&j) = index.get(&c.collider.entity) {
                    Foot::Rock(j)
                } else {
                    continue;
                };
                pile[i].seats.push(Seat {
                    foot,
                    x: c.position.x,
                });
            }
        }
        distribute(&mut pile, loads);
    }
}

fn distribute(pile: &mut [Piece], loads: &mut Vec<PointLoad>) {
    // Work up from fixed bearings, waiting for all supports when possible.
    // A direct path to the stump must not hide a longer path through rubble.
    let mut above = vec![Vec::new(); pile.len()];
    let mut pending = vec![0; pile.len()];
    let mut ready = BTreeSet::new();
    for (i, piece) in pile.iter().enumerate() {
        let mut anchored = false;
        for seat in &piece.seats {
            match seat.foot {
                Foot::Rock(j) => {
                    above[j].push(i);
                    pending[i] += 1;
                }
                Foot::Fixed(_) => anchored = true,
            }
        }
        if anchored {
            ready.insert((pending[i], i));
        }
    }
    let mut order = Vec::new();
    // In a jam, cut the fewest unresolved contacts on a grounded piece.
    // Floating components never enter this set. Rank breaks every cycle.
    while let Some((_, i)) = ready.pop_first() {
        pile[i].depth = order.len();
        order.push(i);
        for &j in &above[i] {
            if pile[j].depth != usize::MAX {
                continue;
            }
            ready.remove(&(pending[j], j));
            pending[j] -= 1;
            ready.insert((pending[j], j));
        }
    }
    for i in order.into_iter().rev() {
        let row = &pile[i];
        let supports = row.seats.iter().copied().filter(|s| match s.foot {
            Foot::Fixed(_) => true,
            Foot::Rock(j) => pile[j].depth < row.depth,
        });
        let left = supports.clone().min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        let right = supports.max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        let width = right.x - left.x;
        let mass = row.mass;
        // Reactions at the two extremes carry the combined weight
        // and moment. A tipping piece cannot pull up on its bearings.
        let right_mass = if width > 1e-5 {
            ((row.first - left.x * mass) / width).clamp(0., mass)
        } else {
            0.
        };
        for (seat, m) in [(left, mass - right_mass), (right, right_mass)] {
            if m <= 0. {
                continue;
            }
            match seat.foot {
                Foot::Rock(j) => {
                    pile[j].mass += m;
                    pile[j].first += m * seat.x;
                }
                Foot::Fixed(at) => loads.push(PointLoad {
                    at,
                    x: seat.x,
                    mass: m,
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(mass: f32, x: f32, feet: &[(Foot, f32)]) -> Piece {
        Piece {
            mass,
            first: mass * x,
            depth: usize::MAX,
            seats: feet.iter().map(|&(foot, x)| Seat { foot, x }).collect(),
        }
    }

    #[test]
    fn bridge_splits_weight_between_a_stump_and_a_stack() {
        let left = Foot::Fixed(CellCoord::new(0, 1));
        let right = Foot::Fixed(CellCoord::new(10, 0));
        let mut pile = [
            piece(10., 3., &[(left, 0.), (Foot::Rock(1), 10.)]),
            piece(2., 10., &[(right, 10.), (right, 10.)]),
        ];
        let mut loads = Vec::new();
        distribute(&mut pile, &mut loads);
        assert_eq!(loads.len(), 2);
        assert_eq!((loads[0].mass, loads[1].mass), (7., 5.));
        assert_eq!((loads[0].x, loads[1].x), (0., 10.));
    }

    #[test]
    fn only_grounded_cycles_deliver_weight_and_only_once() {
        let mut pile = [
            piece(2., 0., &[(Foot::Rock(1), 0.)]),
            piece(1., 0., &[(Foot::Rock(0), 0.)]),
            piece(9., 2., &[]),
        ];
        let mut loads = Vec::new();
        distribute(&mut pile, &mut loads);
        assert!(loads.is_empty());
        pile[1].seats.push(Seat {
            foot: Foot::Fixed(CellCoord::new(0, 0)),
            x: 0.,
        });
        distribute(&mut pile, &mut loads);
        assert_eq!(loads.len(), 1);
        assert_eq!(loads[0].mass, 3.);
    }
}
