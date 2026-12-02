//! One run at a time on a routed model (Q6687): `conduit.reroute_run` lays ONE routed run again
//! (named by its id, a piece of it, a device on it, its circuit, or a point near it) through
//! given waypoints, along a given path, or by itself inside the building's outline;
//! `conduit.add_run` adds one feeder or branch link between two named pieces of equipment;
//! `conduit.runs` lists the runs with how far each leaves the building's outline;
//! `conduit.run_edits` lists the edits and takes one back.
//!
//! - **Every other run stays as it is.** Only the named run's points change in the stored spec;
//!   the pieces are cut again from the spec as it stands ([`super::cut_pieces`]), so each other
//!   run's pieces come out where they were, a leg whose sticks were erased by hand left out
//!   (Q6926). No other run is routed again.
//! - **The run keeps its circuit, size and conductors.** Its id (the circuit it carries), its
//!   raceway size and size source, its system and level stay; its ends (the boxes, the gear) stay
//!   where they are, with the drops at them; only its travel between them is laid again. Its
//!   pieces, wire, supports and box fill follow from cutting it again.
//! - **Nothing changes silently.** The run's path as routed is kept beside the one laid as a
//!   correction (`route`: the design length and bends, the installed ones, the reason, the edit
//!   and who made it); an added run carries its provenance (inferred) and its basis.
//! - **Edits are replayed.** Each edit is kept in the drawing (`route/run-edits.json`) and laid
//!   again after every routing (`conduit.reroute`, `model.build`): found again by its system,
//!   level, circuit and ends, or listed as orphaned (its run's ends moved: the device or the
//!   gear moved since), never misapplied. A feeder's run lives in the spec itself (the feeders'
//!   routing keeps a run while it lands on its gear).
//! - **The outline.** A point is inside the building where the storey's exterior walls (the
//!   spec's `shells`) stand on all four sides of it; a run leaves the outline by the farthest
//!   any of its travel goes from the nearest exterior wall. A storey with no shells has no check.

use cadaddy_mepfix::key;
use std::collections::BTreeSet;

use cadaddy_doc::{Drawing, Handle};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::tags::ElementTag;
use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment, MepRun, RunCorrection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{CommandSpec, bad, bool_param};
use super::{BRANCH_SYSTEM, Routed, fa, lv};
use crate::{Result, Session};

/// Where the edits are kept among the drawing's embedded files.
pub(crate) const EDITS_FILE: &str = "route/run-edits.json";
/// Most edits kept, waypoints or path points one edit takes, runs listed (hostile input).
const MAX_EDITS: usize = 10_000;
const MAX_POINTS: usize = 500;
const MAX_LIST: usize = 5_000;
const MAX_TEXT: usize = 200;
/// Largest coordinate a waypoint may have (drawing units), and the highest travel (feet).
const MAX_COORD: f64 = 1.0e8;
const MAX_BOTTOM_FT: f64 = 200.0;
/// A run's travel is looked at every this many feet for the outline check.
const SAMPLE_FT: f64 = 0.5;
/// An edit finds its run again by its ends within this, feet.
const MATCH_FT: f64 = 0.5;
/// Two points closer than this are one, feet.
const SAME_FT: f64 = 1.0 / 96.0;
/// Most outline checks one shape choice makes (each a sample of a candidate).
const MAX_SAMPLES: usize = 200_000;
/// Most points a laid run may have.
const MAX_PATH: usize = 20_000;

/// One run laid by hand: re-routed (`reroute`) or added (`add`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct RunEdit {
    /// `RR-1`, in the order made.
    pub id: String,
    /// `reroute` or `add`.
    pub op: String,
    /// The run's id when the edit was made.
    #[serde(default)]
    pub run: String,
    /// What the run carries: its circuit's tag (the run id before `#`), a feeder run's feeder.
    #[serde(default)]
    pub circuit: String,
    pub system: String,
    pub level: String,
    /// `reroute`: the run's first and last plan points (where its boxes or gear are).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<[f64; 2]>,
    /// The run's path as laid by the edit (plan points, the spec's frame) and each segment's
    /// bottom (feet over the floor).
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    pub bottoms_ft: Vec<f64>,
    /// `add`: the run added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<MepRun>,
    /// The waypoints or path it was given (`through`, `path`; none: laid by itself).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
    #[serde(default)]
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// The edits kept in the drawing.
pub(crate) fn edits(d: &Drawing) -> Vec<RunEdit> {
    d.embedded.get(EDITS_FILE).and_then(|b| serde_json::from_slice::<Vec<RunEdit>>(b).ok()).unwrap_or_default().into_iter().take(MAX_EDITS).collect()
}

fn store_edits(d: &mut Drawing, list: &[RunEdit]) {
    if list.is_empty() {
        d.embedded.remove(EDITS_FILE);
        return;
    }
    if let Ok(b) = serde_json::to_vec(list) {
        d.embedded.insert(EDITS_FILE.into(), std::sync::Arc::new(b));
    }
}

