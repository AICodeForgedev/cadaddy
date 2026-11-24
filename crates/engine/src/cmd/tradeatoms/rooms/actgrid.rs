//! A lay-in (suspended grid) ceiling laid out at its module (Q6870): its tile field over every
//! part of its zone, the main runners at their spacing the zone's full length (along its long
//! side), the cross tees between them at the tile module, and (a tile shorter than the main
//! spacing, 2x2) the short cross tees between those. Each part of the zone (a corridor cut in two
//! by a landing at another height) is its own field, its border rows balanced: the same cut at
//! both walls, never a sliver under a quarter of a tile (trade practice), a field that fits
//! exactly in whole tiles. The grid runs along the zone's longest edge.
//!
//! Every scan is capped (hostile models): a zone too big or too complex to lay out piece by piece
//! gives None, and the caller keeps its quantities by area.

use super::zones::Zone;
use super::*;
use cadaddy_geom::PolyVertex;
use cadaddy_geom::boolean::{BoolOp, boolean};

/// Most edges of one zone, grid lines one way, tile cells and grid pieces of one zone.
const MAX_EDGES: usize = 4_096;
const MAX_LINES: usize = 4_000;
const MAX_CELLS: usize = 60_000;
const MAX_SEGMENTS: usize = 60_000;
/// A grid piece shorter than this (inches) is not laid (a corner the line only grazes).
const MIN_PIECE_IN: f64 = 0.5;

/// A grid line's piece: its ends (sheet units).
pub(super) type Seg = (Vec2, Vec2);

/// A lay-in zone's layout.
pub(super) struct Layout {
    /// The tile field's body: each tile (cut at the zone's edges) a plate.
    pub tiles: Mesh,
    /// Tiles laid (whole and cut), and the field's area (sheet units²).
    pub cells: usize,
    pub laid: f64,
    /// Main runners: one per run of a line across a part of the zone.
    pub mains: Vec<Seg>,
    /// Cross tees: between the mains (the main spacing long), and the short ones between those.
    pub tees: Vec<Seg>,
    pub short_tees: Vec<Seg>,
    /// The tile's side along the mains and across them (sheet units).
    pub along: f64,
    pub across: f64,
}

/// The positions of grid lines over `lo..hi` at `m` apart, balanced: the border cut the same at
/// both ends and never under a quarter of the module; a span that fits whole tiles has whole
/// tiles. The ends themselves are walls, not grid lines.
fn balanced(lo: f64, hi: f64, m: f64) -> Vec<f64> {
    let span = hi - lo;
    if !(span.is_finite() && m.is_finite()) || m <= 0.0 || span <= m * 1e-6 {
        return Vec::new();
    }
    let eps = m * 1e-4;
    let rem = span - (span / m).floor() * m;
    let first = if rem < eps || m - rem < eps {
        m
    } else {
        let b = rem / 2.0;
        if b < m / 4.0 { b + m / 2.0 } else { b }
    };
    let mut out = Vec::new();
    let mut x = lo + first;
    while x < hi - eps && out.len() < MAX_LINES {
        out.push(x);
        x += m;
    }
    out
}

/// The runs of the line `v = c` inside the polygons (`u` intervals; even-odd, so holes cut).
fn runs_at(polys: &[Vec<Vec2>], c: f64) -> Vec<(f64, f64)> {
    let mut xs: Vec<f64> = Vec::new();
    for l in polys {
        let n = l.len();
        for i in 0..n {
            let (Some(a), Some(b)) = (l.get(i), l.get((i + 1) % n)) else { continue };
            if (a.y > c) != (b.y > c) {
                let t = (c - a.y) / (b.y - a.y);
                xs.push(a.x + (b.x - a.x) * t);
            }
        }
    }
    xs.retain(|x| x.is_finite());
    xs.sort_by(f64::total_cmp);
    xs.chunks_exact(2).filter_map(|p| Some((*p.first()?, *p.get(1)?))).filter(|(a, b)| b > a).collect()
}

/// Whether `p` is inside the polygons (even-odd).
fn inside(polys: &[Vec<Vec2>], p: Vec2) -> bool {
    runs_at(polys, p.y).iter().any(|(a, b)| p.x > *a && p.x < *b)
}

