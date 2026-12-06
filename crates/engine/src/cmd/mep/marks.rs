//! The linework of a printed plumbing plan that is the drawing's marks, not its pipe (Q6890). A
//! pipe is drawn in straight lines, turning at its fittings; read line by line, a plan's marks
//! came in as pipe with it (a revision cloud traced as a zigzag of gas pipe round the kitchen, a
//! fixture tag's pill and its leader as water pipe). Taken out before the plan's pipe is traced:
//! - curves ([`curve_spans`]): a revision cloud's scallops, circles and ovals (a fixture's bowl,
//!   a symbol's ring, a door's swing, the dot a leader ends on). A curve that carries on into a
//!   straight line is a pipe's bend or fitting drawn round, and stays;
//!   A symbol drawn on a line (a cleanout's ring along a main) is taken out and the line runs on
//!   through it;
//! - slanting hatching ([`hatching`]): a fill's lines, or a pair of them taken for a pipe drawn
//!   double;
//! - the outlines round lettering ([`rings`]): the pill round a fixture's tag, the hexagon round a
//!   keynote's number, a box or circle round a tag, a revision's triangle;
//! - the leaders from those outlines and from labels themselves, and the arrowheads they end on
//!   ([`ring_leaders`], [`text_leaders`]): a label whose leader ends on a dot or a symbol names
//!   the pipe there ([`Stripped::tips`]);
//! - the outline of a fixture or a piece of equipment a ringed tag's leader points at, drawn as
//!   objects of its own.
//!
//! Each object keeps its pieces that are none of these: a pill and its leader drawn as one path
//! both go, a pipe drawn on round a bend stays whole.

use cadaddy_doc::{Entity, EntityKind};
use cadaddy_geom::Vec2;
use std::collections::HashMap;
use std::sync::Arc;

/// A curve is drawn as chords at most this long (feet, on the plan) ...
const CURVE_CHORD_FT: f64 = 1.0;
/// ... each turning from the one before by this much at least (degrees) ...
const CURVE_TURN_MIN_DEG: f64 = 0.5;
/// ... and at most this much, all of them the same way ...
const CURVE_TURN_MAX_DEG: f64 = 45.0;
/// ... at least this many turns ...
const CURVE_MIN_TURNS: usize = 2;
/// ... turning this far (degrees) in all.
const CURVE_MIN_TOTAL_DEG: f64 = 40.0;
/// Another object carries a curve's end on when it starts this near it (inches, on the plan).
const JOIN_IN: f64 = 0.5;
/// Hatching: at least this many straight lines side by side, all one way (slanting more than
/// [`HATCH_SQUARE_DEG`] off square to the sheet) ...
const HATCH_MIN_LINES: usize = 6;
const HATCH_SQUARE_DEG: f64 = 5.0;
/// ... each the next no more than this far on (feet) ...
const HATCH_GAP_FT: f64 = 1.0;
/// ... evenly (each gap within this share of the one before) ...
const HATCH_EVEN: f64 = 0.25;
/// ... (or as many times, a line or two missing) ...
const HATCH_SKIP: usize = 3;
/// ... and their ends each side in line (turning less than this, degrees, from one to the
/// next; at a share [`HATCH_ALIGNED`] of them at least: the hatched area's edges).
const HATCH_END_DEG: f64 = 5.0;
const HATCH_ALIGNED: f64 = 0.6;
/// A drawn arc (a bulge) is looked at as chords turning at most this much each (degrees).
const ARC_STEP_DEG: f64 = 10.0;
/// A ring round lettering lies no farther than this many of its heights past the lettering ...
const RING_REACH_H: f64 = 3.0;
/// ... and goes round its middle by this much at least (degrees): a pill, a hexagon, a box, a
/// circle; not lines passing by on its sides.
const RING_COVER_DEG: usize = 300;
/// The smallest outline a ringed tag points at (feet across: a fixture, a piece of equipment;
/// not a valve's symbol).
const OUTLINE_MIN_FT: f64 = 1.0;
/// The biggest ring (feet across).
const RING_MAX_FT: f64 = 8.0;
/// Lettering looked at for a ring: a tag, a number (characters, at most).
const RING_MAX_CHARS: usize = 16;
/// A label's own leader (it has no ring) starts this near its lettering's line (text heights) ...
const TEXT_LEADER_START_H: f64 = 1.0;
/// ... and, square or at 45° (as a pipe runs: within [`PIPE_ANGLE_DEG`]), is at most this long
/// (feet) to the mark it ends on.
const TEXT_LEADER_SQUARE_FT: f64 = 4.0;
/// A line runs as a pipe does within this (degrees) of square or 45°.
const PIPE_ANGLE_DEG: f64 = 3.0;
/// A ring's box takes in lines this many text heights past it (the lettering's own strokes, a
/// pill's ends).
const RING_SLACK_H: f64 = 0.25;
/// A leader from a ring is at most this many lines (a shoulder, the slant to its arrow) ...
const LEADER_LINES: usize = 3;
/// ... and at most this long (feet).
const LEADER_MAX_FT: f64 = 12.0;
/// A leader runs in line with its label's lettering within this (degrees).
const IN_LINE_DEG: f64 = 10.0;
/// An arrowhead at a leader's end is at most this many text heights across.
const ARROW_MAX_H: f64 = 3.0;
/// Most lettering looked at for rings, and most lines.
const MAX_RING_LETTERING: usize = 50_000;
const MAX_LINES: usize = 400_000;
/// Lettering strokes the import made (each letter's lines): no outline's.
const LETTERING_LAYER: &str = "PDF-SHX-SOURCE";

/// What was taken out of a plan's linework as its marks (feet, on the plan).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Marks {
    pub curves_ft: f64,
    pub rings: usize,
    pub rings_ft: f64,
    pub leaders_ft: f64,
    pub outlines_ft: f64,
    pub hatch_ft: f64,
    /// Not a mark: the lines read as pipe that no line type, tag or rule could give a service
    /// they can be (a line typed vent but sized smaller than any vent, with no tag of a service
    /// that size allows, Q6963), left untyped and reported. Not in [`Marks::total_ft`].
    pub untyped_ft: f64,
    /// Not a mark either: the plan's pipe was read as drawn double (its two lines, to scale), so
    /// what it draws on its pipe is drawn as it is built (Q6982: valves drawn as their bodies).
    pub double_line: bool,
}

impl Marks {
    /// All the linework taken out (feet).
    pub fn total_ft(&self) -> f64 {
        self.curves_ft + self.rings_ft + self.leaders_ft + self.outlines_ft + self.hatch_ft
    }
    /// Two plans' together.
    pub fn plus(&self, o: &Marks) -> Marks {
        Marks {
            curves_ft: self.curves_ft + o.curves_ft,
            rings: self.rings + o.rings,
            rings_ft: self.rings_ft + o.rings_ft,
            leaders_ft: self.leaders_ft + o.leaders_ft,
            outlines_ft: self.outlines_ft + o.outlines_ft,
            hatch_ft: self.hatch_ft + o.hatch_ft,
            untyped_ft: self.untyped_ft + o.untyped_ft,
            double_line: self.double_line || o.double_line,
        }
    }
}