fn upf(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// What a run carries: a feeder run's feeder (its source sheet names it), else its circuit's tag
/// (its id before `#`).
pub(crate) fn carried(r: &MepRun) -> String {
    if super::super::ugplan::is_feeder_run(r) {
        return r.source_sheet.clone();
    }
    r.id.split_once('#').map_or(r.id.as_str(), |(k, _)| k).to_string()
}

/// Whether the run lives in the spec itself (a feeder's): a routing doesn't lay it again.
fn in_spec(r: &MepRun) -> bool {
    super::super::ugplan::is_feeder_run(r)
}

/// Whether an edit's run is a feeder's (it lives in the spec).
fn edit_in_spec(e: &RunEdit) -> bool {
    e.system == super::super::gearbuild::FEEDER_SYSTEM || (e.system == super::super::ugplan::E_UG && e.circuit.starts_with("feeder "))
}

/// Whether the run is one the routing lays (a branch, a low-voltage pathway, a fire alarm cable)
/// or a feeder's.
fn editable(r: &MepRun) -> bool {
    r.system == BRANCH_SYSTEM || r.system == lv::LV_SYSTEM || fa::is_system(&r.system) || in_spec(r)
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn ends_of(r: &MepRun) -> Option<([f64; 2], [f64; 2])> {
    Some((*r.points.first()?, *r.points.last()?))
}

/// Whether the run's ends are `ends` (either way round), within `tol`.
fn ends_match(r: &MepRun, ends: &[[f64; 2]], tol: f64) -> bool {
    let (Some((a, b)), [p, q]) = (ends_of(r), ends) else { return false };
    (dist(a, *p) <= tol && dist(b, *q) <= tol) || (dist(a, *q) <= tol && dist(b, *p) <= tol)
}

/// The run an edit names among `runs`: its system, level and circuit, its ends where it was made;
/// the run of the edit's id first.
fn find(runs: &[MepRun], e: &RunEdit, upf: f64) -> Option<usize> {
    let tol = MATCH_FT * upf;
    let fits =
        |r: &MepRun| r.system == e.system && r.level.trim().eq_ignore_ascii_case(e.level.trim()) && r.top_ft.is_none() && carried(r) == e.circuit;
    let mut best: Option<usize> = None;
    for (i, r) in runs.iter().enumerate().take(super::MAX_RUNS) {
        if !fits(r) || !ends_match(r, &e.ends, tol) {
            continue;
        }
        if r.id == e.run {
            return Some(i);
        }
        best = best.or(Some(i));
    }
    best
}

/// A path's plan length, feet, and its bends.
fn shape_text(pts: &[[f64; 2]], upf: f64) -> String {
    let plan: f64 = pts.windows(2).map(|w| if let [a, b] = w { dist(*a, *b) } else { 0.0 }).sum::<f64>() / upf;
    let bends = bends(pts, upf);
    format!("{plan:.1} ft in plan, {bends} bend(s)")
}

/// The changes of direction along a plan path (zero-length steps skipped).
fn bends(pts: &[[f64; 2]], upf: f64) -> usize {
    let eps = SAME_FT * upf;
    let mut dirs: Vec<[f64; 2]> = Vec::new();
    for w in pts.windows(2) {
        let [a, b] = w else { continue };
        let l = dist(*a, *b);
        if l > eps {
            dirs.push([(b[0] - a[0]) / l, (b[1] - a[1]) / l]);
        }
    }
    dirs.windows(2).filter(|w| if let [u, v] = w { (u[0] * v[0] + u[1] * v[1]) < 0.999 } else { false }).count()
}

fn rule_of(e: &RunEdit) -> String {
    format!("run edit {} ({})", e.id, if e.by.is_empty() { "user" } else { e.by.as_str() })
}

fn reason_of(e: &RunEdit) -> String {
    if e.reason.trim().is_empty() {
        let how = if e.how.is_empty() { "laid inside the building's outline".to_string() } else { e.how.clone() };
        format!("{} by {}: {how}", e.op, if e.by.is_empty() { "user" } else { e.by.as_str() })
    } else {
        e.reason.clone()
    }
}

/// The edit laid on its run: its path, the run's routed path kept beside it as the design.
fn lay(r: &mut MepRun, e: &RunEdit, upf: f64) {
    let design = shape_text(&r.points, upf);
    r.points = e.points.clone();
    r.bottoms_ft = e.bottoms_ft.clone();
    r.edited_by = if e.by.is_empty() { "user".into() } else { e.by.clone() };
    let corrected = shape_text(&r.points, upf);
    let (reason, rule) = (reason_of(e), rule_of(e));
    match r.corrections.iter_mut().find(|c| c.key == "route") {
        Some(c) => {
            c.corrected = corrected;
            c.reason = reason;
            c.rule = rule;
        }
        None => r.corrections.push(RunCorrection { key: "route".into(), design, corrected, reason, rule }),
    }
}

/// Lay the drawing's edits again over a routing's runs (in the order made): each re-routed run
/// found again takes its path; each added branch link not there is added. The report's
/// `run_edits` says what each did.
pub(crate) fn replay(d: &Drawing, sp: &BuildingSpec, routed: &mut Routed) {
    let list = edits(d);
    if list.is_empty() {
        return;
    }
    let upf = upf(sp);
    let mut rows = Vec::new();
    let (mut applied, mut orphaned, mut kept) = (0usize, 0usize, 0usize);
    for e in &list {
        let status = match e.op.as_str() {
            "add" => match &e.added {
                Some(r) if in_spec(r) => {
                    kept += 1;
                    "in the spec"
                }
                Some(r) => {
                    if !routed.runs.iter().any(|x| x.id == r.id) && routed.runs.len() < super::MAX_RUNS {
                        routed.runs.push(r.clone());
                    }
                    applied += 1;
                    "applied"
                }
                None => {
                    orphaned += 1;
                    "orphaned"
                }
            },
            _ if edit_in_spec(e) => {
                kept += 1;
                "in the spec"
            }
            _ => match find(&routed.runs, e, upf) {
                Some(i) => {
                    if let Some(r) = routed.runs.get_mut(i) {
                        lay(r, e, upf);
                    }
                    applied += 1;
                    "applied"
                }
                None => {
                    orphaned += 1;
                    "orphaned"
                }
            },
        };
        if rows.len() < MAX_LIST {
            let why = if status == "orphaned" {
                "no run of its circuit ends where it did: its device or gear moved since (conduit.run_edits lists it; conduit.reroute_run lays the run again)"
            } else {
                ""
            };
            rows.push(json!({"edit": e.id, "op": e.op, "run": e.run, key::CIRCUIT: e.circuit, key::LEVEL: e.level, "status": status, "why": why}));
        }
    }
    if let Some(o) = routed.report.as_object_mut() {
        o.insert("run_edits".into(), json!({"applied": applied, "orphaned": orphaned, "in_spec": kept, "list": rows}));
    } else {
        routed.report = json!({"run_edits": {"applied": applied, "orphaned": orphaned, "in_spec": kept, "list": rows}});
    }
}

// ─── The building's outline ─────────────────────────────────────────────────

/// A storey's exterior walls' boxes (the spec's shells), each `[x0, y0, x1, y1]` ordered.
pub(crate) fn walls(sp: &BuildingSpec, level: &str) -> Vec<[f64; 4]> {
    sp.shells
        .iter()
        .find(|(l, _)| l.trim().eq_ignore_ascii_case(level.trim()))
        .map(|(_, b)| {
            b.iter()
                .filter(|b| b.iter().all(|v| v.is_finite()))
                .take(super::MAX_RUNS)
                .map(|b| [b[0].min(b[2]), b[1].min(b[3]), b[0].max(b[2]), b[1].max(b[3])])
                .collect()
        })
        .unwrap_or_default()
}

/// How far `p` is outside the outline the walls make (0: inside, or in a wall): inside where a
/// wall stands on each of its four sides.
fn outside_by(walls: &[[f64; 4]], p: [f64; 2]) -> f64 {
    if walls.is_empty() {
        return 0.0;
    }
    let (x, y) = (p[0], p[1]);
    let spans_y = |b: &[f64; 4]| y >= b[1] && y <= b[3];
    let spans_x = |b: &[f64; 4]| x >= b[0] && x <= b[2];
    let left = walls.iter().any(|b| spans_y(b) && b[0] <= x);
    let right = walls.iter().any(|b| spans_y(b) && b[2] >= x);
    let below = walls.iter().any(|b| spans_x(b) && b[1] <= y);
    let above = walls.iter().any(|b| spans_x(b) && b[3] >= y);
    if left && right && below && above {
        return 0.0;
    }
    walls
        .iter()
        .map(|b| {
            let dx = (b[0] - x).max(0.0).max(x - b[2]);
            let dy = (b[1] - y).max(0.0).max(y - b[3]);
            dx.hypot(dy)
        })
        .fold(f64::INFINITY, f64::min)
}

/// How far a plan path leaves the outline: the farthest (feet) and how long it is outside (feet).
fn path_outside(walls: &[[f64; 4]], pts: &[[f64; 2]], upf: f64, budget: &mut usize) -> (f64, f64) {
    if walls.is_empty() {
        return (0.0, 0.0);
    }
    let step = SAMPLE_FT * upf;
    let (mut far, mut len) = (0.0f64, 0.0f64);
    for w in pts.windows(2) {
        let [a, b] = w else { continue };
        let l = dist(*a, *b);
        let n = ((l / step).ceil() as usize).clamp(1, 10_000);
        for k in 0..=n {
            if *budget == 0 {
                return (far / upf, len / upf);
            }
            *budget -= 1;
            let t = k as f64 / n as f64;
            let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let o = outside_by(walls, q);
            if o > 0.0 {
                far = far.max(o);
                if k < n {
                    len += l / n as f64;
                }
            }
        }
    }
    (far / upf, len / upf)
}

/// How far the run's travel leaves its storey's outline: (farthest, length outside), feet.
pub(crate) fn run_outside(sp: &BuildingSpec, r: &MepRun) -> (f64, f64) {
    if r.top_ft.is_some() {
        return (0.0, 0.0);
    }
    let w = walls(sp, &r.level);
    let mut budget = MAX_SAMPLES;
    path_outside(&w, &r.points, upf(sp), &mut budget)
}

// ─── Laying the travel ──────────────────────────────────────────────────────

/// The square joins from `a` to `b`: straight where they line up, else the two L's.
fn joins(a: [f64; 2], b: [f64; 2], eps: f64) -> Vec<Vec<[f64; 2]>> {
    if (a[0] - b[0]).abs() <= eps || (a[1] - b[1]).abs() <= eps {
        return vec![vec![a, b]];
    }
    vec![vec![a, [b[0], a[1]], b], vec![a, [a[0], b[1]], b]]
}

/// The path from the first of `stops` to the last through each between, square (each step along
/// the plan's axes); of the two L's of a step the one that stays inside the outline (the least
/// outside, then the one going on the way the path went).
fn square_through(stops: &[[f64; 2]], walls: &[[f64; 4]], upf: f64) -> Vec<[f64; 2]> {
    let eps = SAME_FT * upf;
    let mut out: Vec<[f64; 2]> = stops.first().copied().into_iter().collect();
    let mut budget = MAX_SAMPLES;
    for w in stops.windows(2) {
        let [a, b] = w else { continue };
        let options = joins(*a, *b, eps);
        let last_dir = out.len().checked_sub(2).and_then(|i| Some((*out.get(i)?, *out.get(i + 1)?)));
        let goes_on = |o: &Vec<[f64; 2]>| -> bool {
            let (Some((p, q)), Some(n)) = (last_dir, o.get(1)) else { return false };
            let along_x = (q[1] - p[1]).abs() <= eps;
            if along_x { (n[1] - a[1]).abs() <= eps } else { (n[0] - a[0]).abs() <= eps }
        };
        let pick = options
            .iter()
            .map(|o| (path_outside(walls, o, upf, &mut budget).1, !goes_on(o), o))
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
            .map(|(_, _, o)| o.clone())
            .unwrap_or_else(|| vec![*a, *b]);
        out.extend(pick.into_iter().skip(1));
    }
    tidy(out, eps)
}

/// The path from `a` to `b` laid by itself: of the square shapes (the two L's, and the Z's
/// turning at a quarter, half and three quarters of the way) the one least outside the outline,
/// then with the fewest bends, then the shortest.
fn square_auto(a: [f64; 2], b: [f64; 2], walls: &[[f64; 4]], upf: f64) -> Vec<[f64; 2]> {
    let eps = SAME_FT * upf;
    let mut options = joins(a, b, eps);
    if options.len() > 1 {
        for t in [0.25, 0.5, 0.75] {
            let x = a[0] + (b[0] - a[0]) * t;
            let y = a[1] + (b[1] - a[1]) * t;
            options.push(vec![a, [x, a[1]], [x, b[1]], b]);
            options.push(vec![a, [a[0], y], [b[0], y], b]);
        }
    }
    let mut budget = MAX_SAMPLES;
    let len = |o: &Vec<[f64; 2]>| o.windows(2).map(|w| if let [p, q] = w { dist(*p, *q) } else { 0.0 }).sum::<f64>();
    options
        .into_iter()
        .map(|o| (path_outside(walls, &o, upf, &mut budget).1, bends(&o, upf), len(&o), o))
        .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.total_cmp(&y.2)))
        .map_or_else(|| vec![a, b], |(_, _, _, o)| tidy(o, eps))
}