/// Whether the segment a–b passes through the open box lo–hi (shrunk by `eps`).
fn crosses_box(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2, eps: f64) -> bool {
    let (lo, hi) = (lo + Vec2::new(eps, eps), hi - Vec2::new(eps, eps));
    if hi.x <= lo.x || hi.y <= lo.y {
        return false;
    }
    // Liang-Barsky: what is left of the segment inside the box.
    let d = b - a;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-d.x, a.x - lo.x), (d.x, hi.x - a.x), (-d.y, a.y - lo.y), (d.y, hi.y - a.y)] {
        if p.abs() < 1e-15 {
            if q < 0.0 {
                return false;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            t0 = t0.max(r);
        } else {
            t1 = t1.min(r);
        }
        if t0 > t1 {
            return false;
        }
    }
    t1 - t0 > 1e-9
}

/// Pieces of the runs of lines at `at` (in the frame: lines along u at each v), each run cut where
/// it crosses a line of `cuts` (u positions): (v, u0, u1) in the frame.
fn pieces_of(polys: &[Vec<Vec2>], at: &[f64], cuts: &[f64], min: f64, out: &mut Vec<(f64, f64, f64)>) -> bool {
    for v in at {
        for (a, b) in runs_at(polys, *v) {
            let mut x = a;
            for c in cuts.iter().copied().filter(|c| *c > a + min && *c < b - min) {
                out.push((*v, x, c));
                x = c;
            }
            if b - x >= min {
                out.push((*v, x, b));
            }
            if out.len() > MAX_SEGMENTS {
                return false;
            }
        }
    }
    true
}

/// The zone's outer loops, each with the holes inside it.
fn parts(z: &Zone) -> Vec<Vec<Vec<Vec2>>> {
    let (outer, holes): (Vec<&Vec<Vec2>>, Vec<&Vec<Vec2>>) = z.loops.iter().filter(|l| l.len() >= 3).partition(|l| cadaddy_geom::shoelace(l) > 0.0);
    outer
        .into_iter()
        .map(|o| {
            let mut p = vec![o.clone()];
            p.extend(holes.iter().filter(|h| h.first().is_some_and(|q| inside(std::slice::from_ref(o), *q))).map(|h| (*h).clone()));
            p
        })
        .collect()
}