/// One object's linework, its arcs drawn as chords: its points, and whether each line from one
/// point to the next is taken out.
struct Path {
    pts: Vec<Vec2>,
    cut: Vec<bool>,
    /// Closed: its last point is its first.
    closed: bool,
    /// A symbol drawn on its line was taken out of it (the line runs on through).
    changed: bool,
}

/// The object's points (arcs as chords, closed ones round to their first point again, no point
/// repeated), or `None` for an object that is no line work.
fn path_of(e: &Entity) -> Option<(Vec<Vec2>, bool)> {
    let (mut pts, closed) = match &e.kind {
        EntityKind::Line(l) => (vec![l.a.xy(), l.b.xy()], false),
        EntityKind::LwPolyline(p) => {
            let n = p.vertices.len();
            let mut pts: Vec<Vec2> = Vec::with_capacity(n + 1);
            let segs = if p.closed { n } else { n.saturating_sub(1) };
            for i in 0..segs {
                let (Some(a), Some(b)) = (p.vertices.get(i), p.vertices.get((i + 1) % n.max(1))) else { break };
                pts.push(a.p);
                // A bulge: its arc as chords of at most ARC_STEP_DEG.
                let turn = 4.0 * a.bulge.atan();
                if turn.is_finite() && turn.abs() > 1e-6 && a.p.dist(b.p) > 0.0 {
                    let steps = (turn.abs().to_degrees() / ARC_STEP_DEG).ceil().clamp(2.0, 36.0) as usize;
                    let chord = b.p - a.p;
                    let half = 0.5 * a.p.dist(b.p);
                    let r = half / (0.5 * turn).sin();
                    let mid = (a.p + b.p) * 0.5;
                    // The centre: off the chord's middle, on the bulge's other side.
                    let n = Vec2::new(-chord.y, chord.x) * (1.0 / (2.0 * half));
                    let c = mid + n * (r * (0.5 * turn).cos());
                    let a0 = (a.p.y - c.y).atan2(a.p.x - c.x);
                    for k in 1..steps {
                        let t = a0 + turn * k as f64 / steps as f64;
                        pts.push(Vec2::new(c.x + r.abs() * t.cos(), c.y + r.abs() * t.sin()));
                    }
                }
            }
            if let Some(last) = if p.closed { p.vertices.first() } else { p.vertices.last() } {
                pts.push(last.p);
            }
            (pts, p.closed)
        }
        _ => return None,
    };
    pts.dedup_by(|b, a| a.dist(*b) <= 1e-9);
    (pts.len() >= 2 && pts.iter().all(|p| p.is_finite())).then_some((pts, closed))
}

/// The signed turn (degrees, left positive) from `a→b` to `b→c`.
fn turn(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let (u, v) = (b - a, c - b);
    (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y).to_degrees()
}

/// The curves along a path (`chord`: the longest chord of a curve, drawing units): each the
/// first and last of its lines (by index), for the curves that carry on into a straight line at
/// neither end (a pipe's bend or a fitting drawn round does; a scallop, a circle, a leader's dot,
/// a door's swing does not). `beyond`: whether another object carries a straight line on from a
/// point of the path's ends, heading out the given way (a bend drawn as an object of its own).
pub(super) fn curve_spans(pts: &[Vec2], closed: bool, chord: f64, beyond: &dyn Fn(Vec2, Vec2) -> bool) -> Vec<(usize, usize)> {
    let n = pts.len().saturating_sub(1);
    let len = |i: usize| match (pts.get(i), pts.get(i + 1)) {
        (Some(a), Some(b)) => a.dist(*b),
        _ => f64::INFINITY,
    };
    // The turn at the point between line i - 1 and line i.
    let turn_at = |i: usize| match (i.checked_sub(1).and_then(|j| pts.get(j)), pts.get(i), pts.get(i + 1)) {
        (Some(a), Some(b), Some(c)) => turn(*a, *b, *c),
        _ => f64::NAN,
    };
    let bends = |t: f64| t.is_finite() && t.abs() >= CURVE_TURN_MIN_DEG && t.abs() <= CURVE_TURN_MAX_DEG;
    let mut out = Vec::new();
    let mut i = 1;
    while i < n {
        // A curve: short lines i - 1 .. j, each turning from the last one way.
        let t0 = turn_at(i);
        if !(bends(t0) && len(i - 1) <= chord && len(i) <= chord) {
            i += 1;
            continue;
        }
        let (mut j, mut total, mut turns) = (i, t0.abs(), 1usize);
        while j + 1 < n {
            let t = turn_at(j + 1);
            if bends(t) && t.signum() == t0.signum() && len(j + 1) <= chord {
                j += 1;
                total += t.abs();
                turns += 1;
            } else {
                break;
            }
        }
        let (first, last) = (i - 1, j);
        if turns >= CURVE_MIN_TURNS && total >= CURVE_MIN_TOTAL_DEG {
            // Carries on into a straight line at an end: the line beyond is longer than a chord
            // and turns from the curve no more than a chord may.
            let on = |k: usize, at: usize| len(k) > chord && turn_at(at).abs() <= CURVE_TURN_MAX_DEG;
            let heading = |from: Option<&Vec2>, to: Option<&Vec2>| match (from, to) {
                (Some(a), Some(b)) if a.dist(*b) > 0.0 => Some((*b, (*b - *a) * (1.0 / a.dist(*b)))),
                _ => None,
            };
            let start_on = match first.checked_sub(1) {
                Some(k) => on(k, first),
                None => heading(pts.get(1), pts.first()).is_some_and(|(p, d)| beyond(p, d)),
            };
            let end_on = if last + 1 < n {
                on(last + 1, last + 1)
            } else {
                heading(pts.get(n.saturating_sub(1)), pts.get(n)).is_some_and(|(p, d)| beyond(p, d))
            };
            let bend = !closed && (start_on || end_on);
            if !bend {
                out.push((first, last));
            }
        }
        i = j + 1;
    }
    out
}