/// Repeated points (within `eps`) one, and a point straight between its neighbours gone.
fn tidy(pts: Vec<[f64; 2]>, eps: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_some_and(|l| dist(*l, p) <= eps) {
            continue;
        }
        if out.len() >= 2
            && let (Some(a), Some(b)) = (out.get(out.len() - 2).copied(), out.last().copied())
        {
            let cross = (b[0] - a[0]) * (p[1] - b[1]) - (b[1] - a[1]) * (p[0] - b[0]);
            let dot = (b[0] - a[0]) * (p[0] - b[0]) + (b[1] - a[1]) * (p[1] - b[1]);
            if cross.abs() <= eps * dist(a, p).max(eps) && dot >= 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// A run's travel: the first and the last segment with length in plan (its ends' drops and jogs
/// before and after are kept), by index.
fn travel(r: &MepRun, upf: f64) -> Option<(usize, usize)> {
    let eps = SAME_FT * upf;
    let moving: Vec<usize> =
        r.points.windows(2).enumerate().filter(|(_, w)| if let [a, b] = w { dist(*a, *b) > eps } else { false }).map(|(i, _)| i).collect();
    Some((*moving.first()?, *moving.last()?))
}

/// The travel's height: the bottom of its longest segment, feet.
fn travel_bottom(r: &MepRun, k0: usize, k1: usize) -> f64 {
    let mut best = (f64::NEG_INFINITY, r.bottoms_ft.get(k0).copied().unwrap_or(0.0));
    for i in k0..=k1 {
        let (Some(a), Some(b)) = (r.points.get(i), r.points.get(i + 1)) else { continue };
        let l = dist(*a, *b);
        if l > best.0 {
            best = (l, r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0));
        }
    }
    best.1
}

/// How the travel is laid.
#[derive(Clone, Debug)]
enum How {
    /// Square through these waypoints.
    Through(Vec<[f64; 2]>),
    /// Along these points as given.
    Path(Vec<[f64; 2]>),
    /// By itself, inside the outline.
    Auto,
}

impl How {
    fn text(&self) -> String {
        let pts = |v: &[[f64; 2]]| v.iter().map(|p| format!("[{:.2}, {:.2}]", p[0], p[1])).collect::<Vec<_>>().join(", ");
        match self {
            How::Through(v) => format!("through {}", pts(v)),
            How::Path(v) => format!("along {}", pts(v)),
            How::Auto => String::new(),
        }
    }
}

/// The travel from `p` to `q` laid as asked.
fn lay_travel(p: [f64; 2], q: [f64; 2], how: &How, walls: &[[f64; 4]], upf: f64) -> Vec<[f64; 2]> {
    let eps = SAME_FT * upf;
    match how {
        How::Through(w) => {
            let mut stops = vec![p];
            stops.extend(w.iter().copied());
            stops.push(q);
            square_through(&stops, walls, upf)
        }
        How::Path(w) => {
            let mut pts = vec![p];
            pts.extend(w.iter().copied());
            pts.push(q);
            tidy(pts, eps)
        }
        How::Auto => square_auto(p, q, walls, upf),
    }
}

/// The run's points and bottoms with its travel laid again (its ends' drops kept), at `bottom`
/// (feet; default the travel's own).
fn relaid(r: &MepRun, how: &How, bottom: Option<f64>, walls: &[[f64; 4]], upf: f64) -> std::result::Result<(Vec<[f64; 2]>, Vec<f64>), String> {
    if r.top_ft.is_some() {
        return Err("it is a riser (one plan point, straight up): nothing to lay in plan".into());
    }
    let Some((k0, k1)) = travel(r, upf) else { return Err("it has no travel in plan (its points are one spot)".into()) };
    let (Some(p), Some(q)) = (r.points.get(k0).copied(), r.points.get(k1 + 1).copied()) else {
        return Err("its points and bottoms disagree".into());
    };
    let h0 = travel_bottom(r, k0, k1);
    let h = bottom.unwrap_or(h0);
    // A step in place at the travel's height (the corner where the drop meets it) goes to the
    // new height with the travel.
    let eps = SAME_FT * upf;
    let bottom_of = |i: usize| {
        let b = r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(h);
        let in_place = match (r.points.get(i), r.points.get(i + 1)) {
            (Some(a), Some(c)) => dist(*a, *c) <= eps,
            _ => true,
        };
        if in_place && (b - h0).abs() <= 1e-9 { h } else { b }
    };
    let mid = lay_travel(p, q, how, walls, upf);
    let mut pts: Vec<[f64; 2]> = r.points.iter().take(k0).copied().collect();
    let mut bot: Vec<f64> = (0..k0).map(bottom_of).collect();
    let m = mid.len();
    pts.extend(mid);
    bot.extend(std::iter::repeat_n(h, m.saturating_sub(1)));
    for i in k1 + 1..r.points.len() {
        if i > k1 + 1 {
            pts.extend(r.points.get(i).copied());
        }
        bot.push(bottom_of(i));
    }
    // One bottom per point (the last one's for the point after the last segment).
    bot.truncate(pts.len());
    while bot.len() < pts.len() {
        bot.push(bot.last().copied().unwrap_or(h));
    }
    if pts.len() > MAX_PATH {
        return Err("the path has too many points".into());
    }
    Ok((pts, bot))
}

// ─── Parameters ─────────────────────────────────────────────────────────────

fn text(cmd: &str, p: &Value, key: &str) -> Result<Option<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) => Ok(Some(t.trim().chars().take(MAX_TEXT).collect())),
        Some(_) => Err(bad(cmd, format!("`{key}` must be text"))),
    }
}

fn by_param(cmd: &str, p: &Value) -> Result<String> {
    match text(cmd, p, "by")?.as_deref() {
        None | Some("") | Some("user") => Ok("user".into()),
        Some("agent") => Ok("agent".into()),
        Some(_) => Err(bad(cmd, "`by` is user or agent")),
    }
}

fn points(cmd: &str, p: &Value, key: &str) -> Result<Option<Vec<[f64; 2]>>> {
    let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let a = v.as_array().ok_or_else(|| bad(cmd, format!("`{key}` must be a list of [x, y] points")))?;
    if a.len() > MAX_POINTS {
        return Err(bad(cmd, format!("`{key}` takes at most {MAX_POINTS} points")));
    }
    a.iter()
        .map(|q| {
            super::super::point_value(q)
                .filter(|q| q.x.abs() <= MAX_COORD && q.y.abs() <= MAX_COORD)
                .map(|q| [q.x, q.y])
                .ok_or_else(|| bad(cmd, format!("each point of `{key}` must be [x, y] (finite drawing units)")))
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

fn feet(cmd: &str, p: &Value, key: &str, max: f64) -> Result<Option<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let f = v
                .as_f64()
                .filter(|f| f.is_finite() && f.abs() <= max)
                .ok_or_else(|| bad(cmd, format!("`{key}` must be feet (a number up to {max})")))?;
            Ok(Some(f))
        }
    }
}

