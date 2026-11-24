//! A ceiling's own zone (Q6784). The reflected ceiling plan draws each ceiling zone apart: a
//! lay-in corridor with a gypsum ceiling over its elevator landing is two ceilings, and a ceiling
//! split out of a room's (by hand, or a zone the plan draws inside an area it traced on the walls)
//! takes its area out of the room's. So a built ceiling's quantities come from its zone: its
//! outline (its faces merged: a built ceiling is triangles) less every other ceiling or soffit of
//! its level over part of it that is the smaller one (a zone inside it; of two drawn the same, the
//! first built keeps it). The wall angle of a lay-in zone runs along its edges that meet the walls
//! (its room's outline), not along the edge where it meets another zone.
//!
//! Each scan is capped (hostile models); a boolean that is too complex keeps the ceiling's own
//! outline, said on the piece.

use super::*;
use cadaddy_geom::PolyVertex;
use cadaddy_geom::boolean::{BoolOp, boolean};

/// Most faces of one ceiling merged, and most other ceilings cut out of one.
const MAX_FACES: usize = 4_096;
const MAX_OTHERS: usize = 64;
/// An edge lies along a wall within this, inches.
const ALONG_TOL_IN: f64 = 3.0;
/// An edge is sampled at most this far apart, inches; at most this many samples per ceiling.
const STEP_IN: f64 = 3.0;
const MAX_SAMPLES: usize = 200_000;
/// An edge runs along a wall within this angle (its sine, about 10°).
const PARALLEL_SIN: f64 = 0.17;
/// A zone over less than this of a ceiling (sq ft) takes nothing out of it (a shared edge).
const MIN_CUT_SF: f64 = 0.25;

/// A ceiling's zone.
#[derive(Clone, Debug, Default)]
pub(super) struct Zone {
    /// Its loops: outer ones counter-clockwise, holes clockwise.
    pub loops: Vec<Vec<Vec2>>,
    /// Its area, and its own outline's (sheet units²).
    pub area: f64,
    pub own_area: f64,
    /// The other ceilings and soffits whose zones were taken out of it.
    pub by: Vec<Handle>,
    /// Its own outline (its faces merged), and whether merging or cutting was too complex.
    pub own: Vec<Vec<Vec2>>,
    pub too_complex: bool,
}

impl Zone {
    /// The area taken out of it by the zones in it (sheet units²).
    pub fn cut(&self) -> f64 {
        (self.own_area - self.area).max(0.0)
    }

    /// Its biggest outer loop (what its body is drawn as).
    pub fn main_loop(&self) -> &[Vec2] {
        self.loops
            .iter()
            .filter(|l| cadaddy_geom::shoelace(l) > 0.0)
            .max_by(|a, b| cadaddy_geom::shoelace(a).total_cmp(&cadaddy_geom::shoelace(b)))
            .or_else(|| self.own.first())
            .map_or(&[], Vec::as_slice)
    }

    /// Its perimeter, every loop (sheet units).
    pub fn perimeter(&self) -> f64 {
        self.loops.iter().map(|l| super::perimeter(l)).sum()
    }
}

fn ring(p: &[Vec2]) -> Vec<PolyVertex> {
    p.iter().map(|q| PolyVertex { p: *q, ..PolyVertex::default() }).collect()
}

fn points(l: &[PolyVertex]) -> Vec<Vec2> {
    l.iter().map(|v| v.p).collect()
}

/// The signed area of loops (holes clockwise subtract).
fn net_area(loops: &[Vec<Vec2>]) -> f64 {
    loops.iter().map(|l| cadaddy_geom::shoelace(l)).sum::<f64>().max(0.0)
}

/// A ceiling's faces merged into its outline (outer loops counter-clockwise, holes clockwise);
/// None when that is too complex.
pub(super) fn outline(faces: &[Vec<Vec2>], tol: f64) -> Option<Vec<Vec<Vec2>>> {
    let faces: Vec<&Vec<Vec2>> = faces.iter().filter(|f| f.len() >= 3).take(MAX_FACES).collect();
    match faces.as_slice() {
        [] => Some(Vec::new()),
        [one] => Some(vec![if cadaddy_geom::shoelace(one) < 0.0 { one.iter().rev().copied().collect() } else { (*one).clone() }]),
        many => {
            // Each face apart: faces that share an edge merge (even-odd over faces that don't overlap).
            let a: Vec<Vec<PolyVertex>> = many.iter().map(|f| ring(f)).collect();
            let out = boolean(&a, &[], BoolOp::Union, tol).ok()?;
            Some(out.iter().map(|l| points(l)).filter(|l| l.len() >= 3).collect())
        }
    }
}

