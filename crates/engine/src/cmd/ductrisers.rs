//! Duct risers up through the roof (Q6875, `fix-duct-runouts-systems-and-roof-risers`).
//!
//! A mechanical plan draws a duct that goes up to the roof (an exhaust fan's discharge, an
//! outdoor-air intake, a unit's supply and return drops) only to the point where it turns up: a
//! turn-up symbol at its end (a circle with an X on a round duct, a box with a diagonal on a
//! rectangular one) and, often, a note keyed to it (`EXTEND EXHAUST DUCT UP THROUGH ROOF`). The
//! roof plan draws the cap or the unit at the top. The riser between them is drawn by neither,
//! and a build that stops at what is drawn leaves the duct ending in the ceiling.
//!
//! [`risers`] (each mechanical plan, as its ducts are read) finds those ends and builds each
//! riser: a vertical run at the end, the duct's size and system, from the duct's height on the
//! plan up through the roof to its cap (`above_roof_in` over the roof deck: rule data
//! `ductrisers.json`). An end rises where a note naming the way up (`up_words`) is keyed or led
//! to it, or, on the storey right under the roof, where its turn-up symbol is. A note that also
//! names what the duct carries (`OUTDOOR AIR DUCT`) types the duct and its riser by it. Every
//! riser carries what it is (derived from the note, or inferred from the symbol) and why.

use std::sync::OnceLock;

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{Made, MepEquipment, MepKind, MepRun, MepSystem};
use serde::Deserialize;

use super::ductcaps::{End, EndNote, has_any, spaced};

const RULES: &str = include_str!("ductrisers.json");

/// Most duct runs, notes, symbols and drawing objects looked at (hostile drawings).
const MAX_RUNS: usize = 200_000;
const MAX_NOTES: usize = 2_000;
const MAX_OBJECTS: usize = 400_000;
const MAX_SYMBOLS: usize = 20_000;
/// A turn-up symbol is about as wide as its duct: between these shares of the duct's width.
const SYMBOL_SIZE: (f64, f64) = (0.5, 2.5);
/// A circle's X crosses its middle: each of its two lines passes this share of its radius from
/// the centre or nearer, and spans most of its radius or more (a half line from the middle).
const X_CENTRE_SHARE: f64 = 0.25;
const X_SPAN_SHARE: f64 = 0.9;
/// The diagonal of a box goes corner to corner within this share of the box's size.
const CORNER_SHARE: f64 = 0.15;

/// The rule data (`ductrisers.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub up_words: Vec<String>,
    pub not_words: Vec<String>,
    pub system_words: Vec<(String, String)>,
    pub system_basis: String,
    pub note_basis: String,
    pub symbol_basis: String,
    pub above_roof_in: f64,
    pub above_roof_basis: String,
    pub note_reach_ft: f64,
    pub leader_reach_ft: f64,
    pub joint_ft: f64,
    pub symbol_reach_ft: f64,
    pub connect_ft: f64,
    pub connect_basis: String,
    pub symbol_carry_ft: f64,
    pub symbol_carry_basis: String,
    pub device_reach_ft: f64,
}

pub(crate) fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

impl Rules {
    /// Whether a note's text says a duct goes up through the roof.
    pub(crate) fn names_up(&self, text: &str) -> bool {
        let t = spaced(text);
        has_any(&t, &self.up_words) && !has_any(&t, &self.not_words)
    }

    /// The system a note's text names a duct by (`OUTDOOR AIR`: `OA`), the first of the rules'.
    fn system_of(&self, text: &str) -> Option<&str> {
        let t = spaced(text);
        self.system_words.iter().find(|(w, _)| has_any(&t, std::slice::from_ref(w))).map(|(_, s)| s.as_str())
    }
}

/// One place the plan marks a duct going up: a duct's end (the run, its index), or a turn-up
/// symbol a note marks with no duct read to it (its size, sheet units); where, and why.
#[derive(Clone, Debug)]
struct Up {
    run: Option<usize>,
    symbol: Option<f64>,
    at: [f64; 2],
    /// The turn-up symbol a duct's end points at, short of it: the duct is carried on to it.
    carry_to: Option<[f64; 2]>,
    /// The system its note names (`OA`), if any.
    system: Option<String>,
    made: Made,
    basis: String,
}

