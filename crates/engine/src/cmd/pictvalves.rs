//! Valves drawn pictorially on double-line pipe (Q6982). An enlarged plan or detail drawn to
//! scale draws its valves as their bodies: a round (or pill-shaped) or boxed body set across the
//! pipe's two lines, the pipe's edges stopping on either side of it at its end connections. The
//! set's legend draws only single-line symbols (bowties), so no legend sample types them, and they
//! were never built. Here:
//! - a body: a circle, or a closed smooth convex outline (its arcs may come in pieces), or a box,
//!   of a valve's size at the plan's scale ([`find`]);
//! - on a pipe: on each side of it, along one axis through its middle, the pipe's two edges
//!   (parallel lines, as far either side of the axis) narrower than the body, and no edge running
//!   on through it (the pipe is broken round it): one line through a symbol is a single-line
//!   plan's, never read here;
//! - not a device the documents tag (a mark beside it: its own reader builds it);
//! - its kind from a word lettered beside it (rules data), else "valve (kind not shown)", marked
//!   inferred; its size and system from the pipe read where it is drawn ([`equipment`]); the
//!   in-line pass (`inline.rs`) then sets it in its pipe.
//!
//! Every size and word is rules data: `pictvalves.json`, each with its source.

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{MepEquipment, MepRun};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

const RULES: &str = include_str!("pictvalves.json");

/// Pieces of linework looked at on one sheet, at most (hostile input).
const MAX_PIECES: usize = 400_000;
/// Points one piece is sampled to, at most.
const MAX_PIECE_POINTS: usize = 2_000;
/// Pieces one outline is joined from, at most.
const MAX_CHAIN: usize = 64;
/// Bodies looked at on one sheet, at most.
const MAX_BODIES: usize = 20_000;
/// Directions tried for one body's pipe, at most.
const MAX_AXES: usize = 24;
/// Segments looked at round one body, at most.
const MAX_NEAR: usize = 4_000;
/// Cells one segment is put in, at most.
const MAX_GRID_STEPS: usize = 4_096;
/// Block references looked into this deep (a symbol inside a symbol).
const MAX_DEPTH: usize = 3;
/// Property marking what this reader built.
pub(crate) const READ_BY: &str = "pictorial valve on double-line pipe";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct KindWords {
    pub words: Vec<String>,
    pub kind: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub source: String,
    pub round_min_points: usize,
    pub round_max_turn_deg: f64,
    pub body_max_aspect: f64,
    pub body_in: [f64; 2],
    pub body_in_source: String,
    pub across_min_ratio: f64,
    pub across_source: String,
    pub box_along_min_ratio: f64,
    pub box_source: String,
    pub along_min_share: f64,
    pub pipe_reach_ratio: f64,
    pub pipe_reach_source: String,
    pub pipe_width_share: [f64; 2],
    pub edge_angle_deg: f64,
    pub edge_symmetry_share: f64,
    pub edge_min_length_share: f64,
    pub word_reach_ratio: f64,
    pub word_reach_source: String,
    pub kinds: Vec<KindWords>,
    pub kinds_source: String,
    pub unknown_kind: String,
    pub unknown_name: String,
    pub unknown_basis: String,
    pub not_tag_words: Vec<String>,
    pub tag_max_chars: usize,
    pub not_systems: Vec<String>,
    pub description: String,
    pub height_basis: String,
    pub bottom_ft_default: f64,
    pub bottom_basis_default: String,
    pub confidence: f64,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// One drawn object's points (arcs sampled), and whether it closes.
#[derive(Clone, Debug)]
struct Piece {
    pts: Vec<Vec2>,
    closed: bool,
}

/// A piece of lettering: its middle, height and words (upper case).
#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub at: Vec2,
    pub h: f64,
    pub text: String,
}

/// A valve's body found on a double-line pipe (sheet units).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Valve {
    /// Its middle, on the pipe's axis.
    pub at: Vec2,
    /// The pipe's direction (unit).
    pub dir: Vec2,
    /// Its length along the pipe and its width across it.
    pub along: f64,
    pub across: f64,
    /// The pipe's drawn width (its edges' spacing).
    pub pipe_width: f64,
    pub round: bool,
    /// Its kind and name, and whether a word beside it named them.
    pub kind: String,
    pub name: String,
    pub kind_word: Option<String>,
}

/// Points along an arc from `a` to `b` with a polyline's `bulge` (`a` and the inside points).
fn bulge_points(a: Vec2, b: Vec2, bulge: f64, out: &mut Vec<Vec2>) {
    out.push(a);
    let d = a.dist(b);
    if !(bulge.is_finite() && bulge.abs() > 1e-9 && d > 0.0) {
        return;
    }
    let theta = 4.0 * bulge.atan();
    let half = theta / 2.0;
    let t = half.tan();
    if t.abs() < 1e-12 {
        return;
    }
    let chord = (b - a) * (1.0 / d);
    let centre = a.mid(b) + chord.perp() * ((d / 2.0) / t);
    let r0 = a - centre;
    // About one point every 15 degrees.
    let steps = ((theta.abs().to_degrees() / 15.0).ceil() as usize).clamp(2, 24);
    for k in 1..steps {
        out.push(centre + r0.rotate(theta * k as f64 / steps as f64));
    }
}

