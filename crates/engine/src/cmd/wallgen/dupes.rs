//! Two walls never stand in one another or along one another's face as the same wall (Q6909).
//! A plan's linework round a wall reads as more walls than it has: an equipment front or a counter
//! edge beside a wall pairs with the wall's own face, a sill's or a mullion strip's lines just
//! outside an outside wall pair up as a second wall, a shelf line inside a wall's body pairs with
//! one of its faces. Each of those readings runs along the wall, parallel, within one wall's
//! thickness of it, and one of its faces is a line lighter than the plan's wall pen: the wall is
//! the reading on the paired heavy faces, and the other is no wall.
//!
//! Of two parallel readings within the thinner one's thickness of each other (overlapping,
//! touching or a strip apart), running beside each other along at least half of the shorter one,
//! the shorter goes when it has a face lighter than the wall pen and is the worse reading: fewer
//! faces in the wall pen, or as many but a body no wall type is (thicker than any partition, or
//! thinner than a stud), or most of it inside the other's body. Two walls back to back, each on
//! its own heavy faces, stay two. Pieces shorter than [`MIN_LEN_IN`] (a jamb, a door frame's
//! bit) are left to the jamb rules. A plan with no pens known (a drawing with every line by
//! layer) is left as read.

use super::{PlanWall, WallGrid};

/// Readings shorter than this, inches, are left alone (jambs, frame bits).
const MIN_LEN_IN: f64 = 24.0;
/// The two run beside each other along at least this share of the shorter.
const ALONG_SHARE: f64 = 0.5;
/// One inside the other's body along at least this share of the shorter: the same wall read twice.
const INSIDE_SHARE: f64 = 0.75;
/// Bodies overlapping across by more than this, inches, stand in one another.
const OVERLAP_IN: f64 = 0.5;
/// Directions within this sine run the same way.
const PARALLEL_SIN: f64 = 0.02;
/// A wall type's body: a stud partition's at least, a thick masonry wall's at most, inches.
const TYPICAL_IN: (f64, f64) = (3.5, 12.25);
/// Walls weighed at most (hostile drawings): more and nothing is dropped.
const MAX_WALLS: usize = 20_000;
/// Wall comparisons at most, all told.
const MAX_COMPARED: usize = 20_000_000;

/// Drops the readings of `walls` that run along another as described in the module. `pen`: the
/// plan's wall pen (hundredths of a millimetre). `kept`: walls never dropped (a wall type's
/// thickness, a type mark, a poché; by index). `k`: drawing units an inch. Returns how many went
/// and their length.
pub(super) fn drop_duplicates(walls: &mut Vec<PlanWall>, pen: u16, kept: &[bool], k: f64) -> (usize, f64) {
    let n = walls.len();
    if !(2..=MAX_WALLS).contains(&n) || pen == 0 || !(k.is_finite() && k > 0.0) {
        return (0, 0.0);
    }
    let heavy = |w: &PlanWall| w.faces.iter().filter(|p| **p >= pen).count();
    let typical = |w: &PlanWall| w.thickness >= TYPICAL_IN.0 * k && w.thickness <= TYPICAL_IN.1 * k;
    let read = |w: &PlanWall| w.faces.iter().all(|p| *p > 0) && w.edit.is_none() && w.basis.is_none() && w.thickness.is_finite();
    // The better readings first: more heavy faces, a wall type's body, longer.
    let mut order: Vec<usize> = (0..n).filter(|&i| walls.get(i).is_some_and(|w| read(w) && w.a.dist(w.b) > 1e-9)).collect();
    order.sort_by(|&i, &j| {
        let (Some(a), Some(b)) = (walls.get(i), walls.get(j)) else { return std::cmp::Ordering::Equal };
        heavy(b).cmp(&heavy(a)).then(typical(b).cmp(&typical(a))).then(b.a.dist(b.b).total_cmp(&a.a.dist(a.b))).then(i.cmp(&j))
    });
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    let grid = WallGrid::build(walls, (2.0 * max_thick).max(12.0 * k));
    let mut gone = vec![false; n];
    let mut compared = 0usize;
    for &i in &order {
        if gone.get(i).copied().unwrap_or(true) {
            continue;
        }
        let Some(a) = walls.get(i) else { continue };
        let la = a.a.dist(a.b);
        let u = (a.b - a.a) * (1.0 / la);
        let nrm = u.perp();
        let steps = (la / grid_cell(max_thick, k)).ceil().clamp(0.0, 4096.0) as usize;
        let mut near: Vec<usize> = Vec::new();
        for s in 0..=steps {
            near.extend_from_slice(grid.at(a.a + u * (s as f64 * grid_cell(max_thick, k)).min(la)));
        }
        near.sort_unstable();
        near.dedup();
        for j in near {
            compared += 1;
            if compared > MAX_COMPARED {
                return (0, 0.0);
            }
            if j == i || gone.get(j).copied().unwrap_or(true) || kept.get(j).copied().unwrap_or(false) {
                continue;
            }
            let Some(b) = walls.get(j) else { continue };
            let lb = b.a.dist(b.b);
            if !read(b) || lb < MIN_LEN_IN * k || lb > la || !b.faces.iter().any(|p| *p < pen) {
                continue;
            }
            let ub = (b.b - b.a) * (1.0 / lb);
            if u.cross(ub).abs() > PARALLEL_SIN {
                continue;
            }
            let across = nrm.dot(b.a.mid(b.b) - a.a).abs();
            let gap = across - 0.5 * (a.thickness + b.thickness);
            // NaN (hostile numbers) is never near.
            if gap.is_nan() || gap > a.thickness.min(b.thickness) {
                continue;
            }
            let (s0, s1) = (u.dot(b.a - a.a), u.dot(b.b - a.a));
            let along = s0.max(s1).min(la) - s0.min(s1).max(0.0);
            if along < ALONG_SHARE * lb {
                continue;
            }
            let (ha, hb) = (heavy(a), heavy(b));
            let worse = hb < ha || (hb == ha && typical(a) && !typical(b)) || (gap < -OVERLAP_IN * k && hb <= ha && along >= INSIDE_SHARE * lb);
            if worse && let Some(g) = gone.get_mut(j) {
                *g = true;
            }
        }
    }
    let mut dropped = (0usize, 0.0f64);
    let mut idx = 0usize;
    walls.retain(|w| {
        let g = gone.get(idx).copied().unwrap_or(false);
        idx += 1;
        if g {
            dropped.0 += 1;
            dropped.1 += w.a.dist(w.b);
        }
        !g
    });
    dropped
}