fn how(cmd: &str, p: &Value) -> Result<How> {
    match (points(cmd, p, "through")?, points(cmd, p, "path")?) {
        (Some(_), Some(_)) => Err(bad(cmd, "give `through` (waypoints, joined square) or `path` (points as given), not both")),
        (Some(w), None) => Ok(How::Through(w)),
        (None, Some(w)) => Ok(How::Path(w)),
        (None, None) => Ok(How::Auto),
    }
}

/// The spec as the last routing stored it. A model built without its routing stored (a plain
/// `model.build` keeps the routed runs in its pieces only): routed as the build routed it and
/// stored, said in the reply (`routing_stored`).
fn routed_spec(s: &mut Session, cmd: &str) -> Result<(BuildingSpec, bool)> {
    let (sp, stored) = super::super::bspec::current(s, cmd)?;
    if !stored {
        return Err(bad(cmd, "the drawing has no building spec: model.build first"));
    }
    if sp.mep.runs.iter().any(|r| editable(r) && !in_spec(r)) || !super::enabled(s.doc()?) {
        return Ok((sp, false));
    }
    let d = s.doc()?;
    let mut v = super::unrouted(d, &sp);
    let routed = super::route(d, &v);
    if routed.runs.is_empty() {
        return Ok((sp, false));
    }
    let replaced = super::apply(&mut v, &routed);
    let d = s.doc_mut()?;
    super::store_report(d, &routed.report);
    super::store_cable(d, &routed);
    super::store_base(d, &replaced);
    d.building_spec = Some(v.to_json()).into();
    Ok((v, true))
}

