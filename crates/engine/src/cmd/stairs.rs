//! Stairs and ramps from the plan, for the building spec's `stairs`: `stairs.detect` finds them,
//! `stairs.list` says how they measure against the code limits (commercial, IBC 1011.5.2, unless a
//! stair says `code: "irc"`), `stairs.confirm` marks them checked; `model.build` builds them
//! (steps, landings, ramps, handrails and 42″ guards on the landings' open sides, from
//! `cadaddy_walk3d::stairs`), and Walk climbs them.
//!
//! A stair run in plan is a row of parallel tread lines of one length, evenly spaced a tread
//! apart (8″–14″), usually between two stringers; the UP or DN note at its foot (or head) says
//! which way it climbs. Runs whose ends meet across a landing are one stair. A ramp is a closed
//! outline holding a note that says RAMP (`RAMP 1:12`, `RAMPED 8.33%`); a bare SLOPE or `%`
//! (SLOPE TO DRAIN, 50% OPEN) is not one, and with layer roles only outlines on stair layers (or
//! layers named for stairs or ramps) count. Heights come from the levels: a
//! stair climbs from its level to the next one up, in equal risers.

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, RawTag, Space};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_mepfix::key;
use cadaddy_walk3d::stairs::StairRun;
use cadaddy_walk3d::{BuildingSpec, Role, Stair, level_at};
use serde_json::{Value, json};
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{texts, units_per_inch};
use super::*;
use crate::{Result, Session};

/// Segments looked at, at most (hostile drawings); stairs found, at most.
const MAX_SEGS: usize = 100_000;
const MAX_STAIRS: usize = 500;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("stairs.detect", "Detect Stairs", run_detect).params(
            "{store?: bool (put them in the building spec, replacing unconfirmed stairs; confirmed ones stay)} → {stairs: [{name, ramp, level, runs: [{from, to, treads}], width_in, risers, riser_in, tread_in, direction: text|assumed, confidence, objects}], stored}",
        ),
        CommandSpec::new("stairs.list", "List Stairs", run_list)
            .params("{} → {stairs: [{name, ramp, level, to, risers, riser_in, tread_in, length_ft, width_in, confirmed, warnings}]}: the spec's stairs measured against the code limits")
            .noundo(),
        CommandSpec::new("stairs.confirm", "Confirm Stairs", run_confirm)
            .params("{names?: [name], all?: bool, confirmed?: bool (default true)} → {confirmed: [name]}"),
    ]
}

/// A straight segment of a plan object.
#[derive(Clone, Debug)]
struct Seg {
    a: Vec2,
    b: Vec2,
    handle: Handle,
}

fn segs_of(ents: &[&Arc<Entity>]) -> Vec<Seg> {
    let mut out = Vec::new();
    for e in ents {
        for sg in super::perceive::geometry::segments(&[*e]) {
            if out.len() >= MAX_SEGS {
                return out;
            }
            out.push(Seg { a: sg.a, b: sg.b, handle: e.handle });
        }
    }
    out
}

/// A run found: its first and last tread lines' centres, the treads between, width, source.
#[derive(Clone, Debug)]
struct Found {
    from: Vec2,
    to: Vec2,
    treads: u32,
    width: f64,
    objects: Vec<Handle>,
    /// The direction is from an UP/DN note.
    known: bool,
    stringers: bool,
    /// The tread lines (indices into the segments looked at).
    treads_at: Vec<usize>,
    /// Both ends of every tread stop on a line across the run (a stringer, a handrail, the
    /// enclosure's face): a flight, not just a row of parallel lines.
    bounded: bool,
}

