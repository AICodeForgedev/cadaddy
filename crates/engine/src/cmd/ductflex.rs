//! Flexible duct connectors at fan-driven equipment (Q6938, `fix-duct-flex-connectors`).
//!
//! A typical equipment detail labels a `FLEXIBLE CONNECTOR` where the supply and return ducts meet
//! the unit (or a mechanical note, or the duct accessories section, calls flexible connectors at
//! equipment); no plan draws one, and the plans draw the ducts straight into the unit, a return
//! often into its stand. The field sets a fabric connector of the duct's size at every such joint
//! and stops the duct at it.
//!
//! - [`sheet_call`] and [`section_calls`] / [`calls`] (the guided job, before the build): the
//!   first text of a mechanical sheet, else the first paragraph of a duct or air equipment
//!   specification section ([`super::pipeaccess`] reads it), that calls flexible connectors
//!   (`call_words`, none of `not_words`: a pipe's braided connector, a flue's vent connector). Kept
//!   in the spec ([`store_call`], its `kept` data [`KEPT`]).
//! - [`connect`] (the build): every duct joint to a fan-driven unit (`fan_kinds`; a ceiling or
//!   cabinet exhaust fan excepted: `light_words`, or a small fan's airflow `light_cfm_max`) gets its
//!   connector: a duct end on the unit's casing or within `reach_ft` of it (its stand or curb
//!   counted as its body), of the unit's systems (any duct when it names only untyped ones), joined
//!   to no other run of its system and at no air terminal, and a riser standing on the unit. The connector is the duct's size and
//!   `length_in` long, and the duct stops at it: a duct drawn into the unit's body or stand is cut
//!   back to the connector's far face, one drawn short is carried on to it, a riser stands on it,
//!   a duct over the unit drops to it (the drop an inferred vertical piece), each change kept on
//!   the run as a correction beside the design value. Its provenance: derived
//!   from the documents' call, else inferred by trade practice for the units the trade always
//!   isolates (`infer_kinds`); a unit of another kind the documents say nothing of gets none and is
//!   counted.
//!
//! Each connector is a piece of equipment (the takeoff lists it) with `by` [`MARK`], `made` and
//! `basis` in its sources, so a rebuild lays it once; the duct's cut is geometric, so a second
//! pass finds it already at the connector and changes nothing.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment, MepKind, MepRun, RunCorrection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::ductcaps::{has_any, spaced};

const RULES: &str = include_str!("ductflex.json");

/// What the connectors [`connect`] lays carry (`by`): a rebuild replaces them.
pub(crate) const MARK: &str = "duct flexible connector";
/// The connector's kind.
pub(crate) const KIND: &str = "flexible_connector";
/// Where the spec keeps the documents' call ([`store_call`]).
pub(crate) const KEPT: &str = "duct_flex_call";
/// Most runs, units and joints looked at (hostile models).
const MAX_RUNS: usize = 500_000;
const MAX_EQUIPMENT: usize = 200_000;
const MAX_JOINTS: usize = 100_000;
/// Most texts of one sheet looked at.
const MAX_TEXTS: usize = 200_000;
/// Joints listed in the report, at most.
const MAX_LISTED: usize = 40;
/// Heights (feet) and plan lengths (feet) closer than this are one.
const EPS_FT: f64 = 0.01;

/// The rule data (`ductflex.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub call_words: Vec<String>,
    pub not_words: Vec<String>,
    pub call_basis: String,
    pub section_words: Vec<String>,
    pub section_not_words: Vec<String>,
    pub section_basis: String,
    pub sheet_disciplines: Vec<String>,
    pub max_sheets: usize,
    pub fan_kinds: Vec<String>,
    pub infer_kinds: Vec<String>,
    pub infer_basis: String,
    pub light_kinds: Vec<String>,
    pub light_words: Vec<String>,
    pub light_cfm_max: f64,
    pub cfm_keys: Vec<String>,
    pub part_kinds: Vec<String>,
    pub length_in: f64,
    pub min_length_in: f64,
    pub max_length_in: f64,
    pub reach_ft: f64,
    pub aim_ft: f64,
    pub exhaust_kinds: Vec<String>,
    pub riser_reach_ft: f64,
    pub joint_ft: f64,
    pub stop_basis: String,
    pub clear_basis: String,
    pub drop_basis: String,
}

pub(crate) fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

impl Rules {
    /// The connector's length, feet: `length_in` held to `min_length_in`..`max_length_in`.
    fn length_ft(&self) -> f64 {
        let (lo, hi) = (self.min_length_in.max(0.5), self.max_length_in.max(self.min_length_in.max(0.5)));
        let l = if self.length_in.is_finite() { self.length_in.clamp(lo, hi) } else { lo };
        l / 12.0
    }
}

fn kind_in(kind: &str, list: &[String]) -> bool {
    list.iter().any(|k| k.eq_ignore_ascii_case(kind.trim()))
}

// ---- What the documents say ---------------------------------------------------------------------

/// The documents' call for flexible connectors: where (a sheet's number, `spec 23 33 00 ...`) and the text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Call {
    pub source: String,
    pub text: String,
}

/// Whether a text calls flexible duct connectors (its words, none of the `not_words`).
pub(crate) fn calls(text: &str) -> bool {
    let r = rules();
    let t = spaced(text);
    has_any(&t, &r.call_words) && !has_any(&t, &r.not_words)
}

/// Whether a specification section's title is a duct or air equipment section (where its call is
/// for the ducts).
pub(crate) fn section_calls(title: &str) -> bool {
    let r = rules();
    let t = spaced(title);
    has_any(&t, &r.section_words) && !has_any(&t, &r.section_not_words)
}

/// The first text of a mechanical sheet that calls flexible connectors (a typical unit detail's
/// label, a note).
pub(crate) fn sheet_call(sheet: &str, texts: &[TextItem]) -> Option<Call> {
    texts
        .iter()
        .take(MAX_TEXTS)
        .find(|t| calls(&t.value))
        .map(|t| Call { source: sheet.trim().to_string(), text: t.value.trim().chars().take(200).collect() })
}

/// Whether a sheet's discipline is one whose texts speak for the ducts.
pub(crate) fn sheet_discipline(discipline: &str) -> bool {
    kind_in(discipline, &rules().sheet_disciplines)
}

/// The documents' call kept in the spec (none: the documents are silent; [`connect`] then infers
/// by trade practice only).
pub(crate) fn store_call(sp: &mut BuildingSpec, call: Option<&Call>) {
    match call.and_then(|c| serde_json::to_value(c).ok()) {
        Some(v) => {
            sp.kept.insert(KEPT.into(), v);
        }
        None => {
            sp.kept.remove(KEPT);
        }
    }
}

fn stored_call(sp: &BuildingSpec) -> Option<Call> {
    sp.kept.get(KEPT).and_then(|v| serde_json::from_value::<Call>(v.clone()).ok()).filter(|c| !c.text.trim().is_empty())
}

// ---- Geometry -----------------------------------------------------------------------------------

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}
fn len(a: P) -> f64 {
    a[0].hypot(a[1])
}
fn dist(a: P, b: P) -> f64 {
    len(sub(a, b))
}
fn finite(p: P) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

fn units(upf: f64) -> f64 {
    if upf.is_finite() && upf > 0.0 { upf } else { 12.0 }
}

/// A box of a unit's body: plan corners and its bottom and top, feet above the floor.
#[derive(Clone, Copy, Debug)]
struct Body {
    lo: P,
    hi: P,
    z0: f64,
    z1: f64,
}

impl Body {
    fn of(e: &MepEquipment) -> Option<Body> {
        let b = Body {
            lo: [e.min[0].min(e.max[0]), e.min[1].min(e.max[1])],
            hi: [e.min[0].max(e.max[0]), e.min[1].max(e.max[1])],
            z0: e.bottom_ft,
            z1: e.bottom_ft + e.height_ft.max(0.0),
        };
        (finite(b.lo) && finite(b.hi) && b.z0.is_finite() && b.z1.is_finite()).then_some(b)
    }

    /// Plan distance from `p` to the box (0 inside).
    fn plan_dist(&self, p: P) -> f64 {
        let dx = (self.lo[0] - p[0]).max(p[0] - self.hi[0]).max(0.0);
        let dy = (self.lo[1] - p[1]).max(p[1] - self.hi[1]).max(0.0);
        dx.hypot(dy)
    }