/// The run a command names (module doc): `run` (its id), `handle` (a piece of it, or a device on
/// it), `circuit` (its label or tag; one run of it, else `at` or `outside` picks), `at` (the
/// nearest run), with `level` and `system` narrowing.
fn target(cmd: &str, s: &Session, sp: &BuildingSpec, p: &Value) -> Result<usize> {
    let level = text(cmd, p, key::LEVEL)?;
    let system = text(cmd, p, key::SYSTEM)?;
    let at = super::super::point_param(p, "at").map(|q| [q.x, q.y]);
    let on = |r: &MepRun| {
        editable(r)
            && r.top_ft.is_none()
            && level.as_deref().is_none_or(|l| r.level.trim().eq_ignore_ascii_case(l))
            && system.as_deref().is_none_or(|y| r.system.eq_ignore_ascii_case(y))
    };
    let runs = &sp.mep.runs;
    if let Some(id) = text(cmd, p, "run")? {
        return runs
            .iter()
            .position(|r| r.id == id && on(r))
            .ok_or_else(|| bad(cmd, format!("no routed run `{id}` (conduit.runs lists them; a riser has nothing to lay in plan)")));
    }
    let mut circuit = text(cmd, p, key::CIRCUIT)?;
    let mut near = at;
    if let Some(h) = text(cmd, p, "handle")? {
        let hd = Handle::parse_hex(h.trim()).ok_or_else(|| bad(cmd, "`handle` must be a hex handle"))?;
        let d = s.doc()?;
        let e = d.model.get(hd).ok_or_else(|| bad(cmd, format!("no element {h}")))?;
        let off = super::super::bspec::stacked_by(e);
        if let Some(base) = super::super::bimlook::made_tag(e, key::MEPID).map(|id| id.rsplit_once('/').map_or(id, |(b, _)| b)) {
            let hit = runs
                .iter()
                .enumerate()
                .filter(|(_, r)| on(r))
                .filter(|(_, r)| base.starts_with(super::super::mep::run_base(r).as_str()))
                .max_by_key(|(_, r)| super::super::mep::run_base(r).len())
                .map(|(i, _)| i);
            return hit.ok_or_else(|| bad(cmd, format!("element {h} is no piece of a routed run")));
        }
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let c = ps.get(key::CIRCUIT).map(cadaddy_doc::props::Prop::text).unwrap_or_default();
        if c.trim().is_empty() {
            return Err(bad(cmd, format!("element {h} is neither a piece of a run nor a device on a circuit")));
        }
        circuit = Some(c.trim().to_string());
        let bb = super::mesh_box(e).map(|(lo, hi)| [(lo.x + hi.x) / 2.0 - off.x, (lo.y + hi.y) / 2.0 - off.y]);
        near = near.or(bb);
    }
    let mut pool: Vec<usize> = runs.iter().enumerate().filter(|(_, r)| on(r)).map(|(i, _)| i).collect();
    if let Some(c) = &circuit {
        let keys = circuit_keys(sp, c);
        if keys.is_empty() {
            return Err(bad(cmd, format!("no circuit `{c}` in the spec")));
        }
        pool.retain(|i| runs.get(*i).is_some_and(|r| keys.contains(&carried(r)) || keys.iter().any(|k| r.id.starts_with(&format!("{k}~")))));
        if pool.is_empty() {
            return Err(bad(cmd, format!("circuit `{c}` has no routed run (conduit.reroute routes it)")));
        }
    } else if near.is_none() {
        return Err(bad(cmd, "name the run: `run`, `handle`, `circuit` or `at`"));
    }
    if bool_param(cmd, p, "outside")?.unwrap_or(false) {
        let worst = pool
            .iter()
            .filter_map(|i| Some((*i, run_outside(sp, runs.get(*i)?).0)))
            .filter(|(_, o)| *o > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        return worst.ok_or_else(|| bad(cmd, "no run of those leaves the building's outline"));
    }
    if let Some(q) = near {
        let d = |r: &MepRun| {
            r.points
                .windows(2)
                .map(|w| {
                    if let [a, b] = w { super::seg_dist(Vec2::new(q[0], q[1]), Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1])) } else { f64::INFINITY }
                })
                .fold(f64::INFINITY, f64::min)
        };
        return pool
            .iter()
            .filter_map(|i| Some((*i, d(runs.get(*i)?))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .ok_or_else(|| bad(cmd, "no routed run there"));
    }
    match pool.as_slice() {
        [one] => Ok(*one),
        _ => {
            let ids: Vec<String> = pool.iter().take(20).filter_map(|i| runs.get(*i).map(|r| r.id.clone())).collect();
            Err(bad(
                cmd,
                format!(
                    "circuit has {} runs: name one with `run`, `at` or `outside: true` (e.g. {}); conduit.runs lists them",
                    pool.len(),
                    ids.join(", ")
                ),
            ))
        }
    }
}

/// The tags a circuit named by its label (`LP1-12`) or tag id carries its runs under: its tag
/// and its parts' (a split circuit's), its homeruns'.
fn circuit_keys(sp: &BuildingSpec, c: &str) -> BTreeSet<String> {
    let c = c.trim();
    let mut out = BTreeSet::new();
    for t in sp.tags.iter().filter(|t| t.kind == "circuit") {
        let label = t.fields.get(key::CIRCUIT).map(|f| f.value.trim()).unwrap_or_default();
        let of = t.fields.get(key::SPLIT_OF).map(|f| f.value.as_str()).unwrap_or_default();
        let list = t.fields.get("circuits").map(|f| f.value.as_str()).unwrap_or_default();
        let in_list = !list.is_empty()
            && super::super::printcond::parse_circuit_list(list)
                .is_some_and(|(panel, nums)| nums.split(',').any(|n| format!("{panel}-{}", n.trim()).eq_ignore_ascii_case(c)));
        if t.id == c || label.eq_ignore_ascii_case(c) || of == c || in_list {
            out.insert(t.id.clone());
        }
    }
    // A run's id names a circuit no tag lists any more (a routing's own part): as given.
    if c.starts_with(super::super::printcond::CIRCUIT_TAG) {
        out.insert(c.to_string());
    }
    out
}

fn next_id(list: &[RunEdit]) -> String {
    let n = list.iter().filter_map(|e| e.id.strip_prefix("RR-").and_then(|n| n.parse::<usize>().ok())).max().unwrap_or(0);
    format!("RR-{}", n + 1)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn run_json(sp: &BuildingSpec, r: &MepRun, with_points: bool) -> Value {
    let upf = upf(sp);
    let (far, len) = run_outside(sp, r);
    let mut v = json!({
        "run": r.id, key::SYSTEM: r.system, key::LEVEL: r.level, key::CIRCUIT: carried(r), "size_in": r.size_in[0],
        "length_ft": round2(super::run_ft(r, upf)), "bends": bends(&r.points, upf),
        "outside_ft": round2(far), "outside_len_ft": round2(len), "edited_by": r.edited_by,
    });
    if with_points {
        v["points"] = json!(r.points.iter().map(|p| [round2(p[0]), round2(p[1])]).collect::<Vec<_>>());
        v["bottoms_ft"] = json!(r.bottoms_ft.iter().map(|b| round2(*b)).collect::<Vec<_>>());
    }
    v
}

/// The pieces cut again from `sp` (stored), the routing's report kept with the edits' line.
/// The pieces cut again from `sp` (stored), the edit `line` in the stored report; the runs `laid`
/// (laid again by name) are cut whole, every other run as its sticks stand (Q6926).
fn cut_and_store(s: &mut Session, sp: &BuildingSpec, delta_ft: f64, line: Value, laid: &[String]) -> Result<Value> {
    let d = s.doc_mut()?;
    let mut report = super::stored_report(d).unwrap_or_else(|| json!({}));
    if let Some(ft) = report.get("routed_ft").and_then(Value::as_f64) {
        report["routed_ft"] = json!(round2(ft + delta_ft));
    }
    if !report.is_object() {
        report = json!({});
    }
    let mut list = report.get("run_edits").and_then(|v| v.get("list")).and_then(Value::as_array).cloned().unwrap_or_default();
    if list.len() < MAX_LIST {
        list.push(line);
    }
    let n = list.len();
    report["run_edits"]["list"] = json!(list);
    report["run_edits"]["applied"] = json!(n);
    // The boxes sized by the conductors the routing brought into each (the stored report keeps
    // the box fill check's findings in their place).
    // A model routed before they were kept: the routing worked out once more for them alone (its
    // runs not taken: the stored ones stay), and kept.
    let kept = d.embedded.get(super::BOX_PENDING_FILE).and_then(|b| serde_json::from_slice::<Value>(b).ok()).filter(Value::is_array);
    let pending = match kept {
        Some(p) => Some(p),
        None => {
            let fresh = super::route(d, &super::unrouted(d, sp));
            let p = fresh.report["box_fill"]["pending"].clone();
            if let Ok(b) = serde_json::to_vec(&p) {
                d.embedded.insert(super::BOX_PENDING_FILE.into(), std::sync::Arc::new(b));
            }
            p.is_array().then_some(p)
        }
    };
    if let Some(p) = pending {
        report["box_fill"]["pending"] = p;
    }
    d.building_spec = Some(sp.to_json()).into();
    let cut = super::cut_pieces(d, sp, &report, laid);
    s.touch();
    let mut out = json!({"removed": cut.removed, "atoms": cut.atoms["atoms"], "open_ends": cut.atoms["openEnds"], "ends_at_equipment": cut.atoms["endsAtEquipment"]});
    if !cut.left_out.is_null() {
        out["erased_legs_left_out"] = cut.left_out;
    }
    Ok(out)
}

// ─── Commands ───────────────────────────────────────────────────────────────

macro_rules! target_doc {
    () => {
        "run?: id (\"circuit:L1:E-101:LP1-3#2\"; conduit.runs lists them), handle?: hex (a piece of the run, or a device on its circuit: the run nearest it), circuit?: label or tag (\"LP1-3\": its one run, else `at` or `outside` picks), at?: [x, y] (the nearest run, of the circuit when given), outside?: bool (the run of the circuit leaving the building's outline the most), level?: name, system?: name"
    };
}
macro_rules! lay_doc {
    () => {
        "through?: [[x, y], ...] (waypoints: the travel goes through each in turn, square along the plan's axes, each step the L that stays inside the outline), path?: [[x, y], ...] (the travel's corners as given, joined straight), neither: laid by itself (the square shape least outside the building's outline, then fewest bends, then shortest), bottom_ft?: feet over the floor (the travel's height; default its own), reason?: text, by?: user|agent (default user). Points are drawing units on the level's own plan (the spec's frame, as conduit.runs gives them)"
    };
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("conduit.reroute_run", "Reroute One Run", run_reroute_run).params(concat!(
            "{",
            target_doc!(),
            ", ",
            lay_doc!(),
            "} → {edit, run: {run, system, level, circuit, size_in, length_ft, bends, outside_ft, outside_len_ft, points, bottoms_ft}, before: {length_ft, bends, outside_ft, outside_len_ft}, other_runs_kept, routing_stored?, removed, atoms, erased_legs_left_out?: {sticks, pieces, rule}}: ONE routed run (a branch circuit's leg, a low-voltage pathway, a fire alarm cable or a feeder's conduit) laid again between its ends (its boxes or gear and the drops at them stay), keeping its circuit, size and conductors; every other run stays as it is (only the pieces are cut again from the spec, a leg whose sticks were erased by hand left out). The routed path is kept beside it as a correction (`route`). Kept in the drawing and laid again after every routing (conduit.reroute, model.build): found by its circuit and ends, else listed as orphaned (conduit.run_edits)"
        )),
        CommandSpec::new("conduit.add_run", "Add Conduit Run", run_add_run).params(concat!(
            "{from: equipment tag (where the run starts), to: equipment tag (where it ends), level?: name (when tags repeat on several levels; both on it), system?: feeder|branch (default feeder when the spec's feeders list one between them), feeder?: tag (which of several feeders between them), circuit?: label or tag (a branch link's circuit: its conductors), size_in?: inches (default the feeder's conduit, a branch circuit's routed size, else 3/4), ",
            lay_doc!(),
            "} → {edit, run, conduits, other_runs_kept, removed, atoms}: one feeder or branch link between two pieces of equipment on a routed model, out of the top of each and across at the travel height (default the level's ceiling, over both pieces), every other run kept. A feeder's link carries the feeder's conductors (one run per conduit the feeder lists, side by side) and lives in the spec; a branch link carries its circuit's and is laid again after every routing. Inferred, with its basis (the edit, who, the reason). Both pieces on one level"
        )),
        CommandSpec::new("conduit.runs", "Conduit Runs", run_runs)
            .params("{circuit?: label or tag, level?: name, system?: name, outside?: bool (only the runs leaving the building's outline), points?: bool (each run's points and bottoms), max?: n (default 200)} → {runs: [{run, system, level, circuit, size_in, length_ft, bends, outside_ft (the farthest its travel goes past the storey's exterior walls), outside_len_ft, edited_by, points?, bottoms_ft?}], total, outside: {runs, max_ft}, edits}: the routed runs as the spec stores them (the routing's, the feeders', the edits'), each with how far it leaves the outline (the storey's exterior walls, the spec's shells; none listed: no check)")
            .noundo(),
        CommandSpec::new("conduit.run_edits", "Conduit Run Edits", run_edits).params(
            "{revert?: edit id (\"RR-2\": taken back; an added run goes, a re-routed run is laid as the router lays it at the next conduit.reroute), rebuild?: bool (with revert: the pieces cut again now, default true)} → {edits: [{edit, op, run, circuit, system, level, how, by, reason, status: applied|orphaned|in the spec}], reverted?}: the runs laid by hand (conduit.reroute_run, conduit.add_run), each found again on the stored routing or orphaned",
        ),
    ]
}

fn run_reroute_run(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.reroute_run";
    let how = how(C, p)?;
    let bottom = feet(C, p, "bottom_ft", MAX_BOTTOM_FT)?;
    let by = by_param(C, p)?;
    let reason = text(C, p, "reason")?.unwrap_or_default();
    let (mut sp, stored_now) = routed_spec(s, C)?;
    let i = target(C, s, &sp, p)?;
    let upf = upf(&sp);
    let mut list = edits(s.doc()?);
    if list.len() >= MAX_EDITS {
        return Err(bad(C, format!("the drawing holds {MAX_EDITS} run edits already: conduit.run_edits revert takes some back")));
    }
    let before_runs: Vec<MepRun> = sp.mep.runs.clone();
    let r = sp.mep.runs.get(i).cloned().ok_or_else(|| bad(C, "the run is gone"))?;
    let walls = walls(&sp, &r.level);
    let (pts, bot) = relaid(&r, &how, bottom, &walls, upf).map_err(|e| bad(C, format!("run {}: {e}", r.id)))?;
    let (Some((a, b)), true) = (ends_of(&r), !r.id.is_empty() || in_spec(&r)) else {
        return Err(bad(C, "the run has no ends or no name to find it by again"));
    };
    let e = RunEdit {
        id: next_id(&list),
        op: "reroute".into(),
        run: r.id.clone(),
        circuit: carried(&r),
        system: r.system.clone(),
        level: r.level.clone(),
        ends: vec![a, b],
        points: pts,
        bottoms_ft: bot,
        added: None,
        how: how.text(),
        by,
        reason,
    };
    let before = run_json(&sp, &r, false);
    let before_ft = super::run_ft(&r, upf);
    if let Some(x) = sp.mep.runs.get_mut(i) {
        lay(x, &e, upf);
    }
    let after = sp.mep.runs.get(i).map(|x| run_json(&sp, x, true)).unwrap_or(Value::Null);
    let after_ft = sp.mep.runs.get(i).map_or(before_ft, |x| super::run_ft(x, upf));
    let kept = before_runs.iter().enumerate().filter(|(k, x)| *k != i && sp.mep.runs.get(*k) == Some(*x)).count();
    list.push(e.clone());
    store_edits(s.doc_mut()?, &list);
    let line = json!({"edit": e.id, "op": e.op, "run": e.run, key::CIRCUIT: e.circuit, key::LEVEL: e.level, "status": "applied", "why": ""});
    let cut = cut_and_store(s, &sp, after_ft - before_ft, line, &[super::super::mep::run_base(&r)])?;
    s.echo(format!(
        "{} reroute: run {} laid again ({:.1} ft → {:.1} ft), every other run kept; kept in the drawing and laid again after every routing.",
        e.id, e.run, before_ft, after_ft
    ));
    let mut out = json!({
        "edit": serde_json::to_value(&e).unwrap_or(Value::Null), "run": after, "before": before,
        "other_runs_kept": kept, "removed": cut["removed"], "atoms": cut["atoms"], "open_ends": cut["open_ends"],
    });
    if let Some(v) = cut.get("erased_legs_left_out") {
        out["erased_legs_left_out"] = v.clone();
    }
    if stored_now {
        out["routing_stored"] = json!(true);
    }
    Ok(out)
}

/// The one piece of equipment tagged `tag` (on `level` when given).
fn equipment<'a>(cmd: &str, sp: &'a BuildingSpec, tag: &str, level: Option<&str>) -> Result<&'a MepEquipment> {
    let hits: Vec<&MepEquipment> = sp
        .mep
        .equipment
        .iter()
        .filter(|e| e.tag.trim().eq_ignore_ascii_case(tag.trim()))
        .filter(|e| level.is_none_or(|l| e.level.trim().eq_ignore_ascii_case(l)))
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(bad(cmd, format!("no equipment tagged `{tag}`{}", level.map(|l| format!(" on {l}")).unwrap_or_default()))),
        _ => Err(bad(cmd, format!("{} pieces are tagged `{tag}`: name the level", hits.len()))),
    }
}

