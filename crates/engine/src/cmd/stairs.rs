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
        CommandSpec::new("stairs.edit", "Edit Stair", run_edit).params(
            "{name, landing_depth_in?: inches|null (a turning landing's clear depth; null = as deep as the stair is wide), construction?: solid|open_stringer, stringers?: n|null (per flight; null = by the trade rule's spacing), soffit?: bool (board under an open stair's flights)} → {stair, changed: [field], rebuilt: {stairs, railings, guards}|null}: changes how a stair is built and re-builds just that stair in the model (its pieces keep their handles); each value changed carries `user: stairs.edit` as its basis",
        ),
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
    // The plan's lines a turning landing's outline is looked for on (any layer), when a stair
    // turns at one.
    let lines: Vec<Seg> = if stairs.iter().any(|c| c.len() > 1) {
        let plain: Vec<&Arc<Entity>> = all.iter().copied().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).collect();
        segs_of(&plain)
    } else {
        Vec::new()
    };
    let reading = BuildRead::of_rule();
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
        let mut st = Stair {
            name: format!("S{}", i + 1),
            ramp: false,
            level: level.name.clone(),
            to_level: None,
            runs: chain.iter().map(|r| StairRun { from: r6(r.from), to: r6(r.to), treads: r.treads }).collect(),
            width_in: (width * upi * 8.0).round() / 8.0,
            confirmed: false,
            objects: chain.iter().flat_map(|r| r.objects.iter().map(|h| h.hex())).collect(),
            code: None,
            landing_depth_in: None,
            construction: None,
            stringers: None,
            soffit: false,
            basis: Default::default(),
        };
        read_build(&mut st, &notes, &lines, k, &reading);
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
            landing_depth_in: None,
            construction: None,
            stringers: None,
            soffit: false,
            basis: Default::default(),
        };
        out.push((st, json!({ "direction": if known { "text" } else { "assumed" }, key::CONFIDENCE: if known { 0.8 } else { 0.6 } })));
        if out.len() >= MAX_STAIRS {
            break;
        }
    }
    Ok(out)
}

/// [`LANDING_RULE`]'s numbers, inches: how far past a flight's head a turning landing's
/// dimension or outline is looked for, the shallowest landing read, and the share of the
/// landing's width an outline line spans.
struct BuildRead {
    reach_in: f64,
    min_in: f64,
    outline_share: f64,
}

impl BuildRead {
    fn of_rule() -> BuildRead {
        let data = super::provenance::rule_data(LANDING_RULE);
        let num = |k: &str, d: f64| data.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d);
        BuildRead { reach_in: num("reach_in", 144.0), min_in: num("min_in", 30.0), outline_share: num("outline_share", 0.6).min(1.0) }
    }
}

/// A note's words, upper case, split at spaces and punctuation (a word's ends' dots dropped).
fn words_of(t: &str) -> Vec<String> {
    t.to_ascii_uppercase()
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']'))
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty())
        .take(200)
        .collect()
}

fn has_word(words: &[String], key: &[&str]) -> bool {
    words.iter().any(|w| key.iter().any(|k| w.eq_ignore_ascii_case(k)))
}

/// The riser count a note gives (`18 EQ. RISERS`, `UP 18R`).
fn risers_in(t: &str) -> Option<u32> {
    let riser = cadaddy_mepfix::wordrules::words("stairs.riser_words");
    let skip = cadaddy_mepfix::wordrules::words("stairs.riser_skip_words");
    let words = words_of(t);
    for (i, w) in words.iter().enumerate() {
        let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || digits.len() > 3 {
            continue;
        }
        let rest = &w[digits.len()..];
        let n: u32 = digits.parse().ok()?;
        let named = if rest.is_empty() {
            words
                .iter()
                .skip(i + 1)
                .find(|x| !skip.iter().any(|k| x.eq_ignore_ascii_case(k)))
                .is_some_and(|x| riser.iter().any(|k| x.eq_ignore_ascii_case(k)))
        } else {
            riser.iter().any(|k| rest.eq_ignore_ascii_case(k))
        };
        if named && (2..=60).contains(&n) {
            return Some(n);
        }
    }
    None
}

/// The stringer count a stringer note gives: `(3)` anywhere in it, else a plain number in the
/// three words before its stringer word (`3 LSL STRINGERS`; `2X12` is a size, not a count).
fn stringers_in(t: &str) -> Option<u32> {
    let ok = |n: u32| (2..=cadaddy_walk3d::stairs::MAX_STRINGERS).contains(&n).then_some(n);
    let up = t.to_ascii_uppercase();
    let mut rest = up.as_str();
    while let Some(i) = rest.find('(') {
        let after = rest.get(i + 1..).unwrap_or_default();
        if let Some(j) = after.find(')')
            && let Ok(n) = after.get(..j).unwrap_or_default().trim().parse::<u32>()
        {
            return ok(n);
        }
        rest = after;
    }
    let key = cadaddy_mepfix::wordrules::words("stairs.stringer_words");
    let words: Vec<&str> = up.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric())).collect();
    let at = words.iter().position(|w| key.iter().any(|k| w.eq_ignore_ascii_case(k)))?;
    words.get(at.saturating_sub(3)..at)?.iter().rev().find_map(|w| w.parse::<u32>().ok()).and_then(ok)
}

