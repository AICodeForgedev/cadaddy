//! A roof level laid on the storey under it by what both draw (Q6940).
//!
//! A roof plan draws the building's edge as the floor plan does: its parapet and edge stand on
//! the exterior walls, whatever it draws inside (curbs, crickets, hatching) or round it (grids,
//! tags, screens and canopies past the parapet). The storey's walls' outline laid on the roof
//! plan's lines, cell by cell ([`super::outline::fit`]), says where the roof plan's drawing goes
//! over the storey: where its roof, its framing and the devices its trades' roof plans place on it
//! go. (The roof plan's own outline is no measure: a screen drawn past the parapet is its outer
//! edge.) The roof the build makes is no measure of it either: one read off a part of the plan,
//! or the floor plate made where no roof is read, stands where a guess put it (its read part's
//! middle, the plan's corner), and centring it over the walls carried the whole roof level off
//! them by the guess's error.

use super::outline::{Outline, OutlineFit, Raster, Target};
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::tagid::Sim;

/// Outline cells, in feet (the placer's, Q6933).
const CELL_FT: f64 = 0.25;
/// The roof plan stacks its level when this share of the storey's walls' outline lies on its
/// lines... (two real sets' roof plans: 88% and 94%)
const FIT_MIN: f64 = 0.6;
/// ...more than on them at any placement 10' or more away (both: 26 points)...
const FIT_MARGIN: f64 = 0.1;
/// ...and this much more than at the placement it would replace (34% at a floor plate placed by
/// the plan's corner; 25% at a plate placed on the middle of the roof area read).
/// A placement as good stays: a roof read whole off its plan, centred over the walls, is where its
/// plan draws it already.
const FIT_GAIN: f64 = 0.15;
/// The roof plan's outline spans the walls' when it is this share of their size each way at
/// least (a part of the roof, an enlarged plan, does not)...
const MIN_SPAN: f64 = 0.8;
/// ...and this much at most (eaves, canopies, grids and tags round it; a sheet's border round a
/// plan region holding the whole sheet is no roof's edge).
const MAX_SPAN: f64 = 1.6;
/// Placements this close in score to the best (a share) lay the walls about as well
/// ([`plateau_middle`])...
const PLATEAU: f64 = 0.03;
/// ...looked for this far about it, feet.
const PLATEAU_FT: f64 = 2.0;
/// Wall pieces drawn into the storey's outline at most (hostile drawings).
const MAX_WALLS: usize = 50_000;
/// Fits kept for the build's later asks (the same roof plan and walls, a fit apiece).
const MAX_KEPT: usize = 32;

/// A roof plan laid on its storey's walls: `off` moves the roof plan's drawing onto the storey's
/// walls as they stand; `on` is the share of the walls' outline on the roof plan's lines there,
/// `was` the share at the placement it replaces, `margin` over any placement 10' or more away.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoofFit {
    pub off: Vec2,
    pub on: f64,
    pub was: f64,
    pub margin: f64,
}

/// Roof level `roof`'s plan (its region) laid on storey `storey`'s built walls as they stand;
/// `None` when the roof plan's edge doesn't span the storey's, when the walls don't lie on its
/// lines decisively, or when `fallback` (the same move by another way) lays them about as well.
pub(crate) fn roof_on_storey(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, roof: &str, storey: &str, fallback: Option<Vec2>) -> Option<RoofFit> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let region = sp.level(roof)?.region?;
    let cell = CELL_FT * upf;
    let walls = storey_outline(d, storey, cell)?;
    let plan = plan_raster(d, region, cell)?;
    let edge = plan.outline();
    if edge.pts.is_empty() || !super::outline::spans_alike(&edge, &walls, 1.0, MIN_SPAN, MAX_SPAN) {
        return None;
    }
    let lines = plan.lines();
    let key = kept_key(&lines, &walls, upf);
    let tgt = Target::new(lines)?;
    let (f, at) = match kept(key) {
        Some(f) => f,
        None => {
            let f = super::outline::fit(&walls, &tgt, 1.0, upf).map(|f| {
                let (at, n, span) = plateau_middle(&tgt, &walls, &f, upf);
                super::guided::progress_line(&format!(
                    "  roof stack: {roof}'s plan laid on {storey}'s walls: {:.0}% of their outline on its lines, {:.0} points over any placement 10 ft away; {n} placement(s) as good within {PLATEAU_FT} ft ({:.1} x {:.1} ft), their middle used: offset [{:.0}, {:.0}]",
                    f.score * 100.0,
                    f.margin * 100.0,
                    span.x / upf,
                    span.y / upf,
                    -at.x,
                    -at.y
                ));
                (f, at)
            });
            keep(key, f);
            f
        }
    }?;
    // The fit moves the walls onto the roof plan; the roof plan goes the other way.
    let was = fallback.map_or(0.0, |o| tgt.share(&walls, &Sim::scale_offset(1.0, [-o.x, -o.y])));
    let off = Vec2::new(-at.x, -at.y);
    (f.score >= FIT_MIN && f.margin >= FIT_MARGIN && f.score >= was + FIT_GAIN && off.is_finite()).then_some(RoofFit {
        off,
        on: f.score,
        was,
        margin: f.margin,
    })
}