/// The layout of the lay-in zone `z`: tiles `tile` (inches, either way), mains `main_sp` apart
/// (sheet units), the tile's underside at `z0`, `th` thick; None when the zone is too complex or
/// too big to lay out piece by piece (or has no area).
pub(super) fn lay(z: &Zone, tile_in: [f64; 2], main_sp: f64, upf: f64, z0: f64, th: f64) -> Option<Layout> {
    if !tile_in.iter().all(|t| t.is_finite() && *t > 0.0) || z.too_complex || z.loops.iter().map(Vec::len).sum::<usize>() > MAX_EDGES {
        return None;
    }
    // The frame: u along the zone's longest edge (the mains), v across.
    let main = z.main_loop();
    let n = main.len();
    let (o, dir) = (0..n)
        .filter_map(|i| Some((*main.get(i)?, *main.get((i + 1) % n)?)))
        .max_by(|a, b| a.0.dist(a.1).total_cmp(&b.0.dist(b.1)))
        .map(|(a, b)| (a, (b - a) * (1.0 / a.dist(b).max(1e-12))))?;
    if !dir.is_finite() {
        return None;
    }
    let perp = Vec2::new(-dir.y, dir.x);
    let to = |p: Vec2| Vec2::new((p - o).dot(dir), (p - o).dot(perp));
    let back = |u: f64, v: f64| o + dir * u + perp * v;
    // The tile's sides: the long side across the mains where it fits between them (2x4 laid
    // 4' across 4' mains), the other side along; a tile longer than the main spacing lays its
    // long side along them.
    let k = upf / 12.0;
    let (a, b) = (tile_in[0].min(tile_in[1]) * k, tile_in[0].max(tile_in[1]) * k);
    if !(a.is_finite() && b.is_finite()) || a <= 0.0 || main_sp <= 0.0 || !main_sp.is_finite() {
        return None;
    }
    let tol = main_sp * 1e-3;
    let (across, along) = if b <= main_sp + tol { (b, a) } else { (a, b) };
    let per_main = ((main_sp / across).round() as usize).max(1);
    let min = MIN_PIECE_IN * k;
    let mut out = Layout {
        tiles: super::super::super::wallgen::empty_mesh(),
        cells: 0,
        laid: 0.0,
        mains: Vec::new(),
        tees: Vec::new(),
        short_tees: Vec::new(),
        along,
        across,
    };
    let seg = |v: f64, u0: f64, u1: f64| (back(u0, v), back(u1, v));
    let seg_t = |u: f64, v0: f64, v1: f64| (back(u, v0), back(u, v1));
    for part in parts(z) {
        let polys: Vec<Vec<Vec2>> = part.iter().map(|l| l.iter().map(|p| to(*p)).collect()).collect();
        let swapped: Vec<Vec<Vec2>> = polys.iter().map(|l| l.iter().map(|p| Vec2::new(p.y, p.x)).collect()).collect();
        let bx = cadaddy_geom::Bounds2::from_points(polys.iter().flatten().copied());
        if bx.is_empty() {
            continue;
        }
        let (lo, hi) = (bx.min, bx.max);
        // The lines across the mains (v) at the tile module, the mains every `per_main` of them:
        // the set of them that leaves the most even borders.
        let vs = balanced(lo.y, hi.y, across);
        let us = balanced(lo.x, hi.x, along);
        if vs.len() >= MAX_LINES || us.len() >= MAX_LINES {
            return None;
        }
        // The most even; of two as even, the one with the wider border (no short tee stubs
        // between a wall and a main where a main can sit further in).
        let score = |c: usize| {
            let m: Vec<f64> = vs.iter().skip(c).step_by(per_main).copied().collect();
            match (m.first(), m.last()) {
                (Some(f), Some(l)) => ((((f - lo.y) - (hi.y - l)).abs() / tol).round(), -(f - lo.y).min(hi.y - l)),
                _ => (f64::MAX, 0.0),
            }
        };
        let pick = (0..per_main).min_by(|x, y| score(*x).partial_cmp(&score(*y)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
        let (mains_v, short_v): (Vec<(usize, f64)>, Vec<(usize, f64)>) =
            vs.iter().copied().enumerate().partition(|(i, _)| *i >= pick && (*i - pick) % per_main == 0);
        let mains_v: Vec<f64> = mains_v.into_iter().map(|x| x.1).collect();
        let short_v: Vec<f64> = short_v.into_iter().map(|x| x.1).collect();
        // Mains: each run of a main line across the part, whole.
        let mut m = Vec::new();
        if !pieces_of(&polys, &mains_v, &[], min, &mut m) {
            return None;
        }
        out.mains.extend(m.into_iter().map(|(v, u0, u1)| seg(v, u0, u1)));
        // Cross tees: lines across (at u), cut at the mains.
        let mut t = Vec::new();
        if !pieces_of(&swapped, &us, &mains_v, min, &mut t) {
            return None;
        }
        out.tees.extend(t.into_iter().map(|(u, v0, v1)| seg_t(u, v0, v1)));
        // Short cross tees: along the mains between them, cut at the cross tees.
        let mut s = Vec::new();
        if !pieces_of(&polys, &short_v, &us, min, &mut s) {
            return None;
        }
        out.short_tees.extend(s.into_iter().map(|(v, u0, u1)| seg(v, u0, u1)));
        if out.mains.len() + out.tees.len() + out.short_tees.len() > MAX_SEGMENTS {
            return None;
        }
        // The tiles: each cell of the grid, cut to the part where the part's edge crosses it.
        let bu: Vec<f64> = std::iter::once(lo.x).chain(us.iter().copied()).chain(std::iter::once(hi.x)).collect();
        let bv: Vec<f64> = std::iter::once(lo.y).chain(vs.iter().copied()).chain(std::iter::once(hi.y)).collect();
        if (bu.len() - 1).saturating_mul(bv.len() - 1).saturating_add(out.cells) > MAX_CELLS {
            return None;
        }
        let edges: Vec<(Vec2, Vec2)> =
            polys.iter().flat_map(|l| (0..l.len()).filter_map(move |i| Some((*l.get(i)?, *l.get((i + 1) % l.len())?)))).collect();
        let rings: Vec<Vec<PolyVertex>> = polys.iter().map(|l| l.iter().map(|p| PolyVertex { p: *p, ..PolyVertex::default() }).collect()).collect();
        // Each row of tiles: its whole tiles side by side one plate, a cut tile its own.
        let lay_plate = |p: &[Vec2], out: &mut Layout| {
            out.laid += cadaddy_geom::shoelace(p);
            let world: Vec<Vec2> = p.iter().map(|q| back(q.x, q.y)).collect();
            append(&mut out.tiles, &super::plate(&world, z0, th));
        };
        for h in bv.windows(2) {
            let (Some(&v0), Some(&v1)) = (h.first(), h.get(1)) else { continue };
            let mut run: Option<(f64, f64)> = None;
            for w in bu.windows(2) {
                let (Some(&u0), Some(&u1)) = (w.first(), w.get(1)) else { continue };
                let (c0, c1) = (Vec2::new(u0, v0), Vec2::new(u1, v1));
                let quad = |x0: f64, x1: f64| vec![Vec2::new(x0, v0), Vec2::new(x1, v0), Vec2::new(x1, v1), Vec2::new(x0, v1)];
                let cut = edges.iter().any(|(a, b)| crosses_box(*a, *b, c0, c1, tol));
                if !cut && inside(&polys, (c0 + c1) * 0.5) {
                    out.cells += 1;
                    run = Some(run.map_or((u0, u1), |(s, _)| (s, u1)));
                    continue;
                }
                if let Some((s, e)) = run.take() {
                    lay_plate(&quad(s, e), &mut out);
                }
                if !cut {
                    continue;
                }
                let cell: Vec<Vec<PolyVertex>> = vec![quad(u0, u1).iter().map(|p| PolyVertex { p: *p, ..PolyVertex::default() }).collect()];
                let Ok(r) = boolean(&cell, &rings, BoolOp::Intersection, tol) else { continue };
                let left: Vec<Vec<Vec2>> =
                    r.iter().map(|l| l.iter().map(|q| q.p).collect::<Vec<Vec2>>()).filter(|l| cadaddy_geom::shoelace(l) > tol * tol).collect();
                if !left.is_empty() {
                    out.cells += 1;
                }
                for p in left {
                    lay_plate(&p, &mut out);
                }
            }
            if let Some((s, e)) = run.take() {
                lay_plate(&[Vec2::new(s, v0), Vec2::new(e, v0), Vec2::new(e, v1), Vec2::new(s, v1)], &mut out);
            }
        }
    }
    Some(out)
}

/// `m` added to `into`.
fn append(into: &mut Mesh, m: &Mesh) {
    let base = u32::try_from(into.vertices.len()).unwrap_or(u32::MAX);
    into.vertices.extend(m.vertices.iter().copied());
    into.faces.extend(m.faces.iter().map(|f| cadaddy_doc::MeshFace { v: f.v.iter().map(|i| i.saturating_add(base)).collect(), hidden: f.hidden }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn zone(loops: Vec<Vec<Vec2>>) -> Zone {
        let a = loops.iter().map(|l| cadaddy_geom::shoelace(l)).sum();
        Zone { own: loops.clone(), loops, area: a, own_area: a, ..Zone::default() }
    }

    #[test]
    fn borders_are_balanced_and_never_slivers() {
        // 10' at 2': whole tiles, lines every 2' off the walls.
        assert_eq!(balanced(0.0, 120.0, 24.0), vec![24.0, 48.0, 72.0, 96.0]);
        // 11': 1' over: 6" borders would be under a quarter? no (6" = 1/4): kept at 6".
        assert_eq!(balanced(0.0, 132.0, 24.0), vec![6.0, 30.0, 54.0, 78.0, 102.0, 126.0]);
        // 10'-6": a 3" border is a sliver: 15" borders instead.
        assert_eq!(balanced(0.0, 126.0, 24.0), vec![15.0, 39.0, 63.0, 87.0, 111.0]);
        assert!(balanced(0.0, 0.0, 24.0).is_empty());
        assert!(balanced(0.0, 10.0, f64::NAN).is_empty());
    }

    #[test]
    fn a_two_by_two_field_over_a_room() {
        // 12' x 20' (inches), 2x2 tiles, mains 4' o.c.: the mains run the 20' way.
        let z = zone(vec![sq(0.0, 0.0, 240.0, 144.0)]);
        let l = lay(&z, [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).unwrap();
        assert!((l.laid - 240.0 * 144.0).abs() < 1e-6, "{}", l.laid);
        assert_eq!(l.cells, 60);
        assert!(l.mains.iter().all(|(a, b)| (a.dist(*b) - 240.0).abs() < 1e-6), "{:?}", l.mains);
        // Lines across at 24, 48 ... 120 (5); mains every other one, the most even with the
        // wider border: 48/96, not 24/72/120.
        assert_eq!(l.mains.len(), 2, "{:?}", l.mains);
        assert!(l.tees.iter().all(|(a, b)| a.dist(*b) <= 48.0 + 1e-6));
        assert!(l.short_tees.iter().all(|(a, b)| a.dist(*b) <= 24.0 + 1e-6));
        let total: f64 = l.mains.iter().chain(&l.tees).chain(&l.short_tees).map(|(a, b)| a.dist(*b)).sum();
        // Interior lines: 5 x 240 + 9 x 144.
        assert!((total - (5.0 * 240.0 + 9.0 * 144.0)).abs() < 1e-6, "{total}");
    }

    #[test]
    fn a_two_by_four_field_lays_the_long_side_across_the_mains() {
        let z = zone(vec![sq(0.0, 0.0, 240.0, 144.0)]);
        let l = lay(&z, [48.0, 24.0], 48.0, 12.0, 0.0, 0.75).unwrap();
        assert_eq!((l.along, l.across), (24.0, 48.0));
        assert!(l.short_tees.is_empty(), "2x4: no short tees");
        assert_eq!(l.mains.len(), 2, "lines at 48 and 96 across 144\" (12'): {:?}", l.mains);
    }

    #[test]
    fn a_hole_and_two_parts_are_each_tiled() {
        // Two parts with a gap; the first with a 2' x 2' column box out of it.
        let mut hole = sq(48.0, 48.0, 72.0, 72.0);
        hole.reverse();
        let z = zone(vec![sq(0.0, 0.0, 96.0, 240.0), hole, sq(150.0, 0.0, 240.0, 240.0)]);
        let l = lay(&z, [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).unwrap();
        let want = 96.0 * 240.0 - 24.0 * 24.0 + 90.0 * 240.0;
        assert!((l.laid - want).abs() < 1.0, "{} vs {want}", l.laid);
        // Nothing laid in the gap between the parts or through the box.
        for (a, b) in l.mains.iter().chain(&l.tees).chain(&l.short_tees) {
            let c = (*a + *b) * 0.5;
            assert!(!(c.x > 97.0 && c.x < 149.0), "{a:?}-{b:?}");
            assert!(!(c.x > 49.0 && c.x < 71.0 && c.y > 49.0 && c.y < 71.0), "{a:?}-{b:?}");
        }
    }

    #[test]
    fn a_rotated_zone_lays_its_grid_along_its_long_side() {
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        let r = |x: f64, y: f64| Vec2::new(x * c - y * s, x * s + y * c);
        let z = zone(vec![vec![r(0.0, 0.0), r(240.0, 0.0), r(240.0, 72.0), r(0.0, 72.0)]]);
        let l = lay(&z, [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).unwrap();
        assert!((l.laid - 240.0 * 72.0).abs() < 1.0, "{}", l.laid);
        assert!(!l.mains.is_empty());
        for (a, b) in &l.mains {
            assert!((a.dist(*b) - 240.0).abs() < 1e-6);
            let d = (*b - *a) * (1.0 / a.dist(*b));
            assert!((d.x.abs() - c).abs() < 1e-9, "{d:?}");
        }
    }

    #[test]
    fn hostile_zones_give_none() {
        assert!(lay(&Zone::default(), [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).is_none());
        let z = zone(vec![sq(0.0, 0.0, 1.0e9, 1.0e9)]);
        assert!(lay(&z, [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).is_none(), "too many tiles: by area");
        let z = zone(vec![sq(0.0, 0.0, 240.0, 144.0)]);
        assert!(lay(&z, [f64::NAN, 24.0], 48.0, 12.0, 0.0, 0.75).is_none());
        assert!(lay(&z, [24.0, 24.0], 0.0, 12.0, 0.0, 0.75).is_none());
        let mut t = z.clone();
        t.too_complex = true;
        assert!(lay(&t, [24.0, 24.0], 48.0, 12.0, 0.0, 0.75).is_none());
    }
}