/// Inches as printed: `6'-2"`.
fn ft_in(inches: f64) -> String {
    let r = (inches * 8.0).round() / 8.0;
    let ft = (r / 12.0).floor();
    format!("{ft}'-{}\"", r - ft * 12.0)
}

/// What the plan says about how stair `st` is built (Q6923), each value with its basis:
/// - its turning landings' depth: a CLEAR dimension on the landing, else the landing's drawn
///   outline (the nearest line across it past the flights' heads); none read = as deep as the
///   stair is wide (the build's default, IBC 1011.6);
/// - its risers: a riser note at a flight (`18 EQ. RISERS`, `UP 18R`) giving the stair's or
///   that flight's count, which outranks the tread lines counted where they differ;
/// - its construction: a note at it naming stringers makes it an open stringer stair (its
///   stringer count when the note gives one), boarded under when a note boards its underside.
fn read_build(st: &mut Stair, notes: &[(String, Vec2, Handle)], lines: &[Seg], k: f64, rule: &BuildRead) {
    let p = |a: [f64; 2]| Vec2::new(a[0], a[1]);
    let w = st.width_in * k;
    if !(w.is_finite() && w > 0.0 && k.is_finite() && k > 0.0) || st.ramp {
        return;
    }
    let clear = cadaddy_mepfix::wordrules::words("stairs.clear_words");
    let (reach, min) = (rule.reach_in * k, rule.min_in * k);
    // The turning landings: the first one read gives the depth.
    'landings: for pair in st.runs.windows(2) {
        let [r, next] = pair else { continue };
        let (a, b, na, nb) = (p(r.from), p(r.to), p(next.from), p(next.to));
        let (len, nlen) = (a.dist(b), na.dist(nb));
        if !(len > 1e-9 && nlen > 1e-9) {
            continue;
        }
        let u = (b - a) * (1.0 / len);
        let nu = (nb - na) * (1.0 / nlen);
        if nu.dot(u) > 0.99 {
            // Straight on: the landing is the gap between the runs, as drawn.
            continue;
        }
        let side = Vec2::new(-u.y, u.x);
        let nside = Vec2::new(-nu.y, nu.x);
        let rel = |q: Vec2| ((q - b).dot(u), (q - b).dot(side));
        let across: Vec<f64> =
            [b + side * (w / 2.0), b - side * (w / 2.0), na + nside * (w / 2.0), na - nside * (w / 2.0)].iter().map(|q| rel(*q).1).collect();
        let (lo, hi) = across.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), c| (l.min(*c), h.max(*c)));
        if (hi - lo).is_nan() || hi - lo <= 1e-9 {
            continue;
        }
        let on_landing = |q: Vec2| {
            let (al, ac) = rel(q);
            al >= -0.25 * w && al <= reach && ac >= lo - 0.25 * w && ac <= hi + 0.25 * w
        };
        // A CLEAR dimension on it: its value (the text, or a length beside a CLEAR note); not
        // the landing's width across.
        let width_in = (hi - lo) / k;
        let near_clear = |at: Vec2| notes.iter().any(|(t, q, _)| q.dist(at) <= 0.25 * w && has_word(&words_of(t), clear));
        let dim = notes
            .iter()
            .filter(|(_, at, _)| on_landing(*at))
            .filter_map(|(t, at, _)| {
                let d = super::perceive::feet_inches(t)?;
                let named = has_word(&words_of(t), clear) || near_clear(*at);
                (named && d >= rule.min_in && d <= rule.reach_in && (d - width_in).abs() > 3.0).then(|| (d, t.clone(), rel(*at).0))
            })
            .min_by(|x, y| x.2.abs().total_cmp(&y.2.abs()));
        if let Some((d, t, _)) = dim {
            st.landing_depth_in = Some((d * 8.0).round() / 8.0);
            st.basis.insert("landing_depth_in".into(), format!("drawn: the landing's dimension \"{}\"", t.chars().take(60).collect::<String>()));
            break 'landings;
        }
        // Its outline: the nearest line across it past the flights' heads.
        let outline = lines
            .iter()
            .filter_map(|sg| {
                let ((a0, c0), (a1, c1)) = (rel(sg.a), rel(sg.b));
                let span = (c1 - c0).abs();
                if span <= 1e-9 || (a1 - a0).abs() > 0.02 * span {
                    return None;
                }
                let along = (a0 + a1) / 2.0;
                let cover = (c0.max(c1).min(hi) - c0.min(c1).max(lo)) / (hi - lo);
                (along >= min && along <= reach && cover >= rule.outline_share).then_some(along)
            })
            .min_by(f64::total_cmp);
        if let Some(along) = outline {
            let d = (along / k * 8.0).round() / 8.0;
            st.landing_depth_in = Some(d);
            st.basis.insert("landing_depth_in".into(), format!("drawn: the landing's outline, {} past the flights' heads", ft_in(d)));
            break 'landings;
        }
    }
    // Riser notes at the flights.
    let total: u32 = st.runs.iter().map(|r| r.treads.saturating_add(1)).fold(0, u32::saturating_add);
    let mut riser_note: Option<(usize, u32, String)> = None;
    for (i, r) in st.runs.iter().enumerate() {
        let (a, b) = (p(r.from), p(r.to));
        let len = a.dist(b).max(1e-9);
        let u = (b - a) * (1.0 / len);
        let n = Vec2::new(-u.y, u.x);
        let near = |q: Vec2| {
            let rel = q - a;
            let along = rel.dot(u);
            along >= -w && along <= len + w && rel.dot(n).abs() <= w
        };
        if let Some((t, _, _)) = notes.iter().find(|(t, at, _)| near(*at) && risers_in(t).is_some()) {
            riser_note = risers_in(t).map(|c| (i, c, t.clone()));
            break;
        }
    }
    if let Some((i, n, t)) = riser_note {
        let t: String = t.chars().take(60).collect();
        let own = st.runs.get(i).map_or(0, |r| r.treads.saturating_add(1));
        if n == own || n == total {
            st.basis.insert("risers".into(), format!("drawn: the note \"{t}\" (the plan's treads agree)"));
        } else if let Some(r) = st.runs.get_mut(i) {
            // The flight's own count when nearer it than the stair's, else the stair's: the
            // difference taken up on the flight the note is at.
            let treads = if n.abs_diff(own) < n.abs_diff(total) || total == own {
                n - 1
            } else {
                let more = i64::from(n) - i64::from(total);
                u32::try_from((i64::from(r.treads) + more).max(1)).unwrap_or(r.treads)
            };
            let drawn = total;
            r.treads = treads;
            let now: u32 = st.runs.iter().map(|r| r.treads.saturating_add(1)).fold(0, u32::saturating_add);
            st.basis.insert(
                "risers".into(),
                format!("drawn: the note \"{t}\" gives {n} risers; the plan's tread lines counted {drawn} in all, so flight {} takes {treads} treads ({now} risers)", i + 1),
            );
        }
    }
    // A stringer note at the stair: an open stringer stair.
    let lo =
        st.runs.iter().flat_map(|r| [p(r.from), p(r.to)]).fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, q| Vec2::new(m.x.min(q.x), m.y.min(q.y)));
    let hi = st
        .runs
        .iter()
        .flat_map(|r| [p(r.from), p(r.to)])
        .fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, q| Vec2::new(m.x.max(q.x), m.y.max(q.y)));
    let pad = w + st.landing_depth_in.map_or(w, |d| d * k);
    let at_stair = |q: Vec2| q.x >= lo.x - pad && q.x <= hi.x + pad && q.y >= lo.y - pad && q.y <= hi.y + pad;
    let stringer = cadaddy_mepfix::wordrules::words("stairs.stringer_words");
    if let Some((t, _, _)) = notes.iter().find(|(t, at, _)| at_stair(*at) && has_word(&words_of(t), stringer)) {
        let t: String = t.chars().take(60).collect();
        st.construction = Some(cadaddy_walk3d::STAIR_OPEN_STRINGER.into());
        st.basis.insert("construction".into(), format!("drawn: the note \"{t}\""));
        if let Some(n) = stringers_in(&t) {
            st.stringers = Some(n);
            st.basis.insert("stringers".into(), format!("drawn: the note \"{t}\""));
        }
        let under = cadaddy_mepfix::wordrules::words("stairs.underside_words");
        let board = cadaddy_mepfix::wordrules::words("stairs.board_words");
        if let Some((b, _, _)) = notes.iter().find(|(t, at, _)| {
            let w = words_of(t);
            at_stair(*at) && has_word(&w, under) && has_word(&w, board)
        }) {
            st.soffit = true;
            st.basis.insert("soffit".into(), format!("drawn: the note \"{}\"", b.chars().take(60).collect::<String>()));
        }
    }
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

