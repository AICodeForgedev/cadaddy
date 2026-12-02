//! A run's wires follow its raceway (Q6851), the raceway that joins ITS boxes (Q6861).
//!
//! The build lays a run's conductors (each phase, neutral and ground one piece spanning the run)
//! along the run's path, box to box, through the sticks it cut from the same path. A person who
//! then lays the sticks again by hand (moves one, cuts it again, takes it out and lays new
//! straight pieces round an opening) used to leave the conductors on the old path: on a corrected
//! 4-storey model 387 conductors of 127 re-laid receptacle runs still crossed window glass. In
//! the field the wire is pulled after the raceway is complete between its boxes (NEC 300.18(A)),
//! so it is wherever the raceway is.
//!
//! Which sticks are a wire's raceway is a matter of where they stand, not of the build id they
//! carry (Q6861): the usual way to re-lay a run by hand is to copy a clean stick in place and
//! reshape it, and the copy keeps its SOURCE run's id. Grouping a run's sticks by that id alone
//! stitched the source run's wires through copies standing anywhere in the building (1,045 of
//! 1,174 re-laid wires crossed gaps up to 2,316 in). Now:
//!
//! - **A wire's raceway** is the chain of sticks joined end to end (within the joint tolerance)
//!   from the box (fitting) at one of its ends to the box at its other end (the pieces its
//!   `connects` names; a wire with none, its own ends): any stick of the model a candidate, the
//!   chain using the fewest feet of other runs' sticks (a copy keeps its source's id) and then the
//!   shortest. No joined chain: none.
//! - **After every command** that moved, made, copied or erased a stick, a wire is laid again
//!   along its raceway when that raceway used a changed stick: its body ran along a stick moved
//!   or erased, or its raceway now runs through a stick made or moved. No other wire is touched,
//!   whatever run id the changed sticks carry. Each wire's length changes by what its path gained
//!   or lost (its makeup at the boxes is kept), the length the build gave it is kept beside
//!   (`design:length_ft`) with the reason (`relaid`). A wire whose boxes no joined chain reaches
//!   any more is LEFT where it is, length and all, with a `review` (never a straight jump across
//!   the gap); the review goes once the raceway is closed again.
//! - **A wire the command moved itself** (a person laid it by hand) stays as the person left it,
//!   and a run the command laid out itself (a build, a routing: its wires made with its sticks)
//!   is left as laid.
//! - **`conduit.rewire`** lays one run's conductors again along their present raceway (named by
//!   the run or any piece of it), or every wire that leaves its raceway (`all`), no other wire
//!   touched: for a model edited before the wires followed.
//! - **The check** ([`check`]): every wire lies inside a stick end to end (each corner and every
//!   few inches along it within the stick's radius and 1/4 in).

use cadaddy_mepfix::key;
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::super::propfill::WithNote;
use super::super::{CommandSpec, bad, bool_param};
use crate::{Result, Session};

/// Most model pieces looked at, sticks in the raceway network, wires laid in one command,
/// points of one laid wire, samples kept, path steps searched for one wire (hostile models).
const MAX_PIECES: usize = 2_000_000;
const MAX_STICKS: usize = 500_000;
const MAX_WIRES: usize = 200_000;
const MAX_POINTS: usize = 20_000;
const MAX_SAMPLES: usize = 12;
const MAX_SEARCH: usize = 400_000;
/// Most grid cells one stick or one box is spread over (a longer one is looked at by a scan).
const MAX_CELLS: usize = 4_096;
/// Most points the check looks at along one wire.
const MAX_ALONG: usize = 64;
/// How much dearer a stick of another run is than one of the wire's own run, per unit of length:
/// the run's own sticks are taken wherever they join its boxes, another run's (a copy laid in
/// place, a raceway shared further on) only where they do not. The id picks among joined chains;
/// it never makes a stick that is not joined part of one.
const FOREIGN: f64 = 1_000.0;
/// The rule every change here cites.
pub(crate) const RULE: &str = "a run's conductors are pulled through the raceway that joins their two boxes once it is complete between them: laid again along it whenever a stick of it is moved, cut again, copied or erased; left where they are until a raceway that is not closed is closed (NEC 300.18(A); Q6851, Q6861)";
/// The words of the review on a wire whose raceway has a gap (a review this pass wrote itself
/// begins with them, so a later pass can take it back).
const GAP_WORDS: &str = "its raceway is not closed between its boxes";
const GONE_WORDS: &str = "its raceway was taken away";

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn part(e: &Entity) -> Option<&str> {
    super::super::bimlook::made_tag(e, "part")
}

fn is_stick(e: &Entity) -> bool {
    part(e) == Some("atom:conduit")
}

fn is_wire(e: &Entity) -> bool {
    part(e) == Some("atom:wire")
}

/// The run a piece was cut with, read cheaply: its build id (`<run>/<kind><n>`) before the last
/// `/`; a piece with no build id, its `run` property.
fn run_key(e: &Entity) -> Option<String> {
    if let Some((r, _)) = super::super::bimlook::made_tag(e, key::MEPID).and_then(|id| id.rsplit_once('/'))
        && !r.trim().is_empty()
    {
        return Some(r.to_string());
    }
    let r = text(&props::read(&e.common.xdata), "run");
    (!r.trim().is_empty()).then_some(r)
}

/// Whether a wire is a pigtail (it stays in its box: no run's conductor).
fn is_pigtail(e: &Entity) -> bool {
    props::read(&e.common.xdata).get("pigtail_of").is_some()
}

/// The run a stick or a wire belongs to; none for a pigtail or a piece of no run.
fn run_of(e: &Entity) -> Option<String> {
    if is_wire(e) && is_pigtail(e) {
        return None;
    }
    run_key(e)
}

/// Whether `e` is a run's conductor (a wire, not a pigtail).
fn is_conductor(e: &Entity) -> bool {
    is_wire(e) && !is_pigtail(e)
}

/// A body of tubes as its centreline (each tube's ring centres, a corner two tubes share once),
/// its radius and its tubes' sides.
fn line_of(e: &Entity) -> Option<(Vec<Vec3>, f64, u32)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let (segs, r, sides) = super::follow::segments(m)?;
    let mut pts: Vec<Vec3> = Vec::with_capacity(segs.len() + 1);
    for (a, b) in segs {
        if pts.last().is_none_or(|q| (*q - a).len() > 1e-6 * (1.0 + a.len())) {
            pts.push(a);
        }
        pts.push(b);
    }
    (pts.len() >= 2 && pts.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())).then_some((pts, r, sides))
}

