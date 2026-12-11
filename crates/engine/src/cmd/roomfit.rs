//! A room's outline on the room-side faces of its walls (Q6816).
//!
//! A room is the space its walls close: its outline runs on their faces toward it. Rooms are
//! traced on the plan's lines, and the walls are built from the same lines, so at first the two
//! agree. When the walls are built elsewhere than the lines (a wall type's thickness instead of
//! the drawn pair), or moved, thickened or turned after the build, the outline has to follow the
//! faces or every finish taken from it (flooring, base, the ceiling and its paint) is off.
//!
//! [`fit`] moves each edge of an outline onto the wall face that runs along it on the room's side:
//! parallel to it, facing into the room, within a reach. An edge along two walls standing
//! differently (a wall that changes thickness part way) is split where they part, with a step
//! between. An edge with no face along most of it (an open passage, a separation line) stays where
//! it is and meets its neighbours where their new lines cross it. A fit that comes out other than a
//! simple polygon near the old one is refused: the outline stays as it was.
//!
//! [`follow`] moves each edge as far as its face moved between two states of the walls (Q6821): an
//! edge along a wall that did not change stays where it is, and an edit undone puts the outline
//! back.
//!
//! [`Fit::displace`] moves a point of the old outline the way its edge moved: what was built on the
//! room's outline (its ceiling) follows it. Nothing here panics; every scan is capped.

use std::collections::HashMap;

use cadaddy_doc::{Drawing, EntityKind, Mesh};
use cadaddy_geom::{Bounds2, Vec2};

/// Most faces indexed, grid cells one face takes, outline vertices fitted, samples along an edge.
const MAX_FACES: usize = 1_000_000;
const MAX_CELLS_PER_FACE: usize = 4_096;
const MAX_VERTS: usize = 2_048;
const MAX_SAMPLES: usize = 2_000;
/// A face runs along an edge within this (the sine of the angle between them).
const PARALLEL_SIN: f64 = 0.02;
/// A face looks into the room within this (the cosine between its outward side and the room's).
const FACING_COS: f64 = 0.98;
/// The share of an edge a face must run along for the edge to move onto it.
const LEAST_COVER: f64 = 0.3;
/// The shortest edge (inches) that moves onto a face: shorter ones (the pieces of an arc round a
/// door's swing, a jog) stay on their line and meet their neighbours' new lines.
const LEAST_EDGE_IN: f64 = 6.0;
/// Two neighbouring edges this close to parallel (the sine) step from one to the other rather
/// than meet where their lines cross.
const CORNER_SIN: f64 = 0.1;
/// The least run (inches) of an edge on one face position that keeps its own place; shorter runs
/// go with the run beside them.
const LEAST_RUN_IN: f64 = 3.0;
/// Along one edge, a stretch on a face more than this (inches) from the edge's main face is no
/// wall of the room's: the edge crosses an opening there and the face is another's (an alcove's
/// back, the next wall over). The main face: the nearest covering a quarter of the edge.
const MAX_STEP_IN: f64 = 3.0;
const MAIN_SHARE: f64 = 0.25;
/// Two face positions closer than this (inches) along one edge are one.
const SAME_IN: f64 = 1.0 / 32.0;
/// A fitted outline's area against the old one's: outside these, the fit is refused.
const AREA_RATIO: (f64, f64) = (0.6, 1.6);

/// A wall face: from `a` along `u` for `len`, `n` its outward side (away from the wall's body).
/// An anchor (a door's or window's) holds an edge lying on it but pulls none onto it.
#[derive(Clone, Copy, Debug)]
struct Face {
    a: Vec2,
    u: Vec2,
    len: f64,
    n: Vec2,
    anchor: bool,
}

/// The faces of a level's walls, indexed in plan.
#[derive(Default)]
pub(crate) struct Faces {
    faces: Vec<Face>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<u32>>,
}

/// Whether a built element bounds rooms with its faces.
fn bounds_rooms(part: &str) -> bool {
    matches!(part, "wall" | "curtainwall" | "column")
}

/// Whether a built element holds a room's edge that lies on it (a door's leaf, its opening).
fn holds_rooms(part: &str) -> bool {
    matches!(part, "door" | "window" | "glass")
}