/// Rows of parallel, equal, evenly spaced lines: stair runs (bottom → top as drawn; the notes
/// decide later).
fn runs(segs: &[Seg], k: f64) -> Vec<Found> {
    let (len_lo, len_hi) = (24.0 * k, 144.0 * k);
    let (gap_lo, gap_hi) = (8.0 * k, 14.0 * k);
    let mut groups: std::collections::BTreeMap<i64, Vec<(f64, usize)>> = std::collections::BTreeMap::new();
    for (i, s) in segs.iter().enumerate() {
        let d = s.b - s.a;
        let len = d.len();
        if !(len >= len_lo && len <= len_hi) {
            continue;
        }
        let ang = d.y.atan2(d.x).rem_euclid(std::f64::consts::PI);
        let key = (ang.to_degrees() * 2.0).round() as i64 % 360;
        let n = Vec2::new(-ang.sin(), ang.cos());
        groups.entry(key).or_default().push((n.dot(s.a), i));
    }
    let mut out = Vec::new();
    for (key, mut g) in groups {
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ang = (f64::from(key as i32) / 2.0).to_radians();
        let (u, n) = (Vec2::new(ang.cos(), ang.sin()), Vec2::new(-ang.sin(), ang.cos()));
        let span = |i: usize| segs.get(i).map(|s| (u.dot(s.a).min(u.dot(s.b)), u.dot(s.a).max(u.dot(s.b))));
        let mut used = vec![false; g.len()];
        for x in 0..g.len() {
            if used.get(x).copied().unwrap_or(true) {
                continue;
            }
            let Some(&(o0, i0)) = g.get(x) else { continue };
            let Some((a0, a1)) = span(i0) else { continue };
            // Extend greedily: the next line a tread on, the same length and overlapping.
            let mut chain = vec![(o0, i0, x)];
            let mut step: Option<f64> = None;
            let mut y = x + 1;
            while let Some(&(oy, iy)) = g.get(y) {
                let last = chain.last().map_or(o0, |c| c.0);
                let d = oy - last;
                let want = step.unwrap_or(d);
                if d > gap_hi * 1.1 || (step.is_some() && d > want * 1.08) {
                    break;
                }
                let fits = d >= gap_lo
                    && (d - want).abs() <= want * 0.08
                    && span(iy).is_some_and(|(b0, b1)| {
                        let overlap = a1.min(b1) - a0.max(b0);
                        overlap >= 0.85 * (a1 - a0).min(b1 - b0) && ((b1 - b0) - (a1 - a0)).abs() <= 0.15 * (a1 - a0)
                    });
                if fits {
                    step = Some(want);
                    chain.push((oy, iy, y));
                }
                y += 1;
            }
            if chain.len() < 4 {
                continue;
            }
            for c in &chain {
                if let Some(f) = used.get_mut(c.2) {
                    *f = true;
                }
            }
            let (Some(first), Some(last)) = (chain.first(), chain.last()) else { continue };
            let lo = chain.iter().filter_map(|c| span(c.1)).map(|s| s.0).fold(f64::NEG_INFINITY, f64::max);
            let hi = chain.iter().filter_map(|c| span(c.1)).map(|s| s.1).fold(f64::INFINITY, f64::min);
            let mid = (lo + hi) / 2.0;
            let (from, to) = (u * mid + n * first.0, u * mid + n * last.0);
            let width = hi - lo;
            // Stringers: lines along the run at either side.
            let along: Vec<&Seg> = segs
                .iter()
                .filter(|s| {
                    let d = s.b - s.a;
                    d.len() > 1e-9 && (d.dot(n) / d.len()).abs() > 0.99 && ((u.dot(s.a) - lo).abs() < 3.0 * k || (u.dot(s.a) - hi).abs() < 3.0 * k)
                })
                .collect();
            let stringers = along.len() >= 2;
            let bounded = ends_bounded(segs, &chain, u, n, k, &span);
            let mut objects: Vec<Handle> = chain.iter().filter_map(|c| segs.get(c.1)).map(|s| s.handle).collect();
            objects.extend(along.iter().map(|s| s.handle));
            objects.sort_by_key(|h| h.0);
            objects.dedup();
            let treads_at = chain.iter().map(|c| c.1).collect();
            out.push(Found {
                from,
                to,
                treads: u32::try_from(chain.len() - 1).unwrap_or(u32::MAX),
                width,
                objects,
                known: false,
                stringers,
                treads_at,
                bounded,
            });
            if out.len() >= MAX_STAIRS {
                return out;
            }
        }
    }
    out
}

/// How near (inches) a tread's end comes to the line across the run it stops on.
const TREAD_END_IN: f64 = 3.0;