fn path_len(pts: &[Vec3]) -> f64 {
    pts.windows(2).map(|w| if let [a, b] = w { (*b - *a).len() } else { 0.0 }).sum()
}

fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    super::supportfollow::to_segment(p, a, b).0
}

fn to_line(p: Vec3, line: &[Vec3]) -> f64 {
    match line {
        [one] => (p - *one).len(),
        _ => line.windows(2).map(|w| if let [a, b] = w { to_segment(p, *a, *b) } else { f64::INFINITY }).fold(f64::INFINITY, f64::min),
    }
}

/// A box in space: its low and high corners.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn of(pts: &[Vec3]) -> Option<Bounds> {
        let first = *pts.first()?;
        let mut b = Bounds { lo: first, hi: first };
        for p in pts.iter().take(MAX_POINTS * 8) {
            b.lo = Vec3::new(b.lo.x.min(p.x), b.lo.y.min(p.y), b.lo.z.min(p.z));
            b.hi = Vec3::new(b.hi.x.max(p.x), b.hi.y.max(p.y), b.hi.z.max(p.z));
        }
        Some(b)
    }

    fn grown(self, by: f64) -> Bounds {
        let g = Vec3::new(by, by, by);
        Bounds { lo: self.lo - g, hi: self.hi + g }
    }

    fn holds(&self, p: Vec3) -> bool {
        (self.lo.x..=self.hi.x).contains(&p.x) && (self.lo.y..=self.hi.y).contains(&p.y) && (self.lo.z..=self.hi.z).contains(&p.z)
    }

    fn meets(&self, o: &Bounds) -> bool {
        self.lo.x <= o.hi.x && o.lo.x <= self.hi.x && self.lo.y <= o.hi.y && o.lo.y <= self.hi.y && self.lo.z <= o.hi.z && o.lo.z <= self.hi.z
    }
}

type Cell = (i64, i64, i64);

fn cell_of(p: Vec3, size: f64) -> Cell {
    let c = |v: f64| {
        let q = (v / size).floor();
        if q.is_finite() { q.clamp(-1e15, 1e15) as i64 } else { 0 }
    };
    (c(p.x), c(p.y), c(p.z))
}