impl Faces {
    /// The faces of the walls (curtain walls, columns) of `level` in `d` (as built: the model's
    /// coordinates), those near `near` when given; the doors and windows there as anchors.
    /// `reach`: how far (sheet units) an edge looks for its face (the index's cell).
    pub(crate) fn of_level(d: &Drawing, level: &str, near: Option<Bounds2>, reach: f64) -> Faces {
        let mut polys: Vec<Vec<Vec2>> = Vec::new();
        let mut anchors: Vec<Vec<Vec2>> = Vec::new();
        for e in d.model.iter() {
            let Some(part) = super::wallgen::made_as(e) else { continue };
            let (walls, holds) = (bounds_rooms(&part), holds_rooms(&part));
            if !(walls || holds) || !super::bspec::made_level(e).is_some_and(|l| l.trim().eq_ignore_ascii_case(level.trim())) {
                continue;
            }
            let EntityKind::Mesh(own) = &e.kind else { continue };
            // A wall's body as it stood before the cuts of things set through it (Q6989): they
            // move none of its faces.
            let filled = if walls { super::tradeatoms::wall_layout_mesh(e) } else { None };
            let m = filled.as_ref().unwrap_or(own);
            if let Some(b) = near
                && !mesh_box(m).is_some_and(|mb| overlaps(&mb, &b))
            {
                continue;
            }
            if walls {
                polys.extend(footprints(m));
            } else {
                anchors.extend(super::validate::wall_pieces(m).into_iter().take(256).map(|p| p.outline));
                if let Some([a, b]) = super::wallgen::door_opening(e).filter(|[a, b]| a.dist(*b) > 1e-9) {
                    anchors.push(vec![a, b]);
                }
            }
            if polys.len().saturating_add(anchors.len()) >= MAX_FACES / 4 {
                break;
            }
        }
        Faces::of(&polys, &anchors, reach)
    }

    /// The faces of footprint polygons (each a body seen from above): their edges, each facing
    /// away from its polygon. An edge two polygons share is inside a body: no face.
    #[cfg(test)]
    pub(crate) fn of_polys(polys: &[Vec<Vec2>], reach: f64) -> Faces {
        Faces::of(polys, &[], reach)
    }

    /// [`Faces::of_polys`] with `anchors`: outlines (or lines) whose edges hold a room's edge on
    /// them, both ways.
    fn of(polys: &[Vec<Vec2>], anchors: &[Vec<Vec2>], reach: f64) -> Faces {
        let key = |p: Vec2| ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64);
        let mut shared: HashMap<[i64; 4], usize> = HashMap::new();
        let edges = |q: &[Vec2]| -> Vec<(Vec2, Vec2)> {
            if q.len() == 2 {
                return q.first().zip(q.get(1)).map(|(a, b)| vec![(*a, *b)]).unwrap_or_default();
            }
            q.iter().zip(q.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)).collect()
        };
        let ekey = |a: Vec2, b: Vec2| {
            let (ka, kb) = (key(a), key(b));
            if ka < kb { [ka.0, ka.1, kb.0, kb.1] } else { [kb.0, kb.1, ka.0, ka.1] }
        };
        for q in polys {
            for (a, b) in edges(q) {
                *shared.entry(ekey(a, b)).or_default() += 1;
            }
        }
        let mut faces = Vec::new();
        for q in polys {
            let area = cadaddy_geom::shoelace(q);
            if !area.is_finite() || area.abs() < 1e-12 {
                continue;
            }
            for (a, b) in edges(q) {
                let len = a.dist(b);
                if !(len.is_finite() && len > 1e-9) || shared.get(&ekey(a, b)).copied().unwrap_or(0) > 1 {
                    continue;
                }
                let u = (b - a) * (1.0 / len);
                // Counter-clockwise, the body is on the edge's left: its face looks right.
                let n = if area > 0.0 { Vec2::new(u.y, -u.x) } else { Vec2::new(-u.y, u.x) };
                faces.push(Face { a, u, len, n, anchor: false });
                if faces.len() >= MAX_FACES {
                    break;
                }
            }
        }
        for q in anchors {
            for (a, b) in edges(q) {
                let len = a.dist(b);
                if !(len.is_finite() && len > 1e-9) || faces.len() >= MAX_FACES {
                    continue;
                }
                let u = (b - a) * (1.0 / len);
                for n in [Vec2::new(u.y, -u.x), Vec2::new(-u.y, u.x)] {
                    faces.push(Face { a, u, len, n, anchor: true });
                }
            }
        }
        let cell = if reach.is_finite() && reach > 1e-9 { reach } else { 1.0 };
        let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        for (i, f) in faces.iter().enumerate() {
            let Ok(i) = u32::try_from(i) else { break };
            let b = f.a + f.u * f.len;
            let (x0, x1) = (((f.a.x.min(b.x)) / cell).floor() as i64 - 1, ((f.a.x.max(b.x)) / cell).floor() as i64 + 1);
            let (y0, y1) = (((f.a.y.min(b.y)) / cell).floor() as i64 - 1, ((f.a.y.max(b.y)) / cell).floor() as i64 + 1);
            let cells = (x1.saturating_sub(x0).saturating_add(1)).saturating_mul(y1.saturating_sub(y0).saturating_add(1));
            if !(0..=MAX_CELLS_PER_FACE as i64).contains(&cells) {
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        Faces { faces, cell, grid }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The faces within a cell of `p`.
    fn near(&self, p: Vec2) -> impl Iterator<Item = &Face> {
        let k = ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64);
        self.grid.get(&k).into_iter().flatten().filter_map(|i| self.faces.get(*i as usize))
    }
}