/// The plan's linework (lines, polylines, arcs, circles), what block references draw in the
/// plan's own place, never lettering, masks or the screened background.
fn pieces(d: &Drawing) -> (Vec<Piece>, Vec<(Vec2, f64)>) {
    struct Walk<'a> {
        d: &'a Drawing,
        pieces: Vec<Piece>,
        circles: Vec<(Vec2, f64)>,
    }
    fn add(w: &mut Walk, e: &cadaddy_doc::Entity, outer: Option<(&cadaddy_geom::Mat3, &cadaddy_doc::color::Color)>, depth: usize) {
        if w.pieces.len() >= MAX_PIECES
            || !e.common.visible
            || w.d.layer(&e.common.layer).is_some_and(|l| !l.visible())
            || cadaddy_io::pdf_read::is_non_drawing_layer(&e.common.layer)
        {
            return;
        }
        let color = match (&e.common.color, outer) {
            (cadaddy_doc::color::Color::ByBlock, Some((_, c))) => c,
            (c, _) => c,
        };
        if super::mep::screened(color) {
            return;
        }
        let m = outer.map(|(m, _)| m);
        match &e.kind {
            EntityKind::Line(_) | EntityKind::LwPolyline(_) | EntityKind::Circle(_) | EntityKind::Arc(_) => {
                let mut k = e.kind.clone();
                if let Some(m) = m {
                    k.transform(m);
                }
                match &k {
                    EntityKind::Line(l) => {
                        if l.a.xy().is_finite() && l.b.xy().is_finite() {
                            w.pieces.push(Piece { pts: vec![l.a.xy(), l.b.xy()], closed: false });
                        }
                    }
                    EntityKind::LwPolyline(p) => {
                        let n = p.vertices.len().min(MAX_PIECE_POINTS);
                        let mut pts = Vec::new();
                        for i in 0..n {
                            let (Some(v), Some(nx)) = (p.vertices.get(i), p.vertices.get((i + 1) % n.max(1))) else { continue };
                            if i + 1 == n && !p.closed {
                                pts.push(v.p);
                            } else {
                                bulge_points(v.p, nx.p, v.bulge, &mut pts);
                            }
                        }
                        pts.retain(|p| p.is_finite());
                        pts.dedup_by(|a, b| a.dist(*b) <= 1e-9);
                        let closed = p.closed || (pts.len() > 3 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9));
                        if closed && pts.len() > 1 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
                            pts.pop();
                        }
                        if pts.len() >= 2 {
                            w.pieces.push(Piece { pts, closed });
                        }
                    }
                    EntityKind::Circle(c) => {
                        let (at, r) = (c.center.xy(), c.radius);
                        if at.is_finite() && r.is_finite() && r > 0.0 {
                            w.circles.push((at, r));
                        }
                    }
                    EntityKind::Arc(a) => {
                        let (at, r) = (a.center.xy(), a.radius);
                        let mut sweep = a.end - a.start;
                        if sweep <= 0.0 {
                            sweep += std::f64::consts::TAU;
                        }
                        if at.is_finite() && r.is_finite() && r > 0.0 && sweep.is_finite() {
                            let steps = ((sweep.to_degrees() / 15.0).ceil() as usize).clamp(2, 24);
                            let pts: Vec<Vec2> = (0..=steps).map(|k| Vec2::polar(at, r, a.start + sweep * k as f64 / steps as f64)).collect();
                            w.pieces.push(Piece { pts, closed: false });
                        }
                    }
                    _ => {}
                }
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
    let mut w = Walk { d, pieces: Vec::new(), circles: Vec::new() };
    for e in d.model.iter() {
        if d.is_hidden_object(e.handle) {
            continue;
        }
        add(&mut w, e, None, 0);
        if w.pieces.len() >= MAX_PIECES {
            break;
        }
    }
    (w.pieces, w.circles)
}

