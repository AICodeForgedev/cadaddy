//! Water manifolds read from their drawn bars (fix-manifolds-not-from-plan-symbols). A plumbing
//! plan draws each distribution manifold (a PEX home-run manifold, a copper header) as a short
//! bar: two long parallel sides a fraction of an inch apart at the plan's scale, often with a row
//! of outlets along one side, a valve on its feed and a tag (`MAN-CW`, `HW MANIFOLD`) or a note
//! that speaks of manifolds. Placed by a typical pair beside each fixture group instead, every
//! manifold was off its drawn bar, of a stock length, and the short extension bars a station
//! draws beside its cold water manifold were never built. Here:
//! - every bar the plan draws is one manifold, at its drawn place, length and direction
//!   ([`find`]): a bar is tagged with a manifold word, or carries a row of outlets on a sheet
//!   whose notes speak of manifolds;
//! - its system is its tag's, else the pipe's that feeds it, else the system of the bar it
//!   continues on its line (an extension bar beside its manifold) ([`equipment`]);
//! - the valve the plan draws at it is its own valve, built beside it; the feeding pipe's end is
//!   joined to it.
//!
//! The sizes (what a bar's width and length can be, how far a tag or a valve reaches) are rules
//! data: `manifolds.json`. Its depth and height come from the rules too, marked derived.

use super::schedequip::plan_texts;
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{MepEquipment, MepRun};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

const RULES: &str = include_str!("manifolds.json");

/// Most segments looked at on one sheet, and most bars kept.
const MAX_SEGS: usize = 400_000;
const MAX_BARS: usize = 5_000;
/// Directions are grouped a degree at a time.
const ANGLE_STEP_DEG: f64 = 1.0;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SystemWords {
    pub words: Vec<String>,
    pub system: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub tag_words: Vec<String>,
    pub tag_max_words: usize,
    pub bar_width_in: [f64; 2],
    pub bar_length_in: [f64; 2],
    pub bar_min_aspect: f64,
    pub edge_gap_in: f64,
    pub edge_offset_tol_in: f64,
    pub outlet_length_in: [f64; 2],
    pub outlet_touch_in: f64,
    pub outlet_merge_in: f64,
    pub min_outlets: usize,
    pub comb_span_share: f64,
    pub comb_other_side_max: usize,
    pub outlets_basis: String,
    pub tag_reach_in: f64,
    pub feed_reach_in: f64,
    pub station_reach_in: f64,
    pub valve_size_in: [f64; 2],
    pub valve_reach_in: f64,
    pub systems: Vec<SystemWords>,
    pub water_systems: Vec<String>,
    pub kind: String,
    pub valve_kind: String,
    pub description: String,
    pub valve_description: String,
    pub depth_in: f64,
    pub height_in: f64,
    pub body_basis: String,
    pub bottom_ft: f64,
    pub height_basis: String,
    pub valve_size_default_in: f64,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// A manifold bar as a plan draws it (sheet units).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    /// Its middle line, end to end.
    pub a: Vec2,
    pub b: Vec2,
    /// Its drawn width, across.
    pub width: f64,
    /// The outlet strokes drawn along it (each stroke, or each pair, at one place along it).
    pub outlets: usize,
    /// How many outlets it has, where its row is drawn evenly enough to count (a CAD drawing's
    /// comb); `None` where the strokes can't be told apart one outlet from the next (a PDF's
    /// funnel-shaped outlets).
    pub outlet_count: Option<usize>,
    /// Its tag as printed (empty: none).
    pub tag: String,
    /// Its system (`CW`, `HW`, `HWR`; empty: not known yet) and where that came from.
    pub system: String,
    pub system_basis: String,
    /// The box of the valve the plan draws at it.
    pub valve: Option<[Vec2; 2]>,
}

impl Bar {
    fn len(&self) -> f64 {
        self.a.dist(self.b)
    }

    fn dir(&self) -> Vec2 {
        let l = self.len();
        if l > 1e-12 { (self.b - self.a) * (1.0 / l) } else { Vec2::new(1.0, 0.0) }
    }

    /// How far `p` is from the bar's drawn outline (0 inside).
    fn dist(&self, p: Vec2) -> f64 {
        let (d, l) = (self.dir(), self.len());
        let t = (p - self.a).dot(d);
        let s = (p - self.a).dot(d.perp()).abs();
        let along = if t < 0.0 {
            -t
        } else if t > l {
            t - l
        } else {
            0.0
        };
        let across = (s - self.width / 2.0).max(0.0);
        along.hypot(across)
    }

    /// The point of its outline nearest `p`.
    fn nearest(&self, p: Vec2) -> Vec2 {
        let (d, l) = (self.dir(), self.len());
        let n = d.perp();
        let t = (p - self.a).dot(d).clamp(0.0, l);
        let s = (p - self.a).dot(n).clamp(-self.width / 2.0, self.width / 2.0);
        self.a + d * t + n * s
    }
}

/// A straight piece of linework: its direction group, its offset across that direction and its
/// span along it.
#[derive(Clone, Copy, Debug)]
struct Edge {
    group: usize,
    off: f64,
    t0: f64,
    t1: f64,
}

fn groups() -> usize {
    (180.0 / ANGLE_STEP_DEG).round().max(1.0) as usize
}

/// The direction of group `g`.
fn group_dir(g: usize) -> Vec2 {
    Vec2::from_angle((g as f64 * ANGLE_STEP_DEG).to_radians())
}

/// Block references looked into this deep (a symbol inside a symbol).
const MAX_DEPTH: usize = 3;

/// The plan's linework a bar or a valve may be drawn with (lines, polylines, circles, solids),
/// with what block references draw (a PDF import makes each repeated symbol a block: a
/// station drawn alike on every floor is one) in the plan's own place. Hidden objects and those
/// on layers turned off are left out. (A PDF import's masks are not: it adds them after the page's
/// linework whatever order the page painted them in.)
fn linework(d: &Drawing) -> Vec<EntityKind> {
    struct Walk<'a> {
        d: &'a Drawing,
        out: Vec<EntityKind>,
    }
    fn add(w: &mut Walk, e: &cadaddy_doc::Entity, outer: Option<(&cadaddy_geom::Mat3, &cadaddy_doc::color::Color)>, depth: usize) {
        if w.out.len() >= MAX_SEGS || !e.common.visible || w.d.layer(&e.common.layer).is_some_and(|l| !l.visible()) {
            return;
        }
        // Screened (grey) linework is the background the trade draws over, never its work.
        let color = match (&e.common.color, outer) {
            (cadaddy_doc::color::Color::ByBlock, Some((_, c))) => c,
            (c, _) => c,
        };
        if super::mep::screened(color) {
            return;
        }
        let (kind, m) = (&e.kind, outer.map(|(m, _)| m));
        match kind {
            EntityKind::Line(_) | EntityKind::LwPolyline(_) | EntityKind::Circle(_) | EntityKind::Solid(_) => {
                let mut k = kind.clone();
                if let Some(m) = m {
                    k.transform(m);
                }
                w.out.push(k);
            }
            EntityKind::Insert(ins) if depth < MAX_DEPTH => {
                let Some(blk) = w.d.block(&ins.block) else { return };
                let own = ins.transform(blk.base.xy());
                let m = m.map_or(own, |outer| outer.then_before(own));
                for be in blk.entities.iter() {
                    add(w, be, Some((&m, color)), depth + 1);
                }
            }
            _ => {}
        }
    }
    let mut w = Walk { d, out: Vec::new() };
    for e in d.model.iter() {
        if d.is_hidden_object(e.handle) {
            continue;
        }
        add(&mut w, e, None, 0);
        if w.out.len() >= MAX_SEGS {
            break;
        }
    }
    w.out
}