/// Whether a row of tread lines (`chain`: offset across the run, segment index) stops at both
/// ends on lines across it: at each end, some line running across the run (along `n`), within
/// [`TREAD_END_IN`] of the treads' ends there, spanning at least half the row. That is a flight
/// between its stringers or the stair enclosure's walls; a wall's faces never stop so, row after
/// row, a tread apart.
fn ends_bounded(segs: &[Seg], chain: &[(f64, usize, usize)], u: Vec2, n: Vec2, k: f64, span: &dyn Fn(usize) -> Option<(f64, f64)>) -> bool {
    let spans: Vec<(f64, f64)> = chain.iter().filter_map(|c| span(c.1)).collect();
    let (Some(first), Some(last)) = (chain.first(), chain.last()) else { return false };
    if spans.len() != chain.len() {
        return false;
    }
    let (o0, o1) = (first.0.min(last.0), first.0.max(last.0));
    let tol = TREAD_END_IN * k;
    let fold = |f: fn(&(f64, f64)) -> f64| spans.iter().map(f).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let starts = fold(|s| s.0);
    let ends = fold(|s| s.1);
    let stops_at = |(lo, hi): (f64, f64)| {
        segs.iter().any(|s| {
            let d = s.b - s.a;
            let len = d.len();
            if len.is_nan() || len <= 1e-9 || (d.dot(n) / len).abs() <= 0.99 {
                return false;
            }
            let at = (u.dot(s.a) + u.dot(s.b)) / 2.0;
            let (a, b) = (n.dot(s.a).min(n.dot(s.b)), n.dot(s.a).max(n.dot(s.b)));
            at >= lo - tol && at <= hi + tol && b.min(o1) - a.max(o0) >= 0.5 * (o1 - o0)
        })
    };
    stops_at(starts) && stops_at(ends)
}

/// Which of `lines` are a stair's tread lines: rows of at least four parallel lines of one length
/// (2'–12'), evenly spaced a tread apart (8"–14"), both ends stopping on lines across the row
/// (stringers, handrails, the enclosure's walls). `k` is drawing units per inch. The wall tracer
/// leaves them out: two treads side by side are no wall's faces.
pub(crate) fn tread_lines(lines: &[(Vec2, Vec2)], k: f64) -> Vec<bool> {
    let mut treads = vec![false; lines.len()];
    if !k.is_finite() || k <= 0.0 {
        return treads;
    }
    let segs: Vec<Seg> = lines.iter().take(MAX_SEGS).map(|&(a, b)| Seg { a, b, handle: Handle(0) }).collect();
    for f in runs(&segs, k).into_iter().filter(|f| f.bounded) {
        for i in f.treads_at {
            if let Some(t) = treads.get_mut(i) {
                *t = true;
            }
        }
    }
    treads
}

/// UP / DN notes (and slope notes for ramps).
fn up_or_down(t: &str) -> Option<bool> {
    let up = t.trim().to_ascii_uppercase();
    let first = up.split(|c: char| !c.is_ascii_alphabetic()).find(|w| !w.is_empty())?;
    match first {
        "UP" => Some(true),
        "DN" | "DOWN" => Some(false),
        _ => None,
    }
}

/// A note that makes an outline a ramp: it says RAMP (or RAMPS, RAMPED) as a word. A slope
/// (`1:12`, `8.33%`) only counts beside that word, so SLOPE TO DRAIN or 50% OPEN never does.
fn ramp_note(t: &str) -> bool {
    t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphabetic()).any(|w| matches!(w, "RAMP" | "RAMPS" | "RAMPED"))
}

/// The stairs of the plan, as spec entries with their measures and confidence.
fn detect(s: &Session, sp: &BuildingSpec) -> Result<Vec<(Stair, Value)>> {
    detect_with(s, sp, None)
}

/// How far around a stair's traced floor (feet) its flights are looked for: the trace stops at
/// the first tread, the flights run on beyond it.
const STAIR_REACH_FT: f64 = 16.0;
/// How near a flight's foot or head comes to the stair's traced floor (feet) to be its.
const FLIGHT_TOUCH_FT: f64 = 3.0;