/// Where a run leaves a piece of equipment toward `toward`: the point of its outline nearest it.
fn edge_toward(e: &MepEquipment, toward: [f64; 2]) -> [f64; 2] {
    let (x0, x1) = (e.min[0].min(e.max[0]), e.min[0].max(e.max[0]));
    let (y0, y1) = (e.min[1].min(e.max[1]), e.min[1].max(e.max[1]));
    [toward[0].clamp(x0, x1), toward[1].clamp(y0, y1)]
}

fn centre(e: &MepEquipment) -> [f64; 2] {
    [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]
}

fn top_ft(e: &MepEquipment) -> f64 {
    let b = if e.bottom_ft.is_finite() { e.bottom_ft } else { 0.0 };
    let h = if e.height_ft.is_finite() { e.height_ft.max(0.0) } else { 0.0 };
    b + h
}

fn run_add_run(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.add_run";
    let from = text(C, p, "from")?.filter(|t| !t.is_empty()).ok_or_else(|| bad(C, "`from` (an equipment tag) is required"))?;
    let to = text(C, p, "to")?.filter(|t| !t.is_empty()).ok_or_else(|| bad(C, "`to` (an equipment tag) is required"))?;
    let level = text(C, p, key::LEVEL)?;
    let how = how(C, p)?;
    let bottom = feet(C, p, "bottom_ft", MAX_BOTTOM_FT)?;
    let size = feet(C, p, "size_in", 12.0)?.filter(|v| *v > 0.0);
    let by = by_param(C, p)?;
    let reason = text(C, p, "reason")?.unwrap_or_default();
    let system = text(C, p, key::SYSTEM)?;
    let (mut sp, stored_now) = routed_spec(s, C)?;
    let upf = upf(&sp);
    let a = equipment(C, &sp, &from, level.as_deref())?.clone();
    let b = equipment(C, &sp, &to, level.as_deref())?.clone();
    if !a.level.trim().eq_ignore_ascii_case(b.level.trim()) {
        return Err(bad(
            C,
            format!("`{from}` is on {} and `{to}` on {}: a link here is on one level (mep.add lays a riser between levels)", a.level, b.level),
        ));
    }
    let lands = |f: &cadaddy_walk3d::Feeder| {
        let ends = super::super::mepatoms::build::feeder_lands_on;
        (ends(f, &a.tag) && ends(f, &b.tag)) && f.from.trim().len() + f.to.trim().len() > 0
    };
    let feeder_tag = text(C, p, "feeder")?;
    let feeder = sp
        .mep
        .feeders
        .iter()
        .enumerate()
        .filter(|(_, f)| lands(f))
        .filter(|(_, f)| feeder_tag.as_deref().is_none_or(|t| f.tag.trim().eq_ignore_ascii_case(t)))
        .map(|(i, f)| (i, f.clone()))
        .collect::<Vec<_>>();
    let as_feeder = match system.as_deref() {
        Some("feeder") => true,
        Some("branch") => false,
        Some(_) => return Err(bad(C, "`system` is feeder or branch")),
        None => !feeder.is_empty() && text(C, p, key::CIRCUIT)?.is_none(),
    };
    let mut list = edits(s.doc()?);
    if list.len() >= MAX_EDITS {
        return Err(bad(C, format!("the drawing holds {MAX_EDITS} run edits already: conduit.run_edits revert takes some back")));
    }
    let id = next_id(&list);
    let reason_text = if reason.is_empty() { format!("{id} add by {by}: a link from {} to {}", a.tag, b.tag) } else { reason.clone() };
    let basis = format!("added by {by} ({id}, conduit.add_run): {reason_text}");
    // The travel: out of the top of each piece, across at the travel height.
    let first_toward = match &how {
        How::Through(w) | How::Path(w) => w.first().copied().unwrap_or_else(|| centre(&b)),
        How::Auto => centre(&b),
    };
    let last_toward = match &how {
        How::Through(w) | How::Path(w) => w.last().copied().unwrap_or_else(|| centre(&a)),
        How::Auto => centre(&a),
    };
    let pa = edge_toward(&a, first_toward);
    let pb = edge_toward(&b, last_toward);
    let ceiling = sp.level(&a.level).map(|l| l.ceiling_ft).filter(|c| c.is_finite() && *c > 0.0);
    let over = top_ft(&a).max(top_ft(&b)) + 0.5;
    let h = bottom.unwrap_or_else(|| ceiling.filter(|c| *c >= over).unwrap_or(over));
    let walls = walls(&sp, &a.level);
    let mid = lay_travel(pa, pb, &how, &walls, upf);
    let shape = |mid: &[[f64; 2]]| -> (Vec<[f64; 2]>, Vec<f64>) {
        let mut pts = vec![mid.first().copied().unwrap_or(pa)];
        let mut bot = vec![top_ft(&a)];
        pts.extend(mid.iter().copied());
        bot.extend(std::iter::repeat_n(h, mid.len().saturating_sub(1)));
        pts.push(mid.last().copied().unwrap_or(pb));
        bot.push(h);
        bot.push(top_ft(&b));
        bot.truncate(pts.len());
        (pts, bot)
    };
    let mut runs: Vec<MepRun> = Vec::new();
    if as_feeder {
        let (fi, f) = match feeder.as_slice() {
            [one] => one.clone(),
            [] => {
                return Err(bad(
                    C,
                    format!(
                        "the spec's feeders list none between `{from}` and `{to}`: add it to mep.feeders (bspec.set) for its conductors, or give system: branch with its circuit"
                    ),
                ));
            }
            many => {
                let tags: Vec<&str> = many.iter().map(|(_, f)| f.tag.as_str()).collect();
                return Err(bad(C, format!("feeders {} run between them: name one with `feeder`", tags.join(", "))));
            }
        };
        let routed = sp.mep.runs.iter().any(|r| super::super::mepatoms::build::feeder_of_run(&sp, r) == Some(fi));
        if routed {
            return Err(bad(C, format!("feeder {} has its route already: conduit.reroute_run lays it again", f.tag)));
        }
        let n = f.conduits.clamp(1, 64) as usize;
        let size_in = size.unwrap_or(if f.conduit_in.is_finite() && f.conduit_in > 0.0 { f.conduit_in } else { 1.0 });
        let gap = (size_in + 1.0) / 12.0 * upf;
        for k in 0..n {
            let o = gap * k as f64;
            let moved: Vec<[f64; 2]> = mid.iter().map(|q| [q[0] + o, q[1] + o]).collect();
            let (pts, bot) = shape(&moved);
            let mut r = super::super::printcond::run(super::super::gearbuild::FEEDER_SYSTEM, &a.level, "", pts, size_in, h);
            r.bottoms_ft = bot;
            r.source_sheet = format!("feeder {} {}→{}", f.tag, f.from, f.to);
            r.id = format!("{}#add-{id}-{}", r.source_sheet, k + 1);
            r.size_source = "feeder schedule".into();
            r.height_source = format!("by hand ({id})");
            r.made = Made::Inferred;
            r.basis = basis.clone();
            r.edited_by = by.clone();
            runs.push(r);
        }
    } else {
        let c = text(C, p, key::CIRCUIT)?.ok_or_else(|| bad(C, "a branch link needs its `circuit` (label or tag)"))?;
        let keys = circuit_keys(&sp, &c);
        let tag: &ElementTag = sp
            .tags
            .iter()
            .find(|t| keys.contains(&t.id) && t.level.trim().eq_ignore_ascii_case(a.level.trim()))
            .or_else(|| sp.tags.iter().find(|t| keys.contains(&t.id)))
            .ok_or_else(|| bad(C, format!("no circuit `{c}` in the spec")))?;
        let routed_size = sp.mep.runs.iter().filter(|r| carried(r) == tag.id && r.system == BRANCH_SYSTEM).map(|r| r.size_in[0]).fold(0.0, f64::max);
        let (size_in, src) = match size {
            Some(v) => (v, format!("given ({id})")),
            None if routed_size > 0.0 => (routed_size, "its circuit's routed raceway".to_string()),
            None => (0.75, "the smallest trade size (3/4)".to_string()),
        };
        let (pts, bot) = shape(&mid);
        let mut r = super::super::printcond::run(BRANCH_SYSTEM, &a.level, "", pts, size_in, h);
        r.bottoms_ft = bot;
        r.id = format!("{}#add-{id}", tag.id);
        r.size_source = src;
        r.height_source = super::ROUTED.into();
        r.made = Made::Inferred;
        r.basis = basis.clone();
        r.edited_by = by.clone();
        runs.push(r);
    }
    let before_runs = sp.mep.runs.clone();
    let added_ft: f64 = runs.iter().map(|r| super::run_ft(r, upf)).sum();
    for r in &runs {
        if sp.mep.runs.len() < super::MAX_RUNS {
            sp.mep.runs.push(r.clone());
        }
        if list.len() < MAX_EDITS {
            let k = next_id(&list);
            list.push(RunEdit {
                id: if runs.len() == 1 { id.clone() } else { k },
                op: "add".into(),
                run: r.id.clone(),
                circuit: carried(r),
                system: r.system.clone(),
                level: r.level.clone(),
                ends: Vec::new(),
                points: r.points.clone(),
                bottoms_ft: r.bottoms_ft.clone(),
                added: Some(r.clone()),
                how: how.text(),
                by: by.clone(),
                reason: reason.clone(),
            });
        }
    }
    let kept = before_runs.iter().enumerate().filter(|(k, x)| sp.mep.runs.get(*k) == Some(*x)).count();
    store_edits(s.doc_mut()?, &list);
    let line = json!({"edit": id, "op": "add", "run": runs.first().map(|r| r.id.clone()).unwrap_or_default(), key::CIRCUIT: runs.first().map(carried).unwrap_or_default(), key::LEVEL: a.level, "status": "applied", "why": ""});
    let cut = cut_and_store(s, &sp, added_ft, line, &[])?;
    s.echo(format!("{id} add: {} run(s) from {} to {} ({added_ft:.1} ft), every other run kept.", runs.len(), a.tag, b.tag));
    let mut out = json!({
        "edit": id, "run": runs.first().map(|r| run_json(&sp, r, true)).unwrap_or(Value::Null), "conduits": runs.len(),
        key::SYSTEM: if as_feeder { "feeder" } else { "branch" }, "other_runs_kept": kept,
        "removed": cut["removed"], "atoms": cut["atoms"], "open_ends": cut["open_ends"], "ends_at_equipment": cut["ends_at_equipment"],
    });
    if let Some(v) = cut.get("erased_legs_left_out") {
        out["erased_legs_left_out"] = v.clone();
    }
    if stored_now {
        out["routing_stored"] = json!(true);
    }
    Ok(out)
}