/// The cells `b` covers, or `None` when they are more than [`MAX_CELLS`].
fn cells_of(b: &Bounds, size: f64) -> Option<Vec<Cell>> {
    let (l, h) = (cell_of(b.lo, size), cell_of(b.hi, size));
    let span = |a: i64, z: i64| usize::try_from(z.saturating_sub(a).saturating_add(1)).unwrap_or(usize::MAX);
    let n = span(l.0, h.0).saturating_mul(span(l.1, h.1)).saturating_mul(span(l.2, h.2));
    if n > MAX_CELLS {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for x in l.0..=h.0 {
        for y in l.1..=h.1 {
            for z in l.2..=h.2 {
                out.push((x, y, z));
            }
        }
    }
    Some(out)
}

/// One stick of the raceway network.
#[derive(Debug, Clone)]
pub(crate) struct Stick {
    pub handle: Handle,
    pub line: Vec<Vec3>,
    pub r: f64,
    pub run: Option<String>,
    len: f64,
    bounds: Bounds,
}

impl Stick {
    pub(crate) fn new(handle: Handle, line: Vec<Vec3>, r: f64, run: Option<String>) -> Option<Stick> {
        let bounds = Bounds::of(&line)?;
        (line.len() >= 2).then(|| Stick { handle, len: path_len(&line), line, r, run, bounds })
    }

    fn end(&self, which: u8) -> Option<Vec3> {
        if which == 0 { self.line.first().copied() } else { self.line.last().copied() }
    }
}

/// Every stick of a model, with its ends in a grid (for the joints) and its body in a coarser one
/// (for what stands near a point).
pub(crate) struct Net {
    sticks: Vec<Stick>,
    by_handle: HashMap<Handle, usize>,
    upf: f64,
    /// The widest joint tolerance of any two sticks: the end grid's cell.
    tol: f64,
    ends: HashMap<Cell, Vec<(usize, u8)>>,
    /// The body grid's cell, the sticks over each cell, the sticks too long to spread.
    body_cell: f64,
    bodies: HashMap<Cell, Vec<usize>>,
    long: Vec<usize>,
}

/// How far apart two stick ends may stand and still be one joint (drawing units).
fn joint_tol(upf: f64, r: f64) -> f64 {
    let t = super::rules().joint_tol_in;
    let t = if t.is_finite() { t.max(0.0) } else { 1.0 };
    (t / 12.0 * upf).max(r * 2.0) + upf / 48.0
}

impl Net {
    pub(crate) fn of_sticks(sticks: Vec<Stick>, upf: f64) -> Net {
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        let r_max = sticks.iter().map(|s| s.r).filter(|r| r.is_finite()).fold(0.0, f64::max).min(upf * 4.0);
        let tol = joint_tol(upf, r_max).max(1e-6);
        let body_cell = upf * 4.0;
        let mut net = Net { sticks, by_handle: HashMap::new(), upf, tol, ends: HashMap::new(), body_cell, bodies: HashMap::new(), long: Vec::new() };
        for (i, s) in net.sticks.iter().enumerate() {
            net.by_handle.insert(s.handle, i);
            for which in [0u8, 1] {
                if let Some(p) = s.end(which) {
                    net.ends.entry(cell_of(p, tol)).or_default().push((i, which));
                }
            }
            match cells_of(&s.bounds.grown(s.r + upf / 48.0), body_cell) {
                Some(cells) => {
                    for c in cells {
                        net.bodies.entry(c).or_default().push(i);
                    }
                }
                None => net.long.push(i),
            }
        }
        net
    }

    /// Every stick of `d` (`upf`: its drawing units per foot).
    pub(crate) fn of(d: &Drawing, upf: f64) -> Net {
        let sticks: Vec<Stick> = d
            .model
            .iter()
            .take(MAX_PIECES)
            .filter(|e| is_stick(e))
            .filter_map(|e| {
                let (line, r, _) = line_of(e)?;
                Stick::new(e.handle, line, r, run_key(e))
            })
            .take(MAX_STICKS)
            .collect();
        Net::of_sticks(sticks, upf)
    }

    /// The stick ends within the joint tolerance of `p` (but stick `not`'s).
    fn ends_near(&self, p: Vec3, not: usize, r: f64) -> Vec<(usize, u8, f64)> {
        let (cx, cy, cz) = cell_of(p, self.tol);
        let mut out = Vec::new();
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                for z in cz - 1..=cz + 1 {
                    for (i, which) in self.ends.get(&(x, y, z)).into_iter().flatten() {
                        if *i == not {
                            continue;
                        }
                        let Some(s) = self.sticks.get(*i) else { continue };
                        let Some(q) = s.end(*which) else { continue };
                        let dd = (q - p).len();
                        if dd <= joint_tol(self.upf, r.max(s.r)) {
                            out.push((*i, *which, dd));
                        }
                    }
                }
            }
        }
        out
    }

    /// The stick ends inside any of `regions`.
    fn ends_in(&self, regions: &[Bounds]) -> Vec<(usize, u8)> {
        let mut out: Vec<(usize, u8)> = Vec::new();
        for b in regions {
            match cells_of(b, self.tol) {
                Some(cells) => {
                    for c in cells {
                        for (i, which) in self.ends.get(&c).into_iter().flatten() {
                            if self.sticks.get(*i).and_then(|s| s.end(*which)).is_some_and(|p| b.holds(p)) {
                                out.push((*i, *which));
                            }
                        }
                    }
                }
                None => {
                    for (i, s) in self.sticks.iter().enumerate() {
                        for which in [0u8, 1] {
                            if s.end(which).is_some_and(|p| b.holds(p)) {
                                out.push((i, which));
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The sticks whose body may hold `p`.
    fn sticks_near(&self, p: Vec3) -> impl Iterator<Item = &Stick> {
        self.bodies.get(&cell_of(p, self.body_cell)).into_iter().flatten().chain(self.long.iter()).filter_map(|i| self.sticks.get(*i))
    }

    /// Whether `p` lies inside a stick.
    fn inside(&self, p: Vec3) -> bool {
        let slack = self.upf / 48.0;
        self.sticks_near(p).any(|s| s.bounds.grown(s.r + slack).holds(p) && to_line(p, &s.line) <= s.r + slack)
    }

    /// The shortest chain of sticks joined end to end from an end inside `from` to an end inside
    /// `to` (the sticks of run `run` preferred: [`FOREIGN`]): the sticks in order, each with the
    /// end it is entered by. `None`: no joined chain.
    fn chain(&self, from: &[Bounds], to: &[Bounds], run: Option<&str>) -> Option<Vec<(usize, u8)>> {
        #[derive(PartialEq)]
        struct Step(f64, usize, u8);
        impl Eq for Step {}
        impl Ord for Step {
            fn cmp(&self, o: &Self) -> Ordering {
                o.0.total_cmp(&self.0).then_with(|| o.1.cmp(&self.1)).then_with(|| o.2.cmp(&self.2))
            }
        }
        impl PartialOrd for Step {
            fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
                Some(self.cmp(o))
            }
        }
        let goal: HashSet<(usize, u8)> = self.ends_in(to).into_iter().collect();
        if goal.is_empty() {
            return None;
        }
        let cost = |i: usize| -> f64 {
            self.sticks.get(i).map_or(f64::INFINITY, |s| s.len * if run.is_some() && s.run.as_deref() == run { 1.0 } else { 1.0 + FOREIGN })
        };
        // A node: stick `i` walked to its end `out` (entered by the other end). Its best cost and
        // the node it came from (none: entered at the start box).
        let mut best: HashMap<(usize, u8), (f64, Option<(usize, u8)>)> = HashMap::new();
        let mut heap = BinaryHeap::new();
        for (i, which) in self.ends_in(from) {
            let node = (i, 1 - which);
            let c = cost(i);
            if best.get(&node).is_none_or(|b| c < b.0) {
                best.insert(node, (c, None));
                heap.push(Step(c, node.0, node.1));
            }
        }
        let mut popped = 0usize;
        let mut reached: Option<(usize, u8)> = None;
        while let Some(Step(c, i, out)) = heap.pop() {
            popped += 1;
            if popped > MAX_SEARCH {
                return None;
            }
            if best.get(&(i, out)).is_some_and(|b| c > b.0) {
                continue;
            }
            if goal.contains(&(i, out)) {
                reached = Some((i, out));
                break;
            }
            let Some(s) = self.sticks.get(i) else { continue };
            let Some(p) = s.end(out) else { continue };
            for (j, by, dd) in self.ends_near(p, i, s.r) {
                let node = (j, 1 - by);
                let nc = c + dd + cost(j);
                if best.get(&node).is_none_or(|b| nc < b.0) {
                    best.insert(node, (nc, Some((i, out))));
                    heap.push(Step(nc, node.0, node.1));
                }
            }
        }
        let mut at = reached?;
        let mut rev: Vec<(usize, u8)> = Vec::new();
        for _ in 0..self.sticks.len().min(MAX_SEARCH) + 1 {
            rev.push((at.0, 1 - at.1));
            match best.get(&at).and_then(|b| b.1) {
                Some(prev) => at = prev,
                None => break,
            }
        }
        rev.reverse();
        Some(rev)
    }

    /// The path of a chain: each stick's centreline from the end it is entered by.
    fn path(&self, chain: &[(usize, u8)]) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = Vec::new();
        for (i, by) in chain {
            let Some(s) = self.sticks.get(*i) else { continue };
            let pts: Vec<Vec3> = if *by == 0 { s.line.clone() } else { s.line.iter().rev().copied().collect() };
            for p in pts {
                if out.last().is_none_or(|q| (*q - p).len() > 1e-6 * (1.0 + p.len())) && out.len() < MAX_POINTS {
                    out.push(p);
                }
            }
        }
        out
    }
}

/// The atom kind a piece carries (`conduit`, `connector`, `box`…).
fn atom_of(e: &Entity) -> String {
    text(&props::read(&e.common.xdata), super::ATOM_KEY)
}

/// The most a box a fitting names may measure across and still anchor a wire's end (a panel or
/// a piece of gear is anchored by its fitting and the wire's own end, not by its whole body).
const MAX_BOX_FT: f64 = 4.0;

/// Where a wire's two ends are anchored: at each end, the fitting its `connects` names and the
/// box that fitting is set on (each grown by the joint tolerance), the wire's own end apart.
fn anchors(d: &Drawing, e: &Entity, wire: &[Vec3], tol: f64, upf: f64) -> Option<(Vec<Bounds>, Vec<Bounds>)> {
    let (first, last) = (*wire.first()?, *wire.last()?);
    let bounds_of = |x: &Entity| match &x.kind {
        EntityKind::Mesh(m) => Bounds::of(&m.vertices),
        _ => None,
    };
    // Each fitting the wire names, with the boxes it is set on.
    let mut found: Vec<(Bounds, Vec<Bounds>)> = Vec::new();
    for h in super::connects_of(e).into_iter().take(8) {
        let Some(fit) = d.model.get(h) else { continue };
        let Some(b) = bounds_of(fit) else { continue };
        let mut boxes: Vec<Bounds> = Vec::new();
        for g in super::connects_of(fit).into_iter().take(8) {
            let Some(x) = d.model.get(g) else { continue };
            if is_stick(x) || is_wire(x) || matches!(atom_of(x).as_str(), "conduit" | "cable" | "wire") {
                continue;
            }
            if let Some(xb) = bounds_of(x).filter(|xb| (xb.hi - xb.lo).len() <= MAX_BOX_FT * upf) {
                boxes.push(xb.grown(tol));
            }
        }
        found.push((b.grown(tol), boxes));
    }
    let gap = |b: &Bounds, p: Vec3| {
        let c = Vec3::new(p.x.clamp(b.lo.x, b.hi.x), p.y.clamp(b.lo.y, b.hi.y), p.z.clamp(b.lo.z, b.hi.z));
        (c - p).len()
    };
    let mut ends: [Vec<Bounds>; 2] = [Vec::new(), Vec::new()];
    let mut put = |k: usize, f: &(Bounds, Vec<Bounds>)| {
        if let Some(v) = ends.get_mut(k) {
            v.push(f.0);
            v.extend(f.1.iter().copied());
        }
    };
    match found.as_slice() {
        [a, b] => {
            // Two: the pairing that keeps each nearer its end.
            let k = usize::from(gap(&a.0, first) + gap(&b.0, last) > gap(&b.0, first) + gap(&a.0, last));
            put(k, a);
            put(1 - k, b);
        }
        many => {
            for f in many {
                put(usize::from(gap(&f.0, last) < gap(&f.0, first)), f);
            }
        }
    }
    let [from, to] = ends;
    Some((from, to))
}

/// The point `p` as a region grown by `tol`.
fn around(p: Vec3, tol: f64) -> Bounds {
    Bounds { lo: p, hi: p }.grown(tol)
}

/// Path `pts` of a raceway with the wire's tail at each end kept: where the wire's old end
/// stands in the same fitting or box as the raceway's end (it runs on into its box past the end
/// of the stick), that end is kept.
fn with_tails(mut pts: Vec<Vec3>, old: &[Vec3], from: &[Bounds], to: &[Bounds]) -> Vec<Vec3> {
    let (Some(of), Some(ol)) = (old.first().copied(), old.last().copied()) else { return pts };
    let shared = |regions: &[Bounds], a: Vec3, b: Vec3| (a - b).len() > 1e-6 * (1.0 + a.len()) && regions.iter().any(|r| r.holds(a) && r.holds(b));
    if let Some(pf) = pts.first().copied()
        && shared(from, of, pf)
    {
        pts.insert(0, of);
    }
    if let Some(pl) = pts.last().copied()
        && shared(to, ol, pl)
    {
        pts.push(ol);
    }
    pts
}

/// Whether two paths are the same within `eps`: each one's points and the middle of each of its
/// legs on the other.
fn same_path(a: &[Vec3], b: &[Vec3], eps: f64) -> bool {
    let on = |x: &[Vec3], y: &[Vec3]| {
        x.iter().all(|p| to_line(*p, y) <= eps) && x.windows(2).all(|w| if let [p, q] = w { to_line((*p + *q) * 0.5, y) <= eps } else { true })
    };
    on(a, b) && on(b, a)
}

fn feet_text(v: f64) -> String {
    format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Whether the review on a wire is one this pass wrote.
fn our_review(ps: &Props) -> bool {
    let review = text(ps, "review");
    review.starts_with(GAP_WORDS) || review.starts_with(GONE_WORDS)
}

fn e_mesh(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

/// Wire `e` laid along `pts`: its new body and properties; `None` when it already lies there
/// (and carries no review of ours to take back).
fn relaid_wire(e: &Entity, pts: &[Vec3], upf: f64) -> Option<(Mesh, Props)> {
    let (old, r, sides) = line_of(e)?;
    let mut ps = props::read(&e.common.xdata);
    let ours = our_review(&ps);
    if same_path(&old, pts, upf / 96.0) {
        // Where it is already: only a review of ours taken back (the raceway is closed again).
        if !ours {
            return None;
        }
        ps.remove("review");
        return Some((e_mesh(e)?.clone(), ps));
    }
    let (old_len, new_len) = (path_len(&old), path_len(pts));
    let len_ft = text(&ps, "length_ft").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(old_len / upf);
    // Its makeup at the boxes (what its length holds beyond its path) kept.
    let makeup = (len_ft - old_len / upf).max(0.0);
    let ft = new_len / upf + makeup;
    if ps.get("design:length_ft").is_none() {
        ps.set(
            "design:length_ft",
            Prop::new(feet_text(len_ft), Source::computed())
                .with_unit("ft")
                .with_note("its length as the run was first laid, before its raceway was laid again"),
        );
    }
    ps.set("length_ft", Prop::new(feet_text(ft), Source::computed()).with_unit("ft"));
    ps.set("relaid", Prop::new(format!("laid again along its raceway as it now runs ({len_ft:.1} ft -> {ft:.1} ft)"), super::rule_source(RULE)));
    if ours {
        ps.remove("review");
    }
    let segs: Vec<(Vec3, Vec3)> = pts.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b)) } else { None }).collect();
    let mesh = super::follow::tubes(&segs, r, sides);
    if mesh.faces.is_empty() {
        return None;
    }
    // Its height follows its body (over the floor its old body and elevation gave).
    if let (Some(el), Some((z0, z1)), Some((o0, _))) = (
        text(&ps, "elevation").parse::<f64>().ok().filter(|v| v.is_finite()),
        super::build::z_range(&mesh),
        e_mesh(e).and_then(super::build::z_range),
    ) {
        let floor = o0 - el * upf;
        for (k, p) in super::build::elevation_props(z0, z1, floor, upf, false, &Source::computed()) {
            ps.set(k, p);
        }
    }
    Some((mesh, ps))
}

/// Wire `e` whose boxes no joined chain of sticks reaches: left where it is (body and length),
/// with a review; `None` when it already says so or carries a review of someone else's.
fn left_wire(e: &Entity, gone: bool) -> Option<(Mesh, Props)> {
    let mut ps = props::read(&e.common.xdata);
    let review = text(&ps, "review");
    if !review.is_empty() && !our_review(&ps) {
        return None;
    }
    let words = if gone {
        format!("{GONE_WORDS}: no stick stands at either of its boxes; the conductors are left where they were until a raceway is laid")
    } else {
        format!(
            "{GAP_WORDS}: no chain of sticks joined end to end reaches from one of its boxes to the other; the conductors are left where they were (length unchanged) until the raceway is closed"
        )
    };
    if review == words {
        return None;
    }
    ps.set("review", Prop::new(words, super::rule_source(RULE)));
    Some((e_mesh(e)?.clone(), ps))
}

/// What laying wires again did.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Rewired {
    pub runs: usize,
    pub wires: usize,
    /// Wires left where they were: their raceway is not closed between their boxes, or gone.
    pub no_path: usize,
    pub no_raceway: usize,
    pub ft_before: f64,
    pub ft_after: f64,
}

impl Rewired {
    pub(crate) fn json(&self) -> Value {
        json!({
            "runs": self.runs, "wiresRelaid": self.wires, "wiresLeftNotClosed": self.no_path, "wiresNoRaceway": self.no_raceway,
            "wireFtBefore": (self.ft_before * 10.0).round() / 10.0, "wireFtAfter": (self.ft_after * 10.0).round() / 10.0, "rule": RULE,
        })
    }
}

/// One wire's new body and properties.
type Change = (Handle, Mesh, Props);

/// A wire's raceway in `net` as it stands: the chain from its box to its other box and its path.
/// `None`: the wire has no body; `Some(None)`: no joined chain.
/// A wire's raceway: the chain of sticks and the wire's path along it (its tails in its boxes
/// kept); `Some(None)`: no joined chain.
type Raceway = Option<(Vec<(usize, u8)>, Vec<Vec3>)>;

/// A wire's raceway in `net` as it stands (module doc): first from the stick end where the wire
/// itself ends at each end (the raceway as built), else from the fittings and boxes its ends are
/// set on. `None`: the wire has no body.
fn raceway_of(d: &Drawing, net: &Net, e: &Entity, cache: &mut HashMap<String, Option<Vec<(usize, u8)>>>) -> Option<Raceway> {
    let (line, _, _) = line_of(e)?;
    let (first, last) = (*line.first()?, *line.last()?);
    let (boxes_from, boxes_to) = anchors(d, e, &line, net.tol, net.upf)?;
    let run = run_key(e);
    // Each end: the wire's own end when a stick ends there (or its `connects` names nothing),
    // else the fittings and boxes it is set on.
    let end = |p: Vec3, boxes: &[Bounds]| -> Vec<Bounds> {
        let own = around(p, net.tol);
        if boxes.is_empty() || !net.ends_in(std::slice::from_ref(&own)).is_empty() { vec![own] } else { boxes.to_vec() }
    };
    let (from, to) = (end(first, &boxes_from), end(last, &boxes_to));
    let key = format!("{from:?}|{to:?}|{run:?}");
    let chain = match cache.get(&key) {
        Some(c) => c.clone(),
        None => {
            let c = net.chain(&from, &to, run.as_deref()).or_else(|| {
                // The wire's own ends lead nowhere joined: from the fittings and boxes.
                let (f2, t2): (Vec<Bounds>, Vec<Bounds>) = (
                    boxes_from.iter().copied().chain([around(first, net.tol)]).collect(),
                    boxes_to.iter().copied().chain([around(last, net.tol)]).collect(),
                );
                if f2 == from && t2 == to { None } else { net.chain(&f2, &t2, run.as_deref()) }
            });
            cache.insert(key, c.clone());
            c
        }
    };
    Some(chain.map(|c| {
        let pts = with_tails(net.path(&c), &line, &boxes_from, &boxes_to);
        (c, pts)
    }))
}

/// Wires `wires` of `d` laid again along their raceways in `net` (each one whose raceway is
/// found; the others left with a review): what it does and the changes ([`apply`] writes them).
fn plan(d: &Drawing, net: &Net, wires: &[Handle]) -> (Rewired, Vec<Change>) {
    let mut done = Rewired::default();
    let mut changes: Vec<Change> = Vec::new();
    let mut cache: HashMap<String, Option<Vec<(usize, u8)>>> = HashMap::new();
    let mut runs: BTreeSet<String> = BTreeSet::new();
    for h in wires.iter().take(MAX_WIRES) {
        let Some(e) = d.model.get(*h) else { continue };
        let Some(chain) = raceway_of(d, net, e, &mut cache) else { continue };
        let change = match chain {
            Some((_, pts)) => {
                if pts.len() < 2 {
                    continue;
                }
                let Some((m, ps)) = relaid_wire(e, &pts, net.upf) else { continue };
                let was = text(&props::read(&e.common.xdata), "length_ft").parse::<f64>().unwrap_or(0.0);
                let now = text(&ps, "length_ft").parse::<f64>().unwrap_or(0.0);
                if (was - now).abs() > 1e-9 || !e_mesh(e).is_some_and(|o| o.vertices == m.vertices) {
                    done.ft_before += was;
                    done.ft_after += now;
                    done.wires += 1;
                }
                (m, ps)
            }
            None => {
                let gone = run_key(e).is_some_and(|r| !net.sticks.iter().any(|s| s.run.as_deref() == Some(r.as_str())));
                let Some((m, ps)) = left_wire(e, gone) else { continue };
                done.no_path += 1;
                done.no_raceway += usize::from(gone);
                (m, ps)
            }
        };
        if let Some(r) = run_key(e) {
            runs.insert(r);
        }
        changes.push((*h, change.0, change.1));
    }
    done.runs = runs.len();
    (done, changes)
}

fn apply(d: &mut Drawing, changes: Vec<Change>) {
    for (h, m, ps) in changes {
        let _ = d.modify_entity(h, |e| {
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
            e.kind = EntityKind::Mesh(m);
        });
    }
}

/// The wires the command made or moved itself (read before any follow-up changes the model).
pub(crate) fn touched_wires(before: &Drawing, d: &Drawing) -> HashSet<Handle> {
    let (added, modified, _) = before.model.changes(&d.model);
    added.iter().chain(modified.iter()).take(MAX_PIECES).filter(|h| d.model.get(**h).is_some_and(|e| is_wire(e))).copied().collect()
}

/// Whether wire body `wire` runs along stick `s` (its two ends and its middle on the wire).
fn runs_along(wire: &[Vec3], s: &Stick, slack: f64) -> bool {
    let mid = s.line.get(s.line.len() / 2).copied();
    let near = |p: Option<Vec3>| p.is_some_and(|p| to_line(p, wire) <= s.r + slack);
    near(s.line.first().copied()) && near(s.line.last().copied()) && near(mid)
}

/// After a command (and the follow-ups before this one): every wire whose raceway used a stick
/// that was moved, made, copied or erased laid again along its raceway as it now stands (module
/// doc); `hand`: the wires the command made or moved itself.
pub(crate) fn after_command(s: &mut Session, before: &Drawing, hand: &HashSet<Handle>) {
    let Ok(st) = s.state() else { return };
    let d = st.doc.clone();
    let (added, modified, erased) = before.model.changes(&d.model);
    // The sticks the command changed: where they stood (moved, erased) and where they stand now
    // (moved, made); and the runs their ids name (candidates, never the deciding fact).
    let mut was: Vec<Stick> = Vec::new();
    let mut now: BTreeSet<Handle> = BTreeSet::new();
    let mut named: BTreeSet<String> = BTreeSet::new();
    for h in modified.iter().take(MAX_PIECES) {
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        if !is_stick(a) && !is_stick(b) {
            continue;
        }
        if e_mesh(a).zip(e_mesh(b)).is_some_and(|(x, y)| x.vertices == y.vertices) {
            continue;
        }
        if let Some((l, r, _)) = line_of(a).filter(|_| is_stick(a))
            && let Some(st) = Stick::new(*h, l, r, run_key(a))
        {
            was.push(st);
        }
        if is_stick(b) {
            now.insert(*h);
        }
        named.extend(run_key(a).into_iter().chain(run_key(b)));
    }
    // Runs whose wires were made with them (a build, a routing, a split box's joining run) are
    // laid out already.
    let mut laid_out: HashSet<String> = HashSet::new();
    for h in added.iter().take(MAX_PIECES) {
        let Some(e) = d.model.get(*h) else { continue };
        if is_conductor(e) {
            if let Some(r) = run_key(e) {
                laid_out.insert(r);
            }
        } else if is_stick(e) {
            now.insert(*h);
            named.extend(run_key(e));
        }
    }
    for h in erased.iter().take(MAX_PIECES) {
        let Some(e) = before.model.get(*h).filter(|e| is_stick(e)) else { continue };
        if let Some((l, r, _)) = line_of(e)
            && let Some(st) = Stick::new(*h, l, r, run_key(e))
        {
            was.push(st);
        }
        named.extend(run_key(e));
    }
    if was.is_empty() && now.is_empty() {
        return;
    }
    let upf = super::follow::upf_of(&d);
    let slack = upf / 48.0;
    // The wires to look at: those of a run a changed stick names, and those whose body runs
    // along a stick that was moved or erased.
    let mut look: Vec<(Handle, bool)> = Vec::new();
    for e in d.model.iter().take(MAX_PIECES) {
        if !is_wire(e) || hand.contains(&e.handle) {
            continue;
        }
        let run = run_key(e);
        if run.as_ref().is_some_and(|r| laid_out.contains(r)) {
            continue;
        }
        let by_name = run.as_ref().is_some_and(|r| named.contains(r));
        let along = match e_mesh(e).and_then(|m| Bounds::of(&m.vertices)) {
            Some(wb) => {
                let mut hit = false;
                for st in &was {
                    if st.bounds.grown(st.r + slack).meets(&wb) && line_of(e).is_some_and(|(l, _, _)| runs_along(&l, st, slack)) {
                        hit = true;
                        break;
                    }
                }
                hit
            }
            None => false,
        };
        if (by_name || along) && !is_pigtail(e) {
            look.push((e.handle, along));
            if look.len() >= MAX_WIRES {
                break;
            }
        }
    }
    if look.is_empty() {
        return;
    }
    let net = Net::of(&d, upf);
    let now_ix: HashSet<usize> = now.iter().filter_map(|h| net.by_handle.get(h).copied()).collect();
    // A wire's raceway used a changed stick: it ran along one moved or erased, or it now runs
    // through one moved or made. Any other wire is not this command's business.
    let mut cache: HashMap<String, Option<Vec<(usize, u8)>>> = HashMap::new();
    let mut wires: Vec<Handle> = Vec::new();
    for (h, along) in look {
        let Some(e) = d.model.get(h) else { continue };
        let through = matches!(raceway_of(&d, &net, e, &mut cache), Some(Some((c, _))) if c.iter().any(|(i, _)| now_ix.contains(i)));
        if along || through {
            wires.push(h);
        }
    }
    let (done, changes) = plan(&d, &net, &wires);
    if changes.is_empty() {
        return;
    }
    let Ok(dm) = s.doc_mut() else { return };
    apply(dm, changes);
    if done.wires + done.no_path > 0 {
        s.echo(format!(
            "{} run(s)' wires laid again along their raceway: {} wire(s), {:.1} ft -> {:.1} ft{}",
            done.runs,
            done.wires,
            done.ft_before,
            done.ft_after,
            if done.no_path > 0 {
                format!("; {} left where they were: their raceway is not closed between their boxes (a review)", done.no_path)
            } else {
                String::new()
            }
        ));
    }
}

/// What the check found.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Checked {
    pub runs: usize,
    pub wires: usize,
    /// Wires leaving the sticks somewhere along them, and how far (feet, sampled).
    pub outside: usize,
    pub outside_ft: f64,
    /// Wires in no stick at all, of a run with no stick left.
    pub no_raceway: usize,
    /// The runs whose wires leave their sticks, and those wires.
    pub runs_outside: BTreeSet<String>,
    pub wires_outside: Vec<Handle>,
    pub samples: Vec<String>,
}