/// The stairs in the spec's circulation (`STAIR …` spaces traced from their labels), found from
/// their tread lines whatever layer they are on: each named for its space and level (`STAIR 01
/// Level 2`). A print set on one layer has no stair layer to look on; the space says where the
/// stair is.
pub(crate) fn detect_in_circulation(s: &Session, sp: &BuildingSpec) -> Result<Vec<Stair>> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let spaces: Vec<&cadaddy_walk3d::Circulation> = sp.circulation.iter().filter(|c| c.kind == cadaddy_walk3d::CirculationKind::Stair).collect();
    if spaces.is_empty() {
        return Ok(Vec::new());
    }
    let reach = STAIR_REACH_FT * upf;
    let near = |c: &cadaddy_walk3d::Circulation, p: Vec2, by: f64| {
        c.rects.iter().any(|[a, b]| p.x >= a[0] - by && p.x <= b[0] + by && p.y >= a[1] - by && p.y <= b[1] + by)
    };
    let pick = |p: Vec2| spaces.iter().any(|c| near(c, p, reach));
    let found = detect_with(s, sp, Some(&pick))?;
    let touch = FLIGHT_TOUCH_FT * upf;
    // The flights found at each stair space (its index), as one stair: chained end to nearest end.
    let mut at_space: Vec<(usize, Stair)> = Vec::new();
    for (st, _) in found.into_iter().filter(|(st, _)| !st.ramp) {
        let ends: Vec<Vec2> = st.runs.iter().flat_map(|r| [Vec2::new(r.from[0], r.from[1]), Vec2::new(r.to[0], r.to[1])]).collect();
        let Some(i) = spaces.iter().position(|c| c.level.eq_ignore_ascii_case(&st.level) && ends.iter().any(|p| near(c, *p, touch))) else {
            continue;
        };
        match at_space.iter_mut().find(|(j, _)| *j == i) {
            Some((_, whole)) => join_flights(whole, st),
            None => at_space.push((i, st)),
        }
    }
    Ok(at_space
        .into_iter()
        .map(|(i, mut st)| {
            st.name = format!("{} {}", spaces[i].name.trim(), st.level);
            st
        })
        .collect())
}

/// Add `other`'s flights to `stair`: at its head or its foot, whichever end of `other` is
/// nearer, `other` turned round when its far end is the near one. Its width is the narrower.
fn join_flights(stair: &mut Stair, other: Stair) {
    let p = |a: [f64; 2]| Vec2::new(a[0], a[1]);
    let (Some(head), Some(foot)) = (stair.runs.last().map(|r| p(r.to)), stair.runs.first().map(|r| p(r.from))) else {
        *stair = other;
        return;
    };
    let (Some(o_foot), Some(o_head)) = (other.runs.first().map(|r| p(r.from)), other.runs.last().map(|r| p(r.to))) else { return };
    let turned =
        |runs: Vec<StairRun>| -> Vec<StairRun> { runs.into_iter().rev().map(|r| StairRun { from: r.to, to: r.from, treads: r.treads }).collect() };
    // The four ways the two can meet; the shortest gap joins them.
    let options = [(head.dist(o_foot), 0), (head.dist(o_head), 1), (foot.dist(o_head), 2), (foot.dist(o_foot), 3)];
    let best = options.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0, |o| o.1);
    let runs = other.runs;
    match best {
        0 => stair.runs.extend(runs),
        1 => stair.runs.extend(turned(runs)),
        2 => drop(stair.runs.splice(0..0, runs)),
        _ => drop(stair.runs.splice(0..0, turned(runs))),
    }
    stair.width_in = stair.width_in.min(other.width_in);
    stair.objects.extend(other.objects);
}