fn run_edit(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "stairs.edit";
    let (mut sp, _) = current(s, CMD)?;
    let name = str_param(p, "name").ok_or_else(|| bad(CMD, "give the stair's `name`"))?;
    let Some(i) = sp.stairs.iter().position(|x| x.name.eq_ignore_ascii_case(name)) else {
        return Err(bad(CMD, format!("there is no stair named {name}")));
    };
    let Some(st) = sp.stairs.get_mut(i) else { return Err(bad(CMD, format!("there is no stair named {name}"))) };
    if st.ramp {
        return Err(bad(CMD, format!("{name} is a ramp")));
    }
    let user = || "user: stairs.edit".to_string();
    let mut changed = Vec::new();
    if let Some(v) = p.get("landing_depth_in") {
        st.landing_depth_in = match v {
            Value::Null => None,
            v => match v.as_f64().filter(|d| d.is_finite() && *d >= 12.0 && *d <= 600.0) {
                Some(d) => Some(d),
                None => return Err(bad(CMD, "landing_depth_in is inches, 12 to 600 (or null)")),
            },
        };
        st.basis.insert("landing_depth_in".into(), user());
        changed.push("landing_depth_in");
    }
    if let Some(c) = str_param(p, "construction") {
        let c = c.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        if c != cadaddy_walk3d::STAIR_SOLID && c != cadaddy_walk3d::STAIR_OPEN_STRINGER {
            return Err(bad(CMD, format!("construction is {} or {}", cadaddy_walk3d::STAIR_SOLID, cadaddy_walk3d::STAIR_OPEN_STRINGER)));
        }
        st.construction = Some(c);
        st.basis.insert("construction".into(), user());
        changed.push("construction");
    }
    if let Some(v) = p.get("stringers") {
        st.stringers = match v {
            Value::Null => None,
            v => match v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| (2..=cadaddy_walk3d::stairs::MAX_STRINGERS).contains(n)) {
                Some(n) => Some(n),
                None => return Err(bad(CMD, format!("stringers is 2 to {} (or null)", cadaddy_walk3d::stairs::MAX_STRINGERS))),
            },
        };
        st.basis.insert("stringers".into(), user());
        changed.push("stringers");
    }
    if let Some(b) = p.get("soffit").and_then(Value::as_bool) {
        st.soffit = b;
        st.basis.insert("soffit".into(), user());
        changed.push("soffit");
    }
    if changed.is_empty() {
        return Err(bad(CMD, "give landing_depth_in, construction, stringers or soffit"));
    }
    let st = st.clone();
    let d = s.doc_mut()?;
    d.building_spec = Some(sp.to_json()).into();
    // Only the stair is re-built, where the model has it.
    let rebuilt = if d.model.iter().any(|e| piece_of(e, &st.name)) {
        let framed = framed_stringers(d).contains(&st.name.to_ascii_uppercase());
        let b = rebuild_one(d, &sp, &st, framed).map_err(|why| bad(CMD, why))?;
        json!({ "stairs": b.stairs, "railings": b.railings, "guards": b.guards })
    } else {
        Value::Null
    };
    Ok(json!({ "stair": stair_json(&sp, &st), "changed": changed, "rebuilt": rebuilt }))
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