    /// Whether heights `z0`..`z1` overlap the box's (more than `EPS_FT`).
    fn spans(&self, z0: f64, z1: f64) -> bool {
        z0 < self.z1 - EPS_FT && z1 > self.z0 + EPS_FT
    }

    /// Where the segment `a`→`b` first enters the box in plan, as its share of the way (0 at `a`).
    fn enter(&self, a: P, b: P) -> Option<f64> {
        let d = sub(b, a);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for k in 0..2 {
            let (lo, hi, s, v) = (self.lo[k], self.hi[k], a[k], d[k]);
            if v.abs() < 1e-12 {
                if s < lo || s > hi {
                    return None;
                }
                continue;
            }
            let (u0, u1) = ((lo - s) / v, (hi - s) / v);
            t0 = t0.max(u0.min(u1));
            t1 = t1.min(u0.max(u1));
            if t0 > t1 {
                return None;
            }
        }
        Some(t0)
    }

    /// The point of the box's plan nearest `p` (`p` itself inside).
    fn clamp(&self, p: P) -> P {
        [p[0].clamp(self.lo[0], self.hi[0]), p[1].clamp(self.lo[1], self.hi[1])]
    }

    /// The box `dx`, `dy` in from its sides (its middle where it is narrower than that).
    fn inset(&self, dx: f64, dy: f64) -> Body {
        let shrink = |lo: f64, hi: f64, d: f64| if hi - lo > 2.0 * d { (lo + d, hi - d) } else { ((lo + hi) / 2.0, (lo + hi) / 2.0) };
        let (x0, x1) = shrink(self.lo[0], self.hi[0], dx.max(0.0));
        let (y0, y1) = shrink(self.lo[1], self.hi[1], dy.max(0.0));
        Body { lo: [x0, y0], hi: [x1, y1], ..*self }
    }
}

/// A duct's height (feet): its size's height, a round duct's diameter.
fn duct_height_ft(r: &MepRun) -> f64 {
    let s = if r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] };
    s.max(0.0) / 12.0
}

/// Whether a solid of duct `x` (a straight piece's plan box, by its heights) runs into
/// `body` (more than `EPS_FT` deep).
fn runs_into(x: &MepRun, body: &Body, upf: f64) -> bool {
    let half = x.size_in[0].max(0.0) / 24.0 * upf;
    let eps = EPS_FT * upf;
    let inner = Body { lo: [body.lo[0] + eps, body.lo[1] + eps], hi: [body.hi[0] - eps, body.hi[1] - eps], ..*body };
    if inner.lo[0] >= inner.hi[0] || inner.lo[1] >= inner.hi[1] {
        return false;
    }
    // A straight piece's plan box: its two ends, the duct's half width each side across it (a
    // riser's, each way).
    let solid = |a: P, b: P, z0: f64, z1: f64| {
        let d = sub(b, a);
        let l = len(d);
        let n = if l > 0.0 { [-d[1] / l * half, d[0] / l * half] } else { [half, half] };
        let (n0, n1) = (n[0].abs(), n[1].abs());
        let (lo, hi) = ([a[0].min(b[0]) - n0, a[1].min(b[1]) - n1], [a[0].max(b[0]) + n0, a[1].max(b[1]) + n1]);
        lo[0] < inner.hi[0] && hi[0] > inner.lo[0] && lo[1] < inner.hi[1] && hi[1] > inner.lo[1] && body.spans(z0, z1)
    };
    if let Some(top) = x.top_ft {
        let (Some(p), Some(b)) = (x.points.first(), x.bottoms_ft.first()) else { return false };
        return solid(*p, *p, *b, top);
    }
    let h = duct_height_ft(x);
    x.points.windows(2).zip(&x.bottoms_ft).any(|(w, z)| if let [a, b] = w { solid(*a, *b, *z, *z + h) } else { false })
}

// ---- The build ----------------------------------------------------------------------------------

/// How a duct meets its unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// A level duct into the unit's side (or its stand's).
    Side,
    /// A level duct over the unit, joined down to its top.
    Top,
    /// A riser standing on the unit.
    Riser,
}

/// One duct joint to a unit: the unit (its place in the spec's equipment), the run and which end.
#[derive(Clone, Copy, Debug)]
struct Joint {
    unit: usize,
    run: usize,
    first: bool,
    way: Way,
    /// Plan distance from the unit's body, then from its centre (the nearer end of a run lying
    /// over the unit is its joint).
    gap: f64,
    deep: f64,
}

/// The fan-driven units: their place in the spec's equipment (a ceiling or cabinet exhaust fan
/// left out).
fn fan_units(sp: &BuildingSpec) -> Vec<usize> {
    let r = rules();
    sp.mep
        .equipment
        .iter()
        .enumerate()
        .take(MAX_EQUIPMENT)
        .filter(|(_, e)| kind_in(&e.kind, &r.fan_kinds) && !by_mark(e))
        .filter(|(_, e)| !light(e))
        .map(|(i, _)| i)
        .collect()
}

/// A ceiling or cabinet exhaust fan: its row says so, or its airflow is a small fan's.
fn light(e: &MepEquipment) -> bool {
    let r = rules();
    kind_in(&e.kind, &r.light_kinds) && (has_any(&spaced(&unit_text(e)), &r.light_words) || cfm(e).is_some_and(|c| c <= r.light_cfm_max))
}

/// A unit's airflow as its schedule row prints it (`CFM: 1,225`), the first number of the first
/// airflow column.
fn cfm(e: &MepEquipment) -> Option<f64> {
    let keys: Vec<String> = rules().cfm_keys.iter().map(|k| spaced(k)).collect();
    e.properties.iter().take(64).filter(|(k, _)| keys.contains(&spaced(k))).find_map(|(_, v)| {
        let digits: String = v
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
            .filter(|c| *c != ',')
            .collect();
        digits.parse::<f64>().ok().filter(|c| c.is_finite() && *c > 0.0)
    })
}

fn by_mark(e: &MepEquipment) -> bool {
    e.sources.get("by").map(String::as_str) == Some(MARK)
}

/// A unit's words: its kind, title and schedule row.
fn unit_text(e: &MepEquipment) -> String {
    let mut t = format!("{} {}", e.kind.replace('_', " "), e.title);
    for v in e.properties.values().take(64) {
        t.push(' ');
        t.push_str(v);
    }
    t
}

/// A unit's body: its own box, then its stand's or curb's (its tag the unit's, or under its
/// footprint on its level).
fn body_of(sp: &BuildingSpec, u: &MepEquipment) -> Vec<Body> {
    let r = rules();
    let Some(own) = Body::of(u) else { return Vec::new() };
    let mut out = vec![own];
    let tag = u.tag.trim().to_ascii_uppercase();
    for e in sp.mep.equipment.iter().take(MAX_EQUIPMENT) {
        if !kind_in(&e.kind, &r.part_kinds) || !e.level.trim().eq_ignore_ascii_case(u.level.trim()) {
            continue;
        }
        let Some(b) = Body::of(e) else { continue };
        let named = !tag.is_empty()
            && (e.properties.get("UNIT").is_some_and(|v| v.trim().eq_ignore_ascii_case(&tag))
                || e.tag.trim().to_ascii_uppercase().strip_prefix(&tag).is_some_and(|rest| rest.starts_with(' ')));
        let under = b.lo[0] < own.hi[0] && b.hi[0] > own.lo[0] && b.lo[1] < own.hi[1] && b.hi[1] > own.lo[1] && b.z1 <= own.z0 + EPS_FT;
        if named || under {
            out.push(b);
        }
    }
    out
}