/// [`detect`] on the stair layers, or, with `pick`, on the plan's lines (any layer) whose middle
/// it takes.
fn detect_with(s: &Session, sp: &BuildingSpec, pick: Option<&dyn Fn(Vec2) -> bool>) -> Result<Vec<(Stair, Value)>> {
    let plan = super::verify::plan_session(s)?;
    let d: &Drawing = plan.doc()?;
    let k = units_per_inch(d);
    let all = plan_objects(d);
    let stair_layer = |l: &str| {
        let up = l.to_ascii_uppercase();
        cadaddy_mepfix::wordrules::words("layers.stair_words").iter().any(|w| up.contains(w))
    };
    let has_roles = sp.layers.iter().any(|r| r.role == Role::Stair);
    let ents: Vec<&Arc<Entity>> = all
        .iter()
        .copied()
        .filter(|e| match pick {
            Some(pick) => matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) && super::bspec::centre(d, e).is_some_and(pick),
            None if has_roles => sp.role(&e.common.layer).is_some_and(|r| r.role == Role::Stair),
            None => stair_layer(&e.common.layer),
        })
        .collect();
    // Ramp outlines: with layer roles, only those on stair layers (or layers named for them).
    let ramp_layer = |l: &str| !has_roles || stair_layer(l) || sp.role(l).is_some_and(|r| r.role == Role::Stair);
    let notes: Vec<(String, Vec2, Handle)> = texts(&all).into_iter().map(|(h, t, at, _)| (t, at, h)).collect();
    let mut found = runs(&segs_of(&ents), k);
    // Which way each run climbs: an UP note at its foot, or DN at its head.
    for f in &mut found {
        let len = f.from.dist(f.to).max(1e-9);
        let u = (f.to - f.from) * (1.0 / len);
        let n = Vec2::new(-u.y, u.x);
        let near = |p: Vec2| {
            let rel = p - f.from;
            let along = rel.dot(u);
            along >= -f.width && along <= len + f.width && rel.dot(n).abs() <= f.width
        };
        if let Some((t, at, h)) = notes.iter().find(|(t, at, _)| up_or_down(t).is_some() && near(*at)) {
            let up = up_or_down(t).unwrap_or(true);
            let foot_is_from = at.dist(f.from) <= at.dist(f.to);
            if up != foot_is_from {
                std::mem::swap(&mut f.from, &mut f.to);
            }
            f.known = true;
            f.objects.push(*h);
        }
    }
    // Runs that meet across a landing are one stair: the head of one near the foot of the next.
    let mut stairs: Vec<Vec<Found>> = Vec::new();
    let mut left: Vec<Found> = found;
    while let Some(first) = (!left.is_empty()).then(|| left.remove(0)) {
        let mut chain = vec![first];
        while let Some(last) = chain.last() {
            let reach = 1.6 * last.width;
            let next = left.iter().position(|r| r.from.dist(last.to) <= reach || (!r.known && r.to.dist(last.to) <= reach));
            let Some(i) = next else { break };
            let mut r = left.remove(i);
            if r.from.dist(last.to) > reach {
                std::mem::swap(&mut r.from, &mut r.to);
            }
            chain.push(r);
        }
        // And runs that lead into its foot.
        while let Some(head) = chain.first() {
            let reach = 1.6 * head.width;
            let Some(i) = left.iter().position(|r| r.to.dist(head.from) <= reach || (!r.known && r.from.dist(head.from) <= reach)) else { break };
            let mut r = left.remove(i);
            if r.to.dist(head.from) > reach {
                std::mem::swap(&mut r.from, &mut r.to);
            }
            chain.insert(0, r);
        }
        stairs.push(chain);
    }
    let upi = 1.0 / k;
    // Drawing coordinates to a millionth (the arithmetic leaves 22.000000000000007).
    let r6 = |p: Vec2| [(p.x * 1e6).round() / 1e6, (p.y * 1e6).round() / 1e6];
    let mut out = Vec::new();
    for (i, chain) in stairs.iter().enumerate() {
        let Some(first) = chain.first() else { continue };
        let Some(level) = level_at(&sp.levels, first.from.x, first.from.y) else { continue };
        let width = chain.iter().map(|r| r.width).fold(f64::INFINITY, f64::min);
        let known = chain.iter().any(|r| r.known);
        let stringers = chain.iter().all(|r| r.stringers);
        let st = Stair {
            name: format!("S{}", i + 1),
            ramp: false,
            level: level.name.clone(),
            to_level: None,
            runs: chain.iter().map(|r| StairRun { from: r6(r.from), to: r6(r.to), treads: r.treads }).collect(),
            width_in: (width * upi * 8.0).round() / 8.0,
            confirmed: false,
            objects: chain.iter().flat_map(|r| r.objects.iter().map(|h| h.hex())).collect(),
            code: None,
        };
        let confidence = 0.5 + if known { 0.25 } else { 0.0 } + if stringers { 0.15 } else { 0.0 } + if has_roles { 0.1 } else { 0.0 };
        out.push((st, json!({ "direction": if known { "text" } else { "assumed" }, key::CONFIDENCE: confidence })));
    }
    // Ramps: a closed outline holding a ramp note, its long side the run.
    let mut r = 0;
    for (_, at, h) in notes.iter().filter(|(t, _, _)| ramp_note(t)) {
        let outline = all
            .iter()
            .filter(|e| ramp_layer(&e.common.layer))
            .filter_map(|e| match &e.kind {
                EntityKind::LwPolyline(p) if p.closed && p.vertices.len() == 4 => {
                    let q: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                    cadaddy_geom::point_in_polygon(&q, *at).then_some((q, e.handle))
                }
                _ => None,
            })
            .min_by(|a, b| cadaddy_geom::shoelace(&a.0).abs().total_cmp(&cadaddy_geom::shoelace(&b.0).abs()));
        let Some((q, oh)) = outline else { continue };
        if out.iter().any(|(st, _)| st.ramp && st.objects.contains(&oh.hex())) {
            continue;
        }
        let [p0, p1, p2, p3] = [q[0], q[1], q[2], q[3]];
        let (long, short) = if p0.dist(p1) >= p1.dist(p2) { ((p0, p1, p3), p1.dist(p2)) } else { ((p1, p2, p0), p0.dist(p1)) };
        let half = (long.2 - long.0) * 0.5;
        let (mut a, mut b) = (long.0 + half, long.1 + half);
        // Which way: an UP/DN note inside, else the ramp note's arrow end is unknown: assumed.
        let note = notes.iter().find(|(t2, at2, _)| up_or_down(t2).is_some() && cadaddy_geom::point_in_polygon(&q, *at2));
        let known = note.is_some();
        if let Some((t2, at2, _)) = note {
            let up = up_or_down(t2).unwrap_or(true);
            if up != (at2.dist(a) <= at2.dist(b)) {
                std::mem::swap(&mut a, &mut b);
            }
        }
        let Some(level) = level_at(&sp.levels, a.x, a.y) else { continue };
        r += 1;
        let st = Stair {
            name: format!("R{r}"),
            ramp: true,
            level: level.name.clone(),
            to_level: None,
            runs: vec![StairRun { from: r6(a), to: r6(b), treads: 0 }],
            width_in: (short * upi * 8.0).round() / 8.0,
            confirmed: false,
            objects: vec![oh.hex(), h.hex()],
            code: None,
        };
        out.push((st, json!({ "direction": if known { "text" } else { "assumed" }, key::CONFIDENCE: if known { 0.8 } else { 0.6 } })));
        if out.len() >= MAX_STAIRS {
            break;
        }
    }
    Ok(out)
}