/// The plan's lettering: each piece's middle, height and text (upper case).
pub(crate) fn words(d: &Drawing) -> Vec<Word> {
    let mut out = Vec::new();
    let mut push = |text: &str, at: Vec2, h: f64, rot: f64| {
        let text = text.trim().to_ascii_uppercase();
        if text.is_empty() || !at.is_finite() || !(h.is_finite() && h > 0.0) || out.len() >= MAX_PIECES {
            return;
        }
        let n = text.chars().count() as f64;
        let dir = Vec2::from_angle(if rot.is_finite() { rot } else { 0.0 });
        out.push(Word { at: at + dir * (0.45 * h * n) + dir.perp() * (0.5 * h), h, text });
    };
    for e in d.model.iter() {
        match &e.kind {
            EntityKind::Text(t) => push(&t.value, t.insert.xy(), t.height, t.rotation),
            EntityKind::MText(t) => push(&cadaddy_fonts::plain_text(&t.contents), t.insert.xy(), t.height, 0.0),
            EntityKind::Insert(ins) => {
                for a in ins.attribs.iter().take(16) {
                    push(&a.text.value, a.text.insert.xy(), a.text.height, a.text.rotation);
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether `words` (upper case) contain `w` as whole words.
fn has_words(words: &str, w: &str) -> bool {
    let w = w.trim().to_ascii_uppercase();
    if w.is_empty() {
        return false;
    }
    words.match_indices(&w).any(|(i, _)| {
        let before = words.get(..i).and_then(|s| s.chars().next_back());
        let after = words.get(i + w.len()..).and_then(|s| s.chars().next());
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// Whether a piece of lettering is a device's mark (`CP`, `PMP-2`, `MV`): short, a letter
/// first, letters, digits and dashes only, not a word of the rules' non-marks, not a valve
/// kind's word, not a pipe system's code.
fn device_mark(text: &str, systems: &[String], r: &Rules) -> bool {
    let t = text.trim();
    let n = t.chars().count();
    if n == 0 || n > r.tag_max_chars.max(1) || !t.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    if !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return false;
    }
    if r.not_tag_words.iter().any(|w| w.eq_ignore_ascii_case(t)) || systems.iter().any(|s| s.eq_ignore_ascii_case(t)) {
        return false;
    }
    !r.kinds.iter().any(|k| k.words.iter().any(|w| has_words(t, w)))
}

/// The closed outlines the pieces draw: closed pieces as they are, open ones joined end to end
/// where they meet (`tol`), each joined smoothly on (the least turn at a meeting point). Only
/// pieces no larger than `most` across are joined. With the pieces each took.
fn outlines(pieces: &[Piece], tol: f64, most: f64) -> Vec<(Vec<Vec2>, Vec<usize>)> {
    let mut out = Vec::new();
    let small = |p: &Piece| {
        let (lo, hi) = p
            .pts
            .iter()
            .fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(l, h), q| (l.min(*q), h.max(*q)));
        (hi.x - lo.x).max(hi.y - lo.y) <= most
    };
    let cell = tol.max(1e-9) * 4.0;
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut ends: HashMap<(i64, i64), Vec<(usize, bool)>> = HashMap::new();
    let mut open: Vec<bool> = vec![false; pieces.len()];
    for (i, p) in pieces.iter().enumerate() {
        if !small(p) {
            continue;
        }
        if p.closed {
            if p.pts.len() >= 3 && out.len() < MAX_BODIES {
                out.push((p.pts.clone(), vec![i]));
            }
            continue;
        }
        let (Some(a), Some(b)) = (p.pts.first(), p.pts.last()) else { continue };
        if let Some(o) = open.get_mut(i) {
            *o = true;
        }
        ends.entry(key(*a)).or_default().push((i, false));
        ends.entry(key(*b)).or_default().push((i, true));
    }
    let near = |p: Vec2| {
        let (kx, ky) = key(p);
        let mut v: Vec<(usize, bool)> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(l) = ends.get(&(kx + dx, ky + dy)) {
                    v.extend(l.iter().copied());
                }
            }
        }
        v
    };
    let mut used = vec![false; pieces.len()];
    for start in 0..pieces.len() {
        if !open.get(start).copied().unwrap_or(false) || used.get(start).copied().unwrap_or(true) || out.len() >= MAX_BODIES {
            continue;
        }
        let Some(first) = pieces.get(start) else { continue };
        let mut pts = first.pts.clone();
        let mut took = vec![start];
        let mut closed = false;
        while took.len() < MAX_CHAIN && pts.len() < MAX_PIECE_POINTS {
            let (Some(head), Some(tail)) = (pts.first().copied(), pts.last().copied()) else { break };
            if took.len() > 1 && head.dist(tail) <= tol {
                closed = true;
                break;
            }
            let dir_in = pts.len().checked_sub(2).and_then(|k| pts.get(k)).map_or(Vec2::new(0.0, 0.0), |p| (tail - *p).normalized());
            // The next piece: one meeting the tail, the least turn on.
            let best = near(tail)
                .into_iter()
                .filter(|(i, _)| !took.contains(i) && !used.get(*i).copied().unwrap_or(true))
                .filter_map(|(i, at_end)| {
                    let p = pieces.get(i)?;
                    let (e, nx) = if at_end { (p.pts.last()?, p.pts.iter().rev().nth(1)?) } else { (p.pts.first()?, p.pts.get(1)?) };
                    (e.dist(tail) <= tol).then(|| (i, at_end, 1.0 - dir_in.dot((*nx - *e).normalized())))
                })
                .min_by(|a, b| a.2.total_cmp(&b.2));
            let Some((i, at_end, _)) = best else { break };
            let Some(p) = pieces.get(i) else { break };
            if at_end {
                pts.extend(p.pts.iter().rev().skip(1).copied());
            } else {
                pts.extend(p.pts.iter().skip(1).copied());
            }
            took.push(i);
        }
        if closed {
            for i in &took {
                if let Some(u) = used.get_mut(*i) {
                    *u = true;
                }
            }
            pts.pop();
            out.push((pts, took));
        }
    }
    out
}

/// What an outline is as a valve's body: round (a circle, an ellipse, a pill: closed, convex,
/// turning smoothly) or a box (four square corners); else none.
fn body_shape(pts: &[Vec2], r: &Rules) -> Option<bool> {
    let mut p: Vec<Vec2> = pts.to_vec();
    p.dedup_by(|a, b| a.dist(*b) <= 1e-9);
    if p.len() < 3 {
        return None;
    }
    let n = p.len();
    let mut turns: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        let (Some(a), Some(b), Some(c)) = (p.get((i + n - 1) % n), p.get(i), p.get((i + 1) % n)) else { return None };
        let (u, v) = (*b - *a, *c - *b);
        if u.len() <= 1e-12 || v.len() <= 1e-12 {
            continue;
        }
        turns.push(u.cross(v).atan2(u.dot(v)));
    }
    let total: f64 = turns.iter().sum();
    if (total.abs() - std::f64::consts::TAU).abs() > 0.35 {
        return None;
    }
    let sign = total.signum();
    let tiny = 1f64.to_radians();
    if turns.iter().any(|t| t * sign < -tiny) {
        return None;
    }
    let corners: Vec<f64> = turns.iter().copied().filter(|t| t.abs() > tiny).collect();
    let most = r.round_max_turn_deg.to_radians();
    if corners.len() >= r.round_min_points.max(3) && corners.iter().all(|t| t.abs() <= most) {
        return Some(true);
    }
    let square = |t: &f64| (t.abs() - std::f64::consts::FRAC_PI_2).abs() <= 10f64.to_radians();
    (corners.len() == 4 && corners.iter().all(square)).then_some(false)
}

/// A pipe's twin edges on one side of a body: the narrowest-asymmetry pair of lines along `d`
/// either side of the axis through `c`, beyond the body's half length `half`, within `reach`.
/// Its width and asymmetry.
fn side_twin(segs: &[(Vec2, Vec2)], c: Vec2, d: Vec2, side: f64, half: f64, across: f64, reach: f64, r: &Rules) -> Option<(f64, f64)> {
    let n = d.perp();
    let sin_tol = r.edge_angle_deg.to_radians().sin();
    let (lo_w, hi_w) = (r.pipe_width_share[0] * across, r.pipe_width_share[1].min(1.0 / r.across_min_ratio.max(1.0)) * across);
    let mut plus: Vec<(f64, f64)> = Vec::new();
    let mut minus: Vec<(f64, f64)> = Vec::new();
    for (a, b) in segs {
        let s = *b - *a;
        let l = s.len();
        if l <= 0.0 || (s * (1.0 / l)).cross(d).abs() > sin_tol {
            continue;
        }
        let (ta, tb) = ((*a - c).dot(d) * side, (*b - c).dot(d) * side);
        let (t0, t1) = (ta.min(tb), ta.max(tb));
        // Beyond the body on this side (never across its middle), reaching near it.
        if t0 < 0.5 * half || t0 > half + reach || t1 < 0.6 * half {
            continue;
        }
        let o = (a.mid(*b) - c).dot(n);
        let w = 2.0 * o.abs();
        if w < lo_w || w > hi_w || l < r.edge_min_length_share * w {
            continue;
        }
        if o > 0.0 {
            plus.push((o, t0));
        } else {
            minus.push((o, t0));
        }
    }
    let mut best: Option<(f64, f64)> = None;
    for (p, _) in plus.iter().take(MAX_NEAR) {
        for (m, _) in minus.iter().take(MAX_NEAR) {
            let w = p - m;
            let asym = (p + m).abs() / w.max(1e-12);
            if asym <= r.edge_symmetry_share && best.is_none_or(|(bw, ba)| asym < ba - 1e-6 || ((asym - ba).abs() <= 1e-6 && w > bw)) {
                best = Some((w, asym));
            }
        }
    }
    best
}

/// The valves drawn pictorially on double-line pipe on a plan (`upf`: its units a foot).
/// `systems`: the pipe systems read on it (their codes are no device's mark).
pub(crate) fn find(d: &Drawing, upf: f64, systems: &[String]) -> Vec<Valve> {
    let r = rules();
    if !(upf.is_finite() && upf > 0.0) || r.body_in[1] <= 0.0 {
        return Vec::new();
    }
    let inch = upf / 12.0;
    let (lo_size, hi_size) = (r.body_in[0] * inch, r.body_in[1] * inch);
    let (pcs, circles) = pieces(d);
    // The bodies: circles (one drawn twice is one), and closed round or boxed outlines.
    let mut bodies: Vec<(Vec<Vec2>, bool, Vec<usize>)> = Vec::new();
    for (at, rad) in &circles {
        let d2 = 2.0 * rad;
        if d2 < lo_size || d2 > hi_size || bodies.len() >= MAX_BODIES {
            continue;
        }
        let ring: Vec<Vec2> = (0..24).map(|k| Vec2::polar(*at, *rad, std::f64::consts::TAU * f64::from(k) / 24.0)).collect();
        bodies.push((ring, true, Vec::new()));
    }
    for (pts, took) in outlines(&pcs, 0.05 * inch, hi_size) {
        if bodies.len() >= MAX_BODIES {
            break;
        }
        if let Some(round) = body_shape(&pts, r) {
            bodies.push((pts, round, took));
        }
    }
    // The plan's straight work as segments, by piece, in a grid.
    let cell = hi_size.max(1e-9);
    let gkey = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<(Vec2, Vec2, usize)>> = HashMap::new();
    for (i, p) in pcs.iter().enumerate() {
        let k = p.pts.len();
        let sides = if p.closed { k } else { k.saturating_sub(1) };
        for j in 0..sides {
            let (Some(a), Some(b)) = (p.pts.get(j), p.pts.get((j + 1) % k.max(1))) else { continue };
            let l = a.dist(*b);
            if !(l.is_finite() && l > 0.0) {
                continue;
            }
            // Into each cell it passes through (stepped along it, half a cell at a time).
            let steps = ((2.0 * l / cell).ceil() as usize).clamp(1, MAX_GRID_STEPS);
            let mut last: Option<(i64, i64)> = None;
            for k in 0..=steps {
                let at = gkey(a.lerp(*b, k as f64 / steps as f64));
                if last != Some(at) {
                    grid.entry(at).or_default().push((*a, *b, i));
                    last = Some(at);
                }
            }
        }
    }
    let lettering = words(d);
    let mut found: Vec<(Valve, f64)> = Vec::new();
    for (outline, round, own) in &bodies {
        let n = outline.len().max(1) as f64;
        let c = outline.iter().fold(Vec2::new(0.0, 0.0), |s, p| s + *p) * (1.0 / n);
        let size = outline.iter().map(|p| p.dist(c)).fold(0.0, f64::max) * 2.0;
        if size < lo_size || size > hi_size {
            continue;
        }
        let reach = r.pipe_reach_ratio * size;
        let (kx, ky) = gkey(c);
        let span = ((size / 2.0 + reach) / cell).ceil() as i64;
        let mut near: Vec<(Vec2, Vec2)> = Vec::new();
        'g: for dx in -span..=span {
            for dy in -span..=span {
                for (a, b, pi) in grid.get(&(kx + dx, ky + dy)).into_iter().flatten() {
                    if own.contains(pi) {
                        continue;
                    }
                    if near.len() >= MAX_NEAR {
                        break 'g;
                    }
                    near.push((*a, *b));
                }
            }
        }
        near.sort_by(|x, y| (x.0.x, x.0.y, x.1.x, x.1.y).partial_cmp(&(y.0.x, y.0.y, y.1.x, y.1.y)).unwrap_or(std::cmp::Ordering::Equal));
        near.dedup();
        // The directions a pipe may run through it: those of the lines round it.
        let mut axes: Vec<Vec2> = Vec::new();
        for (a, b) in &near {
            let s = *b - *a;
            if s.len() < 0.25 * size {
                continue;
            }
            let mut u = s.normalized();
            if u.x < -1e-12 || (u.x.abs() <= 1e-12 && u.y < 0.0) {
                u = u * -1.0;
            }
            if !axes.iter().any(|v| v.cross(u).abs() < 2f64.to_radians().sin()) && axes.len() < MAX_AXES {
                axes.push(u);
            }
        }
        let mut best: Option<(Valve, f64)> = None;
        for dir in axes {
            let nrm = dir.perp();
            let along = 2.0 * outline.iter().map(|p| (*p - c).dot(dir).abs()).fold(0.0, f64::max);
            let across = 2.0 * outline.iter().map(|p| (*p - c).dot(nrm).abs()).fold(0.0, f64::max);
            if along <= 0.0 || across <= 0.0 || along < r.along_min_share * across || along.max(across) / along.min(across) > r.body_max_aspect {
                continue;
            }
            let (Some((w1, a1)), Some((w2, a2))) =
                (side_twin(&near, c, dir, 1.0, along / 2.0, across, reach, r), side_twin(&near, c, dir, -1.0, along / 2.0, across, reach, r))
            else {
                continue;
            };
            let w = w1.min(w2);
            if !*round && along < r.box_along_min_ratio * w {
                continue;
            }
            // Broken round it: no pipe edge runs on through its middle.
            let sin_tol = r.edge_angle_deg.to_radians().sin();
            let through = near.iter().any(|(a, b)| {
                let s = *b - *a;
                let l = s.len();
                if l <= 0.0 || (s * (1.0 / l)).cross(dir).abs() > sin_tol {
                    return false;
                }
                let (ta, tb) = ((*a - c).dot(dir), (*b - c).dot(dir));
                let o = (a.mid(*b) - c).dot(nrm).abs();
                ta.min(tb) < -along / 4.0 && ta.max(tb) > along / 4.0 && (o - w / 2.0).abs() <= 0.25 * w
            });
            if through {
                continue;
            }
            let asym = a1 + a2;
            if best.as_ref().is_none_or(|(_, ba)| asym < *ba) {
                best = Some((
                    Valve { at: c, dir, along, across, pipe_width: w, round: *round, kind: String::new(), name: String::new(), kind_word: None },
                    asym,
                ));
            }
        }
        let Some((mut v, _)) = best else { continue };
        // The lettering beside it: a device's mark (its own reader builds it), else its kind.
        let word_reach = size / 2.0 + r.word_reach_ratio * size;
        let beside: Vec<&Word> = lettering.iter().filter(|w| w.at.dist(c) <= word_reach + w.h).collect();
        if beside.iter().any(|w| device_mark(&w.text, systems, r)) {
            continue;
        }
        let kind = r.kinds.iter().find_map(|k| beside.iter().find_map(|w| k.words.iter().find(|x| has_words(&w.text, x)).map(|x| (k, x.clone()))));
        match kind {
            Some((k, word)) => {
                v.kind.clone_from(&k.kind);
                v.name.clone_from(&k.name);
                v.kind_word = Some(word);
            }
            None => {
                v.kind.clone_from(&r.unknown_kind);
                v.name.clone_from(&r.unknown_name);
            }
        }
        found.push((v, size));
    }
    // One body inside another (a ring round a valve's middle, a circle drawn twice) is one: the
    // larger.
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out: Vec<(Valve, f64)> = Vec::new();
    for (v, size) in found {
        if out.iter().any(|(o, os)| o.at.dist(v.at) <= os / 2.0) {
            continue;
        }
        out.push((v, size));
    }
    out.into_iter().map(|(v, _)| v).collect()
}

/// Whether a system carries no valves: drainage, vent, flue (rules data `not_systems`, a
/// prefixed name by its last part: `P-UG-SAN`).
pub(crate) fn no_valves_on(system: &str) -> bool {
    let sys = system.trim().to_ascii_uppercase();
    let base = sys.rsplit('-').next().unwrap_or(&sys).to_string();
    rules().not_systems.iter().any(|x| x.eq_ignore_ascii_case(&sys) || x.eq_ignore_ascii_case(&base))
}

/// A drainage, vent or flue run, or a run that falls: no valve's pipe.
fn valve_pipe(run: &MepRun) -> bool {
    run.slope_in_per_ft.abs() <= 1e-9 && !no_valves_on(&run.system)
}

/// The run a body is drawn on: the pipe read along its axis (within its pipe's width of it),
/// within reach, never a riser. Its index and segment.
fn pipe_of(v: &Valve, runs: &[MepRun], r: &Rules) -> Option<(usize, usize)> {
    let reach = v.along / 2.0 + r.pipe_reach_ratio * v.along.max(v.across);
    let off_most = v.pipe_width.max(v.across / 2.0);
    let mut best: Option<(f64, f64, usize, usize)> = None;
    for (ri, run) in runs.iter().enumerate().filter(|(_, run)| run.top_ft.is_none()) {
        for (si, w) in run.points.windows(2).enumerate() {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
            let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
            let s = b - a;
            let l = s.len();
            if l <= 0.0 || (s * (1.0 / l)).cross(v.dir).abs() > 10f64.to_radians().sin() {
                continue;
            }
            let u = s * (1.0 / l);
            let off = (v.at - a).cross(u).abs();
            let t = (v.at - a).dot(u).clamp(0.0, l);
            let dist = (a + u * t).dist(v.at);
            if off <= off_most && dist <= reach && best.is_none_or(|(bo, bd, ..)| off < bo - 1e-9 || ((off - bo).abs() <= 1e-9 && dist < bd)) {
                best = Some((off, dist, ri, si));
            }
        }
    }
    best.map(|(_, _, ri, si)| (ri, si))
}

/// The valves a plan draws on its double-line pipe, as equipment of `level` read off `sheet`
/// (`runs`: the pipe read on it, sheet units; `upf`: its units a foot).
pub(crate) fn equipment(valves: &[Valve], runs: &[MepRun], level: &str, sheet: &str, upf: f64) -> Vec<MepEquipment> {
    let r = rules();
    if !(upf.is_finite() && upf > 0.0) {
        return Vec::new();
    }
    let inch = upf / 12.0;
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    let mut out = Vec::new();
    for (k, v) in valves.iter().enumerate() {
        let pipe = pipe_of(v, runs, r).and_then(|(ri, si)| runs.get(ri).map(|run| (run, si)));
        // A body on a drain, vent or flue is its fitting (a cleanout, a carrier), never a valve.
        if pipe.is_some_and(|(run, _)| !valve_pipe(run)) {
            continue;
        }
        let (d, n) = (v.dir, v.dir.perp());
        let corners = [
            v.at - d * (v.along / 2.0) - n * (v.across / 2.0),
            v.at + d * (v.along / 2.0) - n * (v.across / 2.0),
            v.at + d * (v.along / 2.0) + n * (v.across / 2.0),
            v.at - d * (v.along / 2.0) + n * (v.across / 2.0),
        ];
        let lo = corners.iter().fold(v.at, |m, p| m.min(*p));
        let hi = corners.iter().fold(v.at, |m, p| m.max(*p));
        let height_ft = v.across / inch / 12.0;
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        let mut sources: BTreeMap<String, String> = BTreeMap::new();
        props.insert("DESCRIPTION".into(), r.description.clone());
        props.insert("NAME".into(), v.name.clone());
        props.insert("TRADE".into(), "plumbing".into());
        props.insert("PROVENANCE".into(), "inferred".into());
        props.insert("STATUS".into(), "inferred".into());
        props.insert("READ_BY".into(), READ_BY.into());
        props.insert("DRAWN_BODY".into(), if v.round { "round".into() } else { "boxed".into() });
        props.insert("PLAN_ANGLE_DEG".into(), format!("{}", r1(d.angle().to_degrees().rem_euclid(180.0))));
        props.insert("PIPE_DRAWN_WIDTH_IN".into(), format!("{}", r1(v.pipe_width / inch)));
        // Drawn on its pipe: the in-line pass sets it only in a pipe through its own body.
        props.insert("PIPE_REACH_IN".into(), format!("{}", r1((v.across / 2.0).max(v.pipe_width) / inch)));
        props.insert("BASIS".into(), format!("{} (the body drawn across the pipe, its edges broken round it, on {sheet})", r.source));
        sources.insert("sheet".into(), sheet.to_string());
        sources.insert("position".into(), format!("valve body drawn on the double-line pipe on {sheet}"));
        sources.insert(
            "kind".into(),
            match &v.kind_word {
                Some(w) => format!("{}: `{w}` lettered beside it", r.kinds_source),
                None => r.unknown_basis.clone(),
            },
        );
        let mut systems = Vec::new();
        let bottom_ft = match pipe {
            Some((run, si)) => {
                let size = run.size_in.first().copied().unwrap_or(0.0);
                let sys = run.system.trim().to_ascii_uppercase();
                props.insert("SYSTEM".into(), sys.clone());
                props.insert("SIZE_IN".into(), format!("{size}"));
                sources.insert(key::SYSTEM.into(), format!("the pipe it is drawn on ({sys})"));
                sources.insert("size".into(), format!("the pipe it is drawn on: {size} in {sys}"));
                sources.insert("height".into(), r.height_basis.clone());
                systems.push(sys);
                let bottom = run.bottoms_ft.get(si).or(run.bottoms_ft.first()).copied().unwrap_or(r.bottom_ft_default);
                bottom + size / 24.0 - height_ft / 2.0
            }
            None => {
                sources.insert(key::SYSTEM.into(), "not read: no pressure pipe read where it is drawn".into());
                sources.insert("size".into(), format!("not read: the pipe drawn {} in wide at the plan's scale", r1(v.pipe_width / inch)));
                sources.insert("height".into(), r.bottom_basis_default.clone());
                r.bottom_ft_default
            }
        };
        out.push(MepEquipment {
            // (One sheet's views are of several levels: its level in the tag keeps each one's own.)
            tag: format!("V-{sheet}-{}-{}", level.split_whitespace().collect::<Vec<_>>().join(""), k + 1),
            kind: v.kind.clone(),
            level: level.to_string(),
            min: [lo.x, lo.y],
            max: [hi.x, hi.y],
            bottom_ft,
            height_ft,
            round: v.round,
            systems,
            title: String::new(),
            properties: props,
            sources,
            confidence: r.confidence,
            ..MepEquipment::default()
        });
    }
    out
}

/// A valve two sheets draw at one place on a level (an enlarged plan and a detail of it) is one:
/// of each such pair the one whose sheet ranks first (`rank`: lower first) stays. `upf`: the
/// spec's units a foot. How many were dropped.
pub(crate) fn drop_drawn_twice(eq: &mut Vec<MepEquipment>, upf: f64, rank: &dyn Fn(&str) -> u8) -> usize {
    if !(upf.is_finite() && upf > 0.0) {
        return 0;
    }
    let mine = |e: &MepEquipment| e.properties.get("READ_BY").is_some_and(|v| v == READ_BY);
    let mid = |e: &MepEquipment| Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
    let size = |e: &MepEquipment| (e.max[0] - e.min[0]).max(e.max[1] - e.min[1]);
    let sheet = |e: &MepEquipment| e.sources.get("sheet").cloned().unwrap_or_default();
    let idx: Vec<usize> = eq.iter().enumerate().filter(|(_, e)| mine(e)).map(|(i, _)| i).collect();
    let mut drop: Vec<usize> = Vec::new();
    for (x, &i) in idx.iter().enumerate() {
        for &j in idx.iter().skip(x + 1) {
            let (Some(a), Some(b)) = (eq.get(i), eq.get(j)) else { continue };
            if drop.contains(&i) || drop.contains(&j) || !a.level.eq_ignore_ascii_case(&b.level) || sheet(a) == sheet(b) {
                continue;
            }
            if mid(a).dist(mid(b)) <= size(a).max(size(b)) {
                drop.push(if rank(&sheet(b)) < rank(&sheet(a)) { i } else { j });
            }
        }
    }
    let n = drop.len();
    let mut k = 0;
    eq.retain(|_| {
        let keep = !drop.contains(&k);
        k += 1;
        keep
    });
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Space};

    /// A plan at 3/8" = 1'-0" in paper inches: 0.375 units a foot.
    const UPF: f64 = 0.375;

    fn add(d: &mut Drawing, k: EntityKind) {
        let _ = d.add(&Space::Model, Common::default(), k);
    }
    fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
        let (a, b) = (cadaddy_geom::Vec3::new(a.0, a.1, 0.0), cadaddy_geom::Vec3::new(b.0, b.1, 0.0));
        add(d, EntityKind::Line(cadaddy_doc::Line { a, b }));
    }
    fn circle(d: &mut Drawing, c: (f64, f64), r: f64) {
        add(d, EntityKind::Circle(cadaddy_doc::Circle { center: cadaddy_geom::Vec3::new(c.0, c.1, 0.0), radius: r }));
    }
    fn text(d: &mut Drawing, at: (f64, f64), v: &str) {
        let t = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(at.0, at.1, 0.0),
            align_pt: None,
            height: 0.06,
            value: v.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::Left,
            valign: cadaddy_doc::VAlign::Baseline,
        };
        add(d, EntityKind::Text(t));
    }
    fn poly(d: &mut Drawing, pts: &[(f64, f64)], closed: bool) {
        let vertices = pts.iter().map(|p| cadaddy_geom::PolyVertex::with_bulge(Vec2::new(p.0, p.1), 0.0)).collect();
        add(d, EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }
    /// A double-line pipe along x at `y`, `w` wide, from `x0` to `x1`, broken from `b0` to `b1`
    /// (flanges at the break).
    fn pipe_x(d: &mut Drawing, y: f64, w: f64, x0: f64, x1: f64, brk: Option<(f64, f64)>) {
        match brk {
            Some((b0, b1)) => {
                for (a, b) in [(x0, b0), (b1, x1)] {
                    line(d, (a, y - w / 2.0), (b, y - w / 2.0));
                    line(d, (a, y + w / 2.0), (b, y + w / 2.0));
                }
                // Flanges: short bars across the pipe at the break.
                for x in [b0, b1] {
                    poly(d, &[(x, y - 0.75 * w), (x + 0.01, y - 0.75 * w), (x + 0.01, y + 0.75 * w), (x, y + 0.75 * w)], true);
                }
            }
            None => {
                line(d, (x0, y - w / 2.0), (x1, y - w / 2.0));
                line(d, (x0, y + w / 2.0), (x1, y + w / 2.0));
            }
        }
    }

    #[test]
    fn a_round_body_across_a_broken_double_line_pipe_is_a_valve_and_its_kind_word_names_it() {
        let mut d = Drawing::default();
        // 3" pipe at 3/8" scale: about 0.1 paper in wide; the body 0.15 across.
        pipe_x(&mut d, 0.0, 0.1, 0.0, 2.0, Some((0.9, 1.1)));
        circle(&mut d, (1.0, 0.0), 0.075);
        // A second valve on a vertical pipe, its body drawn as two arcs' points (a pill), CHECK beside it.
        line(&mut d, (2.95, 0.5), (2.95, 1.4));
        line(&mut d, (3.05, 0.5), (3.05, 1.4));
        line(&mut d, (2.95, 1.6), (2.95, 2.5));
        line(&mut d, (3.05, 1.6), (3.05, 2.5));
        let half: Vec<(f64, f64)> =
            (0..=12).map(|k| f64::from(k) * std::f64::consts::PI / 12.0).map(|a| (3.0 + 0.07 * a.cos(), 1.5 + 0.09 * a.sin())).collect();
        poly(&mut d, &half, false);
        let other: Vec<(f64, f64)> = half.iter().map(|(x, y)| (6.0 - x, 3.0 - y)).collect();
        poly(&mut d, &other, false);
        text(&mut d, (3.12, 1.47), "CHECK");
        let v = find(&d, UPF, &[]);
        assert_eq!(v.len(), 2, "{v:?}");
        let h = v.iter().find(|v| v.at.dist(Vec2::new(1.0, 0.0)) < 1e-6);
        assert!(h.is_some_and(|h| h.dir.cross(Vec2::new(1.0, 0.0)).abs() < 1e-6 && (h.pipe_width - 0.1).abs() < 1e-6), "{h:?}");
        assert_eq!(h.map(|h| (h.kind.as_str(), h.name.as_str(), h.round)), Some(("valve", "valve (kind not shown)", true)));
        let c = v.iter().find(|v| v.at.dist(Vec2::new(3.0, 1.5)) < 0.01);
        assert_eq!(c.map(|c| (c.kind.as_str(), c.kind_word.as_deref())), Some(("check_valve", Some("CHECK"))), "{v:?}");
    }

    #[test]
    fn no_valve_where_the_pipe_runs_on_through_a_riser_ends_a_pipe_a_tank_or_a_tag_beside_it() {
        let mut d = Drawing::default();
        // The pipe's edges run on through the circle (a symbol drawn over an unbroken pipe).
        pipe_x(&mut d, 0.0, 0.1, 0.0, 2.0, None);
        circle(&mut d, (1.0, 0.0), 0.075);
        // A pipe ending at a circle of its own width (a riser turning down).
        pipe_x(&mut d, 1.0, 0.1, 0.0, 0.95, None);
        circle(&mut d, (1.0, 1.0), 0.05);
        // A pipe ending at a big tank on one side only.
        pipe_x(&mut d, 2.0, 0.1, 0.0, 0.6, None);
        circle(&mut d, (1.0, 2.0), 0.4);
        // A tagged device on a broken pipe (a pump): its own reader builds it.
        pipe_x(&mut d, 3.0, 0.1, 0.0, 2.0, Some((0.9, 1.1)));
        circle(&mut d, (1.0, 3.0), 0.075);
        text(&mut d, (1.1, 3.1), "CP");
        assert_eq!(find(&d, UPF, &[]), Vec::new());
    }

    #[test]
    fn a_single_line_plans_symbol_on_its_line_is_no_valve_here() {
        let mut d = Drawing::default();
        // One line through a circle, and the same broken round it: no pipe's two edges.
        line(&mut d, (0.0, 0.0), (2.0, 0.0));
        circle(&mut d, (1.0, 0.0), 0.075);
        line(&mut d, (0.0, 1.0), (0.92, 1.0));
        line(&mut d, (1.08, 1.0), (2.0, 1.0));
        circle(&mut d, (1.0, 1.0), 0.075);
        // A bowtie on a single line.
        poly(&mut d, &[(0.92, 1.94), (1.08, 2.06), (1.08, 1.94), (0.92, 2.06)], true);
        line(&mut d, (0.0, 2.0), (0.92, 2.0));
        line(&mut d, (1.08, 2.0), (2.0, 2.0));
        assert_eq!(find(&d, UPF, &[]), Vec::new());
    }

    #[test]
    fn a_short_box_across_a_pipe_is_a_union_not_a_valve_and_a_long_one_is_a_valve() {
        let mut d = Drawing::default();
        pipe_x(&mut d, 0.0, 0.1, 0.0, 0.96, None);
        pipe_x(&mut d, 0.0, 0.1, 1.04, 2.0, None);
        poly(&mut d, &[(0.96, -0.07), (1.04, -0.07), (1.04, 0.07), (0.96, 0.07)], true);
        pipe_x(&mut d, 1.0, 0.1, 0.0, 0.88, None);
        pipe_x(&mut d, 1.0, 0.1, 1.12, 2.0, None);
        poly(&mut d, &[(0.88, 0.92), (1.12, 0.92), (1.12, 1.08), (0.88, 1.08)], true);
        let v = find(&d, UPF, &[]);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v.iter().all(|v| !v.round && (v.at.y - 1.0).abs() < 1e-6));
    }

    #[test]
    fn a_valve_takes_its_pipes_size_and_system_and_is_marked_inferred() {
        let v = Valve {
            at: Vec2::new(1.0, 0.0),
            dir: Vec2::new(1.0, 0.0),
            along: 0.15,
            across: 0.15,
            pipe_width: 0.1,
            round: true,
            kind: "valve".into(),
            name: "valve (kind not shown)".into(),
            kind_word: None,
        };
        let run = |sys: &str, y: f64, size: f64| MepRun {
            system: sys.into(),
            level: "L1".into(),
            points: vec![[0.0, y], [0.9, y]],
            size_in: [size, 0.0],
            bottoms_ft: vec![9.0],
            objects: vec![],
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "S-1".into(),
            slope_in_per_ft: 0.0,
            made: Default::default(),
            basis: String::new(),
            corrections: vec![],
            storey_points: Default::default(),
        };
        // The hot water along its axis is its pipe (a waste line beside it is not).
        let runs = vec![run("SAN", 0.06, 4.0), run("HW", 0.01, 3.0)];
        let eq = equipment(&[v], &runs, "L1", "S-1", UPF);
        assert_eq!(eq.len(), 1);
        let e = eq.first().cloned().unwrap_or_default();
        assert_eq!(e.properties.get("SYSTEM").map(String::as_str), Some("HW"));
        assert_eq!(e.properties.get("SIZE_IN").map(String::as_str), Some("3"));
        assert_eq!(e.properties.get("PROVENANCE").map(String::as_str), Some("inferred"));
        assert!(super::super::inline::is_inline(&e), "the in-line pass sets it in its pipe");
        // Its middle at the pipe's centreline height.
        assert!((e.bottom_ft + e.height_ft / 2.0 - (9.0 + 3.0 / 24.0)).abs() < 1e-9);
        // A body on a drain is the drain's fitting: no valve.
        assert!(equipment(&[v_on_axis()], &[run("SAN", 0.0, 4.0)], "L1", "S-1", UPF).is_empty());
        assert!(equipment(&[v_on_axis()], &[run("P-UG-SAN", 0.0, 4.0)], "L1", "S-1", UPF).is_empty());
        // With no pipe read there: reported in its sources, still built.
        let eq = equipment(&[eq_valve()], &[], "L1", "S-1", UPF);
        assert!(eq.first().is_some_and(|e| e.sources.get(key::SYSTEM).is_some_and(|s| s.starts_with("not read"))));
    }

    fn v_on_axis() -> Valve {
        Valve { dir: Vec2::new(1.0, 0.0), ..eq_valve() }
    }

    fn eq_valve() -> Valve {
        Valve {
            at: Vec2::new(1.0, 0.0),
            dir: Vec2::new(0.0, 1.0),
            along: 0.15,
            across: 0.15,
            pipe_width: 0.1,
            round: true,
            kind: "valve".into(),
            name: "valve (kind not shown)".into(),
            kind_word: None,
        }
    }

    #[test]
    fn a_valve_two_sheets_draw_at_one_place_is_one_the_first_ranked_kept() {
        let one = |sheet: &str| {
            let mut e = equipment(&[eq_valve()], &[], "L1", sheet, 12.0).into_iter().next().unwrap_or_default();
            e.sources.insert("sheet".into(), sheet.into());
            e
        };
        let mut eq = vec![one("S-2"), one("S-9")];
        let n = drop_drawn_twice(&mut eq, 12.0, &|s| u8::from(s != "S-9"));
        assert_eq!(n, 1);
        assert_eq!(eq.first().and_then(|e| e.sources.get("sheet")).map(String::as_str), Some("S-9"));
    }

    #[test]
    fn hostile_numbers_find_nothing_and_do_not_panic() {
        let mut d = Drawing::default();
        circle(&mut d, (f64::NAN, 0.0), 0.075);
        circle(&mut d, (1.0, 0.0), f64::INFINITY);
        line(&mut d, (f64::INFINITY, 0.0), (1.0, f64::NAN));
        poly(&mut d, &[(0.0, 0.0)], true);
        assert!(find(&d, UPF, &[]).is_empty());
        assert!(find(&d, f64::NAN, &[]).is_empty());
        assert!(find(&d, 0.0, &[]).is_empty());
        assert!(equipment(&[eq_valve()], &[], "L1", "S", f64::NAN).is_empty());
    }
}