/// The trade rule an open stringer stair's pieces are sized by (`tradepractice.json`).
pub(crate) const OPEN_RULE: &str = "A-STAIR-OPEN-STRINGER";
/// The rule a stair's landing depth is read by from the plan, and inferred by when none is drawn.
pub(crate) const LANDING_RULE: &str = "A-STAIR-LANDING-DEPTH";

/// [`OPEN_RULE`]'s numbers, inches.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenRule {
    pub tread_in: f64,
    pub riser_in: f64,
    pub stringer_depth_in: f64,
    pub stringer_in: f64,
    /// Stringers at most this far apart, centre to centre.
    pub stringer_spacing_in: f64,
    pub soffit_in: f64,
}

impl OpenRule {
    pub(crate) fn of_rule() -> OpenRule {
        let data = super::provenance::rule_data(OPEN_RULE);
        let num = |k: &str, d: f64| data.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(d);
        OpenRule {
            tread_in: num("tread_in", 1.5),
            riser_in: num("riser_in", 0.75),
            stringer_depth_in: num("stringer_depth_in", 11.875),
            stringer_in: num("stringer_in", 1.75),
            stringer_spacing_in: num("stringer_spacing_in", 18.0).max(6.0),
            soffit_in: num("soffit_in", 0.625),
        }
    }

    /// Stringers a flight `width_in` wide takes: the two at its sides, and as many between as
    /// keep them the spacing apart.
    pub(crate) fn stringers_for(&self, width_in: f64) -> u32 {
        let clear = (width_in - self.stringer_in).max(0.0);
        let bays = (clear / self.stringer_spacing_in).ceil();
        if bays.is_finite() { (bays as u32).saturating_add(1).clamp(2, cadaddy_walk3d::stairs::MAX_STRINGERS) } else { 2 }
    }

    /// The pieces of stair `st`, if it is an open stringer stair: its stringers as the documents
    /// give them, else by the spacing.
    pub(crate) fn build_of(&self, st: &Stair) -> Option<cadaddy_walk3d::stairs::OpenBuild> {
        st.open_stringer().then(|| cadaddy_walk3d::stairs::OpenBuild {
            tread_in: self.tread_in,
            riser_in: self.riser_in,
            stringers: st.stringers.filter(|n| *n >= 2).unwrap_or_else(|| self.stringers_for(st.width_in)),
            stringer_depth_in: self.stringer_depth_in,
            stringer_in: self.stringer_in,
            soffit_in: if st.soffit { self.soffit_in } else { 0.0 },
        })
    }
}