impl Checked {
    pub(crate) fn json(&self) -> Value {
        json!({
            "runs": self.runs, "wires": self.wires, "wiresOutside": self.outside, "wireFtOutside": (self.outside_ft * 10.0).round() / 10.0,
            "runsOutside": self.runs_outside.len(), "wiresNoRaceway": self.no_raceway, "samples": self.samples, "rule": RULE,
        })
    }
}

/// The check of wires `wires` of `d` against the sticks of `net` (module doc).
fn check_wires(d: &Drawing, net: &Net, wires: &[Handle]) -> Checked {
    let upf = net.upf;
    let mut out = Checked::default();
    let mut runs: BTreeSet<String> = BTreeSet::new();
    let run_sticks: HashSet<&str> = net.sticks.iter().filter_map(|s| s.run.as_deref()).collect();
    for h in wires.iter().take(MAX_WIRES) {
        let Some(e) = d.model.get(*h) else { continue };
        let Some((line, _, _)) = line_of(e) else { continue };
        let run = run_key(e).unwrap_or_default();
        runs.insert(run.clone());
        out.wires += 1;
        // Each corner, and points along each leg (at most MAX_ALONG along the wire).
        let total = path_len(&line);
        let step = (upf / 4.0).max(total / MAX_ALONG as f64).max(1e-9);
        let (mut off, mut any_in) = (0.0, false);
        let mut first_off: Option<Vec3> = None;
        for w in line.windows(2) {
            let [a, b] = w else { continue };
            let len = (*b - *a).len();
            let n = ((len / step).ceil() as usize).clamp(1, MAX_ALONG);
            for k in 0..=n {
                let p = *a + (*b - *a) * (k as f64 / n as f64);
                if net.inside(p) {
                    any_in = true;
                } else {
                    if k < n {
                        off += len / n as f64;
                    }
                    first_off.get_or_insert(p);
                }
            }
        }
        let Some(p) = first_off else { continue };
        if !any_in && !run_sticks.contains(run.as_str()) {
            out.no_raceway += 1;
            continue;
        }
        out.outside += 1;
        out.outside_ft += off / upf;
        out.runs_outside.insert(run.clone());
        out.wires_outside.push(*h);
        if out.samples.len() < MAX_SAMPLES {
            out.samples.push(format!("run {run}: wire {} leaves its raceway at {:.1},{:.1},{:.1} ft", h.hex(), p.x / upf, p.y / upf, p.z / upf));
        }
    }
    out.runs = runs.len();
    out
}