fn run_runs(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.runs";
    let (sp, stored) = super::super::bspec::current(s, C)?;
    if !stored {
        return Ok(json!({"runs": [], "total": 0, "note": "the drawing has no building spec: model.build first"}));
    }
    let level = text(C, p, key::LEVEL)?;
    let system = text(C, p, key::SYSTEM)?;
    let only_out = bool_param(C, p, "outside")?.unwrap_or(false);
    let with_points = bool_param(C, p, "points")?.unwrap_or(false);
    let max = p.get("max").and_then(Value::as_u64).map_or(200, |v| v.min(MAX_LIST as u64) as usize);
    let keys = match text(C, p, key::CIRCUIT)? {
        Some(c) => {
            let k = circuit_keys(&sp, &c);
            if k.is_empty() {
                return Err(bad(C, format!("no circuit `{c}` in the spec")));
            }
            Some(k)
        }
        None => None,
    };
    let mut rows = Vec::new();
    let (mut total, mut out_n, mut out_max) = (0usize, 0usize, 0.0f64);
    for r in sp.mep.runs.iter().filter(|r| editable(r)).take(super::MAX_RUNS) {
        if level.as_deref().is_some_and(|l| !r.level.trim().eq_ignore_ascii_case(l))
            || system.as_deref().is_some_and(|y| !r.system.eq_ignore_ascii_case(y))
            || keys.as_ref().is_some_and(|k| !k.contains(&carried(r)) && !k.iter().any(|c| r.id.starts_with(&format!("{c}~"))))
        {
            continue;
        }
        let (far, _) = run_outside(&sp, r);
        if far > 0.0 {
            out_n += 1;
            out_max = out_max.max(far);
        }
        if only_out && far <= 0.0 {
            continue;
        }
        total += 1;
        if rows.len() < max {
            rows.push(run_json(&sp, r, with_points));
        }
    }
    let routed = sp.mep.runs.iter().any(|r| editable(r) && !in_spec(r));
    let mut out = json!({"runs": rows, "total": total, "outside": {"runs": out_n, "max_ft": round2(out_max)}, "edits": edits(s.doc()?).len()});
    if !routed {
        out["note"] = json!(
            "the spec holds no routed branch runs (a plain model.build keeps them in its pieces): conduit.reroute stores the routing, and conduit.reroute_run does it itself"
        );
    }
    Ok(out)
}