/// The joints of `sp`'s ducts to its fan-driven units, each run end to its nearest unit.
fn joints(sp: &BuildingSpec, units: &[usize], upf: f64) -> Vec<Joint> {
    let r = rules();
    let ducts: BTreeSet<String> = sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.to_ascii_uppercase()).collect();
    let is_duct = |x: &MepRun| ducts.contains(&x.system.to_ascii_uppercase()) && x.shape_ok();
    // The duct systems that say what they carry: a unit named only by others (the plans' generic
    // duct layer) takes any duct ending at it.
    let typed: BTreeSet<String> =
        sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct && s.duct_type.is_some()).map(|s| s.name.to_ascii_uppercase()).collect();
    let reach = r.reach_ft.max(0.0) * upf;
    let aim = r.aim_ft.max(r.reach_ft).max(0.0) * upf;
    let joint = r.joint_ft.max(0.0) * upf;
    let exhaust: BTreeSet<String> = sp
        .mep
        .systems
        .iter()
        .filter(|s| s.kind == MepKind::Duct && s.duct_type == Some(cadaddy_walk3d::DuctType::Exhaust))
        .map(|s| s.name.to_ascii_uppercase())
        .collect();
    let level_runs = |level: &str| -> Vec<usize> {
        sp.mep
            .runs
            .iter()
            .enumerate()
            .take(MAX_RUNS)
            .filter(|(_, x)| is_duct(x) && x.level.trim().eq_ignore_ascii_case(level.trim()))
            .map(|(i, _)| i)
            .collect()
    };
    // An end another level run of its system meets is a joint between ducts.
    let met = |runs: &[usize], i: usize, p: P, system: &str| {
        runs.iter().filter(|j| **j != i).filter_map(|j| sp.mep.runs.get(*j)).filter(|x| x.system.eq_ignore_ascii_case(system)).any(|x| {
            match x.top_ft {
                // A riser of its system standing at the end.
                Some(_) => x.points.first().is_some_and(|q| dist(p, *q) <= joint),
                None => x.points.windows(2).any(|w| if let [a, b] = w { seg_dist(p, *a, *b) <= joint } else { false }),
            }
        })
    };
    let mut found: Vec<Joint> = Vec::new();
    let mut by_level: std::collections::BTreeMap<String, Vec<usize>> = std::collections::BTreeMap::new();
    for ui in units {
        let Some(u) = sp.mep.equipment.get(*ui) else { continue };
        let body = body_of(sp, u);
        let Some(own) = body.first().copied() else { continue };
        let top = own.z1;
        let centre = mul(add(own.lo, own.hi), 0.5);
        let runs: &[usize] = by_level.entry(u.level.trim().to_ascii_uppercase()).or_insert_with(|| level_runs(&u.level));
        let named: Vec<&String> = u.systems.iter().filter(|s| typed.contains(&s.to_ascii_uppercase())).collect();
        let of_unit = |name: &str| named.is_empty() || named.iter().any(|s| s.eq_ignore_ascii_case(name));
        // An end at an air terminal (a grille, a diffuser) feeds it, not the unit.
        let terminals: Vec<P> = sp
            .mep
            .terminals
            .iter()
            .take(MAX_EQUIPMENT)
            .filter(|t| t.level.trim().eq_ignore_ascii_case(u.level.trim()) && ducts.contains(&t.system.to_ascii_uppercase()))
            .map(|t| t.at)
            .collect();
        for i in runs {
            let Some(x) = sp.mep.runs.get(*i).filter(|x| of_unit(&x.system)) else { continue };
            if let Some(rt) = x.top_ft {
                // A riser on the unit: its point over the unit, its foot in the unit or within
                // reach above its top.
                let (Some(p), Some(b)) = (x.points.first(), x.bottoms_ft.first()) else { continue };
                let gap = own.plan_dist(*p);
                if gap <= x.size_in[0].max(0.0) / 24.0 * upf && *b <= top + r.riser_reach_ft.max(0.0) && rt > top && *b >= own.z0 - EPS_FT {
                    found.push(Joint { unit: *ui, run: *i, first: true, way: Way::Riser, gap, deep: dist(*p, centre) });
                }
                continue;
            }
            // An exhaust duct joins only a unit that exhausts.
            if exhaust.contains(&x.system.to_ascii_uppercase()) && !kind_in(&u.kind, &r.exhaust_kinds) {
                continue;
            }
            let h = duct_height_ft(x);
            let n = x.points.len();
            for (first, p, q, z) in [
                (true, x.points.first(), x.points.get(1), x.bottoms_ft.first()),
                (false, x.points.last(), n.checked_sub(2).and_then(|k| x.points.get(k)), x.bottoms_ft.last()),
            ] {
                let (Some(p), Some(q), Some(z)) = (p.copied(), q.copied(), z.copied()) else { continue };
                let gap = body.iter().map(|b| b.plan_dist(p)).fold(f64::INFINITY, f64::min);
                if gap.is_nan() || gap > aim || met(runs, *i, p, &x.system) || terminals.iter().any(|t| dist(*t, p) <= reach) {
                    continue;
                }
                // Within reach any way; farther, only pointing at the unit.
                let d = sub(p, q);
                let l = len(d);
                let ahead = if l > 0.0 { add(p, mul(d, aim / l)) } else { p };
                let aimed = |b: &Body| l > 0.0 && b.enter(p, ahead).is_some();
                if gap > reach && !body.iter().any(aimed) {
                    continue;
                }
                let way = if z >= top - EPS_FT && (own.plan_dist(p) <= reach || aimed(&own)) {
                    Way::Top
                } else if body.iter().any(|b| b.spans(z, z + h)) {
                    Way::Side
                } else {
                    continue;
                };
                found.push(Joint { unit: *ui, run: *i, first, way, gap, deep: dist(p, centre) });
            }
            if found.len() >= MAX_JOINTS {
                break;
            }
        }
    }
    // Each run end to its nearest unit, and one end of a run to a unit (a short duct lying over
    // the unit joins it once, at its end deeper over it).
    found.sort_by(|a, b| a.gap.total_cmp(&b.gap).then(a.deep.total_cmp(&b.deep)));
    let mut ends: BTreeSet<(usize, bool)> = BTreeSet::new();
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    found.retain(|j| ends.insert((j.run, j.first || j.way == Way::Riser)) && pairs.insert((j.unit, j.run)));
    found.sort_by_key(|j| (j.unit, j.run, j.first));
    found
}

/// Distance from `p` to the segment `a`–`b`.
fn seg_dist(p: P, a: P, b: P) -> f64 {
    let d = sub(b, a);
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 { ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2 } else { 0.0 };
    dist(p, add(a, mul(d, t.clamp(0.0, 1.0))))
}

fn set_correction(list: &mut Vec<RunCorrection>, key: &str, design: String, corrected: String, reason: &str) {
    if design.trim() == corrected.trim() {
        return;
    }
    let rule = format!("{MARK} (Q6938)");
    match list.iter_mut().find(|c| c.key == key) {
        // A second pass keeps the documents' value as the design value.
        Some(c) => {
            c.corrected = corrected;
            c.reason = reason.to_string();
            c.rule = rule;
        }
        None => list.push(RunCorrection { key: key.to_string(), design, corrected, reason: reason.to_string(), rule }),
    }
}