/// A sloped member's body (a stringer, the board under them), feet to sheet units.
fn member(m: &mut Mesh, s: &cadaddy_walk3d::stairs::Member, upf: f64) {
    let len = s.a.dist(s.b);
    if !(len > 1e-9 && s.width > 1e-9 && s.dv > 1e-9 && s.za.is_finite() && s.zb.is_finite()) {
        return;
    }
    let ba = (s.za - s.dv).max(s.floor).min(s.za - 1e-6);
    let bb = (s.zb - s.dv).max(s.floor).min(s.zb - 1e-6);
    let n = (s.b - s.a).perp() * (s.width / 2.0 / len);
    let p = |q: Vec2, z: f64| Vec3::new(q.x * upf, q.y * upf, z * upf);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.extend([p(s.a - n, ba), p(s.b - n, bb), p(s.b + n, bb), p(s.a + n, ba)]);
    m.vertices.extend([p(s.a - n, s.za), p(s.b - n, s.zb), p(s.b + n, s.zb), p(s.a + n, s.za)]);
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}

/// One built piece of a stair: its part (`stair`, `ramp`, `railing`, `guard`), layer, body and
/// build tags.
struct Piece {
    part: &'static str,
    layer: &'static str,
    mesh: Mesh,
    tags: Vec<RawTag>,
}

/// A stair's properties as built, each with its basis (`prop:KEY=value`, `prop:KEY_BASIS=…`):
/// its construction, its landings' depth, its stringers, its risers and treads.
fn stair_props(st: &Stair, rule: &cadaddy_walk3d::stairs::StairRule, open: Option<&cadaddy_walk3d::stairs::OpenBuild>) -> Vec<String> {
    let mut out = Vec::new();
    let basis = |k: &str, default: &str| st.basis.get(k).map_or_else(|| default.to_string(), |b| b.chars().take(200).collect());
    let construction = if open.is_some() { cadaddy_walk3d::STAIR_OPEN_STRINGER } else { cadaddy_walk3d::STAIR_SOLID };
    out.push(format!("prop:CONSTRUCTION={construction}"));
    out.push(format!("prop:CONSTRUCTION_BASIS={}", basis("construction", "inferred: no document says how it is built; built solid")));
    if st.runs.len() > 1 {
        let (depth, why) = match st.landing_depth_in.filter(|d| d.is_finite() && *d > 0.0) {
            Some(d) => (d, basis("landing_depth_in", "drawn")),
            None => (st.width_in, basis("landing_depth_in", &format!("inferred: {LANDING_RULE}: as deep as the stair is wide (IBC 1011.6)"))),
        };
        out.push(format!("prop:LANDING_DEPTH_IN={}", (depth * 8.0).round() / 8.0));
        out.push(format!("prop:LANDING_DEPTH_BASIS={why}"));
    }
    if let Some(o) = open {
        if o.stringers == 0 {
            out.push(format!(
                "prop:STRINGERS_BASIS=drawn: the floor's framing layout lays its stringers ({})",
                super::tradeatoms::STAIR_FRAMING_RULE
            ));
        } else {
            out.push(format!("prop:STRINGERS_PER_FLIGHT={}", o.stringers));
            out.push(format!(
                "prop:STRINGERS_BASIS={}",
                basis("stringers", &format!("inferred: {OPEN_RULE}: stringers at most {} in apart", OpenRule::of_rule().stringer_spacing_in))
            ));
        }
        out.push(format!("prop:TREAD_THICKNESS_IN={}", o.tread_in));
        out.push(format!("prop:RISER_THICKNESS_IN={}", o.riser_in));
        out.push(format!("prop:UNDERSIDE={}", if o.soffit_in > 0.0 { "board" } else { "open" }));
    }
    out.push(format!("prop:RISERS={}", rule.risers()));
    if let Some(b) = st.basis.get("risers") {
        out.push(format!("prop:RISERS_BASIS={}", b.chars().take(200).collect::<String>()));
    }
    out
}