/// The plan's straight linework as segments: lines, and polylines' straight sides.
fn segments(work: &[EntityKind]) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for kind in work {
        if out.len() >= MAX_SEGS {
            break;
        }
        match kind {
            EntityKind::Line(l) => out.push((l.a.xy(), l.b.xy())),
            EntityKind::LwPolyline(p) => {
                let n = p.vertices.len();
                let sides = if p.closed { n } else { n.saturating_sub(1) };
                for i in 0..sides.min(MAX_SEGS) {
                    let (Some(v), Some(w)) = (p.vertices.get(i), p.vertices.get((i + 1) % n.max(1))) else { continue };
                    if v.bulge.abs() < 1e-9 {
                        out.push((v.p, w.p));
                    }
                }
            }
            _ => {}
        }
    }
    out.retain(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9);
    out
}

/// The segments joined into edges: pieces on one line (within `tol` across) whose spans touch or
/// leave a gap under `gap` are one edge (a PDF draws a bar's side in many pieces, broken where
/// each outlet meets it).
fn edges(segs: &[(Vec2, Vec2)], tol: f64, gap: f64) -> Vec<Edge> {
    let n = groups();
    let mut by: HashMap<usize, Vec<(f64, f64, f64)>> = HashMap::new();
    for (a, b) in segs {
        let ang = (*b - *a).angle().to_degrees().rem_euclid(180.0);
        let g = ((ang / ANGLE_STEP_DEG).round() as usize) % n;
        let d = group_dir(g);
        let (ta, tb) = (a.dot(d), b.dot(d));
        let off = a.mid(*b).dot(d.perp());
        by.entry(g).or_default().push((off, ta.min(tb), ta.max(tb)));
    }
    let mut out = Vec::new();
    for (g, mut v) in by {
        v.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut i = 0;
        while i < v.len() {
            let first = v.get(i).map_or(0.0, |x| x.0);
            let mut j = i;
            while v.get(j + 1).is_some_and(|x| x.0 - first <= tol) {
                j += 1;
            }
            let mut line: Vec<(f64, f64, f64)> = v.get(i..=j).map(<[_]>::to_vec).unwrap_or_default();
            line.sort_by(|x, y| x.1.total_cmp(&y.1));
            let mut cur: Option<(f64, f64, f64, usize)> = None;
            for (off, t0, t1) in line {
                cur = match cur {
                    Some((o, a, b, k)) if t0 <= b + gap => Some((o + off, a, b.max(t1), k + 1)),
                    Some((o, a, b, k)) => {
                        out.push(Edge { group: g, off: o / k as f64, t0: a, t1: b });
                        Some((off, t0, t1, 1))
                    }
                    None => Some((off, t0, t1, 1)),
                };
            }
            if let Some((o, a, b, k)) = cur {
                out.push(Edge { group: g, off: o / k as f64, t0: a, t1: b });
            }
            i = j + 1;
        }
    }
    out
}

/// The bars two parallel edges make: `width` apart across, the same length along, a bar's shape.
fn pairs(edges: &[Edge], r: &Rules, inch: f64) -> Vec<Bar> {
    let mut by: BTreeMap<usize, Vec<&Edge>> = BTreeMap::new();
    for e in edges {
        by.entry(e.group).or_default().push(e);
    }
    let (w_lo, w_hi) = (r.bar_width_in[0] * inch, r.bar_width_in[1] * inch);
    let (l_lo, l_hi) = (r.bar_length_in[0] * inch, r.bar_length_in[1] * inch);
    let mut out = Vec::new();
    for (g, mut v) in by {
        v.retain(|e| e.t1 - e.t0 >= l_lo * 0.8 && e.t1 - e.t0 <= l_hi * 1.25);
        v.sort_by(|x, y| x.off.total_cmp(&y.off));
        let d = group_dir(g);
        let n = d.perp();
        for (i, e) in v.iter().enumerate() {
            for f in v.iter().skip(i + 1) {
                let w = f.off - e.off;
                if w > w_hi {
                    break;
                }
                if w < w_lo {
                    continue;
                }
                let (t0, t1) = (e.t0.max(f.t0), e.t1.min(f.t1));
                let len = t1 - t0;
                let (le, lf) = (e.t1 - e.t0, f.t1 - f.t0);
                // Both sides end where the bar ends: neither runs on past it as another line.
                if len < l_lo || len > l_hi || le > len + 2.0 * w + 0.5 * inch || lf > len + 2.0 * w + 0.5 * inch {
                    continue;
                }
                if len < r.bar_min_aspect * w {
                    continue;
                }
                let mid = (e.off + f.off) / 2.0;
                out.push(Bar {
                    a: d * t0 + n * mid,
                    b: d * t1 + n * mid,
                    width: w,
                    outlets: 0,
                    outlet_count: None,
                    tag: String::new(),
                    system: String::new(),
                    system_basis: String::new(),
                    valve: None,
                });
                if out.len() >= MAX_BARS * 4 {
                    return out;
                }
            }
        }
    }
    out
}

/// The outlets along a bar: short pieces square to it, standing out from one of its long sides.
/// The side with more of them is its outlet side; pieces drawn in pairs (each outlet a small
/// box) count once a pair.
/// Segments filed by the grid squares they cross, for finding those by a bar fast.
struct Grid<'a> {
    segs: &'a [(Vec2, Vec2)],
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

/// Most grid squares one segment is filed under (a longer one is no outlet).
const MAX_CELLS_PER_SEG: i64 = 16;