fn run_edits(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "conduit.run_edits";
    let (mut sp, stored) = super::super::bspec::current(s, C)?;
    let mut list = edits(s.doc()?);
    let mut reverted = Value::Null;
    if let Some(id) = text(C, p, "revert")? {
        let k = list.iter().position(|e| e.id == id).ok_or_else(|| bad(C, format!("no run edit `{id}`")))?;
        let e = list.remove(k);
        let mut changed = false;
        if e.op == "add" && stored {
            let n = sp.mep.runs.len();
            sp.mep.runs.retain(|r| r.id != e.run);
            changed = sp.mep.runs.len() != n;
        }
        store_edits(s.doc_mut()?, &list);
        reverted = json!({"edit": e.id, "op": e.op, "run": e.run, "note": if e.op == "add" { "the added run is gone" } else { "the run keeps this path until conduit.reroute lays it as the router does" }});
        if changed {
            if bool_param(C, p, "rebuild")?.unwrap_or(true) {
                let line = json!({"edit": e.id, "op": "revert", "run": e.run, key::CIRCUIT: e.circuit, key::LEVEL: e.level, "status": "reverted", "why": ""});
                let cut = cut_and_store(s, &sp, 0.0, line, &[])?;
                reverted["removed"] = cut["removed"].clone();
                reverted["atoms"] = cut["atoms"].clone();
                if let Some(v) = cut.get("erased_legs_left_out") {
                    reverted["erased_legs_left_out"] = v.clone();
                }
            } else {
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                s.touch();
            }
        } else {
            s.touch();
        }
    } else {
        bool_param(C, p, "rebuild")?;
    }
    let upf = upf(&sp);
    let rows: Vec<Value> = list
        .iter()
        .take(MAX_LIST)
        .map(|e| {
            let status = match e.op.as_str() {
                "add" if sp.mep.runs.iter().any(|r| r.id == e.run) => "applied",
                "add" => "orphaned",
                _ => match find(&sp.mep.runs, e, upf) {
                    Some(i) if sp.mep.runs.get(i).is_some_and(|r| r.points == e.points) => "applied",
                    Some(_) if edit_in_spec(e) => "in the spec",
                    Some(_) => "applied at the next routing",
                    None => "orphaned",
                },
            };
            json!({"edit": e.id, "op": e.op, "run": e.run, key::CIRCUIT: e.circuit, key::SYSTEM: e.system, key::LEVEL: e.level, "how": e.how, "by": e.by, "reason": e.reason, "status": status})
        })
        .collect();
    let mut out = json!({"edits": rows});
    if !reverted.is_null() {
        out["reverted"] = reverted;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(points: Vec<[f64; 2]>, bottoms: Vec<f64>) -> MepRun {
        let mut r = super::super::super::printcond::run(BRANCH_SYSTEM, "L1", "", points, 0.75, 0.0);
        r.id = "circuit:L1:E-1:P-1#2".into();
        r.bottoms_ft = bottoms;
        r
    }

    /// An L-shaped storey (inches): a wing 0..480 x 0..240 and a wing 0..240 x 240..600, its
    /// exterior walls 6" thick.
    fn l_walls() -> Vec<[f64; 4]> {
        vec![
            [0.0, 0.0, 480.0, 6.0],
            [474.0, 0.0, 480.0, 240.0],
            [240.0, 234.0, 480.0, 240.0],
            [234.0, 234.0, 240.0, 600.0],
            [0.0, 594.0, 240.0, 600.0],
            [0.0, 0.0, 6.0, 600.0],
        ]
    }

    #[test]
    fn a_point_is_inside_where_walls_stand_on_all_four_sides() {
        let w = l_walls();
        assert_eq!(outside_by(&w, [120.0, 120.0]), 0.0);
        assert_eq!(outside_by(&w, [120.0, 400.0]), 0.0);
        // In the notch of the L: 120" past the nearest wall.
        assert!((outside_by(&w, [360.0, 360.0]) - 120.0).abs() < 1e-9, "{}", outside_by(&w, [360.0, 360.0]));
        assert_eq!(outside_by(&[], [1e6, 1e6]), 0.0);
    }

    #[test]
    fn waypoints_are_joined_square_by_the_l_that_stays_inside() {
        let w = l_walls();
        // From the long wing to the short one: the L by the notch's corner leaves the outline,
        // the other doesn't.
        let p = square_through(&[[360.0, 120.0], [120.0, 480.0]], &w, 12.0);
        assert_eq!(p, vec![[360.0, 120.0], [120.0, 120.0], [120.0, 480.0]]);
        let mut b = MAX_SAMPLES;
        assert_eq!(path_outside(&w, &p, 12.0, &mut b).1, 0.0);
        // Through a waypoint: each step its own L.
        let p = square_through(&[[360.0, 120.0], [200.0, 200.0], [120.0, 480.0]], &w, 12.0);
        assert_eq!(p.first(), Some(&[360.0, 120.0]));
        assert!(p.contains(&[200.0, 200.0]) || p.windows(2).any(|s| seg_has(s, [200.0, 200.0])), "{p:?}");
        let mut b = MAX_SAMPLES;
        assert_eq!(path_outside(&w, &p, 12.0, &mut b).1, 0.0);
        assert!(p.windows(2).all(|s| s[0][0] == s[1][0] || s[0][1] == s[1][1]), "square: {p:?}");
    }

    fn seg_has(s: &[[f64; 2]], q: [f64; 2]) -> bool {
        let [a, b] = s else { return false };
        (a[0] == b[0] && a[0] == q[0] && q[1] >= a[1].min(b[1]) && q[1] <= a[1].max(b[1]))
            || (a[1] == b[1] && a[1] == q[1] && q[0] >= a[0].min(b[0]) && q[0] <= a[0].max(b[0]))
    }

    #[test]
    fn a_run_laid_again_keeps_its_ends_and_their_drops() {
        // Up from a box at 1.5 ft to 9 ft, across through the notch, down into a box.
        let r = run(vec![[360.0, 120.0], [360.0, 120.0], [360.0, 480.0], [120.0, 480.0], [120.0, 480.0]], vec![1.5, 9.0, 9.0, 9.0, 1.5]);
        let w = l_walls();
        let (far, _) = {
            let mut b = MAX_SAMPLES;
            path_outside(&w, &r.points, 12.0, &mut b)
        };
        assert!(far > 0.0);
        let (pts, bot) = relaid(&r, &How::Auto, None, &w, 12.0).expect("laid");
        assert_eq!(pts.first(), Some(&[360.0, 120.0]));
        assert_eq!(pts.last(), Some(&[120.0, 480.0]));
        assert_eq!(bot.first(), Some(&1.5));
        assert_eq!(bot.last(), Some(&1.5));
        assert_eq!(pts.len(), bot.len());
        // The travel at the run's own height, inside.
        assert!(bot.iter().skip(1).take(bot.len() - 2).all(|b| *b == 9.0), "{bot:?}");
        let mut b = MAX_SAMPLES;
        assert_eq!(path_outside(&w, &pts, 12.0, &mut b).0, 0.0, "{pts:?}");
        // Along a path as given, at another height.
        let (pts, bot) = relaid(&r, &How::Path(vec![[300.0, 120.0], [300.0, 200.0], [120.0, 200.0]]), Some(10.0), &w, 12.0).expect("laid");
        assert_eq!(pts, vec![[360.0, 120.0], [360.0, 120.0], [300.0, 120.0], [300.0, 200.0], [120.0, 200.0], [120.0, 480.0], [120.0, 480.0]]);
        assert_eq!(bot, vec![1.5, 10.0, 10.0, 10.0, 10.0, 10.0, 1.5]);
        // A riser has nothing to lay in plan.
        let mut up = run(vec![[0.0, 0.0]], vec![0.0]);
        up.top_ft = Some(9.0);
        assert!(relaid(&up, &How::Auto, None, &w, 12.0).is_err());
    }

    #[test]
    fn an_edit_finds_its_run_again_by_its_circuit_and_ends_or_is_orphaned() {
        let r = run(vec![[0.0, 0.0], [0.0, 0.0], [120.0, 0.0], [120.0, 0.0]], vec![1.5, 9.0, 9.0, 1.5]);
        let e = RunEdit {
            id: "RR-1".into(),
            op: "reroute".into(),
            run: "circuit:L1:E-1:P-1#7".into(),
            circuit: carried(&r),
            system: r.system.clone(),
            level: "l1".into(),
            ends: vec![[120.0, 0.0], [0.0, 0.0]],
            points: vec![[0.0, 0.0], [0.0, 0.0], [0.0, 24.0], [120.0, 24.0], [120.0, 0.0], [120.0, 0.0]],
            bottoms_ft: vec![1.5, 9.0, 9.0, 9.0, 9.0, 1.5],
            ..Default::default()
        };
        // Another leg number, the same ends (either way round): it.
        assert_eq!(find(std::slice::from_ref(&r), &e, 12.0), Some(0));
        let mut x = r.clone();
        lay(&mut x, &e, 12.0);
        assert_eq!(x.points, e.points);
        assert!(
            x.corrections.iter().any(|c| c.key == "route" && c.design.contains("10.0 ft") && c.rule == "run edit RR-1 (user)"),
            "{:?}",
            x.corrections
        );
        // Its device moved: no run ends there now.
        let mut moved = r.clone();
        moved.points[3] = [200.0, 0.0];
        assert_eq!(find(&[moved], &e, 12.0), None);
        // Another circuit's run with the same ends isn't it.
        let mut other = r;
        other.id = "circuit:L1:E-1:P-3#2".into();
        assert_eq!(find(&[other], &e, 12.0), None);
    }
}
