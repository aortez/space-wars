//! Discover load-bearing faces after a shock leaves a stepped bearing or
//! several lips on the same side of the crater.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

// Match the bounds of the ordinary overhang survey. A cell is a
// candidate when there is air below within one roof thickness. Trace
// all face-connected candidates, including both sides of a notch.
const DEPTH: i32 = 8;
const WIDTH: usize = 64;

pub(super) fn trace(field: &Terrain, seed: CellCoord) -> Option<Span> {
    let p = field.cell_center(seed);
    let up = if p.x.abs() > p.y.abs() {
        CellCoord::new(p.x.signum() as i32, 0)
    } else {
        CellCoord::new(0, p.y.signum() as i32)
    };
    let across = CellCoord::new(up.y, -up.x);
    let along = |c: CellCoord| c.x * across.x + c.y * across.y;
    let level = |c: CellCoord| c.x * up.x + c.y * up.y;
    let offset = |c: CellCoord, a: i32, b: i32| {
        CellCoord::new(c.x + a * across.x + b * up.x, c.y + a * across.y + b * up.y)
    };
    let solid = |c| field.cell(c).map(|v| v.material != MaterialId::VOID);
    let hanging = |c| {
        for d in 1..=DEPTH {
            if !solid(offset(c, 0, -d))? {
                return Some(true);
            }
        }
        Some(false)
    };
    if !solid(seed)? || !hanging(seed)? {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut columns = BTreeMap::<i32, Vec<CellCoord>>::new();
    let mut stack = vec![seed];
    let mut contacts = vec![];
    while let Some(c) = stack.pop() {
        if !seen.insert((c.x, c.y)) {
            continue;
        }
        let col = columns.entry(along(c)).or_default();
        col.push(c);
        if col.len() > DEPTH as usize || columns.len() > WIDTH {
            return None;
        }
        for (x, y) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let adj = offset(c, x, y);
            if !solid(adj)? {
                continue;
            }
            if hanging(adj)? {
                stack.push(adj);
            } else if x == 0 {
                // Truncated column. Never cut an unmodelled vertical attachment.
                return None;
            } else {
                contacts.push((along(c), x));
            }
        }
    }
    if columns.len() < 2 || contacts.is_empty() {
        return None;
    }
    let left = *columns.first_key_value()?.0;
    let right = *columns.last_key_value()?.0;
    let has_left = contacts.contains(&(left, -1));
    let has_right = contacts.contains(&(right, 1));
    // Every edge back to the planet must be covered by an end joint.
    if contacts
        .iter()
        .any(|&at| at != (left, -1) && at != (right, 1))
    {
        return None;
    }
    let mut columns: Vec<_> = columns.into_values().collect();
    for col in &mut columns {
        col.sort_by_key(|&c| level(c));
    }
    let step = if has_left {
        across
    } else {
        columns.reverse();
        CellCoord::new(-across.x, -across.y)
    };
    Some(Span {
        columns,
        step,
        up: Vec2::new(up.x as f32, up.y as f32),
        bridge: has_left && has_right,
    })
}