impl<'a> Grid<'a> {
    fn new(segs: &'a [(Vec2, Vec2)], cell: f64) -> Grid<'a> {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        let cell = if cell.is_finite() && cell > 0.0 { cell } else { 1.0 };
        for (i, (a, b)) in segs.iter().enumerate() {
            let (lo, hi) = (a.min(*b), a.max(*b));
            let (x0, y0, x1, y1) = ((lo.x / cell).floor(), (lo.y / cell).floor(), (hi.x / cell).floor(), (hi.y / cell).floor());
            if ![x0, y0, x1, y1].iter().all(|v| v.is_finite() && v.abs() < 1e15) {
                continue;
            }
            let (x0, y0, x1, y1) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
            if (x1 - x0 + 1) * (y1 - y0 + 1) > MAX_CELLS_PER_SEG {
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        Grid { segs, cell, cells }
    }

    /// The short segments that may lie within `pad` of the box `lo`..`hi`, once each.
    fn near(&self, lo: Vec2, hi: Vec2, pad: f64) -> Vec<(Vec2, Vec2)> {
        let f = |v: f64| (v / self.cell).floor();
        let (x0, y0, x1, y1) = (f(lo.x - pad), f(lo.y - pad), f(hi.x + pad), f(hi.y + pad));
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite() && v.abs() < 1e15) || (x1 - x0 + 1.0) * (y1 - y0 + 1.0) > 10_000.0 {
            return Vec::new();
        }
        let mut idx: Vec<usize> = Vec::new();
        for x in x0 as i64..=x1 as i64 {
            for y in y0 as i64..=y1 as i64 {
                idx.extend(self.cells.get(&(x, y)).into_iter().flatten());
            }
        }
        idx.sort_unstable();
        idx.dedup();
        idx.into_iter().filter_map(|i| self.segs.get(i).copied()).collect()
    }
}

fn outlets(bar: &Bar, grid: &Grid, r: &Rules, inch: f64) -> (usize, Option<usize>) {
    let (d, l) = (bar.dir(), bar.len());
    let n = d.perp();
    let half = bar.width / 2.0;
    let touch = r.outlet_touch_in * inch;
    let (o_lo, o_hi) = (r.outlet_length_in[0] * inch, r.outlet_length_in[1] * inch);
    let mut sides: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    let (lo, hi) = (bar.a.min(bar.b), bar.a.max(bar.b));
    let near = grid.near(lo, hi, half + o_hi + 2.0 * touch);
    for (p, q) in &near {
        let len = p.dist(*q);
        if len < o_lo || len > o_hi + touch {
            continue;
        }
        let u = (*q - *p) * (1.0 / len);
        if u.dot(d).abs() > 0.1 {
            continue;
        }
        let (tp, tq) = ((*p - bar.a).dot(d), (*q - bar.a).dot(d));
        let t = (tp + tq) / 2.0;
        if t < -touch || t > l + touch {
            continue;
        }
        let (sp, sq) = ((*p - bar.a).dot(n), (*q - bar.a).dot(n));
        for (k, sign) in [(0usize, 1.0), (1usize, -1.0)] {
            let (near, far) = if sign * sp < sign * sq { (sign * sp, sign * sq) } else { (sign * sq, sign * sp) };
            if (near - half).abs() <= touch
                && far - half >= o_lo
                && far - half <= o_hi
                && let Some(s) = sides.get_mut(k)
            {
                s.push(t);
            }
        }
    }
    let merge = r.outlet_merge_in * inch;
    let count = |v: &mut Vec<f64>| -> (usize, Option<usize>, f64) {
        v.sort_by(f64::total_cmp);
        let mut at: Vec<f64> = Vec::new();
        for t in v.iter() {
            if at.last().is_none_or(|a| t - a > merge) {
                at.push(*t);
            }
        }
        // Drawn in pairs (a small box an outlet): gaps short, long, short… count once a pair.
        let gaps: Vec<f64> = at.windows(2).filter_map(|w| Some(w.get(1)? - w.first()?)).collect();
        let paired = at.len() >= 4
            && at.len().is_multiple_of(2)
            && gaps.iter().step_by(2).zip(gaps.iter().skip(1).step_by(2)).all(|(inner, between)| *inner < 0.75 * *between);
        let n = if paired { at.len() / 2 } else { at.len() };
        // Evenly drawn: each outlet's place (a pair's middle) the same step from the next.
        let places: Vec<f64> = if paired { at.chunks(2).map(|c| c.iter().sum::<f64>() / c.len().max(1) as f64).collect() } else { at.clone() };
        let steps: Vec<f64> = places.windows(2).filter_map(|w| Some(w.get(1)? - w.first()?)).collect();
        let mean = steps.iter().sum::<f64>() / steps.len().max(1) as f64;
        let even = !steps.is_empty() && mean > 0.0 && steps.iter().all(|g| (g - mean).abs() <= 0.2 * mean);
        let span = at.last().zip(at.first()).map_or(0.0, |(z, a)| z - a);
        (n, (even || n == 1).then_some(n), span)
    };
    let [a, b] = &mut sides;
    let (x, y) = (count(a), count(b));
    let (row, other) = if y.0 > x.0 { (y, x) } else { (x, y) };
    // A row of outlets: along one side only, over much of the bar (a grille's slots or a
    // fixture's outline have strokes on both sides, or a few by one end).
    if other.0 > r.comb_other_side_max || row.2 < r.comb_span_share * l {
        return (0, None);
    }
    (row.0, row.1)
}

/// Of bars that overlap (one drawn bar paired more than one way), the one with the most outlets,
/// then the narrowest.
fn distinct(mut bars: Vec<Bar>, inch: f64) -> Vec<Bar> {
    bars.sort_by(|x, y| y.outlets.cmp(&x.outlets).then(x.width.total_cmp(&y.width)));
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let (c, d) = (b.a.mid(b.b), b.dir());
        let clash = out.iter().any(|o| {
            let (oc, od) = (o.a.mid(o.b), o.dir());
            if od.dot(d).abs() < 0.99 {
                return false;
            }
            let across = (c - oc).dot(od.perp()).abs();
            let (t0, t1) = ((b.a - o.a).dot(od), (b.b - o.a).dot(od));
            let overlap = t0.max(t1).min(o.len()) - t0.min(t1).max(0.0);
            across < (b.width + o.width) / 2.0 + 0.5 * inch && overlap > 0.5 * b.len().min(o.len())
        });
        if !clash {
            out.push(b);
        }
        if out.len() >= MAX_BARS {
            break;
        }
    }
    out
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect()
}

/// The system a manifold's tag names (`MAN-CW` → `CW`).
pub(crate) fn tag_system(text: &str, r: &Rules) -> Option<String> {
    let w = words(text);
    r.systems.iter().find(|s| s.words.iter().any(|x| w.iter().any(|y| y.eq_ignore_ascii_case(x)))).map(|s| s.system.clone())
}

/// A small closed shape that may be a valve: its box.
fn valve_shapes(work: &[EntityKind], bars: &[Bar], r: &Rules, inch: f64) -> Vec<[Vec2; 2]> {
    let (lo, hi) = (r.valve_size_in[0] * inch, r.valve_size_in[1] * inch);
    let mut boxes: Vec<[Vec2; 2]> = Vec::new();
    let mut push = |pts: &mut dyn Iterator<Item = Vec2>| {
        let b = pts.filter(|p| p.is_finite()).fold(None, |b: Option<[Vec2; 2]>, p| Some(b.map_or([p, p], |[l, h]| [l.min(p), h.max(p)])));
        if let Some([l, h]) = b {
            let size = (h.x - l.x).max(h.y - l.y);
            if size >= lo && size <= hi && boxes.len() < MAX_SEGS {
                boxes.push([l, h]);
            }
        }
    };
    for kind in work {
        match kind {
            EntityKind::LwPolyline(p) => {
                let closed =
                    p.closed || p.vertices.first().zip(p.vertices.last()).is_some_and(|(a, b)| p.vertices.len() > 2 && a.p.dist(b.p) <= 1e-9);
                if closed && p.vertices.len() >= 3 {
                    push(&mut p.vertices.iter().map(|v| v.p));
                }
            }
            EntityKind::Circle(c) => {
                let (m, rr) = (c.center.xy(), c.radius);
                push(&mut [m - Vec2::new(rr, rr), m + Vec2::new(rr, rr)].into_iter());
            }
            EntityKind::Solid(s) => push(&mut s.corners.iter().map(|c| c.xy())),
            _ => {}
        }
    }
    // Only those within a valve's reach of a bar.
    let reach = r.valve_reach_in * inch + hi;
    boxes.retain(|[l, h]| bars.iter().any(|b| b.dist(l.mid(*h)) <= reach));
    // Touching shapes are one symbol (a bowtie's two triangles).
    let pad = 0.1 * inch;
    let mut merged: Vec<[Vec2; 2]> = Vec::new();
    for b in boxes {
        let mut cur = b;
        loop {
            let hit = merged
                .iter()
                .position(|m| cur[0].x <= m[1].x + pad && m[0].x <= cur[1].x + pad && cur[0].y <= m[1].y + pad && m[0].y <= cur[1].y + pad);
            let Some(k) = hit else { break };
            let m = merged.swap_remove(k);
            cur = [cur[0].min(m[0]), cur[1].max(m[1])];
        }
        let size = (cur[1].x - cur[0].x).max(cur[1].y - cur[0].y);
        if size <= hi {
            merged.push(cur);
        }
    }
    merged
}

/// Whether any lettering of `d` speaks of manifolds (a note, a keynote, a tag).
pub(crate) fn speaks_of_manifolds(d: &Drawing) -> bool {
    let r = rules();
    plan_texts(d).iter().any(|t| words(&t.value).iter().any(|w| r.tag_words.iter().any(|x| x.eq_ignore_ascii_case(w))))
}

/// Every manifold bar the plan `d` draws (`upf` its units a foot), with its tag, the system its
/// tag names, its outlets and its valve. `notes_speak`: the sheet's notes (beyond `d`, one view of
/// it) speak of manifolds.
pub(crate) fn find(d: &Drawing, upf: f64, notes_speak: bool) -> Vec<Bar> {
    let r = rules();
    if !(upf.is_finite() && upf > 0.0) || r.kind.is_empty() {
        return Vec::new();
    }
    let inch = upf / 12.0;
    let texts = plan_texts(d);
    let is_word = |w: &String| r.tag_words.iter().any(|t| t.eq_ignore_ascii_case(w));
    // Tags: short lettering with a manifold word, at the middle of their letters.
    let tags: Vec<(Vec2, String)> = texts
        .iter()
        .filter(|t| {
            let w = words(&t.value);
            w.len() <= r.tag_max_words.max(1) && w.iter().any(is_word)
        })
        .map(|t| (Vec2::new(t.at[0] + 0.45 * t.h * t.value.chars().count() as f64, t.at[1] + 0.5 * t.h), t.value.clone()))
        .collect();
    let speaks = notes_speak || speaks_of_manifolds(d);
    if tags.is_empty() && !speaks {
        return Vec::new();
    }
    let work = linework(d);
    let segs = segments(&work);
    let edges = edges(&segs, r.edge_offset_tol_in * inch, r.edge_gap_in * inch);
    let mut bars = pairs(&edges, r, inch);
    let grid = Grid::new(&segs, 12.0 * inch);
    for b in &mut bars {
        (b.outlets, b.outlet_count) = outlets(b, &grid, r, inch);
    }
    let bars = distinct(bars, inch);
    // Each tag names the bar nearest it, one bar a tag.
    let reach = r.tag_reach_in * inch;
    let mut near: Vec<(f64, usize, usize)> = Vec::new();
    for (ti, (at, _)) in tags.iter().enumerate() {
        // A bar with its outlets drawn is the one a tag names over a bare one by it (a coupling,
        // the pipe's elbow).
        let combed = bars.iter().any(|b| b.outlets >= r.min_outlets && b.dist(*at) <= reach);
        for (bi, b) in bars.iter().enumerate() {
            let dd = b.dist(*at);
            if dd <= reach && (!combed || b.outlets >= r.min_outlets) {
                near.push((dd, ti, bi));
            }
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut tag_of: Vec<Option<usize>> = vec![None; bars.len()];
    let mut used = vec![false; tags.len()];
    for (_, ti, bi) in near {
        if used.get(ti).copied().unwrap_or(true) || tag_of.get(bi).is_none_or(Option::is_some) {
            continue;
        }
        if let Some(t) = tag_of.get_mut(bi) {
            *t = Some(ti);
        }
        if let Some(u) = used.get_mut(ti) {
            *u = true;
        }
    }
    let mut out: Vec<Bar> = Vec::new();
    for (b, t) in bars.into_iter().zip(tag_of) {
        let tagged = t.and_then(|ti| tags.get(ti));
        // A bar is a manifold by its tag, or by its outlets on a sheet that speaks of manifolds.
        if tagged.is_none() && !(speaks && b.outlets >= r.min_outlets) {
            continue;
        }
        let mut b = b;
        if let Some((_, text)) = tagged {
            b.tag.clone_from(text);
            if let Some(s) = tag_system(text, r) {
                b.system = s;
                b.system_basis = format!("tag {text}");
            }
        }
        out.push(b);
    }
    // Valves: the small shape nearest each bar, outside its outlet row, one bar a valve.
    let shapes = valve_shapes(&work, &out, r, inch);
    let reach = r.valve_reach_in * inch;
    let mut near: Vec<(f64, usize, usize)> = Vec::new();
    for (si, s) in shapes.iter().enumerate() {
        let c = s[0].mid(s[1]);
        // Part of a bar or its outlets: no valve.
        if out.iter().any(|b| inside_row(b, c, r, inch)) {
            continue;
        }
        for (bi, b) in out.iter().enumerate() {
            let dd = b.dist(c);
            if dd <= reach {
                near.push((dd, si, bi));
            }
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut taken = vec![false; shapes.len()];
    for (_, si, bi) in near {
        if taken.get(si).copied().unwrap_or(true) || out.get(bi).is_none_or(|b| b.valve.is_some()) {
            continue;
        }
        if let (Some(b), Some(s)) = (out.get_mut(bi), shapes.get(si)) {
            b.valve = Some(*s);
        }
        if let Some(t) = taken.get_mut(si) {
            *t = true;
        }
    }
    out
}

/// Whether `p` is on a bar or in the band of its outlets (along it, within an outlet's length of
/// its sides).
fn inside_row(b: &Bar, p: Vec2, r: &Rules, inch: f64) -> bool {
    let (d, l) = (b.dir(), b.len());
    let t = (p - b.a).dot(d);
    let s = (p - b.a).dot(d.perp()).abs();
    t >= 0.0 && t <= l && s <= b.width / 2.0 + r.outlet_length_in[1] * inch
}

/// Whether `run`'s system is a water system of the rules.
fn water(run: &MepRun, r: &Rules) -> bool {
    r.water_systems.iter().any(|w| w.eq_ignore_ascii_case(run.system.trim()))
}

/// The plan's bars as the level's manifolds (and each one's valve), on `level` of `sheet`
/// (`upf` its units a foot): each bar's system from its tag, else the water pipe that ends at it
/// (whose end is joined to it), else the bar it continues on its line. `runs`: the sheet's pipe
/// runs, in the same units.
pub(crate) fn equipment(mut bars: Vec<Bar>, runs: &mut [MepRun], level: &str, sheet: &str, upf: f64) -> Vec<MepEquipment> {
    let r = rules();
    if bars.is_empty() || !(upf.is_finite() && upf > 0.0) {
        return Vec::new();
    }
    let inch = upf / 12.0;
    // The water pipe ending nearest each bar: its feed, joined to it.
    let reach = r.feed_reach_in * inch;
    // (A pipe's end feeds the one bar nearest it, nearest pairs first.)
    let mut near: Vec<(f64, usize, usize, bool)> = Vec::new();
    for (bi, b) in bars.iter().enumerate() {
        for (ri, run) in runs.iter().enumerate().filter(|(_, run)| water(run, r) && run.top_ft.is_none()) {
            for (last, p) in [(false, run.points.first()), (true, run.points.last())] {
                let Some(p) = p else { continue };
                let dd = b.dist(Vec2::new(p[0], p[1]));
                if dd <= reach {
                    near.push((dd, bi, ri, last));
                }
            }
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut feeds: Vec<Option<(usize, bool)>> = vec![None; bars.len()];
    let mut ends_used: Vec<(usize, bool)> = Vec::new();
    for (_, bi, ri, last) in near {
        if ends_used.contains(&(ri, last)) || feeds.get(bi).is_none_or(Option::is_some) {
            continue;
        }
        if let Some(f) = feeds.get_mut(bi) {
            *f = Some((ri, last));
            ends_used.push((ri, last));
        }
    }
    for (b, f) in bars.iter_mut().zip(&feeds) {
        let Some((ri, last)) = f else { continue };
        let Some(run) = runs.get_mut(*ri) else { continue };
        if b.system.is_empty() {
            b.system = run.system.trim().to_ascii_uppercase();
            b.system_basis = "the pipe that feeds it".into();
        }
        let end = if *last { run.points.last_mut() } else { run.points.first_mut() };
        if let Some(p) = end {
            let at = b.nearest(Vec2::new(p[0], p[1]));
            *p = [at.x, at.y];
        }
    }
    // A bar with neither: the system of the bar it continues on its line (an extension bar
    // beside its manifold), nearest first.
    let station = r.station_reach_in * inch;
    for _ in 0..4 {
        let known: Vec<Bar> = bars.iter().filter(|b| !b.system.is_empty()).cloned().collect();
        let mut changed = false;
        for b in bars.iter_mut().filter(|b| b.system.is_empty()) {
            let d = b.dir();
            let best = known
                .iter()
                .filter(|o| o.dir().dot(d).abs() > 0.99 && (o.a.mid(o.b) - b.a).dot(d.perp()).abs() <= (o.width + b.width) / 2.0 + inch)
                .map(|o| (o, [b.a.dist(o.a), b.a.dist(o.b), b.b.dist(o.a), b.b.dist(o.b)].into_iter().fold(f64::INFINITY, f64::min)))
                .filter(|(_, gap)| *gap <= station)
                .min_by(|x, y| x.1.total_cmp(&y.1));
            if let Some((o, _)) = best {
                b.system.clone_from(&o.system);
                b.system_basis = format!("on the line of the {} manifold beside it", o.system);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::new();
    for b in &bars {
        let (d, l) = (b.dir(), b.len());
        let n = d.perp();
        let depth = (r.depth_in * inch).max(b.width);
        let c = b.a.mid(b.b);
        let corners = [
            c - d * (l / 2.0) - n * (depth / 2.0),
            c + d * (l / 2.0) - n * (depth / 2.0),
            c + d * (l / 2.0) + n * (depth / 2.0),
            c - d * (l / 2.0) + n * (depth / 2.0),
        ];
        let lo = corners.iter().fold(c, |m, p| m.min(*p));
        let hi = corners.iter().fold(c, |m, p| m.max(*p));
        let angle = d.angle().to_degrees().rem_euclid(180.0);
        let tag = if b.tag.is_empty() { format!("MANIFOLD-{}", if b.system.is_empty() { "W" } else { b.system.as_str() }) } else { b.tag.clone() };
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        props.insert("DESCRIPTION".into(), r.description.clone());
        props.insert("TRADE".into(), "plumbing".into());
        props.insert("PROVENANCE".into(), "drawn".into());
        props.insert("STATUS".into(), "drawn".into());
        props.insert("LENGTH_IN".into(), format!("{}", r1(l / inch)));
        props.insert("DEPTH_IN".into(), format!("{}", r1(depth / inch)));
        props.insert("PLAN_ANGLE_DEG".into(), format!("{}", r1(angle)));
        if let Some(n) = b.outlet_count {
            props.insert("OUTLETS".into(), n.to_string());
        }
        props.insert("VALVE".into(), if b.valve.is_some() { "drawn".into() } else { "none drawn".into() });
        if !b.system.is_empty() {
            props.insert("SYSTEM".into(), b.system.clone());
        }
        props.insert("BASIS".into(), if b.tag.is_empty() { r.outlets_basis.clone() } else { format!("the plans: the bar tagged {}", b.tag) });
        let mut sources: BTreeMap<String, String> = BTreeMap::new();
        sources.insert("sheet".into(), sheet.to_string());
        sources.insert("position".into(), format!("drawn bar on {sheet}"));
        sources.insert("outline".into(), "drawn bar: its length and direction".into());
        sources.insert("depth".into(), r.body_basis.clone());
        sources.insert("height".into(), r.height_basis.clone());
        sources.insert(
            key::SYSTEM.into(),
            if b.system_basis.is_empty() { "not read: no tag, feeding pipe or manifold beside it names it".into() } else { b.system_basis.clone() },
        );
        out.push(MepEquipment {
            tag: tag.clone(),
            kind: r.kind.clone(),
            level: level.to_string(),
            min: [lo.x, lo.y],
            max: [hi.x, hi.y],
            bottom_ft: r.bottom_ft,
            height_ft: r.height_in / 12.0,
            round: false,
            systems: if b.system.is_empty() { Vec::new() } else { vec![b.system.clone()] },
            title: String::new(),
            properties: props,
            sources,
            confidence: if b.tag.is_empty() { 0.7 } else { 0.9 },
            ..MepEquipment::default()
        });
        if let Some([vlo, vhi]) = b.valve {
            let mut props: BTreeMap<String, String> = BTreeMap::new();
            props.insert("DESCRIPTION".into(), r.valve_description.clone());
            props.insert("TRADE".into(), "plumbing".into());
            props.insert("PROVENANCE".into(), "drawn".into());
            props.insert("STATUS".into(), "drawn".into());
            props.insert("SERVES".into(), tag.clone());
            if !b.system.is_empty() {
                props.insert("SYSTEM".into(), b.system.clone());
            }
            let mut sources: BTreeMap<String, String> = BTreeMap::new();
            sources.insert("sheet".into(), sheet.to_string());
            sources.insert("position".into(), format!("drawn valve symbol on {sheet}"));
            sources.insert("height".into(), r.height_basis.clone());
            let size = r.valve_size_default_in * inch;
            let vc = vlo.mid(vhi);
            let half = Vec2::new((vhi.x - vlo.x).max(size) / 2.0, (vhi.y - vlo.y).max(size) / 2.0);
            out.push(MepEquipment {
                tag: format!("{tag} VALVE"),
                kind: r.valve_kind.clone(),
                level: level.to_string(),
                min: [vc.x - half.x, vc.y - half.y],
                max: [vc.x + half.x, vc.y + half.y],
                bottom_ft: r.bottom_ft,
                height_ft: r.valve_size_default_in / 12.0,
                round: false,
                systems: if b.system.is_empty() { Vec::new() } else { vec![b.system.clone()] },
                title: String::new(),
                properties: props,
                sources,
                confidence: 0.8,
                ..MepEquipment::default()
            });
        }
    }
    out
}

/// A manifold (or its valve) two sheets draw at one place on a level is one (an enlarged plan
/// and the floor plan both draw the station): of each such pair the one whose sheet ranks first
/// (`rank`: lower first; the job ranks the enlarged plans first, as it does their pipe) stays,
/// else the one read first. Two of one sheet's bars that overlap are one bar read twice: the
/// longer stays. `upf`: the spec's units a foot, its items already on their levels'
/// plans. How many were dropped.
pub(crate) fn drop_drawn_twice(eq: &mut Vec<MepEquipment>, upf: f64, rank: &dyn Fn(&str) -> u8) -> usize {
    let r = rules();
    if !(upf.is_finite() && upf > 0.0) {
        return 0;
    }
    let inch = upf / 12.0;
    let mine = |e: &MepEquipment| e.kind == r.kind || e.kind == r.valve_kind;
    let mid = |e: &MepEquipment| Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
    // Its drawn length (a valve: the rules' valve size), and how far off another sheet's reading
    // of it may lie.
    let length = |e: &MepEquipment| {
        let len = e.properties.get("LENGTH_IN").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
        len.unwrap_or(r.valve_size_default_in) * inch
    };
    let reach = |e: &MepEquipment| length(e) / 2.0 + r.valve_size_default_in * inch;
    let sheet = |e: &MepEquipment| e.sources.get("sheet").cloned().unwrap_or_default();
    let idx: Vec<usize> = eq.iter().enumerate().filter(|(_, e)| mine(e)).map(|(i, _)| i).take(MAX_BARS * 8).collect();
    let mut gone = vec![false; eq.len()];
    for (n, &i) in idx.iter().enumerate() {
        for &j in idx.iter().skip(n + 1) {
            let (Some(a), Some(b)) = (eq.get(i), eq.get(j)) else { continue };
            if gone.get(i).copied().unwrap_or(true) || gone.get(j).copied().unwrap_or(true) {
                continue;
            }
            if a.kind != b.kind || !a.level.eq_ignore_ascii_case(&b.level) {
                continue;
            }
            // One sheet's bar read twice (its sides and its outlet row's both taken for a bar):
            // the two overlap, and the longer is the bar. Two sheets' readings of one bar lie a
            // little apart once each is placed by its own sheet's registration.
            let same = sheet(a).eq_ignore_ascii_case(&sheet(b));
            let (la, lb) = (length(a), length(b));
            let near = if same { la.max(lb) / 2.0 } else { reach(a).max(reach(b)) };
            // Two sheets' readings of one bar are about as long (a manifold and the extension bar
            // beside it are two).
            let alike = same || (la - lb).abs() <= (0.25 * la.max(lb)).max(r.valve_size_default_in * inch);
            if !alike || mid(a).dist(mid(b)) > near {
                continue;
            }
            let drop = if same {
                if lb > la { i } else { j }
            } else if rank(&sheet(b)) < rank(&sheet(a)) {
                i
            } else {
                j
            };
            if let Some(g) = gone.get_mut(drop) {
                *g = true;
            }
        }
    }
    let before = eq.len();
    let mut k = 0;
    eq.retain(|_| {
        let keep = !gone.get(k).copied().unwrap_or(false);
        k += 1;
        keep
    });
    before - eq.len()
}

/// Whether `e` is a manifold or valve this reader built (its height to be seated over the
/// ceiling where it is).
pub(crate) fn seats_in_plenum(e: &MepEquipment) -> bool {
    e.sources.get("height").is_some_and(|h| h.starts_with("plenum"))
}

/// The bar's length, depth (drawing units) and direction (degrees) as the reader drew it, for a
/// box turned with its bar: `None` for anything else.
pub(crate) fn drawn_axis(e: &MepEquipment, upf: f64) -> Option<(f64, f64, f64)> {
    let num = |k: &str| e.properties.get(k).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    let (l, dp, ang) = (num("LENGTH_IN")?, num("DEPTH_IN")?, num("PLAN_ANGLE_DEG")?);
    (e.kind == rules().kind && l > 0.0 && dp > 0.0).then_some((l * upf / 12.0, dp * upf / 12.0, ang))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Space};

    #[test]
    fn the_rules_read() {
        let r = rules();
        assert_eq!(r.kind, "water_manifold");
        assert!(r.bar_width_in[0] < r.bar_width_in[1] && r.bar_length_in[0] < r.bar_length_in[1]);
        assert!(!r.tag_words.is_empty() && !r.systems.is_empty() && r.min_outlets >= 1);
        assert!(r.height_basis.starts_with("plenum"));
    }

    #[test]
    fn a_tag_names_its_system() {
        let r = rules();
        assert_eq!(tag_system("MAN-CW", r).as_deref(), Some("CW"));
        assert_eq!(tag_system("HW MANIFOLD", r).as_deref(), Some("HW"));
        assert_eq!(tag_system("MAN-HWR", r).as_deref(), Some("HWR"));
        assert_eq!(tag_system("MANIFOLD", r), None);
    }

    pub(super) fn line(d: &mut Drawing, a: [f64; 2], b: [f64; 2]) {
        let l = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(a[0], a[1], 0.0), b: cadaddy_geom::Vec3::new(b[0], b[1], 0.0) };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Line(l));
    }

    pub(super) fn poly(d: &mut Drawing, pts: &[[f64; 2]], closed: bool) {
        let vertices = pts.iter().map(|p| cadaddy_geom::PolyVertex::with_bulge(Vec2::new(p[0], p[1]), 0.0)).collect();
        let pl = cadaddy_doc::LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::LwPolyline(pl));
    }

    pub(super) fn text(d: &mut Drawing, v: &str, x: f64, y: f64, h: f64) {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: h,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::Left,
            valign: cadaddy_doc::VAlign::Baseline,
        };
        let _ = d.add(&Space::Model, Common::default(), EntityKind::Text(t));
    }

    /// A bar `len` long and `w` wide from `at` along +x (inch units), drawn as its two long sides
    /// in pieces (as a PDF draws them), with `n` outlets standing up from its top side.
    fn bar(d: &mut Drawing, at: [f64; 2], len: f64, w: f64, n: usize) {
        let [x, y] = at;
        for k in 0..4 {
            let (a, b) = (x + len * k as f64 / 4.0, x + len * (k + 1) as f64 / 4.0);
            line(d, [a, y], [b, y]);
            line(d, [a, y + w], [b, y + w]);
        }
        line(d, [x, y], [x, y + w]);
        line(d, [x + len, y], [x + len, y + w]);
        for i in 0..n {
            let ox = x + len * (i as f64 + 0.5) / n as f64;
            line(d, [ox, y + w], [ox, y + w + 0.8]);
        }
    }

    #[test]
    fn a_bar_with_outlets_on_a_sheet_that_speaks_of_manifolds_is_one() {
        // Inch units (12 a foot): a bar 10" x 1" with 6 outlets, a thin box 10" x 1" with none
        // (a shelf), and a long double line (a wall) — only the bar is a manifold.
        let mut d = Drawing::default();
        bar(&mut d, [100.0, 100.0], 10.0, 1.0, 6);
        poly(&mut d, &[[200.0, 100.0], [210.0, 100.0], [210.0, 101.0], [200.0, 101.0]], true);
        line(&mut d, [0.0, 50.0], [300.0, 50.0]);
        line(&mut d, [0.0, 54.5], [300.0, 54.5]);
        text(&mut d, "RUN PEX FROM THE MANIFOLD TO EACH FIXTURE", 0.0, 0.0, 3.0);
        // The same bar drawn screened (the background another trade's plan shows): no manifold.
        let mut grey = Drawing::default();
        bar(&mut grey, [400.0, 100.0], 10.0, 1.0, 6);
        for e in grey.model.iter() {
            let c = Common { color: cadaddy_doc::color::Color::Index(8), ..Common::default() };
            let _ = d.add(&Space::Model, c, e.kind.clone());
        }
        // And one drawn hidden.
        let mut hidden = Drawing::default();
        bar(&mut hidden, [600.0, 100.0], 10.0, 1.0, 6);
        for e in hidden.model.iter() {
            let c = Common { visible: false, ..Common::default() };
            let _ = d.add(&Space::Model, c, e.kind.clone());
        }
        // A bar with outlet-like strokes by one end only (a fixture's outline, a valve's handle).
        bar(&mut d, [200.0, 400.0], 10.0, 1.0, 0);
        for x in [200.2, 200.6, 201.0] {
            line(&mut d, [x, 401.0], [x, 401.8]);
        }
        let bars = find(&d, 12.0, false);
        assert_eq!(bars.len(), 1, "{bars:#?}");
        let b = &bars[0];
        assert_eq!(b.outlets, 6);
        assert!((b.len() - 10.0).abs() < 0.01 && (b.width - 1.0).abs() < 0.01, "{b:?}");
        assert!(b.a.dist(Vec2::new(100.0, 100.5)) < 0.01 || b.b.dist(Vec2::new(100.0, 100.5)) < 0.01, "{b:?}");
        // No word of manifolds anywhere: an untagged bar is no manifold.
        let mut quiet = Drawing::default();
        bar(&mut quiet, [100.0, 100.0], 10.0, 1.0, 6);
        assert!(find(&quiet, 12.0, false).is_empty());
    }

    #[test]
    fn a_bar_keeps_its_drawn_direction_and_length() {
        // A tagged bar standing up the sheet and one drawn at 30°, each 12" x 1", inch units.
        let mut d = Drawing::default();
        poly(&mut d, &[[50.0, 50.0], [51.0, 50.0], [51.0, 62.0], [50.0, 62.0]], true);
        text(&mut d, "MAN-HW", 53.0, 55.0, 1.5);
        let (u, n) = (Vec2::from_angle(30f64.to_radians()), Vec2::from_angle(120f64.to_radians()));
        let o = Vec2::new(200.0, 200.0);
        let c = [o, o + u * 12.0, o + u * 12.0 + n, o + n];
        poly(&mut d, &c.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), true);
        text(&mut d, "MAN-CW", 204.0, 212.0, 1.5);
        let bars = find(&d, 12.0, false);
        assert_eq!(bars.len(), 2, "{bars:#?}");
        let mut eq = equipment(bars, &mut [], "Level 1", "P-901", 12.0);
        eq.sort_by(|a, b| a.min[0].total_cmp(&b.min[0]));
        let axis: Vec<(f64, f64, f64)> = eq.iter().filter_map(|e| drawn_axis(e, 12.0)).collect();
        assert_eq!(axis.len(), 2, "{eq:#?}");
        let (l0, _, a0) = axis[0];
        let (l1, _, a1) = axis[1];
        assert!((l0 - 12.0).abs() < 0.11 && (a0 - 90.0).abs() < 1.1, "{axis:?}");
        assert!((l1 - 12.0).abs() < 0.11 && (a1 - 30.0).abs() < 1.1, "{axis:?}");
        assert_eq!(eq[0].systems, vec!["HW".to_string()]);
        assert_eq!(eq[1].systems, vec!["CW".to_string()]);
        // Its box stands over the drawn bar.
        let mid = |e: &MepEquipment| Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
        assert!(mid(&eq[0]).dist(Vec2::new(50.5, 56.0)) < 0.1, "{:?}", eq[0]);
        assert!(mid(&eq[1]).dist(o + u * 6.0 + n * 0.5) < 0.1, "{:?}", eq[1]);
    }

    #[test]
    fn a_bar_drawn_in_a_repeated_symbol_is_read_where_each_copy_stands() {
        // A PDF import makes a station drawn alike everywhere one block: a 10" x 1" bar with 5
        // outlets, placed twice (once turned a quarter), on a sheet whose note speaks of manifolds.
        let mut sym = Drawing::default();
        bar(&mut sym, [0.0, 0.0], 10.0, 1.0, 5);
        let mut blk = cadaddy_doc::Block::new("PDF-SYM-7");
        for e in sym.model.iter() {
            blk.entities.push(cadaddy_doc::Entity::new(e.handle, e.kind.clone()));
        }
        let mut d = Drawing::default();
        d.blocks.insert("PDF-SYM-7".into(), std::sync::Arc::new(blk));
        for (at, rot) in [([100.0, 100.0], 0.0), ([300.0, 100.0], std::f64::consts::FRAC_PI_2)] {
            let ins = cadaddy_doc::Insert {
                block: "PDF-SYM-7".into(),
                insert: cadaddy_geom::Vec3::new(at[0], at[1], 0.0),
                scale: cadaddy_geom::Vec3::new(1.0, 1.0, 1.0),
                rotation: rot,
                attribs: Vec::new(),
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            let _ = d.add(&Space::Model, Common::default(), EntityKind::Insert(ins));
        }
        text(&mut d, "PROVIDE A MANIFOLD AT EACH STATION, TYPICAL", 0.0, 0.0, 3.0);
        let mut bars = find(&d, 12.0, false);
        bars.sort_by(|a, b| a.a.x.total_cmp(&b.a.x));
        assert_eq!(bars.len(), 2, "{bars:#?}");
        assert!(bars.iter().all(|b| b.outlets == 5 && (b.len() - 10.0).abs() < 0.01), "{bars:#?}");
        let mid = |b: &Bar| b.a.mid(b.b);
        assert!(mid(&bars[0]).dist(Vec2::new(105.0, 100.5)) < 0.01, "{bars:#?}");
        assert!(mid(&bars[1]).dist(Vec2::new(299.5, 105.0)) < 0.01, "{bars:#?}");
    }

    #[test]
    fn a_manifold_hangs_just_over_the_ceiling_where_it_is() {
        let mut d = Drawing::default();
        poly(&mut d, &[[50.0, 50.0], [62.0, 50.0], [62.0, 51.0], [50.0, 51.0]], true);
        text(&mut d, "MAN-CW", 50.0, 53.0, 1.5);
        let eq = equipment(find(&d, 12.0, false), &mut [], "Level 1", "P-901", 12.0);
        assert_eq!(eq.len(), 1, "{eq:#?}");
        let level = serde_json::json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 8.0});
        let mut sp = cadaddy_walk3d::BuildingSpec {
            units_per_foot: 12.0,
            levels: serde_json::from_value(serde_json::json!([level])).unwrap_or_default(),
            ..Default::default()
        };
        sp.mep.equipment = eq;
        assert_eq!(super::super::mep::seat_in_plenum(&mut sp), 1);
        let e = &sp.mep.equipment[0];
        assert!((e.bottom_ft - 8.25).abs() < 1e-9, "{e:#?}");
    }

    #[test]
    fn a_station_two_sheets_draw_is_built_once() {
        // The floor plan and an enlarged plan both draw a station (bar and valve), a few inches
        // apart once each is on the level's plan; another station stands 10 ft off.
        let mut d = Drawing::default();
        poly(&mut d, &[[50.0, 50.0], [62.0, 50.0], [62.0, 51.0], [50.0, 51.0]], true);
        text(&mut d, "MAN-CW", 50.0, 53.0, 1.5);
        poly(&mut d, &[[55.0, 46.0], [57.0, 47.0], [57.0, 46.0], [55.0, 47.0]], true);
        let floor = equipment(find(&d, 12.0, false), &mut [], "Level 1", "P-901", 12.0);
        let mut enlarged = equipment(find(&d, 12.0, false), &mut [], "Level 1", "P-905", 12.0);
        for e in &mut enlarged {
            e.min = [e.min[0] + 2.0, e.min[1] + 1.0];
            e.max = [e.max[0] + 2.0, e.max[1] + 1.0];
        }
        let mut other = equipment(find(&d, 12.0, false), &mut [], "Level 1", "P-901", 12.0);
        for e in &mut other {
            e.min = [e.min[0] + 120.0, e.min[1]];
            e.max = [e.max[0] + 120.0, e.max[1]];
        }
        assert_eq!((floor.len(), enlarged.len()), (2, 2), "{floor:#?}");
        // The enlarged plan's bar read a second time, 2" across and shorter: one bar.
        let mut twice = enlarged.iter().find(|e| e.kind == "water_manifold").cloned().into_iter().collect::<Vec<_>>();
        for e in &mut twice {
            e.min = [e.min[0] + 2.0, e.min[1] + 2.0];
            e.max = [e.max[0] - 2.0, e.max[1] + 2.0];
            e.properties.insert("LENGTH_IN".into(), "8".into());
        }
        // The floor plan's extension bar (5" long) beside where the enlarged plan's manifold
        // landed: its own bar, kept.
        let mut ext = equipment(find(&d, 12.0, false), &mut [], "Level 1", "P-901", 12.0);
        ext.retain(|e| e.kind == "water_manifold");
        for e in &mut ext {
            e.min = [e.min[0] + 5.0, e.min[1]];
            e.max = [e.max[0] - 2.0, e.max[1]];
            e.properties.insert("LENGTH_IN".into(), "5".into());
        }
        let mut eq: Vec<MepEquipment> = floor.into_iter().chain(enlarged).chain(twice).chain(ext).chain(other).collect();
        let dropped = drop_drawn_twice(&mut eq, 12.0, &|s| u8::from(s != "P-905"));
        assert_eq!(dropped, 3);
        let sheets: Vec<(&str, &str)> = eq.iter().map(|e| (e.kind.as_str(), e.sources.get("sheet").map_or("", String::as_str))).collect();
        assert_eq!(
            sheets,
            [
                ("water_manifold", "P-905"),
                ("isolation_valve", "P-905"),
                ("water_manifold", "P-901"),
                ("water_manifold", "P-901"),
                ("isolation_valve", "P-901")
            ],
            "the enlarged plan's stays; the extension bar beside it and the station 10 ft off are their own"
        );
    }

    #[test]
    fn hostile_input_reads_nothing_and_does_not_panic() {
        let mut d = Drawing::default();
        line(&mut d, [f64::NAN, 0.0], [1.0, 1.0]);
        line(&mut d, [0.0, 0.0], [0.0, 0.0]);
        poly(&mut d, &[[1e308, 1e308], [-1e308, 1e308]], true);
        text(&mut d, "MAN-CW", 0.0, 0.0, 1.0);
        assert!(find(&d, 12.0, false).is_empty());
        assert!(find(&d, f64::NAN, false).is_empty());
        assert!(find(&d, 0.0, false).is_empty());
        assert!(equipment(Vec::new(), &mut [], "Level 1", "P-901", 12.0).is_empty());
    }
}