/// What a side joint does to the run: its new path (the unit end last) and bottoms, and the
/// connector's two faces (at the duct, at the unit). None: the duct is too short to stop short of
/// the unit, or lies in it.
fn cut_side(points: &[P], bottoms: &[f64], body: &[Body], z0: f64, h: f64, l: f64, reach: f64) -> Option<(Vec<P>, Vec<f64>, P, P)> {
    let parts: Vec<&Body> = body.iter().filter(|b| b.spans(z0, z0 + h)).collect();
    let n = points.len();
    if n < 2 || bottoms.len() + 1 != n {
        return None;
    }
    // Lengths along the path from its far end.
    let mut cum = vec![0.0f64; n];
    for k in 1..n {
        let (Some(a), Some(b)) = (points.get(k - 1), points.get(k)) else { return None };
        let prev = cum.get(k - 1).copied().unwrap_or(0.0);
        if let Some(c) = cum.get_mut(k) {
            *c = prev + dist(*a, *b);
        }
    }
    let total = cum.last().copied().unwrap_or(0.0);
    let last_dir = {
        let (a, b) = (points.get(n - 2).copied()?, points.get(n - 1).copied()?);
        let d = sub(b, a);
        let l = len(d);
        if l.is_nan() || l <= 0.0 {
            return None;
        }
        mul(d, 1.0 / l)
    };
    // Where the path first enters the body (along it, else on past its end within reach).
    let mut face: Option<f64> = None;
    for k in 0..n - 1 {
        let (Some(a), Some(b)) = (points.get(k).copied(), points.get(k + 1).copied()) else { break };
        let entry = parts.iter().filter_map(|p| p.enter(a, b)).fold(f64::INFINITY, f64::min);
        if entry.is_finite() {
            if k == 0 && entry <= 1e-9 {
                // The duct starts in the body: nothing of it stands outside to stop.
                return None;
            }
            face = Some(cum.get(k).copied().unwrap_or(0.0) + entry * dist(a, b));
            break;
        }
    }
    let s_face = match face {
        Some(f) => f,
        None => {
            // Short of the body: on to it within reach; beside it, the connector at the end.
            let end = points.get(n - 1).copied()?;
            let ahead = add(end, mul(last_dir, reach));
            let entry = parts.iter().filter_map(|p| p.enter(end, ahead)).fold(f64::INFINITY, f64::min);
            if entry.is_finite() { total + entry * reach } else { total }
        }
    };
    let s_cut = s_face - l;
    if s_cut.is_nan() || s_cut <= l / 2.0 {
        return None;
    }
    let at = |s: f64| -> Option<(usize, P)> {
        if s >= total {
            let end = points.get(n - 1).copied()?;
            return Some((n - 2, add(end, mul(last_dir, s - total))));
        }
        let k = (1..n).find(|k| cum.get(*k).is_some_and(|c| *c >= s))?;
        let (a, b) = (points.get(k - 1).copied()?, points.get(k).copied()?);
        let (c0, c1) = (cum.get(k - 1).copied()?, cum.get(k).copied()?);
        let t = if c1 > c0 { (s - c0) / (c1 - c0) } else { 0.0 };
        Some((k - 1, add(a, mul(sub(b, a), t))))
    };
    let (seg, cut) = at(s_cut)?;
    let (_, unit_face) = at(s_face)?;
    let mut new_points: Vec<P> = points.iter().take(seg + 1).copied().collect();
    let mut new_bottoms: Vec<f64> = bottoms.iter().take(seg + 1).copied().collect();
    if new_points.last().is_some_and(|p| dist(*p, cut) <= 1e-9) {
        // The cut falls on a corner: the segment after it goes.
        new_points.pop();
        new_bottoms.pop();
    }
    new_points.push(cut);
    if new_points.len() < 2 || new_bottoms.len() + 1 != new_points.len() {
        return None;
    }
    Some((new_points, new_bottoms, cut, unit_face))
}

/// The connector piece: a box `length` along the duct between `a` and `b` (plan, sheet units), the
/// duct's width across, from `bottom` for `height` feet.
#[allow(clippy::too_many_arguments)]
fn connector(
    u: &MepEquipment,
    x: &MepRun,
    lo: P,
    hi: P,
    bottom: f64,
    height: f64,
    round: bool,
    made: Made,
    basis: &str,
    way: Way,
    tag: String,
) -> MepEquipment {
    let r = rules();
    let size = if x.size_in[1] > 0.0 { format!("{}x{}", fmt_in(x.size_in[0]), fmt_in(x.size_in[1])) } else { fmt_in(x.size_in[0]) };
    let mut e = MepEquipment {
        tag,
        kind: KIND.into(),
        level: u.level.clone(),
        min: lo,
        max: hi,
        bottom_ft: bottom,
        height_ft: height,
        round,
        systems: vec![x.system.clone()],
        title: "flexible duct connector".into(),
        confidence: if made == Made::Derived { 0.8 } else { 0.6 },
        ..MepEquipment::default()
    };
    e.properties.insert("SIZE".into(), size);
    e.properties.insert("LENGTH_IN".into(), fmt_in(r.length_ft() * 12.0));
    e.properties.insert("UNIT".into(), u.tag.trim().to_string());
    e.properties.insert(
        "CONNECTION".into(),
        match way {
            Way::Side => "side",
            Way::Top => "top",
            Way::Riser => "top (riser)",
        }
        .into(),
    );
    e.sources.insert("by".into(), MARK.into());
    e.sources.insert("made".into(), made.as_str().into());
    e.sources.insert("basis".into(), basis.to_string());
    e.sources.insert("position".into(), format!("{}: at {}'s duct joint; {}", made.as_str(), u.tag.trim(), r.stop_basis));
    e
}

fn fmt_in(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if (r - r.round()).abs() < 1e-9 { format!("{}", r.round() as i64) } else { format!("{r}") }
}

fn fresh_tag(base: &str, tags: &mut BTreeSet<String>) -> String {
    let mut n = 1usize;
    let mut tag = format!("{base} FLX-1");
    while tags.contains(&tag.to_ascii_uppercase()) && n < 100_000 {
        n += 1;
        tag = format!("{base} FLX-{n}");
    }
    tags.insert(tag.to_ascii_uppercase());
    tag
}

/// How many duct runs run into a fan-driven unit's body (its stand's) on `sp`.
pub(crate) fn overlaps(sp: &BuildingSpec) -> usize {
    let upf = units(sp.units_per_foot);
    let ducts: BTreeSet<String> = sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.to_ascii_uppercase()).collect();
    let mut n = 0usize;
    for ui in fan_units(sp) {
        let Some(u) = sp.mep.equipment.get(ui) else { continue };
        let body = body_of(sp, u);
        n += sp
            .mep
            .runs
            .iter()
            .take(MAX_RUNS)
            .filter(|x| ducts.contains(&x.system.to_ascii_uppercase()) && x.level.trim().eq_ignore_ascii_case(u.level.trim()))
            .filter(|x| body.iter().any(|b| runs_into(x, b, upf)))
            .count();
    }
    n
}