/// The built pieces of stair `st` (sheet units): one mesh for the stair or ramp (an open stringer
/// stair's treads, risers, stringers and landing decks in it), one for its handrails, one for the
/// guards on its landings. None when it is left out (the reason) or its levels aren't known.
fn pieces(sp: &BuildingSpec, st: &Stair, upf: f64, open_rule: &OpenRule, framed: bool) -> std::result::Result<Vec<Piece>, Option<String>> {
    // Never built silently as no stair can be: left out and said (a confirmed one is the
    // user's to keep; its warning stands).
    if !st.confirmed
        && let Some(why) = sp.stair_unbuildable(st)
    {
        return Err(Some(format!("{}: {why}", st.name)));
    }
    let Some(mut rule) = sp.stair_rule(st) else { return Err(None) };
    rule.open = open_rule.build_of(st).map(|o| if framed { cadaddy_walk3d::stairs::OpenBuild { stringers: 0, ..o } } else { o });
    let g = rule.geometry(Vec2::new(0.0, 0.0), upf);
    let mut m = super::wallgen::empty_mesh();
    for b in &g.blocks {
        super::wallgen::add_box(&mut m, b.a * upf, b.b * upf, b.width * upf, b.z0 * upf, b.z1 * upf);
    }
    for w in &g.wedges {
        wedge(&mut m, w, upf);
    }
    for s in g.stringers.iter().chain(g.soffits.iter()) {
        member(&mut m, s, upf);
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
    let tag = |part: &str, props: &[String]| {
        let t = |code: i32, v: String| RawTag { code, value: v };
        let mut x = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, part.into()),
            t(1000, st.level.chars().take(255).collect()),
            t(1000, source.hex()),
            t(1000, format!("stair:{}", st.name)),
        ];
        x.extend(props.iter().map(|p| t(1000, p.chars().take(255).collect())));
        x
    };
    let part = if st.ramp { "ramp" } else { "stair" };
    let props = if st.ramp { Vec::new() } else { stair_props(st, &rule, rule.open.as_ref()) };
    let mut out = Vec::new();
    for (part, layer, mesh, props) in
        [(part, "3D-Stairs", m, props), ("railing", "3D-Railings", r, Vec::new()), ("guard", "3D-Railings", gm, Vec::new())]
    {
        if !mesh.faces.is_empty() {
            out.push(Piece { part, layer, tags: tag(part, &props), mesh });
        }
    }
    Ok(out)
}

/// Most handrail runs read back for the blocking behind them (Q6937).
const MAX_RAILS: usize = 20_000;

/// The stairs' handrails as built (Q6937): each run's level and its two ends (x, y, z), read
/// back off the railing elements (each run a square beam: four corners round each end).
pub(crate) fn handrails(d: &Drawing) -> Vec<(String, Vec3, Vec3)> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("railing")).take(MAX_STAIRS * 4) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let level = super::bspec::made_level(e).unwrap_or_default();
        let mid = |c: &[Vec3]| c.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + *p) * (1.0 / c.len().max(1) as f64);
        for run in m.vertices.chunks_exact(8).take(MAX_RAILS) {
            let (a, b) = (mid(run.get(..4).unwrap_or_default()), mid(run.get(4..).unwrap_or_default()));
            if a.is_finite() && b.is_finite() && out.len() < MAX_RAILS {
                out.push((level.clone(), a, b));
            }
        }
    }
    out
}

fn stair_layers(d: &mut Drawing) {
    for layer in ["3D-Stairs", "3D-Railings"] {
        if d.layer(layer).is_none() {
            let color = if layer == "3D-Stairs" { 9 } else { 8 };
            d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(color), ..cadaddy_doc::Layer::default() });
        }
    }
}

fn count(b: &mut Built, part: &str) {
    match part {
        "stair" => b.stairs += 1,
        "ramp" => b.ramps += 1,
        "railing" => b.railings += 1,
        _ => b.guards += 1,
    }
}

/// Build the spec's stairs into model space (sheet units): one mesh per stair or ramp, one
/// for its handrails, one for the guards on its landings (42″, IBC 1015.3), both on 3D-Railings.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Built {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let open_rule = OpenRule::of_rule();
    let mut built = Built::default();
    stair_layers(d);
    for st in sp.stairs.iter().take(MAX_STAIRS) {
        match pieces(sp, st, upf, &open_rule, false) {
            Ok(ps) => {
                for p in ps {
                    let common = Common { layer: p.layer.into(), xdata: p.tags.into(), ..Common::default() };
                    if d.add(&Space::Model, common, EntityKind::Mesh(p.mesh)).is_ok() {
                        count(&mut built, p.part);
                    }
                }
            }
            Err(Some(why)) => built.left_out.push(why),
            Err(None) => {}
        }
    }
    built
}

/// The stairs (names, upper case) whose stringers the floor's framing lays (Q6864): a framing
/// piece of theirs laid as a stringer along a flight.
fn framed_stringers(d: &Drawing) -> std::collections::BTreeSet<String> {
    d.model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("atom"))
        .filter_map(|e| {
            let ps = cadaddy_doc::props::read(&e.common.xdata);
            let part = ps.get("stair_part").map(cadaddy_doc::props::Prop::text)?;
            part.eq_ignore_ascii_case("stringer").then(|| ps.get("stair").map(|p| p.text().to_ascii_uppercase())).flatten()
        })
        .take(MAX_STAIRS)
        .collect()
}

/// After the trades' pieces are laid (Q6923): an open stringer stair whose stringers the floor's
/// framing layout lays as drawn (Q6864) gives up its own, re-built in place without them, so
/// the documents' members stand alone, never two sets. The stairs re-built.
pub(crate) fn yield_stringers_to_framing(d: &mut Drawing, sp: &BuildingSpec) -> Vec<String> {
    let framed = framed_stringers(d);
    let mut out = Vec::new();
    for st in sp.stairs.iter().take(MAX_STAIRS).filter(|st| st.open_stringer() && framed.contains(&st.name.to_ascii_uppercase())) {
        if rebuild_one(d, sp, st, true).is_ok() {
            out.push(st.name.clone());
        }
    }
    out
}