/// Every run's conductor of `d` (of the runs `want` only, when given).
fn conductors(d: &Drawing, want: Option<&BTreeSet<String>>) -> Vec<Handle> {
    d.model
        .iter()
        .take(MAX_PIECES)
        .filter(|e| is_conductor(e))
        .filter(|e| want.is_none_or(|w| run_key(e).is_some_and(|r| w.contains(&r))))
        .map(|e| e.handle)
        .take(MAX_WIRES)
        .collect()
}

/// The check of every run of `d` (module doc).
pub(crate) fn check(d: &Drawing) -> Checked {
    check_wires(d, &Net::of(d, super::follow::upf_of(d)), &conductors(d, None))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("conduit.rewire", "Rewire Run", run_rewire).params(
        "{run?: name (a piece's `run` property), handle?: hex (any piece of the run: a stick, a fitting, a wire), all?: bool (every wire that leaves its raceway), dry_run?: bool} → {runs: [name], rewired: {runs, wiresRelaid, wiresLeftNotClosed, wiresNoRaceway, wireFtBefore, wireFtAfter}, check: {before, after (none on a dry run)}}: the conductors of one run laid again along their raceway as it now stands (the sticks joined end to end from one of each wire's boxes to the other, whatever run id they carry), every other wire untouched; each wire's length follows its path (its makeup kept), the build's length kept beside it (`design:length_ft`) with the reason (`relaid`); a wire whose boxes no joined chain of sticks reaches is left where it is and marked for review. The wires follow their sticks after every edit by themselves: this is for a model edited before they did",
    )]
}