/// The zone of the ceiling `own` (its faces, its handle, its level): its outline less the smaller
/// ceilings and soffits of its level over part of it (`ctx.ceilings`).
pub(super) fn zone_of(faces: &[Vec<Vec2>], handle: Handle, level: &str, ctx: &Ctx) -> Zone {
    let tol = 1e-3 * ctx.upf / 12.0;
    let Some(own) = outline(faces, tol) else {
        let own: Vec<Vec<Vec2>> = faces.to_vec();
        let a = own.iter().map(|f| cadaddy_geom::shoelace(f).abs()).sum();
        return Zone { loops: own.clone(), area: a, own_area: a, by: Vec::new(), own, too_complex: true };
    };
    let own_area = net_area(&own);
    let mut z = Zone { loops: own.clone(), area: own_area, own_area, by: Vec::new(), own, too_complex: false };
    if own_area <= 0.0 {
        return z;
    }
    let bx = cadaddy_geom::Bounds2::from_points(z.own.iter().flatten().copied());
    let min_cut = MIN_CUT_SF * ctx.upf * ctx.upf;
    let others = ctx
        .ceilings
        .iter()
        .filter(|c| c.handle != handle && c.level.eq_ignore_ascii_case(level))
        .filter(|c| {
            let o = cadaddy_geom::Bounds2::new(c.lo, c.hi).intersection(&bx);
            !o.is_empty() && o.width() * o.height() > min_cut
        })
        .take(MAX_OTHERS);
    for c in others {
        let Some(theirs) = outline(&c.outlines, tol) else { continue };
        let their_area = net_area(&theirs);
        // The smaller one is the zone; of two the same, the first built (lower handle) keeps it.
        let same = (their_area - own_area).abs() <= own_area * 1e-3;
        if !((their_area < own_area && !same) || (same && c.handle < handle)) {
            continue;
        }
        let a: Vec<Vec<PolyVertex>> = z.loops.iter().map(|l| ring(l)).collect();
        let b: Vec<Vec<PolyVertex>> = theirs.iter().map(|l| ring(l)).collect();
        let Ok(left) = boolean(&a, &b, BoolOp::Difference, tol) else {
            z.too_complex = true;
            continue;
        };
        let left: Vec<Vec<Vec2>> = left.iter().map(|l| points(l)).filter(|l| l.len() >= 3).collect();
        let area = net_area(&left);
        if z.area - area > min_cut {
            z.loops = left;
            z.area = area;
            z.by.push(c.handle);
        }
    }
    z
}

/// The runs of the zone's edges along `walls` (within [`ALONG_TOL_IN`] of a wall line and
/// parallel to it: an edge square to a wall only meets it): each a straight stretch of one edge,
/// its ends (sheet units). The wall angle is laid on them, a run of sticks each.
pub(super) fn along_runs(z: &Zone, walls: &[Vec<Vec2>], upf: f64) -> Vec<(Vec2, Vec2)> {
    let tol = ALONG_TOL_IN / 12.0 * upf;
    let step = (STEP_IN / 12.0 * upf).max(1e-9);
    let segs: Vec<(Vec2, Vec2)> =
        walls.iter().flat_map(|w| (0..w.len()).filter_map(move |i| Some((*w.get(i)?, *w.get((i + 1) % w.len())?)))).take(MAX_SAMPLES).collect();
    let mut n = 0usize;
    let mut out = Vec::new();
    for l in &z.loops {
        for i in 0..l.len() {
            let (Some(a), Some(b)) = (l.get(i).copied(), l.get((i + 1) % l.len()).copied()) else { continue };
            let el = a.dist(b);
            if !el.is_finite() || el <= 0.0 {
                continue;
            }
            let dir = (b - a) * (1.0 / el);
            let k = ((el / step).ceil() as usize).clamp(1, 10_000);
            // The run of samples along a wall so far: from sample `s` (its start) on.
            let mut run: Option<usize> = None;
            let at = |j: usize| a + (b - a) * (j as f64 / k as f64);
            for j in 0..k {
                n += 1;
                if n > MAX_SAMPLES {
                    if let Some(s) = run {
                        out.push((at(s), at(j)));
                    }
                    return out;
                }
                let p = a + (b - a) * ((j as f64 + 0.5) / k as f64);
                let parallel = |s: Vec2, e: Vec2| {
                    let l = s.dist(e);
                    l > 0.0 && (dir.cross((e - s) * (1.0 / l))).abs() <= PARALLEL_SIN
                };
                let on = segs.iter().any(|(s, e)| parallel(*s, *e) && super::seg_dist(p, *s, *e) <= tol);
                match (on, run) {
                    (true, None) => run = Some(j),
                    (false, Some(s)) => {
                        out.push((at(s), at(j)));
                        run = None;
                    }
                    _ => {}
                }
            }
            if let Some(s) = run {
                out.push((at(s), b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn triangles_merge_into_one_outline() {
        let tris = vec![
            vec![Vec2::new(0.0, 0.0), Vec2::new(120.0, 0.0), Vec2::new(120.0, 60.0)],
            vec![Vec2::new(0.0, 0.0), Vec2::new(120.0, 60.0), Vec2::new(0.0, 60.0)],
        ];
        let o = outline(&tris, 1e-3).unwrap();
        assert_eq!(o.len(), 1, "{o:?}");
        assert!((net_area(&o) - 7200.0).abs() < 1e-6);
        let z = Zone { loops: o.clone(), area: 7200.0, own_area: 7200.0, own: o, ..Zone::default() };
        assert!((z.perimeter() - 360.0).abs() < 1e-6, "the outline's, not the triangles': {}", z.perimeter());
    }

    #[test]
    fn edges_along_the_walls_only() {
        // A 20' x 6' zone whose right 4' end meets another zone: its walls are the room's 24' x 6'.
        let z = Zone { loops: vec![sq(0.0, 0.0, 240.0, 72.0)], ..Zone::default() };
        let walls = vec![sq(0.0, 0.0, 288.0, 72.0)];
        let runs = along_runs(&z, &walls, 12.0);
        let l: f64 = runs.iter().map(|(a, b)| a.dist(*b)).sum();
        assert!((l - (240.0 * 2.0 + 72.0)).abs() < 1e-6, "{l}");
        // A run per edge along a wall: the two long sides and the far end.
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert!(runs.iter().any(|(a, b)| a.dist(Vec2::new(0.0, 0.0)) < 1e-9 && b.dist(Vec2::new(240.0, 0.0)) < 1e-9), "{runs:?}");
    }
}