/// A mesh's plan box.
pub(crate) fn mesh_box(m: &Mesh) -> Option<Bounds2> {
    let b = Bounds2::from_points(m.vertices.iter().take(1 << 20).map(|v| v.xy()).filter(|p| p.is_finite()));
    (!b.is_empty()).then_some(b)
}

pub(crate) fn overlaps(a: &Bounds2, b: &Bounds2) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

/// A box grown by `by` all round.
pub(crate) fn grown(b: &Bounds2, by: f64) -> Bounds2 {
    Bounds2 { min: b.min - Vec2::new(by, by), max: b.max + Vec2::new(by, by) }
}

/// A wall mesh's footprints on the plan: each piece's outline ([`super::validate::wall_pieces`]).
fn footprints(m: &Mesh) -> Vec<Vec<Vec2>> {
    let pieces = super::validate::wall_pieces(m);
    // The pieces standing on the floor: one over an opening (a door's head) bounds no room.
    let lo = pieces.iter().map(|p| p.z0).fold(f64::INFINITY, f64::min);
    let hi = pieces.iter().map(|p| p.z1).fold(f64::NEG_INFINITY, f64::max);
    let tol = ((hi - lo).abs() * 1e-6).max(1e-9);
    pieces
        .into_iter()
        .take(4_096)
        .filter(|p| (p.z0 - lo).abs() <= tol)
        .map(|p| p.outline)
        .filter(|o| o.len() >= 3 && o.iter().all(|p| p.is_finite()))
        .collect()
}

/// One edge of the old outline and where it went: its start, direction, length, the side the
/// room is on, and its stretches (`t0`..`t1` of its length) each moved `off` toward the room.
#[derive(Clone, Debug)]
struct Edge {
    a: Vec2,
    u: Vec2,
    len: f64,
    n: Vec2,
    subs: Vec<(f64, f64, f64)>,
}

impl Edge {
    fn at(&self, t: f64, off: f64) -> Vec2 {
        self.a + self.u * (self.len * t) + self.n * off
    }
    fn off_at(&self, t: f64) -> f64 {
        self.subs.iter().find(|(t0, t1, _)| t >= *t0 - 1e-9 && t <= *t1 + 1e-9).map_or(0.0, |s| s.2)
    }
    fn first_off(&self) -> f64 {
        self.subs.first().map_or(0.0, |s| s.2)
    }
    fn last_off(&self) -> f64 {
        self.subs.last().map_or(0.0, |s| s.2)
    }
}