/// Whether `e` is a built piece of the stair named `name`.
fn piece_of(e: &Entity, name: &str) -> bool {
    let want = format!("stair:{name}");
    super::wallgen::made_as(e).is_some() && e.common.xdata.iter().any(|t| t.code == 1000 && t.value.eq_ignore_ascii_case(&want))
}

/// `x` with its build record (the `APP` group) replaced by `tags`; the other applications' data
/// kept.
fn with_record(x: &[RawTag], tags: Vec<RawTag>) -> Vec<RawTag> {
    let mut out = Vec::with_capacity(x.len() + tags.len());
    let mut ours = false;
    for t in x {
        if t.code == 1001 {
            ours = t.value.trim().eq_ignore_ascii_case(super::wallgen::APP);
        }
        if !ours {
            out.push(t.clone());
        }
    }
    out.extend(tags);
    out
}

/// Re-build one stair in place from the spec (`stairs.edit`): each of its pieces keeps its
/// handle (its properties and links stay), new ones are added, ones it no longer has go.
fn rebuild_one(d: &mut Drawing, sp: &BuildingSpec, st: &Stair, framed: bool) -> std::result::Result<Built, String> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let ps = match pieces(sp, st, upf, &OpenRule::of_rule(), framed) {
        Ok(ps) => ps,
        Err(why) => return Err(why.unwrap_or_else(|| format!("{}: its levels aren't known", st.name))),
    };
    stair_layers(d);
    let mut had: Vec<(Handle, String)> =
        d.model.iter().filter(|e| piece_of(e, &st.name)).filter_map(|e| super::wallgen::made_as(e).map(|p| (e.handle, p))).take(64).collect();
    let mut built = Built::default();
    for p in ps {
        let at = had.iter().position(|(_, part)| part.eq_ignore_ascii_case(p.part));
        let done = match at.map(|i| had.remove(i)) {
            Some((h, _)) => d
                .modify_entity(h, |e| {
                    e.kind = EntityKind::Mesh(p.mesh.clone());
                    e.common.xdata = with_record(&e.common.xdata, p.tags.clone()).into();
                })
                .is_ok(),
            None => {
                let common = Common { layer: p.layer.into(), xdata: p.tags.into(), ..Common::default() };
                d.add(&Space::Model, common, EntityKind::Mesh(p.mesh)).is_ok()
            }
        };
        if done {
            count(&mut built, p.part);
        }
    }
    for (h, _) in had {
        d.remove_entity(h);
    }
    Ok(built)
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
    fn riser_and_stringer_notes_are_read_for_their_counts() {
        assert_eq!(risers_in("18 EQ. RISERS"), Some(18));
        assert_eq!(risers_in("UP 18R"), Some(18));
        assert_eq!(risers_in("17 EQUAL RISERS @ 7 1/8\""), Some(17));
        assert_eq!(risers_in("(9) RISERS"), Some(9));
        assert_eq!(risers_in("3/4\" PLY RISERS"), None);
        assert_eq!(risers_in("UP"), None);
        assert_eq!(risers_in("ROOM 18"), None);
        assert_eq!(stringers_in("2X TREADS ON (3) LSL STRINGERS"), Some(3));
        assert_eq!(stringers_in("4 LSL STRINGERS W/ HANGERS"), Some(4));
        assert_eq!(stringers_in("2X12 STRINGERS"), None);
        assert_eq!(stringers_in("WOOD STAIR ON STRINGERS"), None);
        assert_eq!(ft_in(74.0), "6'-2\"");
    }

    #[test]
    fn a_stair_in_its_space_lands_as_deep_as_the_space_draws_it() {
        // Everything on layer 0, as a print set reads (Q6923): a U stair, two 48" flights of 8
        // treads, turning on a landing to the shaft's face 74" past their heads, a stringer note
        // at it; read through its stair space.
        let mut s = Session::new();
        let line = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("line", &json!({"points": [a, b]})).unwrap();
        };
        for y0 in [0.0, 48.0] {
            for i in 0..=8 {
                let x = 58.0 + 11.0 * f64::from(i);
                line(&mut s, [x, y0], [x, y0 + 48.0]);
            }
            line(&mut s, [58.0, y0], [146.0, y0]);
            line(&mut s, [58.0, y0 + 48.0], [146.0, y0 + 48.0]);
        }
        for (a, b) in [([0.0, 0.0], [220.0, 0.0]), ([220.0, 0.0], [220.0, 96.0]), ([220.0, 96.0], [0.0, 96.0]), ([0.0, 96.0], [0.0, 0.0])] {
            line(&mut s, a, b);
        }
        s.execute("text", &json!({"at": [40, 22], "text": "UP", "height": 4})).unwrap();
        s.execute("text", &json!({"at": [60, 110], "text": "WOOD STAIR ON (3) LSL STRINGERS", "height": 4})).unwrap();
        s.execute(
            "bspec.set",
            &json!({"replace": true, "spec": {
                "levels": [
                    {"name": "L1", "elevation_ft": 0, "height_ft": 10.5, "ceiling_ft": 9, "region": [-500, -500, 2000, 2000], "base": [0, 0]},
                    {"name": "L2", "elevation_ft": 10.5, "height_ft": 10.5, "ceiling_ft": 9, "region": [4000, -500, 6000, 2000], "base": [4000, 0]}
                ],
                "circulation": [{"kind": "stair", "level": "L1", "name": "STAIR 1", "at": [30, 48], "rects": [[[0, 0], [220, 96]]]}]
            }}),
        )
        .unwrap();
        let (sp, _) = current(&s, "test").unwrap();
        let found = detect_in_circulation(&s, &sp).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        let st = &found[0];
        assert_eq!(st.landing_depth_in, Some(74.0), "{st:?}");
        assert!(st.open_stringer() && st.stringers == Some(3), "{st:?}");
        // Built: the landing to the shaft's face, the stair open on its stringers.
        let mut sp = sp;
        sp.stairs = found;
        let mut d = Drawing::default();
        let b = build(&mut d, &sp);
        assert_eq!(b.stairs, 1, "{b:?}");
        let m = d.model.iter().find_map(|e| match (&e.kind, super::super::wallgen::made_as(e).as_deref()) {
            (EntityKind::Mesh(m), Some("stair")) => Some(m.clone()),
            _ => None,
        });
        let m = m.unwrap();
        let east = m.vertices.iter().filter(|v| (v.z - 63.0).abs() < 1e-6).map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((east - 220.0).abs() < 1.0, "{east}");
        assert_eq!(m.vertices.iter().filter(|v| v.z.abs() < 1e-6).count(), 4 + 3 * 2);
    }

    #[test]
    fn an_open_stair_gives_up_its_stringers_where_the_floor_framing_lays_them() {
        // An open stringer stair built with its own 3 stringers a flight; then the floor's
        // framing layout lays a stringer of it (Q6864): the stair is re-built without its own.
        let st: Stair = serde_json::from_value(json!({
            "name": "S1", "level": "L1", "width_in": 48, "confirmed": true, "construction": "open_stringer", "stringers": 3,
            "runs": [{"from": [58, 24], "to": [146, 24], "treads": 8}, {"from": [146, 72], "to": [58, 72], "treads": 8}]
        }))
        .unwrap();
        let mut sp: BuildingSpec = serde_json::from_value(json!({"levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10.5, "ceiling_ft": 9},
            {"name": "L2", "elevation_ft": 10.5, "height_ft": 10.5, "ceiling_ft": 9}
        ]}))
        .unwrap();
        sp.stairs = vec![st];
        let mut d = Drawing::default();
        build(&mut d, &sp);
        let stair =
            |d: &Drawing| d.model.iter().find(|e| super::super::wallgen::made_as(e).as_deref() == Some("stair")).map(|e| (**e).clone()).unwrap();
        let on_floor = |e: &Entity| match &e.kind {
            EntityKind::Mesh(m) => m.vertices.iter().filter(|v| v.z.abs() < 1e-6).count(),
            _ => 0,
        };
        let before = stair(&d);
        assert_eq!(on_floor(&before), 4 + 3 * 2);
        // No framing stringer of it yet: nothing changes.
        assert!(yield_stringers_to_framing(&mut d, &sp).is_empty());
        let mut ps = cadaddy_doc::props::Props::default();
        let c = cadaddy_doc::props::Source::computed;
        ps.set("stair", cadaddy_doc::props::Prop::new("S1", c()));
        ps.set("stair_part", cadaddy_doc::props::Prop::new("stringer", c()));
        let tags = vec![RawTag { code: 1001, value: super::super::wallgen::APP.into() }, RawTag { code: 1000, value: "atom".into() }];
        let xdata = cadaddy_doc::props::write(&tags, &ps);
        d.add(&Space::Model, Common { xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(super::super::wallgen::empty_mesh())).unwrap();
        assert_eq!(yield_stringers_to_framing(&mut d, &sp), vec!["S1".to_string()]);
        let after = stair(&d);
        assert_eq!(after.handle, before.handle);
        assert_eq!(on_floor(&after), 4, "only the first riser on the floor: the framing's stringers carry it");
        let prop = |e: &Entity, k: &str| super::super::bimlook::made_prop(e, k).map(str::to_string);
        assert_eq!(prop(&after, "STRINGERS_PER_FLIGHT"), None);
        assert!(prop(&after, "STRINGERS_BASIS").is_some_and(|b| b.contains("framing layout")), "{:?}", after.common.xdata);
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