/// A stair as `stairs.detect` and `stairs.list` report it.
fn stair_json(sp: &BuildingSpec, st: &Stair) -> Value {
    let mut v = serde_json::to_value(st).unwrap_or(Value::Null);
    if let Some((risers, riser, tread, len)) = sp.stair_measures(st) {
        let r = |x: f64| if x.is_finite() { (x * 1000.0).round() / 1000.0 } else { 0.0 };
        v["risers"] = json!(risers);
        v["riser_in"] = json!(r(riser));
        v["tread_in"] = json!(r(tread));
        v["length_ft"] = json!(r(len));
    }
    v
}

fn run_detect(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "stairs.detect")?;
    let found = detect(s, &sp)?;
    let list: Vec<Value> = found
        .iter()
        .map(|(st, extra)| {
            let mut v = stair_json(&sp, st);
            if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            v
        })
        .collect();
    let store = bool_or(p, "store", false);
    if store {
        // Confirmed stairs stay; unconfirmed ones are replaced by what was found (skipping any
        // that a confirmed stair already covers).
        sp.stairs.retain(|x| x.confirmed);
        for (mut st, _) in found {
            let covered = sp.stairs.iter().any(|c| {
                c.runs.first().zip(st.runs.first()).is_some_and(|(a, b)| {
                    let d = |x: [f64; 2], y: [f64; 2]| ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2)).sqrt();
                    d(a.from, b.from).min(d(a.from, b.to)) < 1e-6 * (1.0 + d(a.from, a.to))
                })
            });
            if covered {
                continue;
            }
            let mut n = 1;
            let stem = if st.ramp { "R" } else { "S" };
            while sp.stairs.iter().any(|x| x.name.eq_ignore_ascii_case(&st.name)) {
                n += 1;
                st.name = format!("{stem}{n}");
            }
            sp.stairs.push(st);
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(json!({ "stairs": list, "stored": store }))
}

fn run_list(s: &mut Session, _p: &Value) -> Result<Value> {
    let (sp, _) = current(s, "stairs.list")?;
    let issues = sp.check();
    let list: Vec<Value> = sp
        .stairs
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let mut v = stair_json(&sp, st);
            let at = format!("stairs[{i}]");
            v["warnings"] =
                json!(issues.iter().filter(|x| x.path == at || x.path.starts_with(&format!("{at}."))).map(|x| x.message.clone()).collect::<Vec<_>>());
            if let Some((_, top)) = sp.stair_heights(st) {
                v["to"] = json!(sp.levels.iter().find(|l| (l.elevation_ft - top).abs() < 1e-6).map_or(Value::Null, |l| json!(l.name)));
            }
            v
        })
        .collect();
    Ok(json!({ "stairs": list }))
}