fn run_rewire(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.rewire";
    let all = bool_param(C, p, "all")?.unwrap_or(false);
    let dry = bool_param(C, p, "dry_run")?.unwrap_or(false);
    let run = match p.get("run") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) if !t.trim().is_empty() && t.len() <= 300 => Some(t.trim().to_string()),
        Some(_) => return Err(bad(C, "`run` must be a run's name (up to 300 characters)")),
    };
    let handle = match p.get("handle") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(Handle::parse_hex).ok_or_else(|| bad(C, "`handle` must be a hex handle"))?),
    };
    let d = s.doc()?;
    let net = Net::of(d, super::follow::upf_of(d));
    let (want, wires): (BTreeSet<String>, Vec<Handle>) = match (run, handle, all) {
        (Some(r), None, false) => {
            let want = BTreeSet::from([r]);
            let ws = conductors(d, Some(&want));
            if ws.is_empty() && !net.sticks.iter().any(|st| st.run.as_ref().is_some_and(|x| want.contains(x))) {
                return Err(bad(C, format!("no piece of the model is on run {}", want.iter().next().cloned().unwrap_or_default())));
            }
            (want, ws)
        }
        (None, Some(h), false) => {
            let e = d.model.get(h).ok_or_else(|| bad(C, format!("there is no object {} in the model", h.hex())))?;
            let r = run_of(e).ok_or_else(|| bad(C, format!("{} is not a piece of a run (no `run` property)", h.hex())))?;
            let want = BTreeSet::from([r]);
            let ws = conductors(d, Some(&want));
            (want, ws)
        }
        (None, None, true) => {
            let c = check_wires(d, &net, &conductors(d, None));
            (c.runs_outside, c.wires_outside)
        }
        _ => return Err(bad(C, "name one run (`run` or `handle`), or give `all: true`")),
    };
    let before = check_wires(d, &net, &wires);
    let (done, changes) = plan(d, &net, &wires);
    let (done, after) = if dry {
        (done, None)
    } else if changes.is_empty() {
        (done, Some(before.clone()))
    } else {
        let dm = s.doc_mut()?;
        apply(dm, changes);
        let after = check_wires(dm, &net, &wires);
        s.touch();
        if done.wires + done.no_path > 0 {
            s.echo(format!("{} run(s)' wires laid again along their raceway: {} wire(s)", done.runs, done.wires));
        }
        (done, Some(after))
    };
    Ok(json!({
        "runs": want.iter().take(5_000).collect::<Vec<_>>(),
        "rewired": done.json(),
        "check": {"before": before.json(), "after": after.map(|a| a.json())},
        "dry_run": dry,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn net(lines: &[(&str, Vec<Vec3>)]) -> Net {
        let sticks = lines
            .iter()
            .enumerate()
            .filter_map(|(i, (run, l))| Stick::new(Handle(0x100 + i as u64), l.clone(), 0.4, Some((*run).to_string())))
            .collect();
        Net::of_sticks(sticks, 12.0)
    }

    fn at(p: Vec3) -> Vec<Bounds> {
        vec![Bounds { lo: p, hi: p }.grown(1.0)]
    }

    #[test]
    fn a_detour_is_walked_stick_to_stick_whatever_way_each_was_drawn() {
        // Round an opening: in along x, up and over, back down, out along x; the middle sticks
        // drawn backwards and listed out of order.
        let n = net(&[
            ("a", vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)]),
            ("a", vec![v(10.0, 18.0, 0.0), v(30.0, 18.0, 0.0)]),
            ("a", vec![v(10.0, 0.0, 0.0), v(10.0, 18.0, 0.0)]),
            ("a", vec![v(40.0, 0.0, 0.0), v(30.0, 0.0, 0.0)]),
            ("a", vec![v(30.0, 0.0, 0.0), v(30.0, 18.0, 0.0)]),
        ]);
        let c = n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(40.0, 0.0, 0.0)), Some("a")).expect("joined");
        let pts = n.path(&c);
        assert_eq!(pts, vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 18.0, 0.0), v(30.0, 18.0, 0.0), v(30.0, 0.0, 0.0), v(40.0, 0.0, 0.0)]);
        assert!((path_len(&pts) - 76.0).abs() < 1e-9);
        // From the other box: the same path reversed.
        let r = n.path(&n.chain(&at(v(40.0, 0.0, 0.0)), &at(v(0.0, 0.0, 0.0)), Some("a")).expect("joined"));
        assert_eq!(r, pts.iter().rev().copied().collect::<Vec<_>>());
    }

    #[test]
    fn a_gap_between_sticks_is_no_raceway_and_a_joint_within_the_tolerance_is() {
        let n = net(&[("a", vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)]), ("a", vec![v(16.0, 0.0, 0.0), v(30.0, 0.0, 0.0)])]);
        assert!(n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(30.0, 0.0, 0.0)), Some("a")).is_none(), "6 in apart is not joined");
        let n = net(&[("a", vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)]), ("a", vec![v(10.5, 0.0, 0.0), v(30.0, 0.0, 0.0)])]);
        assert_eq!(n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(30.0, 0.0, 0.0)), Some("a")).map(|c| c.len()), Some(2));
        assert!(net(&[]).chain(&at(v(0.0, 0.0, 0.0)), &at(v(30.0, 0.0, 0.0)), None).is_none());
    }

    #[test]
    fn membership_is_where_a_stick_stands_not_the_run_id_it_carries() {
        // Run b's middle stick is a copy of a stick of run a (it carries a's id); run a's own
        // sticks stand 50 ft away. b's raceway goes through the copy; a's never leaves its own.
        let n = net(&[
            ("b", vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)]),
            ("a", vec![v(10.0, 0.0, 0.0), v(20.0, 0.0, 0.0)]),
            ("b", vec![v(20.0, 0.0, 0.0), v(30.0, 0.0, 0.0)]),
            ("a", vec![v(0.0, 600.0, 0.0), v(10.0, 600.0, 0.0)]),
            ("a", vec![v(10.0, 600.0, 0.0), v(30.0, 600.0, 0.0)]),
        ]);
        let b = n.path(&n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(30.0, 0.0, 0.0)), Some("b")).expect("b joined through the copy"));
        assert!((path_len(&b) - 30.0).abs() < 1e-9 && b.iter().all(|p| p.y == 0.0), "{b:?}");
        let a = n.path(&n.chain(&at(v(0.0, 600.0, 0.0)), &at(v(30.0, 600.0, 0.0)), Some("a")).expect("a joined"));
        assert!((path_len(&a) - 30.0).abs() < 1e-9 && a.iter().all(|p| p.y == 600.0), "{a:?}");
    }

    #[test]
    fn a_runs_own_raceway_is_kept_beside_a_shorter_one_of_another_run_between_the_same_boxes() {
        // Two boxes 10 apart: run a dips under (a U, 30 long), run b goes straight across.
        let n = net(&[
            ("a", vec![v(0.0, 0.0, 0.0), v(0.0, 0.0, -10.0), v(10.0, 0.0, -10.0)]),
            ("a", vec![v(10.0, 0.0, -10.0), v(10.0, 0.0, 0.0)]),
            ("b", vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)]),
        ]);
        let a = n.path(&n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(10.0, 0.0, 0.0)), Some("a")).expect("a joined"));
        assert!((path_len(&a) - 30.0).abs() < 1e-9, "a's wires stay in a's own raceway: {a:?}");
        let b = n.path(&n.chain(&at(v(0.0, 0.0, 0.0)), &at(v(10.0, 0.0, 0.0)), Some("b")).expect("b joined"));
        assert!((path_len(&b) - 10.0).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn a_wires_tail_in_its_box_past_the_end_of_the_stick_is_kept() {
        let boxed = vec![Bounds { lo: v(9.0, -1.0, -3.0), hi: v(11.0, 1.0, 1.0) }];
        let start = vec![Bounds { lo: v(-1.0, -1.0, -1.0), hi: v(1.0, 1.0, 1.0) }];
        let old = vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 0.0, -2.0)];
        let pts = with_tails(vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)], &old, &start, &boxed);
        assert_eq!(pts, old, "the wire runs on from the stick's end to its old end in the box");
        // An old end outside the box (the wire moved away by hand) is not kept.
        let moved = vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 24.0, -2.0)];
        assert_eq!(with_tails(vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)], &moved, &start, &boxed).len(), 2);
    }

    #[test]
    fn the_same_path_drawn_with_extra_points_is_the_same() {
        let a = vec![v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        let b = vec![v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(10.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        assert!(same_path(&a, &b, 0.1));
        let c = vec![v(0.0, 0.0, 0.0), v(10.0, 5.0, 0.0)];
        assert!(!same_path(&a, &c, 0.1));
    }
}