/// Where a sheet's risers go: its level and sheet, the roof's height over its floor where the
/// storey is right under the roof, the storey's height, and its ducts' height where a riser
/// stands with no duct read to it (feet); and the whole sheet its notes are on.
#[derive(Clone, Debug)]
pub(crate) struct Place<'a> {
    pub level: String,
    pub sheet: String,
    pub roof_ft: Option<f64>,
    pub storey_ft: f64,
    pub duct_bottom_ft: f64,
    /// The whole sheet, where its notes are, when only its plan's view is read (its keynote list
    /// is beside the plan, outside the view); none: the sheet read is the whole sheet.
    pub whole: Option<&'a Drawing>,
}

fn units(upf: f64) -> f64 {
    if upf.is_finite() && upf > 0.0 { upf } else { 12.0 }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 0.0 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

/// The notes of a sheet naming the way up through the roof: its keyed notes at their markers
/// (lists under a keynote heading, or headed `NOTES BY SYMBOL`) and its plan notes.
fn up_notes(sub: &Drawing) -> Vec<EndNote> {
    let r = rules();
    let texts = cadaddy_mepfix::sheet_facts::texts(sub);
    let lists = super::keynotes::lists_numbered(&texts, |u| super::keynotes::keynote_heading(u) || u.contains("NOTES BY SYMBOL"), true);
    let keyed_up = lists.iter().any(|l| l.notes.iter().any(|n| r.names_up(&n.text)));
    if !keyed_up && !texts.iter().any(|t| r.names_up(&t.value)) {
        return Vec::new();
    }
    let (segs, boxes, rounds) = super::guided::keynote_marker_shapes(sub, &texts);
    let mut keyed: Vec<(String, String, [f64; 2])> = Vec::new();
    for (li, list) in lists.iter().enumerate() {
        if !list.notes.iter().any(|n| r.names_up(&n.text)) {
            continue;
        }
        for (number, at) in super::keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists, li) {
            if let Some(n) = list.notes.iter().find(|n| n.number == number) {
                keyed.push((number, n.text.clone(), at));
            }
            if keyed.len() >= MAX_NOTES {
                break;
            }
        }
    }
    let areas: Vec<[f64; 4]> = lists.iter().map(|l| l.area).collect();
    super::ductcaps::notes_naming(&texts, &segs, &keyed, &areas, &|t| r.names_up(t))
}

/// The turn-up symbols a sheet draws: each circle with an X through it (its centre and
/// diameter), and each box with a diagonal (its middle and its larger side).
fn turn_symbols(sub: &Drawing) -> Vec<([f64; 2], f64)> {
    let mut lines: Vec<(Vec2, Vec2)> = Vec::new();
    let mut circles: Vec<(Vec2, f64)> = Vec::new();
    let mut boxes: Vec<(Vec2, Vec2)> = Vec::new();
    for e in sub.model.iter().take(MAX_OBJECTS) {
        match &e.kind {
            EntityKind::Line(l) => lines.push((l.a.xy(), l.b.xy())),
            EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 => circles.push((c.center.xy(), c.radius)),
            EntityKind::LwPolyline(p) => {
                let v: Vec<Vec2> = p.vertices.iter().take(64).map(|v| v.p).collect();
                for w in v.windows(2) {
                    if let [a, b] = w {
                        lines.push((*a, *b));
                    }
                }
                if let Some(b) = rect_of(&v, p.closed) {
                    boxes.push(b);
                }
            }
            _ => {}
        }
    }
    lines.retain(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9);
    let mut out = Vec::new();
    for (c, r) in circles.into_iter().take(MAX_SYMBOLS) {
        let crossing =
            lines.iter().filter(|(a, b)| seg_dist(c, *a, *b) <= X_CENTRE_SHARE * r && a.dist(*b) >= X_SPAN_SHARE * r && a.dist(*b) <= 2.2 * r);
        let dirs: Vec<Vec2> = crossing.map(|(a, b)| (*b - *a) * (1.0 / a.dist(*b))).take(8).collect();
        // Two lines across it at an angle (an X), not one (a diameter, a damper's blade).
        let x = dirs.iter().enumerate().any(|(i, u)| dirs.iter().skip(i + 1).any(|v| u.cross(*v).abs() > 0.5));
        if x {
            out.push(([c.x, c.y], 2.0 * r));
        }
    }
    for (lo, hi) in boxes.into_iter().take(MAX_SYMBOLS) {
        let (w, h) = (hi.x - lo.x, hi.y - lo.y);
        let tol = CORNER_SHARE * w.min(h);
        let near = |p: Vec2, q: Vec2| p.dist(q) <= tol;
        let diagonal = lines.iter().any(|(a, b)| {
            let (c1, c2, c3, c4) = (lo, hi, Vec2::new(lo.x, hi.y), Vec2::new(hi.x, lo.y));
            (near(*a, c1) && near(*b, c2)) || (near(*a, c2) && near(*b, c1)) || (near(*a, c3) && near(*b, c4)) || (near(*a, c4) && near(*b, c3))
        });
        if diagonal {
            out.push(([(lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0], w.max(h)));
        }
    }
    out
}

/// An upright rectangle's corners (low, high) when the points are one (closed, 4 corners), none
/// otherwise.
fn rect_of(v: &[Vec2], closed: bool) -> Option<(Vec2, Vec2)> {
    let pts: Vec<Vec2> = match v {
        [a, b, c, d] if closed => vec![*a, *b, *c, *d],
        [a, b, c, d, e] if a.dist(*e) < 1e-6 => vec![*a, *b, *c, *d],
        _ => return None,
    };
    let lo = pts.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |m, p| Vec2::new(m.x.min(p.x), m.y.min(p.y)));
    let hi = pts.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| Vec2::new(m.x.max(p.x), m.y.max(p.y)));
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let tol = 0.02 * w.max(h);
    let corner = |p: &Vec2| ((p.x - lo.x).abs() <= tol || (p.x - hi.x).abs() <= tol) && ((p.y - lo.y).abs() <= tol || (p.y - hi.y).abs() <= tol);
    pts.iter().all(corner).then_some((lo, hi))
}