fn run_confirm(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "stairs.confirm")?;
    let all = bool_or(p, "all", false);
    let names: Vec<String> =
        p.get("names").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    if !all && names.is_empty() {
        return Err(bad("stairs.confirm", "give `names` or `all: true`"));
    }
    if let Some(n) = names.iter().find(|n| !sp.stairs.iter().any(|x| x.name.eq_ignore_ascii_case(n))) {
        return Err(bad("stairs.confirm", format!("there is no stair named {n}")));
    }
    let on = bool_or(p, "confirmed", true);
    let mut done = Vec::new();
    for st in &mut sp.stairs {
        if all || names.iter().any(|n| n.eq_ignore_ascii_case(&st.name)) {
            st.confirmed = on;
            done.push(st.name.clone());
        }
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({ "confirmed": done }))
}

// ---------------- building them ----------------

/// A beam along a 3D segment, `t` square (a handrail).
fn beam(m: &mut Mesh, a: Vec3, b: Vec3, t: f64) {
    let d = b - a;
    let flat = Vec2::new(d.x, d.y);
    if flat.len() <= 1e-9 {
        return;
    }
    let side = Vec2::new(-flat.y, flat.x) * (t / 2.0 / flat.len());
    let up = Vec3::new(0.0, 0.0, t / 2.0);
    let s3 = Vec3::new(side.x, side.y, 0.0);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for p in [a, b] {
        for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            m.vertices.push(p + s3 * i + up * j);
        }
    }
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}

/// A ramp's solid: its sloped top, sides and ends.
fn wedge(m: &mut Mesh, w: &cadaddy_walk3d::stairs::Wedge, upf: f64) {
    let len = w.a.dist(w.b);
    if len <= 1e-9 {
        return;
    }
    let n = Vec2::new(-(w.b - w.a).y, (w.b - w.a).x) * (w.width / 2.0 / len);
    let p = |q: Vec2, z: f64| Vec3::new(q.x * upf, q.y * upf, z * upf);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.extend([
        p(w.a - n, w.z0),
        p(w.b - n, w.z0),
        p(w.b + n, w.z0),
        p(w.a + n, w.z0),
        p(w.a - n, w.za),
        p(w.b - n, w.zb),
        p(w.b + n, w.zb),
        p(w.a + n, w.za),
    ]);
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}

/// What `build` made: meshes of each part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Built {
    pub stairs: usize,
    pub ramps: usize,
    pub railings: usize,
    pub guards: usize,
    /// The stairs not built, each with why: unconfirmed ones that can't be built as measured.
    pub left_out: Vec<String>,
}