/// Every duct joint to a fan-driven unit gets its flexible connector and the duct stops at it
/// ([module docs](self)). The counts, and the joints not built (listed).
pub(crate) fn connect(sp: &mut BuildingSpec) -> Value {
    let r = rules();
    if r.fan_kinds.is_empty() {
        return json!({"error": "no flexible connector rules"});
    }
    let upf = units(sp.units_per_foot);
    // What an earlier build laid is laid again, never twice.
    sp.mep.equipment.retain(|e| !by_mark(e));
    sp.mep.runs.retain(|x| !x.basis.starts_with(MARK));
    let call = stored_call(sp);
    let overlaps_before = overlaps(sp);
    let units = fan_units(sp);
    let found = joints(sp, &units, upf);
    let length = r.length_ft();
    let l = length * upf;
    // A duct drawn short of its unit is carried on to it (within `aim_ft`, pointing at it).
    let aim = r.aim_ft.max(r.reach_ft).max(0.0) * upf;
    let mut tags: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.trim().to_ascii_uppercase()).collect();
    let (mut built, mut derived, mut inferred, mut cut, mut carried, mut stood, mut raised) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut silent: BTreeSet<String> = BTreeSet::new();
    let mut not_built: Vec<String> = Vec::new();
    let mut new_equipment: Vec<MepEquipment> = Vec::new();
    let mut new_runs: Vec<MepRun> = Vec::new();
    let mut drops = 0usize;
    let ft = |p: P| format!("{:.2},{:.2} ft", p[0] / upf, p[1] / upf);
    for j in &found {
        let Some(u) = sp.mep.equipment.get(j.unit).cloned() else { continue };
        let (made, basis) = match &call {
            Some(c) => (Made::Derived, format!("{}: {} ({})", c.source, c.text, r.call_basis)),
            None if kind_in(&u.kind, &r.infer_kinds) => (Made::Inferred, r.infer_basis.clone()),
            None => {
                silent.insert(u.tag.trim().to_string());
                continue;
            }
        };
        let body = body_of(sp, &u);
        let Some(own) = body.first().copied() else { continue };
        let Some(x) = sp.mep.runs.get_mut(j.run) else { continue };
        let w = x.size_in[0].max(0.0) / 24.0 * upf;
        let hd = duct_height_ft(x);
        let tag = |tags: &mut BTreeSet<String>| fresh_tag(u.tag.trim(), tags);
        let piece = match j.way {
            Way::Riser => {
                let (Some(p), Some(b)) = (x.points.first().copied(), x.bottoms_ft.first().copied()) else { continue };
                let foot = own.z1 + length;
                if x.top_ft.is_none_or(|t| t <= foot + EPS_FT) {
                    push_listed(&mut not_built, format!("{}: riser at {} too short to stand on a connector", u.tag.trim(), ft(p)));
                    continue;
                }
                if (b - foot).abs() > EPS_FT {
                    set_correction(&mut x.corrections, "bottom", format!("{b:.2} ft"), format!("{foot:.2} ft"), &r.clear_basis);
                    if let Some(z) = x.bottoms_ft.first_mut() {
                        *z = foot;
                    }
                    stood += 1;
                }
                let d = if x.size_in[1] > 0.0 { x.size_in[1] / 24.0 * upf } else { w };
                let c = own.clamp(p);
                connector(&u, x, [c[0] - w, c[1] - d], [c[0] + w, c[1] + d], own.z1, length, x.size_in[1] <= 0.0, made, &basis, j.way, tag(&mut tags))
            }
            Way::Top => {
                let n = x.points.len();
                let (end, prev) = if j.first {
                    (x.points.first().copied(), x.points.get(1).copied())
                } else {
                    (x.points.last().copied(), n.checked_sub(2).and_then(|k| x.points.get(k).copied()))
                };
                let (Some(end), Some(prev)) = (end, prev) else { continue };
                let along = sub(end, prev);
                // Across the duct its width; along it, its height (the turn down into the unit).
                let (hx, hy) = if along[0].abs() >= along[1].abs() { (hd / 2.0 * upf, w) } else { (w, hd / 2.0 * upf) };
                // A duct drawn short, pointing at the unit, is carried on until its drop stands
                // on the unit (the duct's half width in from the unit's edge, at most its middle).
                let l_along = len(along);
                if own.plan_dist(end) > EPS_FT * upf && l_along > 0.0 {
                    let dir = mul(along, 1.0 / l_along);
                    let ahead = add(end, mul(dir, aim));
                    if let Some(t) = own.enter(end, ahead) {
                        let across = if dir[0].abs() >= dir[1].abs() { own.hi[0] - own.lo[0] } else { own.hi[1] - own.lo[1] };
                        let now = add(end, mul(dir, t * aim + (hd / 2.0 * upf).min(across / 2.0)));
                        let slot = if j.first { x.points.first_mut() } else { x.points.last_mut() };
                        if let Some(pt) = slot {
                            *pt = now;
                        }
                        set_correction(&mut x.corrections, if j.first { "first end" } else { "last end" }, ft(end), ft(now), &r.stop_basis);
                        carried += 1;
                    }
                }
                let end = if j.first { x.points.first().copied() } else { x.points.last().copied() }.unwrap_or(end);
                // Where its drop stands: over the unit, the drop's half size in from its edges.
                let c = own.inset(hx, hy).clamp(end);
                // An end beside the unit runs on over it (an offset at its height) to the drop.
                if dist(end, c) > EPS_FT * upf {
                    let seg_bottom = if j.first { x.bottoms_ft.first() } else { x.bottoms_ft.last() }.copied().unwrap_or(0.0);
                    if j.first {
                        x.points.insert(0, c);
                        x.bottoms_ft.insert(0, seg_bottom);
                    } else {
                        x.points.push(c);
                        x.bottoms_ft.push(seg_bottom);
                    }
                    set_correction(&mut x.corrections, if j.first { "first end" } else { "last end" }, ft(end), ft(c), &r.stop_basis);
                    carried += 1;
                }
                let z = if j.first { x.bottoms_ft.first_mut() } else { x.bottoms_ft.last_mut() };
                if let Some(z) = z
                    && *z < own.z1 + length - EPS_FT
                {
                    let was = *z;
                    *z = own.z1 + length;
                    set_correction(
                        &mut x.corrections,
                        if j.first { "first end bottom" } else { "last end bottom" },
                        format!("{was:.2} ft"),
                        format!("{:.2} ft", *z),
                        &r.clear_basis,
                    );
                    raised += 1;
                }
                // The drop no plan draws, from the connector up to the duct's underside.
                let foot = own.z1 + length;
                if let Some(zb) = if j.first { x.bottoms_ft.first() } else { x.bottoms_ft.last() }.copied()
                    && zb > foot + EPS_FT
                {
                    new_runs.push(drop_piece(x, c, foot, zb, &r.drop_basis));
                    drops += 1;
                }
                connector(&u, x, [c[0] - hx, c[1] - hy], [c[0] + hx, c[1] + hy], own.z1, length, false, made, &basis, j.way, tag(&mut tags))
            }
            Way::Side => {
                let mut pts = x.points.clone();
                let mut bts = x.bottoms_ft.clone();
                if j.first {
                    pts.reverse();
                    bts.reverse();
                }
                let z0 = bts.last().copied().unwrap_or(0.0);
                let was = pts.last().copied().unwrap_or_default();
                let Some((mut np, mut nb, far, near)) = cut_side(&pts, &bts, &body, z0, hd, l, aim) else {
                    push_listed(
                        &mut not_built,
                        format!("{}: duct at {} too short to stop at a connector, or drawn inside the unit", u.tag.trim(), ft(was)),
                    );
                    continue;
                };
                let now = np.last().copied().unwrap_or(was);
                // A duct already at its connector (a second pass) stays as it stands.
                if dist(was, now) > EPS_FT * upf {
                    let key = if j.first { "first end" } else { "last end" };
                    set_correction(&mut x.corrections, key, ft(was), ft(now), &r.stop_basis);
                    // Cut back where the duct ran into the body (or past the connector's face);
                    // carried on where it stopped short.
                    if path_len(&np) < path_len(&pts) {
                        cut += 1;
                    } else {
                        carried += 1;
                    }
                    if j.first {
                        np.reverse();
                        nb.reverse();
                    }
                    x.points = np;
                    x.bottoms_ft = nb;
                }
                // From face to face along the duct, its width across (an end along x is `w` each
                // side of the duct in y; along y, in x).
                let mid = mul(add(far, near), 0.5);
                let along = sub(near, far);
                let (lo, hi) = if along[0].abs() >= along[1].abs() {
                    ([far[0].min(near[0]), mid[1] - w], [far[0].max(near[0]), mid[1] + w])
                } else {
                    ([mid[0] - w, far[1].min(near[1])], [mid[0] + w, far[1].max(near[1])])
                };
                connector(&u, x, lo, hi, z0, hd, false, made, &basis, j.way, tag(&mut tags))
            }
        };
        built += 1;
        if made == Made::Derived {
            derived += 1;
        } else {
            inferred += 1;
        }
        new_equipment.push(piece);
    }
    sp.mep.equipment.extend(new_equipment);
    sp.mep.runs.extend(new_runs);
    let overlaps_after = overlaps(sp);
    let units_joined: BTreeSet<usize> = found.iter().map(|j| j.unit).collect();
    json!({
        "call": call.map(|c| json!({"source": c.source, "text": c.text})),
        "units": units.len(),
        "units_with_ducts": units_joined.len(),
        "joints": found.len(),
        "connectors": built,
        "derived": derived,
        "inferred": inferred,
        "ducts_cut_back": cut,
        "ducts_carried_on": carried,
        "risers_stood_on_connector": stood,
        "ducts_raised_over_unit": raised,
        "drops_to_unit_built": drops,
        "units_documents_silent": silent.into_iter().take(MAX_LISTED).collect::<Vec<_>>(),
        "not_built": not_built,
        "overlaps_before": overlaps_before,
        "overlaps_after": overlaps_after,
    })
}