/// The places the sheet marks a duct going up ([module docs](self)): the turn-up symbols and the
/// open ends of `ducts` its notes are keyed or led to (a symbol in a note's reach first; an end
/// with a symbol at it is the end), and on
/// the storey right under the roof (`under_roof`) the ends its turn-up symbols are at.
fn ups(sub: &Drawing, whole: &Drawing, ducts: &[&MepRun], devices: &[[f64; 2]], upf: f64, under_roof: bool) -> Vec<Up> {
    let r = rules();
    // An end at an air device feeds it (a runout), and an air device's own symbol (a square
    // diffuser's box with its X) is no turn-up.
    let at_device = |p: [f64; 2], reach: f64| devices.iter().any(|d| dist(*d, p) <= reach);
    let device_reach = r.device_reach_ft.max(0.0) * upf;
    // A trunk's ends, its runouts' tees aside (a runout off a trunk's last feet leaves its end open).
    let trunks: Vec<&MepRun> = ducts.iter().copied().filter(|x| !x.basis.starts_with(cadaddy_mepfix::duct_reader::RUNOUT_BASIS)).collect();
    let ends: Vec<End> = super::ductcaps::open_ends(&trunks, r.joint_ft.max(0.0) * upf, upf)
        .into_iter()
        .filter(|e| !at_device(e.at, device_reach))
        .filter_map(|e| {
            let trunk = *trunks.get(e.run)?;
            Some(End { run: ducts.iter().position(|x| std::ptr::eq(*x, trunk))?, ..e })
        })
        .collect();
    let notes = up_notes(whole);
    let symbols: Vec<([f64; 2], f64)> = if under_roof || !notes.is_empty() { turn_symbols(sub) } else { Vec::new() }
        .into_iter()
        .filter(|(at, size)| !at_device(*at, size / 2.0))
        .collect();
    let near = r.symbol_reach_ft.max(0.0) * upf;
    let at_end = |at: [f64; 2], size: f64| ends.iter().any(|e| dist(at, e.at) <= size / 2.0 + near);
    // The places a note may mark: each open end, then each symbol at no open end.
    let mut places: Vec<(Option<usize>, Option<f64>, [f64; 2])> = ends.iter().map(|e| (Some(e.run), None, e.at)).collect();
    places.extend(symbols.iter().filter(|(at, size)| !at_end(*at, *size)).map(|(at, size)| (None, Some(*size), *at)));
    let mut out: Vec<Up> = Vec::new();
    let taken = |out: &[Up], at: [f64; 2]| out.iter().any(|u| dist(u.at, at) < 1e-6);
    // By the notes: each note to the place nearest it (its marker's or leader's end).
    let reach = r.note_reach_ft.max(0.0) * upf;
    let leader = r.leader_reach_ft.max(0.0) * upf;
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (ni, n) in notes.iter().enumerate().take(MAX_NOTES) {
        for (pi, (.., at)) in places.iter().enumerate() {
            let d = n
                .points
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let d = dist(*p, *at);
                    if k == 0 {
                        d
                    } else if d <= leader {
                        0.0
                    } else {
                        f64::INFINITY
                    }
                })
                .fold(f64::INFINITY, f64::min);
            if d <= reach {
                pairs.push((d, ni, pi));
            }
        }
    }
    // A note goes to the turn-up symbol in its reach before a duct's end: the riser stands where
    // the plan draws it turning up.
    let is_symbol = |pi: usize| places.get(pi).is_some_and(|(run, ..)| run.is_none());
    pairs.sort_by(|a, b| is_symbol(b.2).cmp(&is_symbol(a.2)).then(a.0.total_cmp(&b.0)));
    let mut note_used = vec![false; notes.len()];
    for (_, ni, pi) in pairs {
        let (Some(n), Some((run, symbol, at))) = (notes.get(ni), places.get(pi)) else { continue };
        if note_used.get(ni).copied().unwrap_or(true) || taken(&out, *at) {
            continue;
        }
        if let Some(u) = note_used.get_mut(ni) {
            *u = true;
        }
        let text: String = n.text.chars().take(200).collect();
        out.push(Up {
            run: *run,
            symbol: *symbol,
            at: *at,
            carry_to: None,
            system: r.system_of(&text).map(str::to_string),
            made: Made::Derived,
            basis: format!("{}: {text} ({})", n.what, r.note_basis),
        });
    }
    // By the turn-up symbols at the ends, on the storey under the roof (each symbol once).
    let mut used: Vec<[f64; 2]> = Vec::new();
    if under_roof {
        for e in &ends {
            let Some(run) = ducts.get(e.run) else { continue };
            if taken(&out, e.at) {
                continue;
            }
            let width = run.size_in[0].max(0.0) / 12.0 * upf;
            let fits = |size: f64| width <= 0.0 || (size >= SYMBOL_SIZE.0 * width && size <= SYMBOL_SIZE.1 * width);
            // The symbol at the end, or ahead of it along the duct within `symbol_carry_ft` (a
            // duct read short of its turn-up: the fittings drawn on its last feet).
            let carry = r.symbol_carry_ft.max(0.0) * upf;
            let ahead = symbols
                .iter()
                .filter(|(at, size)| fits(*size) && !taken(&out, *at) && !used.iter().any(|u| dist(*u, *at) < 1e-6))
                .filter_map(|(at, size)| {
                    let v = [at[0] - e.at[0], at[1] - e.at[1]];
                    let along = v[0] * e.dir[0] + v[1] * e.dir[1];
                    let across = (v[0] * e.dir[1] - v[1] * e.dir[0]).abs();
                    let reach = size / 2.0 + near;
                    (dist(*at, e.at) <= reach || (along > 0.0 && along <= carry + reach && across <= reach)).then_some((along, *at, reach))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((along, at, reach)) = ahead {
                used.push(at);
                let carry_to = (along > reach).then_some(at);
                let basis = if carry_to.is_some() { format!("{} ({})", r.symbol_basis, r.symbol_carry_basis) } else { r.symbol_basis.clone() };
                out.push(Up { run: Some(e.run), symbol: None, at: e.at, carry_to, system: None, made: Made::Inferred, basis });
            }
        }
    }
    out
}

/// A run of `system` at `place`, `size_in`, `bottom` up: a riser at its one point to `top` (feet
/// over the floor), or level along `points`; what it is and why (`why`: made, basis).
fn duct_run(place: &Place, system: &str, size_in: [f64; 2], points: Vec<[f64; 2]>, bottom: f64, top: Option<f64>, why: (Made, String)) -> MepRun {
    let (made, basis) = why;
    MepRun {
        system: system.to_string(),
        level: place.level.clone(),
        bottoms_ft: vec![bottom; points.len().saturating_sub(1).max(1)],
        points,
        size_in,
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: "rule".into(),
        height_source: "rule".into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: top,
        source_sheet: place.sheet.clone(),
        slope_in_per_ft: 0.0,
        made,
        basis,
        corrections: Vec::new(),
        storey_points: Default::default(),
    }
}

/// The risers of a mechanical plan's ducts ([module docs](self)): `runs`, `systems` and
/// `equipment` as read off the sheet `sub` (sheet units, `upf` per foot; `devices` its air
/// devices' places), at `place`. A riser
/// rises from its duct's height (or, at a symbol no duct is read to, the sheet's duct height) to
/// over the roof; at such a symbol the duct from the unit beside it (within `connect_ft`) to the
/// symbol is laid too. A note naming the duct's system types the duct it is keyed to as well.
/// Returns the risers (and connecting ducts), and the systems they bring in.
pub(crate) fn risers(
    sub: &Drawing,
    runs: &mut [MepRun],
    systems: &[MepSystem],
    equipment: &[MepEquipment],
    devices: &[[f64; 2]],
    upf: f64,
    place: &Place,
) -> (Vec<MepRun>, Vec<String>) {
    let r = rules();
    let upf = units(upf);
    // A roof plan's ducts are on the roof: the risers come up to them from the storey under it.
    if super::schedequip::is_roof(&place.level) {
        return (Vec::new(), Vec::new());
    }
    let duct = |x: &MepRun| x.top_ft.is_none() && systems.iter().find(|s| s.name == x.system).is_none_or(|s| s.kind == MepKind::Duct);
    let idx: Vec<usize> = runs.iter().enumerate().filter(|(_, x)| duct(x)).map(|(i, _)| i).take(MAX_RUNS).collect();
    let found = {
        let ducts: Vec<&MepRun> = idx.iter().filter_map(|i| runs.get(*i)).collect();
        ups(sub, place.whole.unwrap_or(sub), &ducts, devices, upf, place.roof_ft.is_some())
    };
    let top = place.roof_ft.unwrap_or(place.storey_ft) + r.above_roof_in.max(0.0) / 12.0;
    let mut out = Vec::new();
    let mut named = Vec::new();
    for u in found {
        let riser_basis =
            |what: &str| format!("riser through the roof{what}: {}; its top {:.2} ft over the floor: {}", u.basis, top, r.above_roof_basis);
        match (u.run, u.symbol) {
            (Some(k), _) => {
                let Some(run) = idx.get(k).and_then(|i| runs.get_mut(*i)) else { continue };
                if let Some(sys) = &u.system
                    && *sys != run.system
                {
                    let why = format!("system {sys}: {}", r.system_basis);
                    run.basis = if run.basis.is_empty() { why } else { format!("{}; {why}", run.basis) };
                    run.system.clone_from(sys);
                    named.push(sys.clone());
                }
                let first = run.points.first().is_some_and(|p| dist(*p, u.at) < 1e-6);
                let bottom = if first { run.bottoms_ft.first() } else { run.bottoms_ft.last() }.copied().filter(|b| b.is_finite()).unwrap_or(0.0);
                if top > bottom {
                    let at = u.carry_to.unwrap_or(u.at);
                    if let Some(to) = u.carry_to {
                        let mut piece = duct_run(place, &run.system, run.size_in, vec![u.at, to], bottom, None, (Made::Inferred, u.basis.clone()));
                        piece.size_source.clone_from(&run.size_source);
                        piece.source_sheet.clone_from(&run.source_sheet);
                        out.push(piece);
                    }
                    let mut riser = duct_run(place, &run.system, run.size_in, vec![at], bottom, Some(top), (u.made, riser_basis("")));
                    riser.size_source.clone_from(&run.size_source);
                    riser.source_sheet.clone_from(&run.source_sheet);
                    out.push(riser);
                }
            }
            (None, Some(size)) => {
                // A riser at the symbol, as big as it is drawn, and the duct to it from the unit beside it.
                // As drawn, to the half inch.
                let inches = (size / upf * 24.0).round() / 2.0;
                let unit = equipment
                    .iter()
                    .filter(|e| e.level.eq_ignore_ascii_case(&place.level) || e.level.is_empty())
                    .map(|e| (box_point(e, u.at), e))
                    .filter(|(p, _)| dist(*p, u.at) <= r.connect_ft.max(0.0) * upf)
                    .min_by(|a, b| dist(a.0, u.at).total_cmp(&dist(b.0, u.at)));
                let system = u
                    .system
                    .clone()
                    .or_else(|| unit.and_then(|(_, e)| e.systems.first().cloned()).filter(|s| !s.is_empty()))
                    .unwrap_or_else(|| "M-DUCT".to_string());
                if !systems.iter().any(|x| x.name == system) {
                    named.push(system.clone());
                }
                let bottom = place.duct_bottom_ft;
                if top > bottom {
                    out.push(duct_run(place, &system, [inches, 0.0], vec![u.at], bottom, Some(top), (u.made, riser_basis(" at its turn-up symbol"))));
                }
                if let Some((from, e)) = unit
                    && dist(from, u.at) > 1e-6
                {
                    let basis = format!(
                        "the duct from {} to the turn-up it rises at, as big as the turn-up ({}): {}",
                        if e.tag.is_empty() { e.kind.replace('_', " ") } else { e.tag.clone() },
                        u.basis,
                        r.connect_basis
                    );
                    out.push(duct_run(place, &system, [inches, 0.0], vec![from, u.at], bottom, None, (Made::Inferred, basis)));
                }
            }
            (None, None) => {}
        }
    }
    named.sort();
    named.dedup();
    (out, named)
}

/// The point of `e`'s plan box nearest `p`.
fn box_point(e: &MepEquipment, p: [f64; 2]) -> [f64; 2] {
    let (lo, hi) = ([e.min[0].min(e.max[0]), e.min[1].min(e.max[1])], [e.min[0].max(e.max[0]), e.min[1].max(e.max[1])]);
    [p[0].clamp(lo[0], hi[0]), p[1].clamp(lo[1], hi[1])]
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec3;

    /// A 6" round duct on Level 1, 10 ft up, from (0, 0) to (60, 0) (building inches: 5 ft).
    fn duct(system: &str) -> MepRun {
        MepRun {
            system: system.into(),
            level: "Level 1".into(),
            points: vec![[0.0, 0.0], [60.0, 0.0]],
            size_in: [6.0, 0.0],
            bottoms_ft: vec![10.0],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "M-1".into(),
            slope_in_per_ft: 0.0,
            made: Default::default(),
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        }
    }

    fn sheet(texts: &[(&str, [f64; 2])], circle_at: Option<[f64; 2]>) -> Drawing {
        let mut d = Drawing::new_imperial();
        let common = cadaddy_doc::Common::default();
        for (t, at) in texts {
            let text = cadaddy_doc::Text {
                insert: Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: 4.0,
                value: (*t).into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            };
            d.add(&cadaddy_doc::Space::Model, common.clone(), EntityKind::Text(text)).expect("text");
        }
        if let Some(c) = circle_at {
            let r = 3.5;
            d.add(
                &cadaddy_doc::Space::Model,
                common.clone(),
                EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::new(c[0], c[1], 0.0), radius: r }),
            )
            .expect("circle");
            let k = r * std::f64::consts::FRAC_1_SQRT_2;
            for (a, b) in [([-k, -k], [k, k]), ([-k, k], [k, -k])] {
                let line = cadaddy_doc::Line { a: Vec3::new(c[0] + a[0], c[1] + a[1], 0.0), b: Vec3::new(c[0] + b[0], c[1] + b[1], 0.0) };
                d.add(&cadaddy_doc::Space::Model, common.clone(), EntityKind::Line(line)).expect("x");
            }
        }
        d
    }

    fn place(roof_ft: Option<f64>) -> Place<'static> {
        Place { level: "Level 1".into(), sheet: "M-1".into(), roof_ft, storey_ft: 10.0, duct_bottom_ft: 10.0, whole: None }
    }

    fn systems() -> Vec<MepSystem> {
        ["SA", "EA"].iter().map(|n| super::super::readers::duct_system(n, [6.0, 0.0])).collect()
    }

    /// Q6875: a note by a duct's end saying the outdoor-air duct goes up through the roof: the
    /// duct rises there from its height to 1 ft over the roof, and is the outdoor air the note
    /// names (not the supply its unit made it).
    #[test]
    fn a_note_saying_up_through_roof_raises_the_duct_and_names_its_system() {
        let d = sheet(&[("6\"Ø OUTDOOR AIR DUCT UP THROUGH ROOF", [40.0, 6.0])], None);
        let mut runs = vec![duct("SA")];
        let (risers, named) = risers(&d, &mut runs, &systems(), &[], &[], 12.0, &place(Some(12.0625)));
        assert_eq!(risers.len(), 1, "{risers:?}");
        let r = &risers[0];
        assert_eq!((r.points.as_slice(), r.system.as_str(), r.made), (&[[60.0, 0.0]][..], "OA", Made::Derived));
        assert_eq!(r.bottoms_ft, vec![10.0]);
        assert!(r.top_ft.is_some_and(|t| (t - 13.0625).abs() < 1e-9), "{:?}", r.top_ft);
        assert!(r.basis.contains("UP THROUGH ROOF"), "{}", r.basis);
        assert_eq!((runs[0].system.as_str(), named), ("OA", vec!["OA".to_string()]));
    }

    /// A turn-up symbol a note marks, with no duct read to it, beside an exhaust fan: the riser
    /// stands at the symbol, as big as it is drawn, and the fan's duct runs to it.
    #[test]
    fn a_noted_turn_up_with_no_duct_read_rises_and_is_joined_to_its_fan() {
        let d = sheet(&[("EXTEND EXHAUST DUCT UP THROUGH ROOF", [100.0, 10.0])], Some([120.0, 0.0]));
        let fan = MepEquipment {
            tag: "EF-1".into(),
            kind: "exhaust_fan".into(),
            level: "Level 1".into(),
            min: [90.0, -6.0],
            max: [102.0, 6.0],
            systems: vec!["EA".into()],
            ..MepEquipment::default()
        };
        let mut runs: Vec<MepRun> = Vec::new();
        let (out, _) = risers(&d, &mut runs, &systems(), &[fan], &[], 12.0, &place(Some(12.0)));
        let riser = out.iter().find(|r| r.top_ft.is_some()).expect("a riser");
        assert_eq!((riser.points.as_slice(), riser.system.as_str(), riser.size_in), (&[[120.0, 0.0]][..], "EA", [7.0, 0.0]));
        assert_eq!(riser.bottoms_ft, vec![10.0]);
        let joint = out.iter().find(|r| r.top_ft.is_none()).expect("the fan's duct");
        assert_eq!((joint.points.as_slice(), joint.made), (&[[102.0, 0.0], [120.0, 0.0]][..], Made::Inferred));
    }

    /// The turn-up symbol at a duct's end (a circle with an X) on the storey under the roof: the
    /// duct rises to the roof (inferred). On a storey under another storey it says nothing of
    /// where the duct goes, and a note about a pipe through the roof raises no duct.
    #[test]
    fn a_turn_up_symbol_raises_the_duct_only_under_the_roof() {
        let d = sheet(&[], Some([63.0, 0.0]));
        let mut runs = vec![duct("EA")];
        let (risers_under_roof, _) = risers(&d, &mut runs, &systems(), &[], &[], 12.0, &place(Some(12.0)));
        assert_eq!(risers_under_roof.len(), 1);
        assert_eq!((risers_under_roof[0].made, risers_under_roof[0].system.as_str()), (Made::Inferred, "EA"));
        let (risers_mid, _) = risers(&d, &mut runs, &systems(), &[], &[], 12.0, &place(None));
        assert!(risers_mid.is_empty());
        let pipe = sheet(&[("CONDENSATE PIPE DOWN THROUGH ROOF", [40.0, 6.0])], None);
        assert!(risers(&pipe, &mut runs, &systems(), &[], &[], 12.0, &place(Some(12.0))).0.is_empty());
    }

    #[test]
    fn up_notes_are_told_from_pipes_and_down_notes() {
        let r = rules();
        assert!(r.names_up("EXTEND EXHAUST DUCT UP THROUGH ROOF AND TERMINATE WITH CAP"));
        assert!(r.names_up("6\"Ø OUTDOOR AIR DUCT UP THRU ROOF."));
        assert!(!r.names_up("CONDENSATE PIPE DOWN THROUGH ROOF TO MOP SINK"));
        assert!(!r.names_up("PROVIDE SANITARY VENT THROUGH ROOF"));
        assert_eq!(r.system_of("6\"Ø OUTDOOR AIR DUCT UP THROUGH ROOF"), Some("OA"));
        assert_eq!(r.system_of("EXTEND EXHAUST DUCT UP THROUGH ROOF"), Some("EA"));
        assert_eq!(r.system_of("DUCT UP THROUGH ROOF"), None);
    }
}