/// A grid of lines by the cells their boxes touch.
struct Grid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    fn key(&self, p: Vec2) -> Option<(i64, i64)> {
        let (x, y) = ((p.x / self.cell).floor(), (p.y / self.cell).floor());
        (x.abs() < 1e12 && y.abs() < 1e12).then_some((x as i64, y as i64))
    }
    fn add(&mut self, a: Vec2, b: Vec2, i: usize) {
        let (Some(lo), Some(hi)) = (self.key(Vec2::new(a.x.min(b.x), a.y.min(b.y))), self.key(Vec2::new(a.x.max(b.x), a.y.max(b.y)))) else { return };
        // (A line across more than a few hundred cells is a sheet's border: no ring's.)
        if (hi.0 - lo.0 + 1).saturating_mul(hi.1 - lo.1 + 1) > 400 {
            return;
        }
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                self.cells.entry((x, y)).or_default().push(i);
            }
        }
    }
    fn near(&self, lo: Vec2, hi: Vec2) -> Vec<usize> {
        let (Some(a), Some(b)) = (self.key(lo), self.key(hi)) else { return Vec::new() };
        let mut v = Vec::new();
        for x in a.0..=b.0.min(a.0.saturating_add(32)) {
            for y in a.1..=b.1.min(a.1.saturating_add(32)) {
                v.extend(self.cells.get(&(x, y)).into_iter().flatten().copied());
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// The lines on closed loops: those joined end to end (within `tol`) that no single line's
/// taking away would part (not a leader hanging off a loop, nor a line between two loops), in
/// sets joined to each other. `lines`: their two ends; `use_line`: the lines looked at.
fn loops(lines: &[(Vec2, Vec2)], use_line: &[bool], tol: f64) -> Vec<Vec<usize>> {
    // The points the lines end at, those within `tol` of each other one.
    let mut grid = Grid { cell: tol.max(1e-9) * 4.0, cells: HashMap::new() };
    let mut nodes: Vec<Vec2> = Vec::new();
    let mut node = |p: Vec2, grid: &mut Grid| -> usize {
        let r = Vec2::new(tol, tol);
        if let Some(k) = grid.near(p - r, p + r).into_iter().find(|k| nodes.get(*k).is_some_and(|q| q.dist(p) <= tol)) {
            return k;
        }
        nodes.push(p);
        grid.add(p, p, nodes.len() - 1);
        nodes.len() - 1
    };
    let mut edges: Vec<(usize, usize, usize)> = Vec::new();
    for (i, (a, b)) in lines.iter().enumerate() {
        if !use_line.get(i).copied().unwrap_or(false) {
            continue;
        }
        let (u, v) = (node(*a, &mut grid), node(*b, &mut grid));
        if u != v {
            edges.push((u, v, i));
        }
    }
    let n = nodes.len();
    let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (e, (u, v, _)) in edges.iter().enumerate() {
        if let Some(a) = adj.get_mut(*u) {
            a.push((*v, e));
        }
        if let Some(a) = adj.get_mut(*v) {
            a.push((*u, e));
        }
    }
    // The bridges (depth first, each node's earliest reach).
    let mut disc = vec![usize::MAX; n];
    let mut low = vec![usize::MAX; n];
    let mut bridge = vec![false; edges.len()];
    let mut time = 0usize;
    for root in 0..n {
        if disc.get(root).is_none_or(|d| *d != usize::MAX) {
            continue;
        }
        if let (Some(d), Some(l)) = (disc.get_mut(root), low.get_mut(root)) {
            (*d, *l) = (time, time);
        }
        time += 1;
        let mut stack: Vec<(usize, usize, usize)> = vec![(root, usize::MAX, 0)];
        while let Some((u, from, next)) = stack.last().copied() {
            if let Some(&(v, e)) = adj.get(u).and_then(|a| a.get(next)) {
                if let Some(top) = stack.last_mut() {
                    top.2 += 1;
                }
                if e == from {
                    continue;
                }
                match disc.get(v).copied() {
                    Some(usize::MAX) => {
                        if let (Some(d), Some(l)) = (disc.get_mut(v), low.get_mut(v)) {
                            (*d, *l) = (time, time);
                        }
                        time += 1;
                        stack.push((v, e, 0));
                    }
                    Some(dv) => {
                        if let Some(l) = low.get_mut(u) {
                            *l = (*l).min(dv);
                        }
                    }
                    None => {}
                }
            } else {
                stack.pop();
                if let Some(&(p, _, _)) = stack.last() {
                    let lu = low.get(u).copied().unwrap_or(usize::MAX);
                    if let Some(l) = low.get_mut(p) {
                        *l = (*l).min(lu);
                    }
                    if lu > disc.get(p).copied().unwrap_or(0)
                        && let Some(b) = bridge.get_mut(from)
                    {
                        *b = true;
                    }
                }
            }
        }
    }
    // The lines left, by the sets they join.
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = parent.get(i) {
            if p == i {
                break;
            }
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(x) = parent.get_mut(i) {
                *x = gp;
            }
            i = p;
        }
        i
    }
    for ((u, v, _), b) in edges.iter().zip(&bridge) {
        if !b {
            let (ru, rv) = (root(&mut parent, *u), root(&mut parent, *v));
            if let Some(x) = parent.get_mut(ru) {
                *x = rv;
            }
        }
    }
    let mut sets: HashMap<usize, Vec<usize>> = HashMap::new();
    for ((u, _, i), b) in edges.iter().zip(&bridge) {
        if !b {
            sets.entry(root(&mut parent, *u)).or_default().push(*i);
        }
    }
    let mut out: Vec<Vec<usize>> = sets.into_values().collect();
    out.sort_unstable();
    out
}

/// How far round `c` (degrees, by whole degrees) the lines go.
fn cover(c: Vec2, lines: &mut dyn Iterator<Item = (Vec2, Vec2)>) -> usize {
    let mut seen = [false; 360];
    for (p, q) in lines {
        let (a0, a1) = ((p.y - c.y).atan2(p.x - c.x).to_degrees(), (q.y - c.y).atan2(q.x - c.x).to_degrees());
        let mut span = a1 - a0;
        if span > 180.0 {
            span -= 360.0;
        } else if span < -180.0 {
            span += 360.0;
        }
        let (from, to) = if span >= 0.0 { (a0, a0 + span) } else { (a0 + span, a0) };
        let mut deg = from.floor();
        while deg < to {
            if let Some(x) = seen.get_mut(deg.rem_euclid(360.0) as usize) {
                *x = true;
            }
            deg += 1.0;
        }
    }
    seen.iter().filter(|x| **x).count()
}

/// The rings round lettering (see the module): each ring's box `[lo, hi]`, its text height, the
/// lines of the ring and lying wholly in its box (`lines`: their two ends), and which of the
/// closed loops (`sets`: [`loops`]) it is. A ring is lines on a closed loop that goes
/// round a label's middle ([`RING_COVER_DEG`]), no farther than [`RING_REACH_H`] of its text
/// heights past its lettering and [`RING_MAX_FT`] across. `lettering`: each label's middle line
/// ([`super::label_line`]), height and characters.
pub(super) fn rings(
    lettering: &[([Vec2; 2], f64, usize)],
    lines: &[(Vec2, Vec2)],
    sets: &[Vec<usize>],
    upf: f64,
) -> Vec<([Vec2; 2], f64, Vec<usize>, usize)> {
    let mut hs: Vec<f64> = lettering.iter().map(|l| l.1).filter(|h| h.is_finite() && *h > 0.0).collect();
    if hs.is_empty() || lines.is_empty() || !(upf.is_finite() && upf > 0.0) {
        return Vec::new();
    }
    hs.sort_by(f64::total_cmp);
    let cell = hs.get(hs.len() / 2).copied().unwrap_or(1.0) * 4.0;
    // The labels by their middles.
    let mut labels = Grid { cell, cells: HashMap::new() };
    for (k, ([s, e], h, chars)) in lettering.iter().enumerate().take(MAX_RING_LETTERING) {
        if h.is_finite() && *h > 0.0 && s.is_finite() && e.is_finite() && (1..=RING_MAX_CHARS).contains(chars) {
            let c = (*s + *e) * 0.5;
            labels.add(c, c, k);
        }
    }
    let mut all = Grid { cell, cells: HashMap::new() };
    for (i, (a, b)) in lines.iter().enumerate().take(MAX_LINES) {
        all.add(*a, *b, i);
    }
    let mut out: Vec<([Vec2; 2], f64, Vec<usize>, usize)> = Vec::new();
    for (si, set) in sets.iter().enumerate() {
        let [lo, hi] = bbox(&set.iter().filter_map(|i| lines.get(*i)).flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        if !(lo.is_finite() && hi.is_finite()) || (hi.x - lo.x).max(hi.y - lo.y) > RING_MAX_FT * upf {
            continue;
        }
        let ringed = labels.near(lo, hi).into_iter().find(|k| {
            let Some(([s, e], h, _)) = lettering.get(*k) else { return false };
            let c = (*s + *e) * 0.5;
            let r = RING_REACH_H * h + 0.5 * h;
            let fits = lo.x >= s.x.min(e.x) - r && hi.x <= s.x.max(e.x) + r && lo.y >= s.y.min(e.y) - r && hi.y <= s.y.max(e.y) + r;
            let inside = c.x > lo.x && c.x < hi.x && c.y > lo.y && c.y < hi.y;
            fits && inside && cover(c, &mut set.iter().filter_map(|i| lines.get(*i)).copied()) >= RING_COVER_DEG
        });
        let Some(h) = ringed.and_then(|k| lettering.get(k)).map(|l| l.1) else { continue };
        let slack = RING_SLACK_H * h;
        let (lo, hi) = (lo - Vec2::new(slack, slack), hi + Vec2::new(slack, slack));
        let inside = |p: Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
        let mut mine: Vec<usize> = all.near(lo, hi).into_iter().filter(|i| lines.get(*i).is_some_and(|(p, q)| inside(*p) && inside(*q))).collect();
        mine.extend(set);
        mine.sort_unstable();
        mine.dedup();
        out.push(([lo, hi], h, mine, si));
    }
    out
}

/// The marks a leader ends on (arrowheads, dots, symbols' curves), by their boxes.
struct Tips {
    boxes: Vec<[Vec2; 2]>,
    grid: Grid,
}

impl Tips {
    fn new(boxes: &[[Vec2; 2]], cell: f64) -> Self {
        let mut grid = Grid { cell: cell.max(1e-9), cells: HashMap::new() };
        for (k, [lo, hi]) in boxes.iter().enumerate() {
            grid.add(*lo, *hi, k);
        }
        Tips { boxes: boxes.to_vec(), grid }
    }

    /// Whether `p` is on a mark (within half a text height `h`) at most [`ARROW_MAX_H`] of them
    /// across.
    fn at(&self, p: Vec2, h: f64) -> bool {
        let r = Vec2::new(0.5 * h, 0.5 * h);
        self.grid.near(p - r, p + r).into_iter().filter_map(|m| self.boxes.get(m)).any(|[lo, hi]| {
            (hi.x - lo.x).max(hi.y - lo.y) <= ARROW_MAX_H * h && p.x >= lo.x - r.x && p.x <= hi.x + r.x && p.y >= lo.y - r.y && p.y <= hi.y + r.y
        })
    }
}

/// Whether a piece (`pts`, from its end `start`, `h`: its label's text height) is a leader's
/// shape: it slants off a pipe's angles somewhere, or it ends on a mark (`tips`); one in line
/// with its label's lettering (`along`: the way it reads) only within [`TEXT_LEADER_SQUARE_FT`].
fn leader_shape(pts: &[Vec2], from_first: bool, h: f64, tips: &Tips, along: Option<Vec2>, upf: f64) -> bool {
    let length: f64 = pts.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum();
    if pts.len() > LEADER_LINES + 1 || length > LEADER_MAX_FT * upf || length < h {
        return false;
    }
    let (start, next, tip) = if from_first { (pts.first(), pts.get(1), pts.last()) } else { (pts.last(), pts.iter().rev().nth(1), pts.first()) };
    let (Some(&start), Some(&next), Some(&tip)) = (start, next, tip) else { return false };
    if pts.windows(2).any(|w| matches!(w, [a, b] if !pipe_angle(*b - *a))) {
        return true;
    }
    let d = next - start;
    let l = d.x.hypot(d.y);
    let in_line = l > 1e-12 && along.is_some_and(|u| (d * (1.0 / l)).dot(u).abs() >= IN_LINE_DEG.to_radians().cos());
    tips.at(tip, h) && (!in_line || length <= TEXT_LEADER_SQUARE_FT * upf)
}

/// The leaders from the rings (`rings`: each ring's box and text height): each a piece of an
/// object (`pieces`: its points) of a leader's shape ([`leader_shape`]), one end on a ring and
/// heading out from it. Indices into `pieces`, the tip each ends at and its ring's text height.
fn ring_leaders(rings: &[([Vec2; 2], f64)], pieces: &[Vec<Vec2>], tips: &Tips, upf: f64) -> Vec<(usize, Vec2, f64)> {
    let on = |p: Vec2, [lo, hi]: [Vec2; 2]| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
    if rings.is_empty() {
        return Vec::new();
    }
    let mut boxes = Grid { cell: rings.iter().map(|(_, h)| *h).fold(0.0, f64::max).max(1e-9) * 8.0, cells: HashMap::new() };
    for (k, ([lo, hi], _)) in rings.iter().enumerate() {
        boxes.add(*lo, *hi, k);
    }
    let mut out = Vec::new();
    for (i, pts) in pieces.iter().enumerate() {
        let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { continue };
        let found = [(a, pts.get(1), true, b), (b, pts.iter().rev().nth(1), false, a)].into_iter().find_map(|(end, next, from_first, tip)| {
            let next = *next?;
            boxes.near(end, end).into_iter().find_map(|k| {
                let ([lo, hi], h) = rings.get(k)?;
                let mid = (*lo + *hi) * 0.5;
                // (Heading out from the ring, not along its side.)
                let away = (next - end).dot(end - mid) > 0.0;
                (on(end, [*lo, *hi]) && !on(next, [*lo, *hi]) && away && leader_shape(pts, from_first, *h, tips, None, upf)).then_some((tip, *h))
            })
        });
        if let Some((tip, h)) = found {
            out.push((i, tip, h));
        }
    }
    out
}

/// Whether a line heads square or at 45° (as a pipe runs), within [`PIPE_ANGLE_DEG`].
fn pipe_angle(d: Vec2) -> bool {
    let a = d.y.atan2(d.x).to_degrees().rem_euclid(45.0);
    a.min(45.0 - a) <= PIPE_ANGLE_DEG
}

/// The labels' own leaders (no ring round them): each a piece (`pieces`: its points) of a
/// leader's shape ([`leader_shape`]) that starts within [`TEXT_LEADER_START_H`] text heights of a
/// label's lettering line (`lettering`) and heads away from it. (piece, label, tip) each.
fn text_leaders(lettering: &[([Vec2; 2], f64, usize)], pieces: &[Vec<Vec2>], tips: &Tips, upf: f64) -> Vec<(usize, usize, Vec2)> {
    let mut hs: Vec<f64> = lettering.iter().map(|l| l.1).filter(|h| h.is_finite() && *h > 0.0).collect();
    if hs.is_empty() || pieces.is_empty() || !(upf.is_finite() && upf > 0.0) {
        return Vec::new();
    }
    hs.sort_by(f64::total_cmp);
    let cell = hs.get(hs.len() / 2).copied().unwrap_or(1.0) * 4.0;
    let mut labels = Grid { cell, cells: HashMap::new() };
    for (k, ([s, e], h, _)) in lettering.iter().enumerate().take(MAX_RING_LETTERING) {
        if h.is_finite() && *h > 0.0 && s.is_finite() && e.is_finite() {
            let r = Vec2::new(TEXT_LEADER_START_H * h, TEXT_LEADER_START_H * h);
            labels.add(Vec2::new(s.x.min(e.x), s.y.min(e.y)) - r, Vec2::new(s.x.max(e.x), s.y.max(e.y)) + r, k);
        }
    }
    let mut out = Vec::new();
    for (i, pts) in pieces.iter().enumerate() {
        let (Some(&a), Some(&b)) = (pts.first(), pts.last()) else { continue };
        let found = [(a, true, b), (b, false, a)].into_iter().find_map(|(start, from_first, tip)| {
            labels.near(start, start).into_iter().find_map(|k| {
                let ([s, e], h, _) = lettering.get(k)?;
                let d0 = super::seg_dist(start, *s, *e);
                let l = s.dist(*e);
                let along = (l > 1e-9).then(|| (*e - *s) * (1.0 / l));
                // (Heading out from the label: a pipe lettered beside its end runs on past it.)
                let next = if from_first { pts.get(1) } else { pts.iter().rev().nth(1) };
                let away = next.is_some_and(|n| (*n - start).dot(start - (*s + *e) * 0.5) > 0.0);
                (d0 <= TEXT_LEADER_START_H * h
                    && away
                    && super::seg_dist(tip, *s, *e) > d0 + *h
                    && leader_shape(pts, from_first, *h, tips, along, upf))
                .then_some((k, tip))
            })
        });
        if let Some((k, tip)) = found {
            out.push((i, k, tip));
        }
    }
    out
}

/// The hatching among single straight lines (`lines`: each one object's two ends): families of
/// at least [`HATCH_MIN_LINES`] lines all one way, side by side [`HATCH_GAP_FT`] apart at most and
/// evenly ([`HATCH_EVEN`]), overlapping along their length, their ends each side lined up along
/// the hatched area's edges ([`HATCH_END_DEG`], [`HATCH_ALIGNED`]). A plan's fill, or a pair of
/// them read as a pipe drawn double; pipes run side by side are fewer, or end apart.
fn hatching(lines: &[(usize, Vec2, Vec2)], upf: f64) -> Vec<usize> {
    // By direction (half-degree steps), with each line's offset across and extent along.
    let mut by_dir: HashMap<i64, Vec<(f64, f64, f64, Vec2, Vec2, usize)>> = HashMap::new();
    for (k, a, b) in lines {
        let d = *b - *a;
        let l = d.x.hypot(d.y);
        if !(l.is_finite() && l > 0.25 * upf) {
            continue;
        }
        let mut u = d * (1.0 / l);
        if u.y < 0.0 || (u.y == 0.0 && u.x < 0.0) {
            u = u * -1.0;
        }
        let ang = u.y.atan2(u.x).to_degrees();
        let n = Vec2::new(-u.y, u.x);
        let (t0, t1) = (a.dot(u).min(b.dot(u)), a.dot(u).max(b.dot(u)));
        let (lo, hi) = if a.dot(u) <= b.dot(u) { (*a, *b) } else { (*b, *a) };
        by_dir.entry((ang * 2.0).round() as i64).or_default().push((a.dot(n), t0, t1, lo, hi, *k));
    }
    let straight = HATCH_END_DEG.to_radians().sin();
    let in_line = |p: Vec2, q: Vec2, r: Vec2| {
        let (v, w) = (q - p, r - q);
        let (lv, lw) = (v.x.hypot(v.y), w.x.hypot(w.y));
        lv > 1e-9 && lw > 1e-9 && ((v.x * w.y - v.y * w.x) / (lv * lw)).abs() <= straight && v.dot(w) > 0.0
    };
    let mut out = Vec::new();
    for (dir, fam) in by_dir.iter_mut() {
        // (Slanting: rules square to the sheet are a table's, a stair's treads.)
        let deg = *dir as f64 / 2.0;
        if (deg.rem_euclid(90.0)).min(90.0 - deg.rem_euclid(90.0)) <= HATCH_SQUARE_DEG {
            continue;
        }
        fam.sort_by(|x, y| x.0.total_cmp(&y.0));
        // Side by side runs of them (lines of other hatched areas the same way lie between).
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for (i, y) in fam.iter().enumerate().take(MAX_LINES) {
            // (The run it carries on most evenly, a lone line's any.)
            let joins = runs
                .iter_mut()
                .filter_map(|run| {
                    let x = run.last().and_then(|k| fam.get(*k))?;
                    let prev = run.len().checked_sub(2).and_then(|k| run.get(k)).and_then(|k| fam.get(*k));
                    let g = y.0 - x.0;
                    let overlap = x.2.min(y.2) - x.1.max(y.1);
                    let gap_max = if prev.is_some() { HATCH_SKIP as f64 * HATCH_GAP_FT * upf } else { HATCH_GAP_FT * upf };
                    // (A line or two of it may be missing: clipped out, or drawn over.)
                    let step = run.windows(2).filter_map(|w| Some(fam.get(*w.get(1)?)?.0 - fam.get(*w.first()?)?.0)).fold(f64::INFINITY, f64::min);
                    let off = if prev.is_some() {
                        (1..=HATCH_SKIP).map(|k| (g - k as f64 * step).abs()).fold(f64::INFINITY, f64::min)
                    } else {
                        HATCH_EVEN * g
                    };
                    let even = prev.is_none() || off <= HATCH_EVEN * step;
                    (g > 1e-9 && g <= gap_max && even && overlap > 0.25 * (x.2 - x.1).min(y.2 - y.1)).then_some((off, run))
                })
                .min_by(|p, q| p.0.total_cmp(&q.0))
                .map(|(_, run)| run);
            match joins {
                Some(run) => run.push(i),
                None => runs.push(vec![i]),
            }
        }
        for run in runs.into_iter().filter(|r| r.len() >= HATCH_MIN_LINES) {
            let run: Vec<&(f64, f64, f64, Vec2, Vec2, usize)> = run.iter().filter_map(|k| fam.get(*k)).collect();
            let triples = run.len().saturating_sub(2);
            let lined = |end: &dyn Fn(&(f64, f64, f64, Vec2, Vec2, usize)) -> Vec2| {
                run.windows(3).filter(|w| matches!(w, [p, q, r] if in_line(end(p), end(q), end(r)))).count() as f64 >= HATCH_ALIGNED * triples as f64
            };
            if lined(&|l| l.3) && lined(&|l| l.4) {
                out.extend(run.iter().map(|l| l.5));
            }
        }
    }
    out
}

/// The pieces of a path not yet cut: the first and end point of each.
fn uncut(p: &Path) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.cut.len() {
        if p.cut.get(i).copied().unwrap_or(true) {
            i += 1;
            continue;
        }
        let start = i;
        while p.cut.get(i).is_some_and(|c| !c) {
            i += 1;
        }
        out.push((start, i));
    }
    out
}

/// The pieces of each path not yet cut: their points, and (path, first point, end point).
fn pieces_of(paths: &[Option<Path>]) -> (Vec<Vec<Vec2>>, Vec<(usize, usize, usize)>) {
    let mut pieces: Vec<Vec<Vec2>> = Vec::new();
    let mut piece_of: Vec<(usize, usize, usize)> = Vec::new();
    for (k, p) in paths.iter().enumerate() {
        let Some(p) = p else { continue };
        for (a, b) in uncut(p) {
            pieces.push(p.pts.get(a..=b).map(<[Vec2]>::to_vec).unwrap_or_default());
            piece_of.push((k, a, b));
        }
    }
    (pieces, piece_of)
}

/// Cut lines `a..b` of a path; how long (drawing units) was not cut before.
fn cut(p: &mut Path, a: usize, b: usize) -> f64 {
    let mut len = 0.0;
    for i in a..b {
        if p.cut.get(i).is_some_and(|c| !c) {
            len += p.pts.get(i).zip(p.pts.get(i + 1)).map_or(0.0, |(x, y)| x.dist(*y));
        }
        if let Some(c) = p.cut.get_mut(i) {
            *c = true;
        }
    }
    len
}

/// The box round points.
fn bbox(pts: &[Vec2]) -> [Vec2; 2] {
    pts.iter().fold([Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)], |[lo, hi], q| {
        [Vec2::new(lo.x.min(q.x), lo.y.min(q.y)), Vec2::new(hi.x.max(q.x), hi.y.max(q.y))]
    })
}

/// A plan's linework without its marks ([`strip`]).
pub(super) struct Stripped {
    /// What is left of the linework.
    pub linework: Vec<Arc<Entity>>,
    pub marks: Marks,
    /// Where each label's own leader points (by its index in the lettering), when it has one.
    pub tips: Vec<Option<Vec2>>,
    /// The boxes of the rings round lettering ([`rings`]): a fixture tag's pill, a box round a
    /// drain's mark and size.
    pub rings: Vec<[Vec2; 2]>,
}

/// The plan's linework (`linework`) without its marks (see the module), what was taken out, and
/// where the labels' own leaders point. `lettering`: every label's middle line
/// ([`super::label_line`]), height and characters. An object whose marks were only part of it is
/// kept as its other pieces (polylines of its points, its handle and pen).
pub(super) fn strip(linework: &[&Arc<Entity>], lettering: &[([Vec2; 2], f64, usize)], upf: f64) -> Stripped {
    let mut marks = Marks::default();
    let mut tips: Vec<Option<Vec2>> = vec![None; lettering.len()];
    if !(upf.is_finite() && upf > 0.0) {
        return Stripped { linework: linework.iter().map(|e| Arc::clone(e)).collect(), marks, tips, rings: Vec::new() };
    }
    let chord = CURVE_CHORD_FT * upf;
    let mut paths: Vec<Option<Path>> = Vec::with_capacity(linework.len());
    for e in linework {
        paths.push(path_of(e).map(|(pts, closed)| {
            let n = pts.len().saturating_sub(1);
            Path { pts, cut: vec![false; n], closed, changed: false }
        }));
    }
    // Curves. (Their objects' ends: where each starts or ends, the way it heads in from there,
    // and how long its line there is.)
    let join = JOIN_IN / 12.0 * upf;
    let mut ends = Grid { cell: join.max(1e-9) * 4.0, cells: HashMap::new() };
    let mut end_at: Vec<(Vec2, Vec2, f64, usize)> = Vec::new();
    for (k, p) in paths.iter().enumerate().filter_map(|(k, p)| Some((k, p.as_ref()?))).filter(|(_, p)| !p.closed) {
        let n = p.pts.len();
        for (a, b) in [(p.pts.first(), p.pts.get(1)), (p.pts.last(), n.checked_sub(2).and_then(|i| p.pts.get(i)))] {
            if let (Some(a), Some(b)) = (a, b)
                && a.dist(*b) > 0.0
            {
                ends.add(*a, *a, end_at.len());
                end_at.push((*a, (*b - *a) * (1.0 / a.dist(*b)), a.dist(*b), k));
            }
        }
    }
    let beyond = |at: Vec2, heading: Vec2| {
        let r = Vec2::new(join, join);
        let cos = CURVE_TURN_MAX_DEG.to_radians().cos();
        ends.near(at - r, at + r)
            .into_iter()
            .filter_map(|i| end_at.get(i))
            .any(|(q, d, l, _)| q.dist(at) <= join && *l > chord && d.dot(heading) >= cos)
    };
    // Where another object (not `k`) carries a straight line on from a point of a symbol (`pts`).
    let carried = |k: usize, pts: &[Vec2]| -> Option<Vec2> {
        let [lo, hi] = bbox(pts);
        let r = Vec2::new(join, join);
        ends.near(lo - r, hi + r)
            .into_iter()
            .filter_map(|i| end_at.get(i))
            .find(|(q, _, l, o)| *o != k && *l > chord && pts.iter().any(|p| p.dist(*q) <= join))
            .map(|(q, ..)| *q)
    };
    // (Curves one after another are one symbol: a cleanout's ring drawn as two halves.)
    let joined = |spans: Vec<(usize, usize)>| {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for (a, b) in spans {
            match out.last_mut() {
                Some(last) if last.1 + 1 == a => last.1 = b,
                _ => out.push((a, b)),
            }
        }
        out
    };
    let curves: Vec<Vec<(usize, usize)>> =
        paths.iter().map(|p| p.as_ref().map(|p| joined(curve_spans(&p.pts, p.closed, chord, &beyond))).unwrap_or_default()).collect();
    // The marks a leader may end on: the curves (a dot, a symbol's ring) and the small closed
    // shapes (an arrowhead).
    let mut ends_on: Vec<[Vec2; 2]> = Vec::new();
    for (k, (p, spans)) in paths.iter_mut().zip(&curves).enumerate() {
        let Some(p) = p else { continue };
        // (Last first: taking a symbol out of a line moves the points after it.)
        for &(a, b) in spans.iter().rev() {
            if let Some(pts) = p.pts.get(a..=b + 1) {
                ends_on.push(bbox(pts));
            }
            let len = |i: usize| p.pts.get(i).zip(p.pts.get(i + 1)).map_or(0.0, |(x, y)| x.dist(*y));
            // A symbol drawn on a line (a cleanout's ring along a main): the line runs on through
            // (the path goes on in straight lines both ways, not into the next scallop).
            let curved = |i: usize| spans.iter().any(|(x, y)| (*x..=*y).contains(&i));
            let on_line = !p.closed && a > 0 && b + 2 < p.pts.len() && !curved(a - 1) && !curved(b + 1);
            if on_line {
                marks.curves_ft += (a..=b).map(len).sum::<f64>() / upf;
                let back = p.pts.get(a).zip(p.pts.get(b + 1)).is_some_and(|(x, y)| x.dist(*y) <= 1e-9);
                let to = if back { b + 1 } else { b };
                if a < to && to < p.pts.len() {
                    p.pts.drain(a + 1..=to);
                    p.cut.drain(a + 1..=to.min(p.cut.len()));
                    p.cut.truncate(p.pts.len().saturating_sub(1));
                    p.changed = true;
                }
            } else if let Some(q) =
                p.pts.get(a..).filter(|_| !p.closed && a > 0 && b + 2 == p.pts.len() && !curved(a - 1)).and_then(|c| carried(k, c))
            {
                // A symbol on the end of a line that another object carries on from: the line runs
                // on to it.
                marks.curves_ft += (a..=b).map(len).sum::<f64>() / upf;
                p.pts.truncate(a + 1);
                p.pts.push(q);
                p.cut.truncate(a);
                p.cut.push(false);
                p.changed = true;
            } else if let Some(q) =
                p.pts.get(..=b + 1).filter(|_| !p.closed && a == 0 && b + 2 < p.pts.len() && !curved(b + 1)).and_then(|c| carried(k, c))
            {
                marks.curves_ft += (a..=b).map(len).sum::<f64>() / upf;
                p.pts.drain(..=b);
                p.pts.insert(0, q);
                p.cut.drain(..=b.min(p.cut.len().saturating_sub(1)));
                p.cut.insert(0, false);
                p.changed = true;
            } else {
                marks.curves_ft += cut(p, a, b + 1) / upf;
            }
        }
        if p.closed && p.pts.len() <= 6 {
            ends_on.push(bbox(&p.pts));
        }
    }
    // Hatching (single lines).
    let singles: Vec<(usize, Vec2, Vec2)> = paths
        .iter()
        .enumerate()
        .filter_map(|(k, p)| match p.as_ref()?.pts.as_slice() {
            [a, b] if p.as_ref()?.cut.iter().all(|c| !c) => Some((k, *a, *b)),
            _ => None,
        })
        .collect();
    let hatched = hatching(&singles, upf);
    for k in hatched {
        if let Some(Some(p)) = paths.get_mut(k) {
            marks.hatch_ft += cut(p, 0, 1) / upf;
        }
    }
    // Rings round lettering (looked for among all the lines, curves too: a pill's ends).
    let mut lines: Vec<(Vec2, Vec2)> = Vec::new();
    let mut ring_ok: Vec<bool> = Vec::new();
    let mut owner: Vec<(usize, usize)> = Vec::new();
    for (k, (p, e)) in paths.iter().zip(linework).enumerate() {
        let Some(p) = p else { continue };
        let lettering_strokes = e.common.layer.eq_ignore_ascii_case(LETTERING_LAYER);
        for (i, w) in p.pts.windows(2).enumerate() {
            if let [a, b] = w {
                lines.push((*a, *b));
                ring_ok.push(!lettering_strokes);
                owner.push((k, i));
            }
        }
        if lines.len() >= MAX_LINES {
            break;
        }
    }
    let sets = loops(&lines, &ring_ok, JOIN_IN / 12.0 * upf);
    let found = rings(lettering, &lines, &sets, upf);
    for (_, _, mine, _) in &found {
        marks.rings += 1;
        for li in mine {
            let Some(&(k, i)) = owner.get(*li) else { continue };
            if let Some(Some(p)) = paths.get_mut(k) {
                marks.rings_ft += cut(p, i, i + 1) / upf;
            }
        }
    }
    // The leaders: from the rings, then from the labels themselves.
    let boxes: Vec<([Vec2; 2], f64)> = found.iter().map(|(b, h, ..)| (*b, *h)).collect();
    let mut leader_tips: Vec<(Vec2, f64)> = Vec::new();
    let (pieces, piece_of) = pieces_of(&paths);
    let ends_on = Tips::new(&ends_on, lettering.iter().map(|l| l.1).filter(|h| h.is_finite()).fold(1e-9, f64::max) * 4.0);
    for (pi, tip, h) in ring_leaders(&boxes, &pieces, &ends_on, upf) {
        let Some(&(k, a, b)) = piece_of.get(pi) else { continue };
        if let Some(Some(p)) = paths.get_mut(k) {
            marks.leaders_ft += cut(p, a, b) / upf;
        }
        leader_tips.push((tip, h));
    }
    // The outlines the ringed tags point at: a fixture's, a piece of equipment's (a closed loop
    // [`OUTLINE_MIN_FT`] to [`RING_MAX_FT`] across with a ring's leader ending on it).
    let ringed: Vec<usize> = found.iter().map(|f| f.3).collect();
    for (si, set) in sets.iter().enumerate() {
        if ringed.contains(&si) {
            continue;
        }
        let [lo, hi] = bbox(&set.iter().filter_map(|i| lines.get(*i)).flat_map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        let (w, h) = (hi.x - lo.x, hi.y - lo.y);
        if !(w.is_finite() && h.is_finite()) || w.min(h) < OUTLINE_MIN_FT * upf || w.max(h) > RING_MAX_FT * upf {
            continue;
        }
        if !leader_tips.iter().any(|(t, th)| t.x >= lo.x - 0.5 * th && t.x <= hi.x + 0.5 * th && t.y >= lo.y - 0.5 * th && t.y <= hi.y + 0.5 * th) {
            continue;
        }
        // (Drawn on its own: no object of it runs on out of it, as a pipe through a cleanout's
        // ring or a trap's body does.)
        let mut of: HashMap<usize, usize> = HashMap::new();
        for li in set {
            if let Some(&(k, _)) = owner.get(*li) {
                *of.entry(k).or_default() += 1;
            }
        }
        if of.iter().any(|(k, n)| paths.get(*k).and_then(Option::as_ref).is_none_or(|p| p.cut.iter().filter(|c| !**c).count() > *n)) {
            continue;
        }
        for li in set {
            let Some(&(k, i)) = owner.get(*li) else { continue };
            if let Some(Some(p)) = paths.get_mut(k) {
                marks.outlines_ft += cut(p, i, i + 1) / upf;
            }
        }
    }
    let (pieces, piece_of) = pieces_of(&paths);
    let mut pointing: Vec<usize> = vec![0; lettering.len()];
    for (pi, label, tip) in text_leaders(lettering, &pieces, &ends_on, upf) {
        let Some(&(k, a, b)) = piece_of.get(pi) else { continue };
        if let Some(Some(p)) = paths.get_mut(k) {
            marks.leaders_ft += cut(p, a, b) / upf;
        }
        let h = lettering.get(label).map_or(0.0, |l| l.1);
        leader_tips.push((tip, h));
        if let (Some(n), Some(t)) = (pointing.get_mut(label), tips.get_mut(label)) {
            *n += 1;
            *t = Some(tip);
        }
    }
    // (A label with leaders to several places points at none of them for certain.)
    for (t, n) in tips.iter_mut().zip(&pointing) {
        if *n > 1 {
            *t = None;
        }
    }
    // The arrowheads the leaders end on: a small closed shape with a corner on the tip.
    if !leader_tips.is_empty() {
        for p in paths.iter_mut().flatten() {
            if !p.closed || p.pts.len() > 6 {
                continue;
            }
            let [lo, hi] = bbox(&p.pts);
            let size = (hi.x - lo.x).max(hi.y - lo.y);
            if leader_tips.iter().any(|(t, h)| size <= ARROW_MAX_H * h && p.pts.iter().any(|q| q.dist(*t) <= 0.25 * h)) {
                let n = p.cut.len();
                marks.leaders_ft += cut(p, 0, n) / upf;
            }
        }
    }
    // What is left of each object.
    let mut out: Vec<Arc<Entity>> = Vec::with_capacity(linework.len());
    for (e, p) in linework.iter().zip(&paths) {
        let Some(p) = p.as_ref().filter(|p| p.changed || p.cut.iter().any(|c| *c)) else {
            out.push(Arc::clone(e));
            continue;
        };
        for pts in uncut(p).into_iter().filter_map(|(a, b)| p.pts.get(a..=b)) {
            let mut piece: Entity = (***e).clone();
            piece.kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts.iter().map(|q| cadaddy_geom::PolyVertex { p: *q, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            });
            out.push(Arc::new(piece));
        }
    }
    Stripped { linework: out, marks, tips, rings: boxes.iter().map(|(b, _)| *b).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter circle from `c`+(r, 0), `n` chords.
    fn arc(c: Vec2, r: f64, from_deg: f64, to_deg: f64, n: usize) -> Vec<Vec2> {
        (0..=n)
            .map(|k| {
                let a = (from_deg + (to_deg - from_deg) * k as f64 / n as f64).to_radians();
                Vec2::new(c.x + r * a.cos(), c.y + r * a.sin())
            })
            .collect()
    }

    #[test]
    fn a_clouds_scallops_are_curves_and_a_pipes_drawn_bend_is_not() {
        let none = |_: Vec2, _: Vec2| false;
        // Two scallops meeting at a cusp.
        let mut cloud = arc(Vec2::new(12.0, 0.0), 12.0, 180.0, 0.0, 8);
        cloud.extend(arc(Vec2::new(36.0, 0.0), 12.0, 180.0, 0.0, 8).into_iter().skip(1));
        let spans = curve_spans(&cloud, false, 12.0, &none);
        let cut: usize = spans.iter().map(|(a, b)| b - a + 1).sum();
        assert_eq!(cut, cloud.len() - 1, "{spans:?}");
        // A pipe's leg, its bend drawn round, its next leg: one pipe.
        let mut pipe = vec![Vec2::new(-120.0, 12.0)];
        pipe.extend(arc(Vec2::new(0.0, 0.0), 12.0, 90.0, 0.0, 4));
        pipe.push(Vec2::new(12.0, -120.0));
        assert!(curve_spans(&pipe, false, 12.0, &none).is_empty());
        // The bend drawn as an object of its own: its legs carry it on.
        let bend = arc(Vec2::new(0.0, 0.0), 12.0, 90.0, 0.0, 4);
        let legs = |_: Vec2, _: Vec2| true;
        assert!(curve_spans(&bend, false, 12.0, &legs).is_empty());
        assert_eq!(curve_spans(&bend, false, 12.0, &none), [(0, 3)]);
        // A circle (a dot, a symbol's ring) is a curve all round.
        let ring = arc(Vec2::new(0.0, 0.0), 3.0, 0.0, 360.0, 12);
        assert_eq!(curve_spans(&ring, true, 12.0, &none), [(0, 11)]);
    }

    #[test]
    fn a_hexagon_round_a_number_is_a_ring_and_lines_passing_a_label_are_not() {
        let hex: Vec<Vec2> =
            (0..=6).map(|k| Vec2::new(10.0 * (k as f64 * 60.0f64).to_radians().cos(), 10.0 * (k as f64 * 60.0f64).to_radians().sin())).collect();
        let mut lines: Vec<(Vec2, Vec2)> = hex.windows(2).map(|w| (w[0], w[1])).collect();
        // A leader off its right corner, and a pipe passing below.
        lines.push((Vec2::new(10.0, 0.0), Vec2::new(40.0, 20.0)));
        lines.push((Vec2::new(-60.0, -30.0), Vec2::new(60.0, -30.0)));
        let ok = vec![true; lines.len()];
        let sets = loops(&lines, &ok, 0.5);
        let label = ([Vec2::new(-2.0, 0.0), Vec2::new(2.0, 0.0)], 6.0, 1);
        let found = rings(&[label], &lines, &sets, 12.0);
        assert_eq!(found.len(), 1);
        let mine = &found[0].2;
        assert_eq!(mine, &(0..6).collect::<Vec<_>>(), "the hexagon's sides only");
        // A label between two pipes is in no ring.
        let pipes = vec![(Vec2::new(-60.0, -8.0), Vec2::new(60.0, -8.0)), (Vec2::new(-60.0, 8.0), Vec2::new(60.0, 8.0))];
        let sets = loops(&pipes, &[true, true], 0.5);
        assert!(rings(&[label], &pipes, &sets, 12.0).is_empty());
    }

    #[test]
    fn slanting_hatching_is_found_and_a_tables_rules_are_not() {
        // Eight lines at 45°, 6" apart, their ends on the hatched band's two edges.
        let hatch: Vec<(usize, Vec2, Vec2)> = (0..8).map(|k| (k, Vec2::new(8.5 * k as f64, 0.0), Vec2::new(8.5 * k as f64 + 30.0, 30.0))).collect();
        let mut found = hatching(&hatch, 12.0);
        found.sort_unstable();
        assert_eq!(found, (0..8).collect::<Vec<_>>());
        // Five are too few; rules square to the sheet are a table's.
        assert!(hatching(&hatch[..5], 12.0).is_empty());
        let rows: Vec<(usize, Vec2, Vec2)> = (0..8).map(|k| (k, Vec2::new(0.0, 12.0 * k as f64), Vec2::new(240.0, 12.0 * k as f64))).collect();
        assert!(hatching(&rows, 12.0).is_empty());
        // Pipes side by side ending apart are no hatching.
        let pipes: Vec<(usize, Vec2, Vec2)> = (0..8)
            .map(|k| (k, Vec2::new(8.5 * k as f64, 0.0), Vec2::new(8.5 * k as f64 + 30.0 + 40.0 * (k % 3) as f64, 30.0 + 40.0 * (k % 3) as f64)))
            .collect();
        assert!(hatching(&pipes, 12.0).is_empty());
    }
}