/// Build the spec's stairs into model space (sheet units): one mesh per stair or ramp, one
/// for its handrails, one for the guards on its landings (42″, IBC 1015.3), both on 3D-Railings.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Built {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (mut stairs, mut ramps, mut rails, mut guards) = (0, 0, 0, 0);
    let mut left_out = Vec::new();
    for layer in ["3D-Stairs", "3D-Railings"] {
        if d.layer(layer).is_none() {
            let color = if layer == "3D-Stairs" { 9 } else { 8 };
            d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(color), ..cadaddy_doc::Layer::default() });
        }
    }
    for st in sp.stairs.iter().take(MAX_STAIRS) {
        // Never built silently as no stair can be: left out and said (a confirmed one is the
        // user's to keep; its warning stands).
        if !st.confirmed
            && let Some(why) = sp.stair_unbuildable(st)
        {
            left_out.push(format!("{}: {why}", st.name));
            continue;
        }
        let Some(rule) = sp.stair_rule(st) else { continue };
        let g = rule.geometry(Vec2::new(0.0, 0.0), upf);
        let mut m = super::wallgen::empty_mesh();
        for b in &g.blocks {
            super::wallgen::add_box(&mut m, b.a * upf, b.b * upf, b.width * upf, b.z0 * upf, b.z1 * upf);
        }
        for w in &g.wedges {
            wedge(&mut m, w, upf);
        }
        let mut r = super::wallgen::empty_mesh();
        for (a, b) in &g.rails {
            let v = |x: [f64; 3]| Vec3::new(x[0] * upf, x[1] * upf, x[2] * upf);
            beam(&mut r, v(*a), v(*b), 0.15 * upf);
        }
        // Guards: a panel from the landing up to exactly 42″ above it.
        let mut gm = super::wallgen::empty_mesh();
        for q in &g.guards {
            super::wallgen::add_box(&mut gm, q.a * upf, q.b * upf, 0.15 * upf, q.z0 * upf, q.z1 * upf);
        }
        let source = st.objects.first().and_then(|h| u64::from_str_radix(h, 16).ok()).map_or(Handle(0), Handle);
        let tag = |part: &str| {
            let t = |code: i32, v: String| RawTag { code, value: v };
            vec![
                t(1001, super::wallgen::APP.into()),
                t(1000, part.into()),
                t(1000, st.level.chars().take(255).collect()),
                t(1000, source.hex()),
                t(1000, format!("stair:{}", st.name)),
            ]
        };
        let part = if st.ramp { "ramp" } else { "stair" };
        if !m.faces.is_empty()
            && d.add(&Space::Model, Common { layer: "3D-Stairs".into(), xdata: tag(part).into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok()
        {
            if st.ramp {
                ramps += 1;
            } else {
                stairs += 1;
            }
        }
        if !r.faces.is_empty()
            && d.add(&Space::Model, Common { layer: "3D-Railings".into(), xdata: tag("railing").into(), ..Common::default() }, EntityKind::Mesh(r))
                .is_ok()
        {
            rails += 1;
        }
        if !gm.faces.is_empty()
            && d.add(&Space::Model, Common { layer: "3D-Railings".into(), xdata: tag("guard").into(), ..Common::default() }, EntityKind::Mesh(gm))
                .is_ok()
        {
            guards += 1;
        }
    }
    Built { stairs, ramps, railings: rails, guards, left_out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stair_on_one_layer_is_found_in_its_stair_space_as_one_stair() {
        let mut s = Session::new();
        let line = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [a, b]})).unwrap();
        };
        // Everything on layer 0: a switchback, two flights of 9 treads (11" × 44") turning on a
        // landing, its stringers; and the same pattern far off in another room (no stair space).
        let flight = |s: &mut Session, x0: f64, y0: f64, dir: f64| {
            for i in 0..=9 {
                let x = x0 + dir * 11.0 * f64::from(i);
                line(s, [x, y0], [x, y0 + 44.0]);
            }
            let x1 = x0 + dir * 99.0;
            line(s, [x0, y0], [x1, y0]);
            line(s, [x0, y0 + 44.0], [x1, y0 + 44.0]);
        };
        flight(&mut s, 100.0, 200.0, 1.0);
        flight(&mut s, 199.0, 250.0, -1.0);
        flight(&mut s, 1500.0, 200.0, 1.0);
        s.execute(
            "bspec.set",
            &json!({"replace": true, "spec": {
                "levels": [
                    {"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-500, -500, 2000, 2000], "base": [0, 0]},
                    {"name": "L2", "elevation_ft": 12, "height_ft": 12, "ceiling_ft": 9, "region": [4000, -500, 6000, 2000], "base": [4000, 0]}
                ],
                "circulation": [{"kind": "stair", "level": "L1", "name": "STAIR 1", "at": [230, 250], "rects": [[[199, 200], [260, 294]]]}]
            }}),
        )
        .unwrap();
        let (sp, _) = current(&s, "test").unwrap();
        let found = detect_in_circulation(&s, &sp).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].level.as_str(), found[0].runs.len()), ("STAIR 1 L1", "L1", 2), "{found:?}");
        assert_eq!(found[0].runs.iter().map(|r| r.treads).sum::<u32>(), 18, "{found:?}");
    }

    #[test]
    fn notes() {
        assert_eq!(up_or_down("UP"), Some(true));
        assert_eq!(up_or_down("up 18R"), Some(true));
        assert_eq!(up_or_down("DN"), Some(false));
        assert_eq!(up_or_down("DOWN TO LOBBY"), Some(false));
        assert_eq!(up_or_down("UPPER"), None);
        assert!(ramp_note("RAMP 1:12") && ramp_note("RAMPED 8.33%") && ramp_note("ramp up") && !ramp_note("STAIR"));
        assert!(
            !ramp_note("SLOPE TO DRAIN") && !ramp_note("50% OPEN") && !ramp_note("8.33% SLOPE") && !ramp_note("1:12") && !ramp_note("TRAMPOLINE")
        );
    }
}