/// The middle of the placements about the best that lay the walls on the roof plan's lines about
/// as well: a parapet's two faces and the roof's edge are lines a few inches apart, and the walls'
/// faces lie on one or another of them (the west wall on the parapet's inner face and the east on
/// its outer, or the other way about: 2 points and 1.7' apart on a real set), so the best cell alone is
/// either end of that band; the walls stand between.
fn plateau_middle(tgt: &Target, walls: &Outline, f: &OutlineFit, upf: f64) -> (Vec2, usize, Vec2) {
    let c = tgt.outline.cell;
    let best = Vec2::new(f.sim.tx, f.sim.ty);
    if !(c.is_finite() && c > 0.0) {
        return (best, 1, Vec2::ZERO);
    }
    let reach = ((PLATEAU_FT * upf / c).ceil() as i64).clamp(0, 64);
    let (mut sum, mut n) = (Vec2::ZERO, 0usize);
    let mut b = cadaddy_geom::Bounds2::EMPTY;
    for i in -reach..=reach {
        for j in -reach..=reach {
            let at = best + Vec2::new(i as f64 * c, j as f64 * c);
            if tgt.share(walls, &Sim::scale_offset(1.0, [at.x, at.y])) + PLATEAU >= f.score {
                sum += at;
                n += 1;
                b = b.union(&cadaddy_geom::Bounds2::from_points([at]));
            }
        }
    }
    if n == 0 {
        return (best, 1, Vec2::ZERO);
    }
    (sum * (1.0 / n as f64), n, Vec2::new(b.width(), b.height()))
}

/// The outline of storey `storey`'s built walls: each wall's plan edges (a mesh's faces seen from
/// above, else its extent's sides), so a wall at an angle is drawn at its angle.
fn storey_outline(d: &Drawing, storey: &str, cell: f64) -> Option<Outline> {
    let mine: Vec<_> = d
        .model
        .iter()
        .filter(|e| {
            super::wallgen::made_as(e).as_deref() == Some("wall") && super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(storey))
        })
        .take(MAX_WALLS)
        .collect();
    let bounds: Vec<cadaddy_geom::Bounds2> = mine.iter().map(|e| cadaddy_doc::entity_bounds(d, e, 0)).collect();
    let all = bounds.iter().fold(cadaddy_geom::Bounds2::EMPTY, |a, b| a.union(b));
    if all.is_empty() || !(all.min.is_finite() && all.max.is_finite()) {
        return None;
    }
    let mut r = Raster::new([all.min.x, all.min.y, all.max.x, all.max.y], cell)?;
    for (e, b) in mine.iter().zip(&bounds) {
        match &e.kind {
            EntityKind::Mesh(m) => {
                for f in &m.faces {
                    let at = |i: &u32| m.vertices.get(*i as usize).map(|v| v.xy());
                    let pts: Vec<Vec2> = f.v.iter().filter_map(at).collect();
                    for (k, a) in pts.iter().enumerate() {
                        if let Some(b) = pts.get((k + 1) % pts.len()) {
                            r.mark_segment(*a, *b);
                        }
                    }
                }
            }
            _ if !b.is_empty() => {
                let c = [b.min, Vec2::new(b.max.x, b.min.y), b.max, Vec2::new(b.min.x, b.max.y)];
                for k in 0..4 {
                    if let (Some(a), Some(z)) = (c.get(k), c.get((k + 1) % 4)) {
                        r.mark_segment(*a, *z);
                    }
                }
            }
            _ => {}
        }
    }
    let o = r.outline();
    (!o.pts.is_empty()).then_some(o)
}

/// The linework drawn in plan region `region`, cell by cell.
fn plan_raster(d: &Drawing, region: [f64; 4], cell: f64) -> Option<Raster> {
    let rect = [region[0].min(region[2]), region[1].min(region[3]), region[0].max(region[2]), region[1].max(region[3])];
    let mut r = Raster::new(rect, cell)?;
    for e in super::bspec::plan_objects(d) {
        let segs: Vec<(Vec2, Vec2)> = match &e.kind {
            EntityKind::Line(l) => vec![(l.a.xy(), l.b.xy())],
            EntityKind::LwPolyline(pl) => {
                let mut v: Vec<_> = pl.vertices.windows(2).filter_map(|w| Some((w.first()?.p, w.get(1)?.p))).collect();
                if pl.closed
                    && pl.vertices.len() > 2
                    && let (Some(a), Some(b)) = (pl.vertices.last(), pl.vertices.first())
                {
                    v.push((a.p, b.p));
                }
                v
            }
            _ => continue,
        };
        let Some(c) = super::bspec::centre(d, e) else { continue };
        if c.x < rect[0] || c.x > rect[2] || c.y < rect[1] || c.y > rect[3] {
            continue;
        }
        for (a, b) in segs {
            r.mark_segment(a, b);
        }
    }
    Some(r)
}

/// The fits made: the build asks for a roof level's stacking more than once (its roofs, the
/// stack, each step routing or framing across the levels), and the two outlines decide it.
static KEPT: std::sync::Mutex<Vec<(u64, Option<(OutlineFit, Vec2)>)>> = std::sync::Mutex::new(Vec::new());

fn kept_key(lines: &Outline, walls: &Outline, upf: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for o in [lines, walls] {
        o.pts.len().hash(&mut h);
        o.cell.to_bits().hash(&mut h);
        for p in &o.pts {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
        }
    }
    upf.to_bits().hash(&mut h);
    h.finish()
}

fn kept(key: u64) -> Option<Option<(OutlineFit, Vec2)>> {
    KEPT.lock().ok()?.iter().find(|(k, _)| *k == key).map(|(_, f)| *f)
}

fn keep(key: u64, f: Option<(OutlineFit, Vec2)>) {
    if let Ok(mut k) = KEPT.lock() {
        if k.len() >= MAX_KEPT {
            k.remove(0);
        }
        k.push((key, f));
    }
}