/// The vertical duct from a unit's connector (`foot`, feet) up to the underside of the duct over
/// it (`top`), at `at`: the duct's size and system, inferred (no document draws it), its basis
/// [`MARK`] first so a rebuild lays it again once.
fn drop_piece(x: &MepRun, at: P, foot: f64, top: f64, basis: &str) -> MepRun {
    MepRun {
        system: x.system.clone(),
        level: x.level.clone(),
        points: vec![at],
        size_in: x.size_in,
        bottoms_ft: vec![foot],
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: x.size_source.clone(),
        height_source: MARK.into(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: Some(top),
        source_sheet: x.source_sheet.clone(),
        slope_in_per_ft: 0.0,
        made: Made::Inferred,
        basis: format!("{MARK}: {basis}"),
        corrections: Vec::new(),
        storey_points: Default::default(),
    }
}

/// A path's length.
fn path_len(p: &[P]) -> f64 {
    p.windows(2).map(|w| if let [a, b] = w { dist(*a, *b) } else { 0.0 }).sum()
}

fn push_listed(list: &mut Vec<String>, s: String) {
    if list.len() < MAX_LISTED {
        list.push(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;
    use cadaddy_walk3d::{DuctType, Level, MepSystem};

    /// Sheet units per foot: an inch each.
    const UPF: f64 = 12.0;

    fn system(name: &str, duct_type: DuctType) -> MepSystem {
        MepSystem {
            name: name.into(),
            layer: format!("M-{name}"),
            kind: MepKind::Duct,
            size_in: [10.0, 8.0],
            bottom_ft: 9.0,
            show: true,
            duct_type: Some(duct_type),
            color_index: 0,
        }
    }

    fn duct(system: &str, size: [f64; 2], points: Vec<P>, bottom: f64) -> MepRun {
        let segs = points.len().saturating_sub(1).max(1);
        MepRun {
            system: system.into(),
            level: "L1".into(),
            points,
            size_in: size,
            bottoms_ft: vec![bottom; segs],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "tag".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "M-1".into(),
            slope_in_per_ft: 0.0,
            made: Made::Drawn,
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        }
    }

    fn riser(system: &str, size: [f64; 2], at: P, bottom: f64, top: f64) -> MepRun {
        MepRun { top_ft: Some(top), bottoms_ft: vec![bottom], ..duct(system, size, vec![at], bottom) }
    }

    fn unit(tag: &str, kind: &str, lo: P, hi: P, bottom: f64, height: f64) -> MepEquipment {
        MepEquipment {
            tag: tag.into(),
            kind: kind.into(),
            level: "L1".into(),
            min: lo,
            max: hi,
            bottom_ft: bottom,
            height_ft: height,
            title: "EQUIPMENT SCHEDULE".into(),
            ..MepEquipment::default()
        }
    }

    /// A made-up storey: a vertical fan coil unit FCU-1 on a 1 ft stand (its top at 6 ft), its
    /// supply riser drawn from inside it and its return drawn into the stand's side; an air
    /// handler AHU-1 hung at 8 ft, its supply drawn 6 in short of it and its return drawn into it;
    /// a ceiling exhaust fan with its duct; a supply turning near AHU-1 (a joint between ducts).
    fn storey() -> BuildingSpec {
        let mut sp = BuildingSpec {
            units_per_foot: UPF,
            levels: vec![Level {
                name: "L1".into(),
                elevation_ft: 0.0,
                height_ft: 12.0,
                ceiling_ft: 9.0,
                region: None,
                base: Some([0.0, 0.0]),
                attr: None,
                sheet: None,
            }],
            ..BuildingSpec::default()
        };
        sp.mep.systems = vec![system("SA", DuctType::Supply), system("RA", DuctType::Return), system("EA", DuctType::Exhaust)];
        let mut stand = unit("FCU-1 STAND", "equipment_stand", [100.0, 100.0], [124.0, 124.0], 0.0, 1.0);
        stand.properties.insert("UNIT".into(), "FCU-1".into());
        let mut ef = unit("EF-1", "exhaust_fan", [500.0, 100.0], [512.0, 112.0], 9.0, 0.75);
        ef.properties.insert("TYPE".into(), "CEILING EXHAUST".into());
        sp.mep.equipment = vec![
            unit("FCU-1", "fan_coil_unit", [100.0, 100.0], [124.0, 124.0], 1.0, 5.0),
            stand,
            unit("AHU-1", "ahu", [300.0, 100.0], [360.0, 148.0], 8.0, 2.5),
            ef,
        ];
        sp.mep.runs = vec![
            // FCU-1: the supply rises from inside the unit; the return runs into the stand.
            riser("SA", [10.0, 8.0], [112.0, 112.0], 5.5, 11.0),
            duct("RA", [10.0, 8.0], vec![[40.0, 112.0], [112.0, 112.0]], 0.25),
            // AHU-1: the supply stops 6 in short; the return runs into the unit.
            duct("SA", [12.0, 10.0], vec![[460.0, 124.0], [366.0, 124.0]], 8.5),
            duct("RA", [12.0, 10.0], vec![[330.0, 40.0], [330.0, 130.0]], 8.25),
            // The ceiling fan's duct.
            duct("EA", [6.0, 0.0], vec![[512.0, 106.0], [560.0, 106.0]], 9.2),
            // A supply turning 10 in off AHU-1: its ends meet each other, not the unit.
            duct("SA", [12.0, 0.0], vec![[300.0, 230.0], [300.0, 158.0]], 8.5),
            duct("SA", [12.0, 0.0], vec![[300.0, 158.0], [200.0, 158.0]], 8.5),
        ];
        sp
    }

    fn detail_call() -> Call {
        let texts: Vec<TextItem> = ["TYPICAL VERTICAL FAN COIL UNIT DETAIL", "SUPPLY AIR", "FLEXIBLE CONNECTOR", "RETURN AIR", "FLEXIBLE CONNECTOR"]
            .iter()
            .enumerate()
            .map(|(i, v)| TextItem { value: (*v).into(), at: Vec2::new(10.0, 10.0 * i as f64), height: 3.0, rotation: 0.0 })
            .collect();
        sheet_call("M-9", &texts).expect("the detail calls them")
    }

    fn connectors(sp: &BuildingSpec) -> Vec<&MepEquipment> {
        sp.mep.equipment.iter().filter(|e| by_mark(e)).collect()
    }

    #[test]
    fn the_rules_load() {
        let r = rules();
        assert!(!r.fan_kinds.is_empty() && !r.call_words.is_empty() && r.reach_ft > 0.0, "{r:?}");
        let l = r.length_ft() * 12.0;
        assert!((r.min_length_in..=r.max_length_in).contains(&l) && (3.0..=6.0).contains(&l), "{l}");
    }

    #[test]
    fn texts_that_call_flexible_duct_connectors() {
        for t in [
            "FLEXIBLE CONNECTOR",
            "FLEX CONNECTION (TYP.)",
            "Install flexible connectors to connect ducts to equipment.",
            "FLEXIBLE DUCT CONNECTOR AT UNIT",
        ] {
            assert!(calls(t), "{t}");
        }
        for t in [
            "FLEXIBLE PIPE CONNECTOR (TYP)",
            "BRAIDED FLEXIBLE CONNECTORS AT PUMPS",
            "FLEXIBLE GAS CONNECTOR",
            "FLEXIBLE DUCT",
            "FLEX HOSE CONNECTION",
            "SUPPLY AIR",
        ] {
            assert!(!calls(t), "{t}");
        }
        assert!(section_calls("AIR DUCT ACCESSORIES") && section_calls("HVAC POWER VENTILATORS") && section_calls("METAL DUCTS"));
        assert!(!section_calls("HYDRONIC PIPING") && !section_calls("DUCT INSULATION") && !section_calls("FACILITY NATURAL-GAS PIPING"));
        let c = detail_call();
        assert_eq!((c.source.as_str(), c.text.as_str()), ("M-9", "FLEXIBLE CONNECTOR"));
        assert!(
            sheet_call("M-9", &[TextItem { value: "FLEXIBLE PIPE CONNECTOR".into(), at: Vec2::new(0.0, 0.0), height: 3.0, rotation: 0.0 }]).is_none()
        );
        assert!(sheet_discipline("M") && sheet_discipline("mechanical") && !sheet_discipline("E"));
    }

    /// The finding's check: duct-to-unit joints = connectors, and no duct solid runs into a unit's
    /// (or its stand's).
    #[test]
    fn every_duct_joint_to_a_fan_unit_gets_its_connector_and_the_duct_stops_at_it() {
        let mut sp = storey();
        assert_eq!(overlaps(&sp), 3, "drawn: the FCU's supply in the unit, its return in the stand, the AHU's return in the unit");
        store_call(&mut sp, Some(&detail_call()));
        let v = connect(&mut sp);
        assert_eq!(v["joints"], json!(4), "{v}");
        assert_eq!(v["connectors"], json!(4), "{v}");
        assert_eq!((v["derived"].clone(), v["inferred"].clone()), (json!(4), json!(0)), "{v}");
        assert_eq!((v["overlaps_before"].clone(), v["overlaps_after"].clone()), (json!(3), json!(0)), "{v}");
        assert_eq!(overlaps(&sp), 0);
        assert_eq!(
            (v["ducts_cut_back"].clone(), v["ducts_carried_on"].clone(), v["risers_stood_on_connector"].clone()),
            (json!(2), json!(1), json!(1)),
            "{v}"
        );
        let c = connectors(&sp);
        assert_eq!(c.len(), 4);
        assert!(c.iter().all(|e| e.kind == KIND && e.sources.get("made").map(String::as_str) == Some("derived")), "{c:?}");
        assert!(c.iter().all(|e| e.sources.get("basis").is_some_and(|b| b.starts_with("M-9: FLEXIBLE CONNECTOR"))), "{c:?}");
        // The FCU's return: cut back from the stand's face (x 100) by the connector's 4 in.
        let ret = sp.mep.runs.get(1).expect("return");
        assert_eq!(ret.points.last().copied(), Some([96.0, 112.0]));
        assert!(
            ret.corrections.iter().any(|k| k.key == "last end" && k.design.starts_with("9.33") && k.corrected.starts_with("8.00")),
            "{:?}",
            ret.corrections
        );
        let fc = c
            .iter()
            .find(|e| {
                e.properties.get("UNIT").map(String::as_str) == Some("FCU-1") && e.properties.get("CONNECTION").map(String::as_str) == Some("side")
            })
            .expect("return connector");
        assert_eq!((fc.min, fc.max), ([96.0, 107.0], [100.0, 117.0]), "the duct's size across, 4 in along");
        assert!((fc.bottom_ft - 0.25).abs() < 1e-9 && (fc.height_ft - 8.0 / 12.0).abs() < 1e-9, "{fc:?}");
        assert_eq!(fc.properties.get("SIZE").map(String::as_str), Some("10x8"));
        // The FCU's supply stands on its connector on the unit's top.
        let sup = sp.mep.runs.first().expect("supply");
        assert!((sup.bottoms_ft.first().copied().unwrap_or(0.0) - (6.0 + 4.0 / 12.0)).abs() < 1e-9, "{sup:?}");
        assert!(sup.corrections.iter().any(|k| k.key == "bottom" && k.design == "5.50 ft"), "{:?}", sup.corrections);
        let top = c.iter().find(|e| e.properties.get("CONNECTION").map(String::as_str) == Some("top (riser)")).expect("riser connector");
        assert!(
            (top.bottom_ft - 6.0).abs() < 1e-9 && (top.height_ft - 4.0 / 12.0).abs() < 1e-9 && top.min == [107.0, 108.0] && top.max == [117.0, 116.0],
            "{top:?}"
        );
        // The AHU's supply carried on to 4 in off its face; its return cut back to 4 in below it.
        assert_eq!(sp.mep.runs.get(2).and_then(|x| x.points.last().copied()), Some([364.0, 124.0]));
        assert_eq!(sp.mep.runs.get(3).and_then(|x| x.points.last().copied()), Some([330.0, 96.0]));
        // The ceiling fan's duct and the turning supply are left as drawn.
        let drawn = storey();
        for i in 4..7 {
            assert_eq!(sp.mep.runs.get(i), drawn.mep.runs.get(i), "run {i}");
        }
        assert!(!c.iter().any(|e| e.properties.get("UNIT").map(String::as_str) == Some("EF-1")));
        assert!(c.iter().all(|e| e.tag.contains(" FLX-")), "{c:?}");
    }

    #[test]
    fn documents_silent_the_units_the_trade_always_isolates_take_them_inferred() {
        let mut sp = storey();
        let v = connect(&mut sp);
        assert_eq!((v["joints"].clone(), v["connectors"].clone(), v["inferred"].clone()), (json!(4), json!(2), json!(2)), "{v}");
        assert_eq!(v["units_documents_silent"], json!(["FCU-1"]), "{v}");
        let c = connectors(&sp);
        assert!(
            c.iter()
                .all(|e| e.properties.get("UNIT").map(String::as_str) == Some("AHU-1")
                    && e.sources.get("made").map(String::as_str) == Some("inferred")),
            "{c:?}"
        );
        assert!(c.iter().all(|e| e.sources.get("basis").is_some_and(|b| b.contains("trade practice"))), "{c:?}");
    }

    #[test]
    fn a_rebuild_lays_them_once_and_moves_no_duct_again() {
        let mut sp = storey();
        store_call(&mut sp, Some(&detail_call()));
        connect(&mut sp);
        let once = sp.clone();
        let v = connect(&mut sp);
        assert_eq!(v["connectors"], json!(4), "{v}");
        assert_eq!(
            (v["ducts_cut_back"].clone(), v["ducts_carried_on"].clone(), v["risers_stood_on_connector"].clone()),
            (json!(0), json!(0), json!(0)),
            "{v}"
        );
        assert_eq!(sp.mep.runs, once.mep.runs);
        assert_eq!(connectors(&sp).len(), 4);
        assert_eq!(sp.mep.equipment.len(), once.mep.equipment.len());
        // The call taken back: the documents' connectors go, the ducts stay where they stand.
        store_call(&mut sp, None);
        connect(&mut sp);
        assert_eq!(connectors(&sp).len(), 2);
    }

    #[test]
    fn a_duct_over_a_unit_is_joined_down_to_its_top() {
        let mut sp = storey();
        // A supply over AHU-1 ending over its middle, its bottom 2 in over the unit's top (10.5
        // ft); a return over FCU-1 (its top 6 ft) at 9 ft, its short stub's both ends over it.
        sp.mep.runs = vec![
            duct("SA", [12.0, 10.0], vec![[460.0, 124.0], [330.0, 124.0]], 10.5 + 2.0 / 12.0),
            duct("RA", [10.0, 8.0], vec![[104.0, 112.0], [116.0, 112.0]], 9.0),
        ];
        store_call(&mut sp, Some(&detail_call()));
        let v = connect(&mut sp);
        assert_eq!((v["joints"].clone(), v["connectors"].clone()), (json!(2), json!(2)), "{v}");
        assert_eq!((v["ducts_raised_over_unit"].clone(), v["drops_to_unit_built"].clone()), (json!(1), json!(1)), "{v}");
        let x = sp.mep.runs.first().expect("run");
        assert!((x.bottoms_ft.first().copied().unwrap_or(0.0) - (10.5 + 4.0 / 12.0)).abs() < 1e-9, "{x:?}");
        let c = connectors(&sp);
        assert!(c.iter().any(|e| (e.bottom_ft - 10.5).abs() < 1e-9 && e.properties.get("CONNECTION").map(String::as_str) == Some("top")), "{c:?}");
        assert!(c.iter().any(|e| (e.bottom_ft - 6.0).abs() < 1e-9 && e.properties.get("UNIT").map(String::as_str) == Some("FCU-1")), "{c:?}");
        // The return drops from its underside to the connector on FCU-1: one riser, inferred.
        let drops: Vec<&MepRun> = sp.mep.runs.iter().filter(|x| x.basis.starts_with(MARK)).collect();
        assert_eq!(drops.len(), 1, "{drops:?}");
        let d = drops.first().expect("drop");
        assert!(
            d.top_ft.is_some_and(|t| (t - 9.0).abs() < 1e-9) && (d.bottoms_ft.first().copied().unwrap_or(0.0) - (6.0 + 4.0 / 12.0)).abs() < 1e-9,
            "{d:?}"
        );
        assert_eq!((d.made, d.system.as_str(), d.size_in), (Made::Inferred, "RA", [10.0, 8.0]));
        assert_eq!(overlaps(&sp), 0);
        // Built again: the same connectors and drop, once.
        let once = sp.clone();
        connect(&mut sp);
        assert_eq!(sp.mep.runs, once.mep.runs);
        assert_eq!(connectors(&sp).len(), 2);
    }

    /// A small direct-drive exhaust fan (a ceiling cabinet fan by its airflow, its row naming no
    /// mounting) takes its duct straight; a large one gets its connector.
    #[test]
    fn small_exhaust_fans_take_their_duct_straight() {
        let mut sp = storey();
        let mut small = unit("EF-2", "exhaust_fan", [600.0, 100.0], [612.0, 112.0], 8.0, 0.75);
        small.properties.insert("CFM".into(), "75".into());
        let mut big = unit("EF-3", "exhaust_fan", [700.0, 100.0], [730.0, 130.0], 8.0, 2.0);
        big.properties.insert("CFM".into(), "2,400".into());
        sp.mep.equipment = vec![small, big];
        sp.mep.runs = vec![
            duct("EA", [6.0, 0.0], vec![[660.0, 106.0], [606.0, 106.0]], 8.1),
            duct("EA", [12.0, 12.0], vec![[800.0, 115.0], [715.0, 115.0]], 8.5),
        ];
        store_call(&mut sp, Some(&detail_call()));
        let v = connect(&mut sp);
        assert_eq!((v["units"].clone(), v["joints"].clone(), v["connectors"].clone()), (json!(1), json!(1), json!(1)), "{v}");
        assert!(connectors(&sp).iter().all(|e| e.properties.get("UNIT").map(String::as_str) == Some("EF-3")));
        assert_eq!(sp.mep.runs.first().map(|x| x.points.clone()), Some(vec![[660.0, 106.0], [606.0, 106.0]]), "the small fan's duct as drawn");
        assert_eq!(sp.mep.runs.get(1).and_then(|x| x.points.last().copied()), Some([734.0, 115.0]), "4 in off the fan's face at 730");
    }

    /// A unit the build gave only the plans' generic duct layer takes the supply ending at it; a
    /// duct ending at a grille beside the unit feeds the grille.
    #[test]
    fn a_unit_named_by_the_generic_duct_layer_takes_any_duct_and_a_grille_end_is_none() {
        let mut sp = storey();
        sp.mep.systems.push(MepSystem { duct_type: None, ..system("M-DUCT", DuctType::Other) });
        let mut ahu = unit("AHU-1", "ahu", [300.0, 100.0], [360.0, 148.0], 8.0, 2.5);
        ahu.systems = vec!["M-DUCT".into()];
        sp.mep.equipment = vec![ahu];
        sp.mep.runs = vec![
            duct("SA", [12.0, 10.0], vec![[460.0, 124.0], [366.0, 124.0]], 8.5),
            duct("RA", [12.0, 10.0], vec![[330.0, 40.0], [330.0, 94.0]], 8.25),
        ];
        sp.mep.terminals = vec![
            serde_json::from_value(
                json!({"system": "RA", "level": "L1", "at": [330.0, 92.0], "size_in": [12.0, 12.0], "bottom_ft": 9.0, "terminal_kind": "grille"}),
            )
            .expect("terminal"),
        ];
        let v = connect(&mut sp);
        assert_eq!((v["joints"].clone(), v["connectors"].clone()), (json!(1), json!(1)), "{v}");
        assert!(connectors(&sp).iter().all(|e| e.systems == vec!["SA".to_string()]), "{:?}", connectors(&sp));
        assert_eq!(sp.mep.runs.get(1).map(|x| x.points.clone()), Some(vec![[330.0, 40.0], [330.0, 94.0]]), "the grille's duct as drawn");
    }

    /// A duct drawn 2 ft short pointing at a unit is drawn to it (carried on); one ending 2 ft 6 in
    /// off it running past is not. An exhaust duct beside a fan coil passes it; one ending at its
    /// own riser beside an exhaust fan joins the riser.
    #[test]
    fn ducts_drawn_toward_a_unit_are_carried_on_to_it_and_passing_ones_are_not() {
        let mut sp = storey();
        let mut ef = unit("EF-9", "exhaust_fan", [600.0, 100.0], [630.0, 130.0], 8.0, 2.0);
        ef.properties.insert("CFM".into(), "2000".into());
        sp.mep.equipment = vec![
            unit("AHU-1", "ahu", [300.0, 100.0], [360.0, 148.0], 8.0, 2.5),
            unit("FCU-9", "fan_coil_unit", [500.0, 100.0], [524.0, 124.0], 0.0, 4.0),
            ef,
        ];
        sp.mep.runs = vec![
            // At AHU-1: a supply 2 ft short pointing at it; a return over it, 2 ft short; a
            // supply ending 2 ft 6 in below it running past.
            duct("SA", [12.0, 10.0], vec![[460.0, 124.0], [384.0, 124.0]], 8.5),
            duct("RA", [10.0, 10.0], vec![[330.0, 20.0], [330.0, 76.0]], 11.0),
            duct("SA", [12.0, 10.0], vec![[200.0, 70.0], [300.0, 70.0]], 8.5),
            // An exhaust duct into FCU-9's side.
            duct("EA", [6.0, 0.0], vec![[450.0, 112.0], [510.0, 112.0]], 1.0),
            // An exhaust duct ending 10 in off EF-9 at its riser.
            duct("EA", [8.0, 8.0], vec![[700.0, 115.0], [640.0, 115.0]], 8.5),
            riser("EA", [8.0, 8.0], [640.0, 115.0], 8.5, 30.0),
            // A supply over the unit's height ending 6 in beside it, running along it.
            duct("SA", [12.0, 10.0], vec![[250.0, 154.0], [320.0, 154.0]], 11.0),
        ];
        store_call(&mut sp, Some(&detail_call()));
        let v = connect(&mut sp);
        assert_eq!((v["joints"].clone(), v["connectors"].clone(), v["ducts_carried_on"].clone()), (json!(3), json!(3), json!(3)), "{v}");
        assert_eq!(sp.mep.runs.first().and_then(|x| x.points.last().copied()), Some([364.0, 124.0]), "carried on to 4 in off the face");
        // The return over the unit carried on until its drop stands on it (5 in in from its edge).
        assert_eq!(sp.mep.runs.get(1).and_then(|x| x.points.last().copied()), Some([330.0, 105.0]));
        let drops: Vec<&MepRun> = sp.mep.runs.iter().filter(|x| x.basis.starts_with(MARK)).collect();
        assert_eq!(drops.iter().map(|x| x.points.clone()).collect::<Vec<_>>(), vec![vec![[330.0, 105.0]], vec![[320.0, 142.0]]], "{drops:?}");
        // The supply beside the unit runs on over it to its drop, the drop standing on the unit
        // (its half size in from the unit's edge).
        let beside = sp.mep.runs.get(6).expect("beside");
        assert_eq!((beside.points.clone(), beside.bottoms_ft.clone()), (vec![[250.0, 154.0], [320.0, 154.0], [320.0, 142.0]], vec![11.0, 11.0]));
        assert!(beside.corrections.iter().any(|k| k.key == "last end"), "{:?}", beside.corrections);
        let c = connectors(&sp);
        assert!(c.iter().all(|e| e.properties.get("UNIT").map(String::as_str) == Some("AHU-1")), "{c:?}");
        assert_eq!(sp.mep.runs.get(2).map(|x| x.points.clone()), Some(vec![[200.0, 70.0], [300.0, 70.0]]));
        assert_eq!(sp.mep.runs.get(3).map(|x| x.points.clone()), Some(vec![[450.0, 112.0], [510.0, 112.0]]));
        assert_eq!(sp.mep.runs.get(4).map(|x| x.points.clone()), Some(vec![[700.0, 115.0], [640.0, 115.0]]));
    }

    /// The connectors reach the model and the takeoff: a mechanical equipment line each, derived.
    #[test]
    fn the_takeoff_lists_each_connector() {
        let mut sp = storey();
        store_call(&mut sp, Some(&detail_call()));
        connect(&mut sp);
        let mut s = crate::Session::empty();
        s.open_drawing(cadaddy_doc::Drawing::new_imperial(), "Flexible connectors", None);
        s.execute("bspec.set", &json!({"replace": true, "spec": serde_json::from_str::<Value>(&sp.to_json()).expect("json")})).expect("spec");
        s.execute("model.build", &json!({"route": false})).expect("build");
        let bom = s.execute("bim.bom", &json!({"group_by": "trade"})).expect("bom");
        let lines: Vec<&Value> = bom["lines"]
            .as_array()
            .map(|a| a.iter().filter(|l| l["category"] == "equipment" && l["item"].as_str().is_some_and(|i| i.contains(KIND))).collect())
            .unwrap_or_default();
        assert_eq!(lines.iter().map(|l| l["net"].as_f64().unwrap_or(0.0)).sum::<f64>(), 4.0, "{bom}");
        assert!(lines.iter().all(|l| l["trade"] == "mechanical" && l["made"] == "derived"), "{lines:?}");
    }

    #[test]
    fn hostile_numbers_build_nothing_and_never_panic() {
        let mut sp = storey();
        store_call(&mut sp, Some(&detail_call()));
        if let Some(x) = sp.mep.runs.get_mut(1) {
            x.points = vec![[f64::NAN, 1.0], [f64::INFINITY, 2.0]];
        }
        if let Some(e) = sp.mep.equipment.get_mut(2) {
            e.min = [f64::NAN, 0.0];
        }
        sp.units_per_foot = f64::NAN;
        let v = connect(&mut sp);
        assert!(v["connectors"].as_u64().is_some(), "{v}");
    }
}