/// An outline fitted to its faces.
#[derive(Clone, Debug)]
pub(crate) struct Fit {
    /// The fitted outline (counter-clockwise).
    pub outline: Vec<Vec2>,
    /// How far its farthest edge moved (sheet units).
    pub moved: f64,
    edges: Vec<Edge>,
    /// Where each old vertex (the start of the edge of its index) went.
    corners: Vec<Vec2>,
}

/// The ring of an outline: no closing point, no repeated points, counter-clockwise.
fn ring_of(outline: &[Vec2]) -> Vec<Vec2> {
    let mut ring: Vec<Vec2> = Vec::new();
    for p in outline.iter().take(MAX_VERTS + 1) {
        if ring.last().is_none_or(|q: &Vec2| q.dist(*p) > 1e-9) {
            ring.push(*p);
        }
    }
    if ring.len() > 1 && ring.first().zip(ring.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
        ring.pop();
    }
    if cadaddy_geom::shoelace(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Where the line through `p` along `u` meets the one through `q` along `v`.
fn meet(p: Vec2, u: Vec2, q: Vec2, v: Vec2) -> Option<Vec2> {
    let den = cross(u, v);
    if den.abs() < 1e-12 {
        return None;
    }
    let t = cross(q - p, v) / den;
    let x = p + u * t;
    x.is_finite().then_some(x)
}

/// The stretches of an edge on its faces: each sample's face position, runs of one position,
/// short runs joined to the run beside them.
fn stretches(offs: &[Option<f64>], inch: f64, len: f64) -> Vec<(f64, f64, f64)> {
    let n = offs.len();
    if n == 0 {
        return vec![(0.0, 1.0, 0.0)];
    }
    let covered = offs.iter().filter(|o| o.is_some()).count();
    if (covered as f64) < LEAST_COVER * n as f64 {
        return vec![(0.0, 1.0, 0.0)];
    }
    // Runs of samples on one position (a sample on no face goes with the run it is in).
    let same = SAME_IN * inch;
    let mut runs: Vec<(usize, usize, Vec<f64>)> = Vec::new();
    for (i, o) in offs.iter().enumerate() {
        match (o, runs.last_mut()) {
            (Some(v), Some(r)) if r.2.is_empty() || r.2.iter().all(|x| (x - v).abs() <= same) => {
                r.1 = i + 1;
                r.2.push(*v);
            }
            (Some(v), _) => runs.push((i, i + 1, vec![*v])),
            (None, Some(r)) => r.1 = i + 1,
            (None, None) => runs.push((i, i + 1, Vec::new())),
        }
    }
    // A run on no face at the start goes with the next.
    if runs.len() > 1 && runs.first().is_some_and(|r| r.2.is_empty()) {
        let first = runs.remove(0);
        if let Some(r) = runs.first_mut() {
            r.0 = first.0;
        }
    }
    // Short runs join the longer of their neighbours.
    let least = ((LEAST_RUN_IN * inch) / (len / n as f64).max(1e-12)).ceil() as usize;
    loop {
        if runs.len() <= 1 {
            break;
        }
        let Some((i, _)) = runs.iter().enumerate().filter(|(_, r)| r.1 - r.0 < least.max(1)).min_by_key(|(_, r)| r.1 - r.0) else { break };
        let j = match (i.checked_sub(1).and_then(|p| runs.get(p)), runs.get(i + 1)) {
            (Some(p), Some(q)) => {
                if p.1 - p.0 >= q.1 - q.0 {
                    i - 1
                } else {
                    i + 1
                }
            }
            (Some(_), None) => i - 1,
            _ => i + 1,
        };
        let r = runs.remove(i);
        let j = if j > i { j - 1 } else { j };
        if let Some(t) = runs.get_mut(j) {
            t.0 = t.0.min(r.0);
            t.1 = t.1.max(r.1);
            t.2.extend(r.2);
        }
    }
    // Each run's position, and the edge's main one; a run too far from it takes it.
    let pos: Vec<(usize, usize, f64)> = runs
        .into_iter()
        .map(|(a, b, mut vs)| {
            vs.sort_by(f64::total_cmp);
            (a, b, vs.get(vs.len() / 2).copied().unwrap_or(0.0))
        })
        .collect();
    let main = pos
        .iter()
        .filter(|(a, b, _)| (b - a) as f64 >= MAIN_SHARE * n as f64)
        .map(|r| r.2)
        .min_by(|x, y| x.abs().total_cmp(&y.abs()))
        .or_else(|| pos.iter().max_by_key(|(a, b, _)| b - a).map(|r| r.2))
        .unwrap_or(0.0);
    // Neighbouring runs on one position are one.
    let mut out: Vec<(usize, usize, f64)> = Vec::new();
    for (a, b, v) in pos {
        let v = if (v - main).abs() > MAX_STEP_IN * inch { main } else { v };
        match out.last_mut() {
            Some(l) if (l.2 - v).abs() <= same => l.1 = b,
            _ => out.push((a, b, v)),
        }
    }
    let nf = n as f64;
    let last = out.len().saturating_sub(1);
    out.into_iter()
        .enumerate()
        .map(|(k, (a, b, v))| (if k == 0 { 0.0 } else { a as f64 / nf }, if k == last { 1.0 } else { b as f64 / nf }, v))
        .collect()
}

/// Whether a closed ring crosses itself (two edges that are not neighbours meet).
fn self_crossing(ring: &[Vec2]) -> bool {
    let n = ring.len();
    let seg = |i: usize| (ring.get(i).copied().unwrap_or(Vec2::ZERO), ring.get((i + 1) % n).copied().unwrap_or(Vec2::ZERO));
    for i in 0..n {
        let (a, b) = seg(i);
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (c, d) = seg(j);
            let d1 = cross(b - a, c - a);
            let d2 = cross(b - a, d - a);
            let d3 = cross(d - c, a - c);
            let d4 = cross(d - c, b - c);
            if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
thread_local! {
    /// Off (a probe's "before"): no outline is fitted, nothing follows.
    pub(crate) static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `outline` fitted to `faces`: each edge onto the face along it on the room's side within
/// `reach` (sheet units; `upf` per foot). None when nothing moves, or when the fit is no room
/// (crosses itself, or its area is far from the old one's).
pub(crate) fn fit(outline: &[Vec2], faces: &Faces, reach: f64, upf: f64) -> Option<Fit> {
    if faces.is_empty() {
        return None;
    }
    let inch = upf / 12.0;
    fit_by(outline, reach, upf, |a, u, len, nrm, count| sample_offs(faces, a, u, len, nrm, count, reach, inch))
}

/// `outline` following its faces from `before` to `after` (the same walls as they were and are,
/// Q6821): each stretch of an edge moves as far as the face along it moved, so an edge along a
/// wall that did not change stays where it is (on its face or not), one along a moved wall keeps
/// its distance from that wall's face, and an edge a face came within reach of goes onto it. An
/// edit undone by another (a wall moved and moved back) puts the outline back where it was.
/// None when nothing moves, or the result is no room ([`fit`]).
pub(crate) fn follow(outline: &[Vec2], before: &Faces, after: &Faces, reach: f64, upf: f64) -> Option<Fit> {
    if after.is_empty() {
        return None;
    }
    let inch = upf / 12.0;
    fit_by(outline, reach, upf, |a, u, len, nrm, count| {
        let was = sample_offs(before, a, u, len, nrm, count, reach, inch);
        let is = sample_offs(after, a, u, len, nrm, count, reach, inch);
        was.into_iter()
            .zip(is)
            .map(|(w, i)| match (w, i) {
                (Some(w), Some(i)) => Some(i - w),
                (None, Some(i)) => Some(i),
                (_, None) => None,
            })
            .collect()
    })
}

/// Along an edge from `a` (direction `u`, length `len`, the room on the `nrm` side): at each of
/// `count` samples, how far the nearest face looking into the room lies across it (toward the
/// room), within `reach` (an anchor's only right on the edge). None: no face there.
#[allow(clippy::too_many_arguments)]
fn sample_offs(faces: &Faces, a: Vec2, u: Vec2, len: f64, nrm: Vec2, count: usize, reach: f64, inch: f64) -> Vec<Option<f64>> {
    let slack = inch / 16.0;
    // An anchor holds an edge this close to it.
    let hold = inch / 16.0;
    (0..count)
        .map(|j| {
            let p = a + u * (len * (j as f64 + 0.5) / count as f64);
            faces
                .near(p)
                .filter(|f| cross(u, f.u).abs() <= PARALLEL_SIN && f.n.dot(nrm) >= FACING_COS)
                .filter(|f| {
                    let along = (p - f.a).dot(f.u);
                    along >= -slack && along <= f.len + slack
                })
                .map(|f| ((f.a - p).dot(nrm), f.anchor))
                .filter(|(o, anchor)| o.is_finite() && o.abs() <= if *anchor { hold } else { reach })
                .map(|(o, _)| o)
                .min_by(|x, y| x.abs().total_cmp(&y.abs()))
        })
        .collect()
}

/// `outline` with each edge moved by `offs` (per sample along it, [`sample_offs`]'s form).
fn fit_by(outline: &[Vec2], reach: f64, upf: f64, offs: impl Fn(Vec2, Vec2, f64, Vec2, usize) -> Vec<Option<f64>>) -> Option<Fit> {
    #[cfg(test)]
    if OFF.with(std::cell::Cell::get) {
        return None;
    }
    if !(reach.is_finite() && reach > 0.0 && upf.is_finite() && upf > 0.0) {
        return None;
    }
    let ring = ring_of(outline);
    let n = ring.len();
    if !(3..=MAX_VERTS).contains(&n) || !ring.iter().all(|p| p.is_finite()) {
        return None;
    }
    let inch = upf / 12.0;
    let mut edges: Vec<Edge> = Vec::with_capacity(n);
    for i in 0..n {
        let (Some(a), Some(b)) = (ring.get(i).copied(), ring.get((i + 1) % n).copied()) else { return None };
        let len = a.dist(b);
        if !(len.is_finite() && len > 1e-9) {
            return None;
        }
        let u = (b - a) * (1.0 / len);
        // Counter-clockwise, the room is on the edge's left.
        let nrm = Vec2::new(-u.y, u.x);
        if len < LEAST_EDGE_IN * inch {
            edges.push(Edge { a, u, len, n: nrm, subs: vec![(0.0, 1.0, 0.0)] });
            continue;
        }
        let count = ((4.0 * len / inch).ceil() as usize).clamp(1, MAX_SAMPLES);
        let offs = offs(a, u, len, nrm, count);
        edges.push(Edge { a, u, len, n: nrm, subs: stretches(&offs, inch, len) });
    }
    let moved = edges.iter().flat_map(|e| e.subs.iter().map(|s| s.2.abs())).fold(0.0, f64::max);
    if moved < inch / 64.0 {
        return None;
    }
    // The new ring: at each old vertex where the two edges' new lines meet (a step between
    // near-parallel ones), along each edge a step where it changes face.
    let mut out: Vec<Vec2> = Vec::new();
    let mut corners: Vec<Vec2> = Vec::with_capacity(n);
    for i in 0..n {
        let (Some(prev), Some(e)) = (edges.get((i + n - 1) % n), edges.get(i)) else { return None };
        let p = prev.at(1.0, prev.last_off());
        let q = e.at(0.0, e.first_off());
        let x = (cross(prev.u, e.u).abs() >= CORNER_SIN).then(|| meet(p, prev.u, q, e.u)).flatten().filter(|x| x.dist(e.a) <= 2.0 * reach);
        match x {
            Some(x) => {
                out.push(x);
                corners.push(x);
            }
            None => {
                out.push(p);
                if q.dist(p) > 1e-9 {
                    out.push(q);
                }
                corners.push(q);
            }
        }
        for w in e.subs.windows(2) {
            if let [s, t] = w {
                out.push(e.at(s.1, s.2));
                out.push(e.at(s.1, t.2));
            }
        }
    }
    let mut ring2: Vec<Vec2> = Vec::with_capacity(out.len());
    for p in out {
        if ring2.last().is_none_or(|q: &Vec2| q.dist(p) > 1e-9) {
            ring2.push(p);
        }
    }
    if ring2.len() > 1 && ring2.first().zip(ring2.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
        ring2.pop();
    }
    let (old_area, new_area) = (cadaddy_geom::shoelace(&ring), cadaddy_geom::shoelace(&ring2));
    if ring2.len() < 3 || !(new_area > 0.0 && old_area > 0.0) {
        return None;
    }
    let ratio = new_area / old_area;
    if !(AREA_RATIO.0..=AREA_RATIO.1).contains(&ratio) || (ring2.len() <= 512 && self_crossing(&ring2)) {
        return None;
    }
    Some(Fit { outline: ring2, moved, edges, corners })
}

impl Fit {
    /// Where a point of the old outline went: an old corner (within `tol`) to its new place, a
    /// point on an old edge across by as far as that edge moved there. None: on no old edge.
    pub(crate) fn displace(&self, p: Vec2, tol: f64) -> Option<Vec2> {
        for (e, c) in self.edges.iter().zip(&self.corners) {
            if e.a.dist(p) <= tol {
                return Some(*c + (p - e.a));
            }
        }
        let mut best: Option<(f64, Vec2)> = None;
        for e in &self.edges {
            let s = (p - e.a).dot(e.u);
            if s < -tol || s > e.len + tol {
                continue;
            }
            let d = (p - e.a).dot(e.n).abs();
            if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                let t = (s / e.len).clamp(0.0, 1.0);
                best = Some((d, p + e.n * e.off_at(t)));
            }
        }
        best.map(|(_, q)| q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn span(o: &[Vec2]) -> (f64, f64, f64, f64) {
        let b = Bounds2::from_points(o.iter().copied());
        (b.min.x, b.min.y, b.max.x, b.max.y)
    }

    /// A 20' x 10' room between four walls; the east wall's room face moved 1 1/2" in.
    #[test]
    fn an_edge_moves_onto_the_face_beside_it() {
        let walls = [sq(-6.0, -6.0, 246.0, 0.0), sq(-6.0, 120.0, 246.0, 126.0), sq(-6.0, 0.0, 0.0, 120.0), sq(238.5, 0.0, 246.0, 120.0)];
        let faces = Faces::of_polys(&walls, 12.0);
        let f = fit(&sq(0.0, 0.0, 240.0, 120.0), &faces, 12.0, 12.0).expect("the east edge moves");
        let (x0, y0, x1, y1) = span(&f.outline);
        assert!((x0 - 0.0).abs() < 1e-9 && (y0 - 0.0).abs() < 1e-9 && (y1 - 120.0).abs() < 1e-9 && (x1 - 238.5).abs() < 1e-9, "{:?}", f.outline);
        assert!((f.moved - 1.5).abs() < 1e-9);
        // A point on the old east edge goes across with it; one on the west edge stays.
        assert_eq!(f.displace(Vec2::new(240.0, 60.0), 0.25), Some(Vec2::new(238.5, 60.0)));
        assert_eq!(f.displace(Vec2::new(0.0, 60.0), 0.25), Some(Vec2::new(0.0, 60.0)));
        assert_eq!(f.displace(Vec2::new(240.0, 120.0), 0.25), Some(Vec2::new(238.5, 120.0)));
        assert_eq!(f.displace(Vec2::new(100.0, 60.0), 0.25), None);
    }

    /// Already on its faces: nothing to fit.
    #[test]
    fn an_outline_on_its_faces_stays() {
        let walls = [sq(-6.0, -6.0, 246.0, 0.0), sq(-6.0, 120.0, 246.0, 126.0), sq(-6.0, 0.0, 0.0, 120.0), sq(240.0, 0.0, 246.0, 120.0)];
        assert!(fit(&sq(0.0, 0.0, 240.0, 120.0), &Faces::of_polys(&walls, 12.0), 12.0, 12.0).is_none());
    }

    /// The east side along two walls standing differently: the edge steps where they part. The
    /// north side is open (no wall): it stays on its line and meets the moved ones.
    #[test]
    fn an_edge_along_two_walls_steps_and_an_open_side_stays() {
        let walls = [sq(-6.0, -6.0, 246.0, 0.0), sq(-6.0, 0.0, 0.0, 120.0), sq(241.0, 0.0, 246.0, 60.0), sq(238.0, 60.0, 246.0, 120.0)];
        let f = fit(&sq(0.0, 0.0, 240.0, 120.0), &Faces::of_polys(&walls, 12.0), 12.0, 12.0).expect("fits");
        let want = [[0.0, 0.0], [241.0, 0.0], [241.0, 60.0], [238.0, 60.0], [238.0, 120.0], [0.0, 120.0]];
        assert_eq!(f.outline.len(), want.len(), "{:?}", f.outline);
        for (p, w) in f.outline.iter().zip(want) {
            assert!(p.dist(Vec2::new(w[0], w[1])) < 0.3, "{:?}", f.outline);
        }
    }

    /// A face looking away from the room (a wall's far side) is no room's, and one past the reach
    /// is not looked for; one moved into the room and looking into it is the room's face now.
    #[test]
    fn only_faces_looking_into_the_room_within_reach_are_taken() {
        let room = sq(0.0, 0.0, 240.0, 120.0);
        // Its near face 14" in (past the reach), its far face looking away from the room.
        assert!(fit(&room, &Faces::of_polys(&[sq(226.0, 0.0, 232.0, 120.0)], 12.0), 12.0, 12.0).is_none());
        let far = [sq(260.0, 0.0, 266.0, 120.0)];
        assert!(fit(&room, &Faces::of_polys(&far, 12.0), 12.0, 12.0).is_none());
        let moved_in = fit(&room, &Faces::of_polys(&[sq(230.0, 0.0, 236.0, 120.0)], 12.0), 12.0, 12.0).expect("the wall moved 10\" in");
        assert!((span(&moved_in.outline).2 - 230.0).abs() < 1e-9, "{:?}", moved_in.outline);
    }

    /// Q6821: a room 3" off its east wall's face (and on the others). Its west wall moved 1/2" in:
    /// only the west edge follows, by 1/2"; the east edge stays off its face. The wall moved back:
    /// the outline is the one it started from.
    #[test]
    fn edges_follow_their_faces_by_how_far_they_moved() {
        let fixed = [sq(-6.0, -6.0, 246.0, 0.0), sq(-6.0, 120.0, 246.0, 126.0), sq(243.0, 0.0, 249.0, 120.0)];
        let with = |west: f64| -> Faces {
            let mut w: Vec<Vec<Vec2>> = fixed.to_vec();
            w.push(sq(west - 6.0, 0.0, west, 120.0));
            Faces::of_polys(&w, 12.0)
        };
        let room = sq(0.0, 0.0, 240.0, 120.0);
        let there = follow(&room, &with(0.0), &with(0.5), 12.0, 12.0).expect("the west edge follows");
        assert_eq!(span(&there.outline), (0.5, 0.0, 240.0, 120.0), "{:?}", there.outline);
        let back = follow(&there.outline, &with(0.5), &with(0.0), 12.0, 12.0).expect("and back");
        assert_eq!(span(&back.outline), (0.0, 0.0, 240.0, 120.0), "{:?}", back.outline);
        // Nothing changed: nothing moves, though the east edge is off its face.
        assert!(follow(&room, &with(0.0), &with(0.0), 12.0, 12.0).is_none());
        assert!(fit(&room, &with(0.0), 12.0, 12.0).is_some(), "a fit takes the east edge onto its face");
    }

    /// Hostile input never panics.
    #[test]
    fn hostile_outlines_never_panic() {
        let faces = Faces::of_polys(&[sq(0.0, 0.0, 1.0, 1.0), vec![Vec2::new(f64::NAN, 0.0); 3], Vec::new()], 12.0);
        for o in [Vec::new(), vec![Vec2::ZERO; 3], vec![Vec2::new(f64::INFINITY, 1.0), Vec2::ZERO, Vec2::new(1.0, 1.0)], sq(0.0, 0.0, 1e300, 1e300)] {
            let _ = fit(&o, &faces, 12.0, 12.0);
            let _ = fit(&o, &faces, f64::NAN, 0.0);
            let _ = follow(&o, &faces, &faces, 12.0, 12.0);
            let _ = follow(&o, &Faces::default(), &faces, f64::NAN, 0.0);
        }
    }
}