/// The grid's cell: twice the thickest wall, a foot at least.
fn grid_cell(max_thick: f64, k: f64) -> f64 {
    (2.0 * max_thick).max(12.0 * k).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn w(a: (f64, f64), b: (f64, f64), t: f64, faces: [u16; 2]) -> PlanWall {
        PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: t,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces,
            fit: None,
        }
    }

    /// A 20' outside wall cut in 0.35 mm with a 5" strip of sill linework just outside it (its
    /// own face and a 0.09 mm line), a 16" reading inside it between its heavy face and a shelf
    /// line, and a reading in its body; then a demising wall back to back with another, each on
    /// heavy faces. Drawing units are inches.
    #[test]
    fn readings_along_a_wall_on_lighter_lines_are_no_second_wall() {
        let mut walls = vec![
            w((0.0, 0.0), (240.0, 0.0), 8.0, [35, 35]),
            // The strip outside: its inner face is the wall's outer face.
            w((10.0, -6.5), (230.0, -6.5), 5.0, [9, 35]),
            // Equipment front 16" deep against the inside face.
            w((40.0, 12.0), (120.0, 12.0), 16.0, [35, 15]),
            // A reading inside the wall's body (its face and a layer line).
            w((60.0, 1.0), (200.0, 1.0), 6.0, [35, 9]),
            // Two walls back to back, both on heavy faces.
            w((0.0, 100.0), (240.0, 100.0), 6.0, [35, 35]),
            w((0.0, 106.0), (240.0, 106.0), 6.0, [35, 35]),
            // A short piece (a jamb's bit) left alone.
            w((100.0, -5.0), (110.0, -5.0), 4.0, [9, 35]),
        ];
        let n = walls.len();
        let (dropped, len) = drop_duplicates(&mut walls, 35, &vec![false; n], 1.0);
        assert_eq!(dropped, 3, "{walls:?}");
        assert!((len - (220.0 + 80.0 + 140.0)).abs() < 1e-6, "{len}");
        assert_eq!(walls.len(), 4);
        assert!(walls.iter().any(|x| x.a == Vec2::new(0.0, 106.0)) && walls.iter().any(|x| x.a == Vec2::new(0.0, 100.0)));
        assert!(walls.iter().any(|x| x.a == Vec2::new(100.0, -5.0)));
    }

    #[test]
    fn kept_and_unpenned_and_far_readings_stay() {
        let base = || {
            vec![
                w((0.0, 0.0), (240.0, 0.0), 8.0, [35, 35]),
                w((10.0, -6.5), (230.0, -6.5), 5.0, [9, 35]),
                // A wall a room away, parallel.
                w((0.0, 120.0), (240.0, 120.0), 4.0, [9, 9]),
                // Across the wall, not along it.
                w((100.0, 4.0), (100.0, 80.0), 5.0, [15, 15]),
            ]
        };
        let n = base().len();
        let mut x = base();
        assert_eq!(drop_duplicates(&mut x, 35, &vec![false; n], 1.0).0, 1);
        // Kept by the caller.
        let mut x = base();
        assert_eq!(drop_duplicates(&mut x, 35, &[false, true, false, false], 1.0).0, 0);
        // No pen known, or no pens on the faces.
        let mut x = base();
        assert_eq!(drop_duplicates(&mut x, 0, &vec![false; n], 1.0).0, 0);
        let mut x: Vec<PlanWall> = base()
            .into_iter()
            .map(|mut w| {
                w.faces = [0, 0];
                w
            })
            .collect();
        assert_eq!(drop_duplicates(&mut x, 35, &vec![false; n], 1.0).0, 0);
        // Hostile scales and thicknesses.
        let mut x = base();
        assert_eq!(drop_duplicates(&mut x, 35, &vec![false; n], f64::NAN).0, 0);
        let mut x = base();
        if let Some(w) = x.get_mut(1) {
            w.thickness = f64::NAN;
        }
        assert_eq!(drop_duplicates(&mut x, 35, &vec![false; n], 1.0).0, 0);
    }
}
