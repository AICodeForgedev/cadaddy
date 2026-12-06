//! Quantities from the MEP model: the takeoff of the spec's duct, pipe and conduit runs,
//! terminals and scheduled equipment (what `model.build` makes in 3D).
//!
//! - `mep.qty {level?, system?, group_by?, file?, table?}`: duct surface area and sheet-metal
//!   weight by gauge, pipe and conduit length by system and size, fittings counted by type and
//!   size (elbows, drops, tees, crosses, transitions and reducers), terminals, the equipment
//!   list and a hanger estimate, grouped by level and system. `file` exports the takeoff as CSV
//!   or XLSX; `table` places it in the drawing as a table that `model.build` refreshes, so it
//!   follows every edit of the model.
//! - `mep.qty.refresh`: rebuilds the linked takeoff tables now.
//!
//! The gauge table is ours (sizes in the manner of the published sheet-metal duct standards,
//! weights of galvanised steel per square foot); `gauges` replaces it. Hanger spacing is a rule
//! per kind and size (`hanger_spacing_ft` overrides it); the rod reaches the next floor.

use cadaddy_doc::{Common, Drawing, EntityKind, Handle, RawTag, Space};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, MepKind, MepRun, MepSystem};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::bspec::current;
use super::*;
use crate::{Result, Session};

pub(crate) mod built;

/// The xdata application of a linked takeoff table.
pub const APP: &str = "CADADDY_MEPQTY";
/// Runs, terminals and equipment counted, at most (hostile drawings).
const MAX_ITEMS: usize = 20_000;
/// Points per run, at most.
const MAX_POINTS: usize = 10_000;
/// Rows in a takeoff table, at most (the table's own limit).
const MAX_TABLE_ROWS: usize = 1_900;
/// Linked tables refreshed per build, at most.
const MAX_TABLES: usize = 200;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("mep.qty", "MEP Quantities", run_qty).long().params(
            "{level?: name, system?: name, group_by?: \"level_system\" (default) | \"system\" | \"level\" | \"none\", gauges?: [{max_in, gauge, lb_per_sqft}] (rectangular by the longer side, round by the diameter), round_gauges?: [...], allowance_pct?: percent added to duct area and weight for seams (0), hanger_spacing_ft?: {duct?, round_duct?, pipe?, conduit?}, file?: path (.csv/.xlsx; an existing file only with force: true), format?: csv|xlsx, force?: bool, table?: {at: [x,y], part?: all|ducts|pipes|fittings|terminals|equipment|hangers|lug_kits|labels|grounding|concrete} (a linked table model.build refreshes)} → {ducts: [{level, system, shape, size, gauge, length_ft, area_sqft, weight_lb, runs}], pipes: [{level, system, kind, size, length_ft, runs}], fittings: [{level, system, type, size, count}], terminals: [{level, system, kind, size, count}], equipment: [{tag, kind, level, systems, size, title}], hangers: [{level, system, kind, size, spacing_ft, count, rod_ft}], lug_kits: [{gear, point, lugs, lug, bolts, bolt, nuts, flat_washers, belleville_washers}] (lugs ordered separately from their gear: required items), labor_conditions: [{gear, conditions, factor}], labels: [{item, unit, qty, note}] (what the labels need: labels.bom), grounding: [{item, unit, qty, note}] (grounding.takeoff), concrete: [{category, level, element, item, size, quantity, unit}] (pads, bases, encasement: Concrete when ours, Concrete, by others (owner) otherwise), totals, rows, csv, path?, table?}",
        ),
        CommandSpec::new("mep.qty.refresh", "Refresh MEP Quantities", run_refresh).long().params("{} → {tables}: rebuild every linked takeoff table from the model now"),
    ]
}

// ---------------- settings ----------------

/// A row of the gauge table: up to `max_in` (the longer side, or the diameter) is `gauge`, at
/// `lb_per_sqft` of galvanised sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gauge {
    pub max_in: f64,
    pub gauge: u32,
    pub lb_per_sqft: f64,
}

/// Rectangular duct, by the longer side.
const RECT_GAUGES: [Gauge; 5] = [
    Gauge { max_in: 12.0, gauge: 26, lb_per_sqft: 0.906 },
    Gauge { max_in: 30.0, gauge: 24, lb_per_sqft: 1.156 },
    Gauge { max_in: 54.0, gauge: 22, lb_per_sqft: 1.406 },
    Gauge { max_in: 84.0, gauge: 20, lb_per_sqft: 1.656 },
    Gauge { max_in: f64::INFINITY, gauge: 18, lb_per_sqft: 2.156 },
];
/// Round duct, by the diameter.
const ROUND_GAUGES: [Gauge; 5] = [
    Gauge { max_in: 12.0, gauge: 26, lb_per_sqft: 0.906 },
    Gauge { max_in: 18.0, gauge: 24, lb_per_sqft: 1.156 },
    Gauge { max_in: 30.0, gauge: 22, lb_per_sqft: 1.406 },
    Gauge { max_in: 48.0, gauge: 20, lb_per_sqft: 1.656 },
    Gauge { max_in: f64::INFINITY, gauge: 18, lb_per_sqft: 2.156 },
];

/// How the takeoff is counted and grouped.
#[derive(Clone, Debug)]
struct Settings {
    level: Option<String>,
    system: Option<String>,
    by_level: bool,
    by_system: bool,
    rect: Vec<Gauge>,
    round: Vec<Gauge>,
    allowance: f64,
    duct_ft: f64,
    round_duct_ft: f64,
    pipe_ft: Option<f64>,
    conduit_ft: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            level: None,
            system: None,
            by_level: true,
            by_system: true,
            rect: RECT_GAUGES.to_vec(),
            round: ROUND_GAUGES.to_vec(),
            allowance: 0.0,
            duct_ft: 8.0,
            round_duct_ft: 10.0,
            pipe_ft: None,
            conduit_ft: 10.0,
        }
    }
}

fn gauges_param(cmd: &str, v: Option<&Value>, default: &[Gauge]) -> Result<Vec<Gauge>> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(default.to_vec()) };
    let a = v.as_array().ok_or_else(|| bad(cmd, "gauge tables are arrays of {max_in, gauge, lb_per_sqft}"))?;
    let mut out = Vec::new();
    for g in a.iter().take(64) {
        let max_in = match g.get("max_in") {
            None | Some(Value::Null) => f64::INFINITY,
            Some(x) => x.as_f64().filter(|x| *x > 0.0).ok_or_else(|| bad(cmd, "`max_in` must be a positive number of inches"))?,
        };
        let gauge =
            g.get("gauge").and_then(Value::as_u64).filter(|n| (1..=40).contains(n)).ok_or_else(|| bad(cmd, "`gauge` must be from 1 to 40"))?;
        let lb = g
            .get("lb_per_sqft")
            .and_then(Value::as_f64)
            .filter(|x| x.is_finite() && *x > 0.0 && *x < 100.0)
            .ok_or_else(|| bad(cmd, "`lb_per_sqft` must be a positive weight"))?;
        out.push(Gauge { max_in, gauge: gauge as u32, lb_per_sqft: lb });
    }
    if out.is_empty() {
        return Err(bad(cmd, "a gauge table needs at least one row"));
    }
    out.sort_by(|a, b| a.max_in.total_cmp(&b.max_in));
    Ok(out)
}

fn settings(cmd: &str, p: &Value) -> Result<Settings> {
    let mut st = Settings {
        level: str_param(p, key::LEVEL).map(str::to_string),
        system: str_param(p, key::SYSTEM).map(str::to_string),
        ..Settings::default()
    };
    match str_param(p, "group_by").unwrap_or("level_system") {
        "level_system" => {}
        key::SYSTEM => st.by_level = false,
        key::LEVEL => st.by_system = false,
        "none" => (st.by_level, st.by_system) = (false, false),
        g => return Err(bad(cmd, format!("`group_by` is level_system, system, level or none (not {g})"))),
    }
    st.rect = gauges_param(cmd, p.get("gauges"), &RECT_GAUGES)?;
    st.round = gauges_param(cmd, p.get("round_gauges"), &ROUND_GAUGES)?;
    if let Some(a) = p.get("allowance_pct").filter(|v| !v.is_null()) {
        st.allowance = a.as_f64().filter(|x| (0.0..=100.0).contains(x)).ok_or_else(|| bad(cmd, "`allowance_pct` must be from 0 to 100"))? / 100.0;
    }
    if let Some(h) = p.get("hanger_spacing_ft").filter(|v| !v.is_null()) {
        let get = |k: &str| -> Result<Option<f64>> {
            match h.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_f64()
                    .filter(|x| x.is_finite() && *x >= 1.0 && *x <= 100.0)
                    .map(Some)
                    .ok_or_else(|| bad(cmd, format!("hanger spacing `{k}` must be from 1 to 100 feet"))),
            }
        };
        st.duct_ft = get("duct")?.unwrap_or(st.duct_ft);
        st.round_duct_ft = get("round_duct")?.unwrap_or(st.round_duct_ft);
        st.pipe_ft = get("pipe")?;
        st.conduit_ft = get("conduit")?.unwrap_or(st.conduit_ft);
    }
    Ok(st)
}

impl Settings {
    fn gauge(&self, size: [f64; 2]) -> Option<Gauge> {
        let (table, key) = if size[1] > 0.0 { (&self.rect, size[0].max(size[1])) } else { (&self.round, size[0]) };
        table.iter().find(|g| key <= g.max_in).or(table.last()).copied()
    }

    /// Hanger spacing, feet: ducts by shape; pipe by size (up to 1": 6', 2": 8', 4": 10', larger
    /// 12'); conduit and cable tray.
    fn spacing(&self, kind: MepKind, size: [f64; 2]) -> f64 {
        match kind {
            MepKind::Duct if size[1] > 0.0 => self.duct_ft,
            MepKind::Duct => self.round_duct_ft,
            MepKind::Conduit | MepKind::Tray | MepKind::Cable => self.conduit_ft,
            MepKind::Pipe => self.pipe_ft.unwrap_or(match size[0] {
                d if d <= 1.0 => 6.0,
                d if d <= 2.0 => 8.0,
                d if d <= 4.0 => 10.0,
                _ => 12.0,
            }),
        }
    }

    fn wants(&self, level: &str, system: &str) -> bool {
        self.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(level)) && self.system.as_deref().is_none_or(|s| s.eq_ignore_ascii_case(system))
    }

    fn key_level(&self, level: &str) -> String {
        if self.by_level { level.to_string() } else { "All".into() }
    }

    fn key_system(&self, system: &str) -> String {
        if self.by_system { system.to_string() } else { "All".into() }
    }
}

// ---------------- sizes ----------------

/// Inches as a fraction to the nearest sixteenth: `3/4"`, `1-1/2"`, `10"`.
fn inches(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "?".into();
    }
    let n = (v * 16.0).round() as i64;
    let (whole, mut num, mut den) = (n / 16, n % 16, 16);
    while num > 0 && num % 2 == 0 {
        num /= 2;
        den /= 2;
    }
    match (whole, num) {
        (w, 0) => format!("{w}\""),
        (0, f) => format!("{f}/{den}\""),
        (w, f) => format!("{w}-{f}/{den}\""),
    }
}

/// A section's size: `24x12` rectangular, `10"Ø` round duct, `2"` pipe or conduit.
fn size_label(kind: MepKind, size: [f64; 2]) -> String {
    let n = |v: f64| if (v - v.round()).abs() < 1e-6 { format!("{}", v.round() as i64) } else { format!("{:.1}", v) };
    match kind {
        MepKind::Duct if size[1] > 0.0 => format!("{}x{}", n(size[0]), n(size[1])),
        MepKind::Duct => format!("{}Ø", inches(size[0])),
        MepKind::Tray => format!("{}x{}", n(size[0]), n(size[1])),
        _ => inches(size[0]),
    }
}

/// Feet and inches for a plan dimension: `4'-6"`.
fn ft_in(ft: f64) -> String {
    if !ft.is_finite() {
        return "?".into();
    }
    let total = (ft.abs() * 12.0).round() as i64;
    format!("{}'-{}\"", total / 12, total % 12)
}

fn kind_str(kind: MepKind) -> &'static str {
    match kind {
        MepKind::Duct => "duct",
        MepKind::Pipe => "pipe",
        MepKind::Conduit => "conduit",
        MepKind::Tray => "tray",
        MepKind::Cable => "cable",
    }
}

fn r2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    // + 0.0 turns -0.0 (a tiny negative sum) into 0.0, so reports never say "-0.0 ft".
    r + 0.0
}

// ---------------- the takeoff ----------------

#[derive(Default)]
struct DuctRow {
    shape: &'static str,
    gauge: u32,
    length_ft: f64,
    area_sqft: f64,
    weight_lb: f64,
    runs: Vec<usize>,
}

#[derive(Default)]
struct LenRow {
    length_ft: f64,
    /// Of `length_ft`, the part standing up (Q6964): risers, fixture legs, drops.
    vertical_ft: f64,
    runs: Vec<usize>,
}

/// A length row's horizontal and vertical feet, each rounded to the hundredth so the two sum to
/// its rounded length exactly (Q6964).
fn split_ft(r: &LenRow) -> (f64, f64) {
    let total = r2(r.length_ft);
    let vertical = r2(r.vertical_ft.clamp(0.0, r.length_ft.max(0.0))).min(total);
    (r2(total - vertical), vertical)
}

/// One pipe system's feet by part (Q6964): see [`Takeoff::pipe_by_system`].
#[derive(Default)]
struct PipeSplit {
    drawn: f64,
    drawn_vertical: f64,
    derived: f64,
    inferred_horizontal: f64,
    vertical: f64,
}

impl PipeSplit {
    fn json(&self) -> Value {
        let (d, i, v) = (r2(self.drawn), r2(self.inferred_horizontal), r2(self.vertical));
        json!({
            "drawn_ft": d, "drawn_vertical_ft": r2(self.drawn_vertical), "derived_ft": r2(self.derived), "inferred_horizontal_ft": i,
            "vertical_ft": v, "horizontal_ft": r2(d + i), "total_ft": r2(d + i + v),
        })
    }
}

/// The pipe-by-system split as one line of the job's log (Q6964).
fn pipe_split_line(by: &Value) -> String {
    let f = |x: &Value, k: &str| x[k].as_f64().unwrap_or(0.0);
    let parts: Vec<String> = by
        .as_object()
        .into_iter()
        .flatten()
        .take(MAX_SYSTEMS_LOGGED)
        .map(|(sys, x)| {
            format!(
                "{sys} {} ft = {} drawn + {} inferred horizontal + {} vertical legs (horizontal {})",
                f(x, "total_ft"),
                f(x, "drawn_ft"),
                f(x, "inferred_horizontal_ft"),
                f(x, "vertical_ft"),
                f(x, "horizontal_ft")
            )
        })
        .collect();
    format!("Pipe by system, horizontal and vertical: {}.", parts.join("; "))
}

/// Systems [`pipe_split_line`] names, at most.
const MAX_SYSTEMS_LOGGED: usize = 60;

#[derive(Default)]
struct HangerRow {
    spacing_ft: f64,
    count: usize,
    rod_ft: f64,
}

/// Group key: level, system, then what is counted (size, type…).
type Key = (String, String, String);

/// The takeoff, grouped.
#[derive(Default)]
pub struct Takeoff {
    ducts: BTreeMap<Key, DuctRow>,
    pipes: BTreeMap<(String, String, &'static str, String), LenRow>,
    fittings: BTreeMap<(String, String, String, String), usize>,
    terminals: BTreeMap<(String, String, String, String), usize>,
    equipment: Vec<Value>,
    hangers: BTreeMap<(String, String, &'static str, String), HangerRow>,
    /// Lugs ordered separately from the gear they land on, with their bolt kits (required items).
    lug_kits: Vec<Value>,
    /// Gear accepted with review failures, and the factor on its installation.
    labor: Vec<Value>,
    /// What the labels need (`labels.bom`): the printer, tape, label stock, arc flash labels.
    labels: Vec<Value>,
    /// The grounding and bonding's required items (`grounding.takeoff`).
    grounding: Vec<Value>,
    /// Concrete rows (pads, bases, encasement…): ours, or listed as by others.
    concrete: Vec<Vec<String>>,
}

/// A run's corner: an elbow (a turn in plan) or a drop (a change of height), with the plan turn
/// in degrees. The same test `model.build` makes its fittings with: a sloped drain's segment
/// ends `falls[i]` (feet) under its start (Q6760), and a drop is only where the next segment
/// starts at another height than that end (Q6800); its fall is length along the segment, never a
/// drop at each corner.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Corner {
    Elbow(f64),
    Drop(f64),
}

fn corners(pts: &[Vec2], bottoms: &[f64], falls: &[f64]) -> Vec<Corner> {
    let mut out = Vec::new();
    for (i, w) in pts.windows(3).enumerate() {
        let [a, b, c] = [w[0], w[1], w[2]];
        let (u, v) = (b - a, c - b);
        let turn = u.len() > 1e-9 && v.len() > 1e-9 && (u.cross(v) / (u.len() * v.len())).abs() > 0.09;
        let z = bottoms.get(i).copied().unwrap_or(0.0) - falls.get(i).copied().filter(|f| f.is_finite()).unwrap_or(0.0);
        let z2 = bottoms.get(i + 1).copied().unwrap_or(0.0);
        if (z2 - z).abs() > 1e-9 {
            out.push(Corner::Drop((z2 - z).abs()));
        } else if turn {
            let cos = (u.dot(v) / (u.len() * v.len())).clamp(-1.0, 1.0);
            out.push(Corner::Elbow(cos.acos().to_degrees()));
        }
    }
    out
}

/// An elbow's name by its turn, snapped to the standard fittings: 22.5°, 45° or 90° (a turn
/// past 90° is still bought as a 90°).
fn elbow_name(deg: f64) -> String {
    if deg < 33.75 {
        "elbow 22.5°".into()
    } else if deg < 67.5 {
        "elbow 45°".into()
    } else {
        "elbow 90°".into()
    }
}

/// A run counted for its joints: its index, the run, its system and, for a riser's piece,
/// whether the riser goes on under its foot and over its head (Q6493 cuts it at the floors).
type JointRun<'a> = (usize, &'a MepRun, &'a MepSystem, [bool; 2]);

/// A run's bottom at its first or last end, feet over its floor (its segments' bottoms; a sloped
/// drain's last end its last segment's fall under that segment's start, Q6800).
fn end_bottom(r: &MepRun, last: bool, upf: f64) -> f64 {
    let i = if last { r.points.len().saturating_sub(2) } else { 0 };
    let b = r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().filter(|b| b.is_finite()).unwrap_or(0.0);
    match (last, r.points.get(i), r.points.get(i + 1)) {
        (true, Some(a), Some(z)) => b - super::plumbing::segment_fall_ft(r, (z[0] - a[0]).hypot(z[1] - a[1]), upf),
        _ => b,
    }
}

/// A run's bottom where `p` is on its segment `si` (feet over its floor): the segment's bottom,
/// less a sloped drain's fall from the segment's start to `p`'s place along it (Q6800).
fn bottom_along(r: &MepRun, si: usize, p: Vec2, upf: f64) -> f64 {
    let b = r.bottoms_ft.get(si).or(r.bottoms_ft.last()).copied().filter(|b| b.is_finite()).unwrap_or(0.0);
    let (Some(a), Some(z)) = (r.points.get(si), r.points.get(si + 1)) else { return b };
    let (a, z) = (Vec2::new(a[0], a[1]), Vec2::new(z[0], z[1]));
    let ab = z - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-18 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    b - super::plumbing::segment_fall_ft(r, l2.sqrt() * t, upf)
}

/// A run's depth, feet (a round run's diameter).
fn depth_ft(r: &MepRun) -> f64 {
    let d = if r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] };
    if d.is_finite() { d.max(0.0) / 12.0 } else { 0.0 }
}

/// Height spans (feet) overlapping, an inch of slack.
fn meet_in_height(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0 <= b1 + 1.0 / 12.0 && b0 <= a1 + 1.0 / 12.0
}

/// Where runs meet, per service and level (Q6598: the systems that are one service,
/// [`cadaddy_walk3d::mepties`], meet though they are named apart; two systems' runs must also meet
/// in height): a tee where a run ends on another's side or leaves a riser's side between its foot
/// and its head (two at one height a cross); at a shared end, a tee (three runs), a cross (four or
/// more), or a transition (rectangular) / reducer (round) between two sizes. A fitting is counted
/// under its main run's system and carries both runs' sizes.
fn joints(runs: &[JointRun], upf: f64, st: &Settings, t: &mut Takeoff) {
    // Per service and level: the run ends.
    let mut groups: BTreeMap<(String, &str), Vec<JointRun>> = BTreeMap::new();
    for r in runs {
        groups.entry((cadaddy_walk3d::mepties::service_key(r.2), r.1.level.as_str())).or_default().push(*r);
    }
    for ((_, level), rs) in groups {
        let tol_of = |size: [f64; 2]| (size[0].max(size[1]) / 24.0 + 0.1) * upf;
        let key = |system: &str, what: &str, size: String| (st.key_level(level), st.key_system(system), what.to_string(), size);
        // Ends: (point, run index in rs, the last end).
        let ends: Vec<(Vec2, usize, bool)> = rs
            .iter()
            .enumerate()
            .flat_map(|(i, (_, r, _, _))| {
                let f = r.points.first().map(|p| (Vec2::new(p[0], p[1]), false));
                let l = if r.points.len() > 1 { r.points.last().map(|p| (Vec2::new(p[0], p[1]), true)) } else { None };
                f.into_iter().chain(l).map(move |(p, last)| (p, i, last))
            })
            .collect();
        let mut used = vec![false; ends.len()];
        // Ends a riser's tee took.
        let mut taken = vec![false; ends.len()];
        // Leaving a riser's side: an end at its plan point whose height it passes, under it and
        // over it (at the riser's foot or head they meet end to end).
        for (ri, (_, riser, rsy, goes_on)) in rs.iter().enumerate() {
            let (Some(top), [p]) = (riser.top_ft, riser.points.as_slice()) else { continue };
            let (p, rz0) = (Vec2::new(p[0], p[1]), riser.bottoms_ft.first().copied().unwrap_or(0.0));
            if !(top.is_finite() && rz0.is_finite() && top > rz0 && p.is_finite()) {
                continue;
            }
            let tol = tol_of(riser.size_in);
            // The ends leaving it, by height: (lowest, highest, branch sizes).
            let mut at: Vec<(f64, f64, Vec<[f64; 2]>)> = Vec::new();
            for (ei, (q, rj, last)) in ends.iter().enumerate() {
                let Some((_, b, _, _)) = rs.get(*rj).filter(|_| *rj != ri) else { continue };
                if b.top_ft.is_some() || used.get(ei).copied().unwrap_or(true) || q.dist(p) > tol {
                    continue;
                }
                let z0 = end_bottom(b, *last, upf);
                let z1 = z0 + depth_ft(b);
                let inch = 1.0 / 12.0;
                if !((goes_on[0] || rz0 < z0 - inch / 2.0) && (goes_on[1] || top > z1 + inch / 2.0) && meet_in_height(z0, z1, rz0, top)) {
                    continue;
                }
                for u in [used.get_mut(ei), taken.get_mut(ei)].into_iter().flatten() {
                    *u = true;
                }
                match at.iter_mut().find(|(lo, hi, _)| meet_in_height(*lo, *hi, z0, z1)) {
                    Some((lo, hi, sizes)) => {
                        (*lo, *hi) = (lo.min(z0), hi.max(z1));
                        sizes.push(b.size_in);
                    }
                    None => at.push((z0, z1, vec![b.size_in])),
                }
            }
            for (_, _, mut sizes) in at {
                sizes.sort_by(|a, b| (a[0] * a[1].max(1.0)).total_cmp(&(b[0] * b[1].max(1.0))));
                let label = |s: [f64; 2]| size_label(rsy.kind, s);
                match sizes.as_slice() {
                    [b] => *t.fittings.entry(key(&rsy.name, "tee", format!("{} x {}", label(riser.size_in), label(*b)))).or_default() += 1,
                    [..] => *t.fittings.entry(key(&rsy.name, "cross", label(riser.size_in))).or_default() += 1,
                }
            }
        }
        for (ei, (p, ri, last)) in ends.iter().enumerate() {
            let Some((_, run, sy, _)) = rs.get(*ri) else { continue };
            if taken.get(ei).copied().unwrap_or(true) {
                continue;
            }
            // Its height, for runs of another system: they meet only where they meet in height.
            let z0 = end_bottom(run, *last, upf);
            let z1 = z0 + depth_ft(run);
            // On another run's side?
            let mut on_side = None;
            for (rj, (_, other, osy, _)) in rs.iter().enumerate() {
                if rj == *ri {
                    continue;
                }
                let tol = tol_of(other.size_in);
                let pts: Vec<Vec2> = other.points.iter().take(MAX_POINTS).map(|q| Vec2::new(q[0], q[1])).collect();
                let near_end = pts.first().is_some_and(|q| q.dist(*p) <= tol) || pts.last().is_some_and(|q| q.dist(*p) <= tol);
                if near_end {
                    continue;
                }
                let Some(si) = pts.windows(2).position(|w| seg_dist(*p, w[0], w[1]) <= tol) else { continue };
                if osy.name != sy.name {
                    let oz = bottom_along(other, si, *p, upf);
                    if !meet_in_height(z0, z1, oz, oz + depth_ft(other)) {
                        continue;
                    }
                }
                on_side = Some((other, osy));
                break;
            }
            if let Some((main, msy)) = on_side {
                let size = format!("{} x {}", size_label(sy.kind, main.size_in), size_label(sy.kind, run.size_in));
                *t.fittings.entry(key(&msy.name, "tee", size)).or_default() += 1;
                if let Some(u) = used.get_mut(ei) {
                    *u = true;
                }
                continue;
            }
            if used.get(ei).copied().unwrap_or(true) {
                continue;
            }
            // Shared ends.
            let tol = tol_of(run.size_in);
            let mut at: Vec<usize> = vec![ei];
            for (ej, (q, rj, qlast)) in ends.iter().enumerate().skip(ei + 1) {
                if rj == ri || used.get(ej).copied().unwrap_or(true) || q.dist(*p) > tol {
                    continue;
                }
                if let Some((_, o, osy, _)) = rs.get(*rj)
                    && osy.name != sy.name
                    && o.top_ft.is_none()
                    && run.top_ft.is_none()
                {
                    let oz = end_bottom(o, *qlast, upf);
                    if !meet_in_height(z0, z1, oz, oz + depth_ft(o)) {
                        continue;
                    }
                }
                at.push(ej);
            }
            if at.len() < 2 {
                continue;
            }
            for e in &at {
                if let Some(u) = used.get_mut(*e) {
                    *u = true;
                }
            }
            let mut sized: Vec<([f64; 2], &str)> =
                at.iter().filter_map(|e| ends.get(*e)).filter_map(|(_, r, _)| rs.get(*r)).map(|(_, r, s, _)| (r.size_in, s.name.as_str())).collect();
            sized.sort_by(|(a, _), (b, _)| (b[0] * b[1].max(1.0)).total_cmp(&(a[0] * a[1].max(1.0))));
            // Counted under the largest run's system.
            let main_system = sized.first().map_or(sy.name.as_str(), |(_, s)| *s);
            let sizes: Vec<[f64; 2]> = sized.iter().map(|(s, _)| *s).collect();
            let label = |s: &[f64; 2]| size_label(sy.kind, *s);
            match sizes.as_slice() {
                [a, b] if (a[0] - b[0]).abs() > 1e-6 || (a[1] - b[1]).abs() > 1e-6 => {
                    let what = if sy.kind == MepKind::Duct && (a[1] > 0.0 || b[1] > 0.0) { "transition" } else { "reducer" };
                    *t.fittings.entry(key(main_system, what, format!("{} to {}", label(a), label(b)))).or_default() += 1;
                }
                [_, _] => {}
                [a, _, c] => {
                    // Sorted largest first: the main and the smallest branch.
                    *t.fittings.entry(key(main_system, "tee", format!("{} x {}", label(a), label(c)))).or_default() += 1;
                }
                [a, ..] => {
                    *t.fittings.entry(key(main_system, "cross", label(a))).or_default() += 1;
                }
                [] => {}
            }
        }
    }
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-18 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * t)
}

/// The takeoff of the spec's MEP model.
/// The built runs' lengths, by level, system (with what no plan draws apart) and size, and the
/// hangers along their straight pieces (Q6804).
fn laid_runs(sp: &BuildingSpec, st: &Settings, ps: &[built::Piece], upf: f64, t: &mut Takeoff) {
    // The spec's runs each piece was built from (by its id and system): the rows name them.
    let mut runs_of: std::collections::HashMap<(String, &str), Vec<usize>> = std::collections::HashMap::new();
    for (i, r) in sp.mep.runs.iter().enumerate().take(MAX_ITEMS) {
        runs_of.entry((super::mep::run_base(r), r.system.as_str())).or_default().push(i);
    }
    let push_runs = |to: &mut Vec<usize>, p: &built::Piece| {
        for i in runs_of.get(&(p.run.clone(), p.system.as_str())).into_iter().flatten() {
            if !to.contains(i) && to.len() < MAX_ITEMS {
                to.push(*i);
            }
        }
    };
    for p in ps {
        if !st.wants(&p.level, &p.system) {
            continue;
        }
        let lk = st.key_level(&p.level);
        let mut sk = st.key_system(&p.system);
        if let Some(m) = &p.made {
            sk = format!("{sk} ({m})");
        }
        let size = size_label(p.kind, p.size_in);
        match p.kind {
            MepKind::Duct => {
                let round = p.size_in[1] <= 0.0;
                let perim_ft = if round { std::f64::consts::PI * p.size_in[0] / 12.0 } else { 2.0 * (p.size_in[0] + p.size_in[1]) / 12.0 };
                let area = perim_ft * p.length_ft * (1.0 + st.allowance);
                let g = st.gauge(p.size_in);
                let row = t.ducts.entry((lk.clone(), sk.clone(), size.clone())).or_default();
                row.shape = if round { "round" } else { "rectangular" };
                row.gauge = g.map_or(0, |g| g.gauge);
                row.length_ft += p.length_ft;
                row.area_sqft += area;
                row.weight_lb += area * g.map_or(0.0, |g| g.lb_per_sqft);
                push_runs(&mut row.runs, p);
            }
            MepKind::Pipe | MepKind::Conduit | MepKind::Tray | MepKind::Cable => {
                let row = t.pipes.entry((lk.clone(), sk.clone(), kind_str(p.kind), size.clone())).or_default();
                row.length_ft += p.length_ft;
                row.vertical_ft += p.vertical_ft;
                push_runs(&mut row.runs, p);
            }
        }
        if p.hung.is_empty() {
            continue;
        }
        // Hangers along each straight piece on the floor; the rod from its top to the floor above
        // (none for a piece in the ground).
        let level = sp.level(&p.level);
        let floor = level.map_or(0.0, |l| l.elevation_ft) * upf;
        let height = level.map_or(0.0, |l| l.height_ft).max(0.0);
        let spacing = st.spacing(p.kind, p.size_in);
        let row = t.hangers.entry((lk, sk, kind_str(p.kind), size)).or_default();
        row.spacing_ft = spacing;
        for (plan_ft, top) in &p.hung {
            let top_ft = (top - floor) / upf;
            if !plan_ft.is_finite() || *plan_ft <= 1e-9 || !top_ft.is_finite() || top_ft < -1e-6 {
                continue;
            }
            let nf = (plan_ft / spacing).ceil().max(1.0);
            let n = if nf.is_finite() { (nf as usize).min(MAX_ITEMS) } else { 0 };
            row.count = row.count.saturating_add(n);
            row.rod_ft += n as f64 * (height - top_ft).max(0.0);
        }
    }
}

/// A built run segment's length along its body (sheet units): the centrelines of its straight
/// pieces (Q6804), what the takeoff counts it as.
pub(crate) fn run_body_length(m: &cadaddy_doc::Mesh) -> f64 {
    built::legs(m).iter().map(built::Leg::len).sum()
}

/// The model's built runs (Q6804): `None` before `model.build` has laid any.
fn built_pieces(d: &Drawing, sp: &BuildingSpec) -> Option<Vec<built::Piece>> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    built::pieces(d, upf)
}

/// The takeoff of `sp`; with the model's built runs (`built`), their lengths (and the hangers
/// along them) are the elements' own, from their bodies (Q6804): what a copy, a scale, a stretch,
/// a move or an erase made of them, a piece of a system the spec no longer names under its own.
/// A run the build never lays (its system not shown, on a level the model doesn't have) stays
/// counted from the spec.
fn takeoff(sp: &BuildingSpec, st: &Settings, types: &cadaddy_doc::bimspec::BimTypes, laid_pieces: Option<&[built::Piece]>) -> Takeoff {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut t = Takeoff::default();
    // A riser through several storeys is counted a piece per storey, each on its own level
    // (Q6493); its pieces keep the run's index.
    let given = sp.mep.runs.get(..sp.mep.runs.len().min(MAX_ITEMS)).unwrap_or_default();
    let storeys = super::risercut::all_storey_runs(sp, given, MAX_ITEMS);
    let mut counted: Vec<JointRun> = Vec::new();
    for (id, piece) in &storeys {
        let (id, r): (usize, &MepRun) = (*id, &piece.run);
        let Some(sy) = sp.mep.systems.iter().find(|s| s.name == r.system) else { continue };
        if !st.wants(&r.level, &r.system) || !r.size_in.iter().all(|v| v.is_finite()) || r.size_in[0] <= 0.0 {
            continue;
        }
        let level = sp.level(&r.level);
        let pts: Vec<Vec2> = r.points.iter().take(MAX_POINTS).map(|p| Vec2::new(p[0], p[1])).filter(|p| p.is_finite()).collect();
        let bottoms: Vec<f64> = r.bottoms_ft.iter().map(|b| if b.is_finite() { *b } else { 0.0 }).collect();
        let plan_ft: Vec<f64> = pts.windows(2).map(|w| w[0].dist(w[1]) / upf).collect();
        // A sloped drain's segments fall along them (Q6760): each one's fall, feet, and its
        // length along its fall (what `model.build` lays and the built takeoff measures, Q6800).
        let falls: Vec<f64> = plan_ft.iter().map(|l| super::plumbing::segment_fall_ft(r, l * upf, upf)).collect();
        let along_ft: f64 = plan_ft.iter().zip(&falls).map(|(l, f)| l.hypot(*f)).sum();
        let cs = corners(&pts, &bottoms, &falls);
        let rise_ft: f64 = cs.iter().map(|c| if let Corner::Drop(d) = c { *d } else { 0.0 }).sum();
        // A riser's length is its height, bottom to top.
        let riser_ft = match (r.top_ft, bottoms.first()) {
            (Some(top), Some(bot)) if pts.len() == 1 && top.is_finite() && top > *bot => top - bot,
            _ => 0.0,
        };
        let length = along_ft + rise_ft + riser_ft;
        let (lk, mut sk) = (st.key_level(&r.level), st.key_system(&r.system));
        // A run no plan draws (derived from another floor's, or inferred from a rule: a fill-in,
        // a routed path) is counted apart from the drawn (Q6216: every total shows drawn,
        // derived and inferred).
        let p = super::provenance::made_of_run(r);
        if !p.is_drawn() {
            sk = format!("{sk} ({})", p.as_str());
        }
        let size = size_label(sy.kind, r.size_in);
        let goes_on = piece.cut.as_ref().map_or([false, false], |c| [c.index > 0, c.index + 1 < c.count]);
        counted.push((id, r, sy, goes_on));
        // Laid in the model: its length and hangers are its elements' (below). A run the build
        // never lays (its system not shown, a level the model doesn't have) stays the spec's.
        let laid = laid_pieces.is_some() && sy.show && level.is_some();

        match sy.kind {
            _ if laid => {}
            MepKind::Duct => {
                let round = r.size_in[1] <= 0.0;
                let perim_ft = if round { std::f64::consts::PI * r.size_in[0] / 12.0 } else { 2.0 * (r.size_in[0] + r.size_in[1]) / 12.0 };
                let area = perim_ft * length * (1.0 + st.allowance);
                let g = st.gauge(r.size_in);
                let row = t.ducts.entry((lk.clone(), sk.clone(), size.clone())).or_default();
                row.shape = if round { "round" } else { "rectangular" };
                row.gauge = g.map_or(0, |g| g.gauge);
                row.length_ft += length;
                row.area_sqft += area;
                row.weight_lb += area * g.map_or(0.0, |g| g.lb_per_sqft);
                row.runs.push(id);
            }
            MepKind::Pipe | MepKind::Conduit | MepKind::Tray | MepKind::Cable => {
                let row = t.pipes.entry((lk.clone(), sk.clone(), kind_str(sy.kind), size.clone())).or_default();
                row.length_ft += length;
                // Its drops and a riser's height stand up; along its plan it lies (Q6964).
                row.vertical_ft += rise_ft + riser_ft;
                row.runs.push(id);
            }
        }

        for c in &cs {
            let what = match c {
                Corner::Elbow(deg) => elbow_name(*deg),
                Corner::Drop(_) => if sy.kind == MepKind::Duct { "drop" } else { "offset" }.to_string(),
            };
            *t.fittings.entry((lk.clone(), sk.clone(), what, size.clone())).or_default() += 1;
        }

        if laid {
            continue;
        }
        // Hangers along each straight plan segment; the rod from the top of the run to the
        // floor above.
        let spacing = st.spacing(sy.kind, r.size_in);
        let section_ft = if r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] } / 12.0;
        let height = level.map_or(0.0, |l| l.height_ft).max(0.0);
        let row = t.hangers.entry((lk, sk, kind_str(sy.kind), size)).or_default();
        row.spacing_ft = spacing;
        for (i, l) in plan_ft.iter().enumerate() {
            if !l.is_finite() || *l <= 1e-9 {
                continue;
            }
            // At the segment's middle: a sloped drain's half its fall under its start.
            let top = bottoms.get(i).copied().unwrap_or(0.0) - falls.get(i).copied().unwrap_or(0.0) / 2.0 + section_ft;
            // A run in the ground (below its floor: a buried conduit, a drain under the slab)
            // hangs from nothing.
            if top < -1e-6 {
                continue;
            }
            let nf = (l / spacing).ceil().max(1.0);
            let n = if nf.is_finite() { (nf as usize).min(MAX_ITEMS) } else { 0 };
            row.count = row.count.saturating_add(n);
            row.rod_ft += n as f64 * (height - top).max(0.0);
        }
    }
    joints(&counted, upf, st, &mut t);
    if let Some(ps) = laid_pieces {
        laid_runs(sp, st, ps, upf, &mut t);
    }

    for term in sp.mep.terminals.iter().take(MAX_ITEMS) {
        if !st.wants(&term.level, &term.system) {
            continue;
        }
        let kind = sp.mep.systems.iter().find(|s| s.name == term.system).map_or(MepKind::Duct, |s| s.kind);
        let size = if term.size_in[1] > 0.0 { size_label(MepKind::Duct, term.size_in) } else { size_label(kind, term.size_in) };
        *t.terminals.entry((st.key_level(&term.level), st.key_system(&term.system), term.terminal_kind.clone(), size)).or_default() += 1;
    }

    // A through-wall unit's wall sleeve and outside grille (Q6546, M-THROUGH-WALL): bought with it.
    let through_wall = super::throughwall::Rule::load();
    for e in sp.mep.equipment.iter().take(MAX_ITEMS) {
        let level_ok = st.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(&e.level));
        let system_ok = st.system.as_deref().is_none_or(|s| e.systems.iter().any(|x| x.eq_ignore_ascii_case(s)));
        if !level_ok || !system_ok {
            continue;
        }
        let w = (e.max[0] - e.min[0]).abs() / upf;
        let dp = (e.max[1] - e.min[1]).abs() / upf;
        let size = if e.round {
            format!("{}Ø x {} H", ft_in(w.min(dp)), ft_in(e.height_ft))
        } else {
            format!("{} x {} x {} H", ft_in(w), ft_in(dp), ft_in(e.height_ft))
        };
        let mut row = json!({
            "tag": e.tag, key::KIND: e.kind, key::LEVEL: e.level, "systems": e.systems, "size": size,
            "title": e.title, "properties": e.properties,
        });
        // What a piece no plan draws is by the documents (a duct's termination, Q6918), and why.
        if let Some(m) = e.sources.get("made").filter(|m| cadaddy_walk3d::Made::parse(m).is_some_and(|m| !m.is_drawn())) {
            row["made"] = json!(m);
            row["basis"] = json!(e.sources.get("basis").map_or("", String::as_str).chars().take(300).collect::<String>());
        }
        if !e.round && through_wall.names(&e.kind) {
            let face = format!("{} x {} H", ft_in(w.max(dp)), ft_in(e.height_ft));
            row["through_wall"] = json!({
                "sleeve": format!("{face}, {} in deep (the wall's depth where thicker)", through_wall.sleeve_depth_in),
                "grille": face,
                "rule": super::throughwall::RULE,
            });
        }
        t.equipment.push(row);
    }
    t.equipment.sort_by(|a, b| (a[key::LEVEL].as_str(), a["tag"].as_str()).cmp(&(b[key::LEVEL].as_str(), b["tag"].as_str())));
    let gear_level = |tag: &str| sp.mep.equipment.iter().find(|e| e.tag == tag).map(|e| e.level.clone()).unwrap_or_default();
    let on_level = |tag: &str| st.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(&gear_level(tag)));
    if st.system.is_none() {
        t.lug_kits = super::gear::lug_kits(sp).into_iter().filter(|k| on_level(k["gear"].as_str().unwrap_or_default())).collect();
        t.labor = super::gear::labor(sp).into_iter().filter(|k| on_level(k["gear"].as_str().unwrap_or_default())).collect();
        t.concrete = super::concrete::mep_rows(sp, types, st.level.as_deref());
    }
    t
}

impl Takeoff {
    fn to_json(&self, st: &Settings) -> Value {
        let ducts: Vec<Value> = self
            .ducts
            .iter()
            .map(|((l, s, size), r)| {
                json!({key::LEVEL: l, key::SYSTEM: s, "shape": r.shape, "size": size, "gauge": r.gauge, "length_ft": r2(r.length_ft),
                    "area_sqft": r2(r.area_sqft), "weight_lb": r2(r.weight_lb), "runs": r.runs})
            })
            .collect();
        let pipes: Vec<Value> = self
            .pipes
            .iter()
            .map(|((l, s, k, size), r)| {
                let (horizontal, vertical) = split_ft(r);
                json!({key::LEVEL: l, key::SYSTEM: s, key::KIND: k, "size": size, "length_ft": r2(r.length_ft),
                    "horizontal_ft": horizontal, "vertical_ft": vertical, "runs": r.runs})
            })
            .collect();
        let fittings: Vec<Value> =
            self.fittings.iter().map(|((l, s, ty, size), n)| json!({key::LEVEL: l, key::SYSTEM: s, "type": ty, "size": size, "count": n})).collect();
        let terminals: Vec<Value> = self
            .terminals
            .iter()
            .map(|((l, s, k, size), n)| json!({key::LEVEL: l, key::SYSTEM: s, key::KIND: k, "size": size, "count": n}))
            .collect();
        let hangers: Vec<Value> = self
            .hangers
            .iter()
            .filter(|(_, r)| r.count > 0)
            .map(|((l, s, k, size), r)| json!({key::LEVEL: l, key::SYSTEM: s, key::KIND: k, "size": size, "spacing_ft": r.spacing_ft, "count": r.count, "rod_ft": r2(r.rod_ft)}))
            .collect();
        let sum_len = |k: &str| r2(self.pipes.iter().filter(|((_, _, x, _), _)| *x == k).map(|(_, r)| r.length_ft).sum());
        let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
        for e in &self.equipment {
            *by_kind.entry(e[key::KIND].as_str().unwrap_or("").to_string()).or_default() += 1;
        }
        let gauge_json = |g: &[Gauge]| -> Vec<Value> {
            g.iter().map(|g| json!({"max_in": if g.max_in.is_finite() { json!(g.max_in) } else { Value::Null }, "gauge": g.gauge, "lb_per_sqft": g.lb_per_sqft})).collect()
        };
        // Every total split by what the work is by the documents (Q6216): a row of work no plan
        // draws says so after its system (`CW (inferred)`).
        let made_of = |sk: &str| {
            let t = sk.trim_end();
            if t.ends_with("(inferred)") {
                "inferred"
            } else if t.ends_with("(derived)") {
                "derived"
            } else {
                "drawn"
            }
        };
        let mut by_made = serde_json::Map::new();
        for m in ["drawn", "derived", "inferred"] {
            let len = |kind: &str| r2(self.pipes.iter().filter(|((_, sk, x, _), _)| *x == kind && made_of(sk) == m).map(|(_, r)| r.length_ft).sum());
            by_made.insert(
                m.to_string(),
                json!({
                    "duct_length_ft": r2(self.ducts.iter().filter(|((_, sk, _), _)| made_of(sk) == m).map(|(_, r)| r.length_ft).sum()),
                    "pipe_length_ft": len("pipe"),
                    "conduit_length_ft": len("conduit"),
                }),
            );
        }
        let mut out = json!({
            "ducts": ducts, "pipes": pipes, "fittings": fittings, "terminals": terminals,
            "equipment": self.equipment, "hangers": hangers, "lug_kits": self.lug_kits, "labor_conditions": self.labor, "labels": self.labels, "grounding": self.grounding,
            "concrete": self.concrete.iter().map(|r| json!({"category": r.first(), key::LEVEL: r.get(1), "element": r.get(2), "item": r.get(3), "size": r.get(4), "quantity": r.get(6).and_then(|q| q.parse::<f64>().ok()), "unit": r.get(7)})).collect::<Vec<_>>(),
            "totals": {
                "duct_length_ft": r2(self.ducts.values().map(|r| r.length_ft).sum()),
                "duct_area_sqft": r2(self.ducts.values().map(|r| r.area_sqft).sum()),
                "duct_weight_lb": r2(self.ducts.values().map(|r| r.weight_lb).sum()),
                "pipe_length_ft": sum_len("pipe"),
                // Of it, the pipe no plan draws (derived from another floor's, or inferred).
                "pipe_length_ft_filled_in": r2(self.pipes.iter().filter(|((_, sk, x, _), _)| *x == "pipe" && made_of(sk) != "drawn").map(|(_, r)| r.length_ft).sum()),
                "conduit_length_ft": sum_len("conduit"),
                "fittings": self.fittings.values().sum::<usize>(),
                "terminals": self.terminals.values().sum::<usize>(),
                "equipment": self.equipment.len(),
                "equipment_by_kind": by_kind,
                "hangers": self.hangers.values().map(|r| r.count).fold(0usize, usize::saturating_add),
                "hanger_rod_ft": r2(self.hangers.values().map(|r| r.rod_ft).sum()),
            },
            "gauge_table": {"rectangular": gauge_json(&st.rect), "round": gauge_json(&st.round), "allowance_pct": st.allowance * 100.0},
        });
        out["totals"]["by_made"] = Value::Object(by_made);
        out["totals"]["pipe_by_system"] = self.pipe_by_system();
        out
    }

    /// Each pipe system's feet in the parts a plan-measured check compares (Q6964): `drawn_ft`
    /// (the pipe the plans draw, a typical floor's copies, `derived_ft`, among it; of it,
    /// `drawn_vertical_ft` stands up: a drawn riser or stack), `inferred_horizontal_ft` (the
    /// arms, stub-outs, branches and mains no plan draws) and `vertical_ft` (the vertical pipe no
    /// plan draws: fixture legs, inferred risers and stacks, drops); `horizontal_ft` is drawn
    /// plus inferred horizontal, and the three parts sum to `total_ft`, the system's pipe on the
    /// takeoff's lines.
    fn pipe_by_system(&self) -> Value {
        let mut by: BTreeMap<String, PipeSplit> = BTreeMap::new();
        for ((_, sk, kind, _), r) in &self.pipes {
            if *kind != "pipe" {
                continue;
            }
            let (system, made) = match sk.trim_end().rsplit_once(" (") {
                Some((b, m)) if m.ends_with(')') => (b.trim_end(), m.trim_end_matches(')')),
                _ => (sk.trim_end(), "drawn"),
            };
            let (horizontal, vertical) = split_ft(r);
            let x = by.entry(system.to_string()).or_default();
            match made {
                "inferred" => {
                    x.inferred_horizontal += horizontal;
                    x.vertical += vertical;
                }
                m => {
                    x.drawn += horizontal + vertical;
                    x.drawn_vertical += vertical;
                    if m == "derived" {
                        x.derived += horizontal + vertical;
                    }
                }
            }
        }
        Value::Object(by.into_iter().map(|(k, x)| (k, x.json())).collect())
    }

    /// The takeoff as one flat table (header first), the part asked for: what a spreadsheet,
    /// the CSV and the drawing's table show.
    fn rows(&self, part: &str) -> Vec<Vec<String>> {
        let n = |v: f64| format!("{}", r2(v));
        let mut out = vec![
            ["Category", "Level", "System", "Item", "Size", "Gauge", "Quantity", "Unit", "Area (sq ft)", "Weight (lb)"].map(String::from).to_vec(),
        ];
        let all = part == "all";
        if all || part == "ducts" {
            for ((l, s, size), r) in &self.ducts {
                out.push(vec![
                    "Duct".into(),
                    l.clone(),
                    s.clone(),
                    format!("{} duct", r.shape),
                    size.clone(),
                    r.gauge.to_string(),
                    n(r.length_ft),
                    "ft".into(),
                    n(r.area_sqft),
                    n(r.weight_lb),
                ]);
            }
        }
        if all || part == "pipes" {
            for ((l, s, k, size), r) in &self.pipes {
                let cat = if *k == "conduit" { "Conduit" } else { "Pipe" };
                out.push(vec![
                    cat.into(),
                    l.clone(),
                    s.clone(),
                    k.to_string(),
                    size.clone(),
                    String::new(),
                    n(r.length_ft),
                    "ft".into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        if all || part == "fittings" {
            for ((l, s, ty, size), c) in &self.fittings {
                out.push(vec![
                    "Fitting".into(),
                    l.clone(),
                    s.clone(),
                    ty.clone(),
                    size.clone(),
                    String::new(),
                    c.to_string(),
                    "ea".into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        if all || part == "terminals" {
            for ((l, s, k, size), c) in &self.terminals {
                out.push(vec![
                    "Terminal".into(),
                    l.clone(),
                    s.clone(),
                    k.clone(),
                    size.clone(),
                    String::new(),
                    c.to_string(),
                    "ea".into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        if all || part == "equipment" {
            for e in &self.equipment {
                let sys = e["systems"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                let item = format!("{} {}", e["tag"].as_str().unwrap_or(""), e[key::KIND].as_str().unwrap_or("")).trim().to_string();
                out.push(vec![
                    "Equipment".into(),
                    e[key::LEVEL].as_str().unwrap_or("").into(),
                    sys,
                    item,
                    e["size"].as_str().unwrap_or("").into(),
                    String::new(),
                    "1".into(),
                    "ea".into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        if all || part == "lug_kits" {
            // Required items: lugs ordered separately from their gear, each with its bolt kit.
            for k in &self.lug_kits {
                let gear = k["gear"].as_str().unwrap_or("");
                let level = sp_level(&self.equipment, gear);
                let at = format!("{gear} {}", k["point"].as_str().unwrap_or(""));
                let mut line = |item: String, qty: &Value| {
                    out.push(vec![
                        "Lug kit".into(),
                        level.clone(),
                        at.clone(),
                        item,
                        String::new(),
                        String::new(),
                        qty.to_string(),
                        "ea".into(),
                        String::new(),
                        String::new(),
                    ]);
                };
                line(format!("lug, {}", k["lug"].as_str().unwrap_or("")), &k["lugs"]);
                line(format!("bolt, {}", k["bolt"].as_str().unwrap_or("")), &k["bolts"]);
                line("nut".into(), &k["nuts"]);
                line("flat washer".into(), &k["flat_washers"]);
                line("Belleville washer".into(), &k["belleville_washers"]);
            }
        }
        for (name, cat, list) in [("labels", "Labels", &self.labels), ("grounding", "Grounding", &self.grounding)] {
            if !(all || part == name) {
                continue;
            }
            for l in list {
                let mut item = l["item"].as_str().unwrap_or("").to_string();
                if let Some(note) = l["note"].as_str().filter(|n| !n.is_empty()) {
                    item = format!("{item} ({note})");
                }
                out.push(vec![
                    cat.into(),
                    String::new(),
                    String::new(),
                    item,
                    String::new(),
                    String::new(),
                    l["qty"].to_string(),
                    l["unit"].as_str().unwrap_or("ea").into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        if all || part == "concrete" {
            // Pads, bases and encasement: ours, or listed as by others so nobody assumes them.
            out.extend(self.concrete.iter().cloned());
        }
        if all || part == "hangers" {
            for ((l, s, k, size), r) in self.hangers.iter().filter(|(_, r)| r.count > 0) {
                let item = format!("{k} hanger @ {}' (rod {} ft)", n(r.spacing_ft), n(r.rod_ft));
                out.push(vec![
                    "Hanger".into(),
                    l.clone(),
                    s.clone(),
                    item,
                    size.clone(),
                    String::new(),
                    r.count.to_string(),
                    "ea".into(),
                    String::new(),
                    String::new(),
                ]);
            }
        }
        out
    }
}

/// The level of the equipment tagged `tag` in the takeoff's equipment list.
fn sp_level(equipment: &[Value], tag: &str) -> String {
    equipment.iter().find(|e| e["tag"].as_str() == Some(tag)).and_then(|e| e[key::LEVEL].as_str()).unwrap_or_default().to_string()
}

/// A CSV field: quoted when it holds a comma, quote or line break; text a spreadsheet would run
/// as a formula (`=`, `+`, `-`, `@` and not a number) starts with an apostrophe.
fn csv_field(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']) && text.parse::<f64>().is_err();
    let t = if formula { format!("'{text}") } else { text.to_string() };
    if t.contains([',', '"', '\n', '\r']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t }
}

fn csv(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for r in rows {
        out.push_str(&r.iter().map(|c| csv_field(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}

const PARTS: [&str; 11] = ["all", "ducts", "pipes", "fittings", "terminals", "equipment", "hangers", "lug_kits", "labels", "grounding", "concrete"];

// ---------------- linked tables ----------------

fn tag(v: String) -> RawTag {
    RawTag { code: 1000, value: v.chars().take(250).collect() }
}

/// Push a JSON value into xdata as `prefix:<chunk>` tags, each at most 250 chars.
fn push_json_tags(x: &mut Vec<RawTag>, prefix: &str, v: &Value) {
    let s = v.to_string();
    let limit = 250 - prefix.len() - 1; // "prefix:" + chunk
    let mut pos = 0;
    while pos < s.len() {
        let end = (pos + limit).min(s.len());
        x.push(tag(format!("{prefix}:{}", &s[pos..end])));
        pos = end;
    }
}

/// Read chunked JSON tags back from xdata (returns None if no chunks found).
fn read_json_tags(tags: &[(&str, &str)], prefix: &str) -> Option<Value> {
    let mut buf = String::new();
    for &(k, v) in tags {
        if k == prefix {
            buf.push_str(v);
        }
    }
    if buf.is_empty() { None } else { serde_json::from_str(&buf).ok() }
}

/// The settings a linked table keeps (in its xdata), to count again with.
fn link_xdata(p: &Value, part: &str) -> Vec<RawTag> {
    let mut x = vec![RawTag { code: 1001, value: APP.into() }, tag(format!("part:{part}"))];
    for k in [key::LEVEL, key::SYSTEM, "group_by"] {
        if let Some(v) = str_param(p, k) {
            x.push(tag(format!("{k}:{v}")));
        }
    }
    x.push(tag(format!("allowance_pct:{}", p.get("allowance_pct").and_then(Value::as_f64).unwrap_or(0.0))));
    if let Some(g) = p.get("gauges").filter(|v| !v.is_null()) {
        push_json_tags(&mut x, "gauges", g);
    }
    if let Some(g) = p.get("round_gauges").filter(|v| !v.is_null()) {
        push_json_tags(&mut x, "round_gauges", g);
    }
    if let Some(h) = p.get("hanger_spacing_ft").filter(|v| !v.is_null()) {
        push_json_tags(&mut x, "hanger_spacing_ft", h);
    }
    x
}

/// A linked table's settings back from its xdata (None: not a takeoff table).
fn link_params(xdata: &[RawTag]) -> Option<(Value, String)> {
    let at = xdata.iter().position(|t| t.code == 1001 && t.value == APP)?;
    let mut p = json!({});
    let mut part = "all".to_string();
    let tags: Vec<(&str, &str)> = xdata.iter().skip(at + 1).take_while(|t| t.code != 1001).filter_map(|t| t.value.split_once(':')).collect();
    for &(k, v) in &tags {
        match k {
            "part" => part = v.to_string(),
            key::LEVEL | key::SYSTEM | "group_by" => p[k] = json!(v),
            "allowance_pct" => p[k] = json!(v.parse::<f64>().unwrap_or(0.0)),
            _ => {}
        }
    }
    if let Some(g) = read_json_tags(&tags, "gauges") {
        p["gauges"] = g;
    }
    if let Some(g) = read_json_tags(&tags, "round_gauges") {
        p["round_gauges"] = g;
    }
    if let Some(h) = read_json_tags(&tags, "hanger_spacing_ft") {
        p["hanger_spacing_ft"] = h;
    }
    Some((p, part))
}

fn table_title(p: &Value) -> String {
    let mut t = "MEP Quantities".to_string();
    for k in [key::LEVEL, key::SYSTEM] {
        if let Some(v) = str_param(p, k) {
            t.push_str(&format!(" — {v}"));
        }
    }
    t
}

fn table_style(d: &Drawing) -> cadaddy_doc::TableStyle {
    let cur = d.header.str("CTABLESTYLE", "Standard");
    d.table_styles.iter().find(|t| t.name.eq_ignore_ascii_case(&cur)).or(d.table_styles.first()).cloned().unwrap_or_default()
}

fn make(d: &Drawing, at: Vec2, rows: &[Vec<String>], p: &Value) -> cadaddy_doc::Table {
    let st = table_style(d);
    let header = rows.first().cloned();
    let body: Vec<Vec<String>> = rows.iter().skip(1).take(MAX_TABLE_ROWS).cloned().collect();
    let cols = header.as_ref().map_or(1, Vec::len);
    let mut t = super::table::make_table(&st, at, body.len(), cols, None, None, Some(&table_title(p)), header, &body);
    // Item and size columns are wider.
    for (i, w) in t.col_widths.iter_mut().enumerate() {
        *w = st.text_height
            * if i == 3 {
                22.0
            } else if i == 4 || i == 2 {
                10.0
            } else {
                7.0
            };
    }
    t
}

/// Rebuild every linked takeoff table in model space from `sp`. The number refreshed.
pub(crate) fn refresh(d: &mut Drawing, sp: &BuildingSpec) -> usize {
    let linked: Vec<(Handle, Value, String, Vec2)> = d
        .model
        .iter_kinds(cadaddy_doc::KIND_TABLE)
        .filter_map(|e| {
            let EntityKind::Table(t) = &e.kind else { return None };
            let (p, part) = link_params(&e.common.xdata)?;
            Some((e.handle, p, part, Vec2::new(t.insert.x, t.insert.y)))
        })
        .take(MAX_TABLES)
        .collect();
    let mut n = 0;
    // The built runs, measured once for every table (Q6804).
    let mut measured: Option<Option<Vec<built::Piece>>> = None;
    for (h, p, part, at) in linked {
        let Ok(st) = settings("mep.qty", &p) else { continue };
        let laid = measured.get_or_insert_with(|| built_pieces(d, sp)).as_deref();
        let mut tk = takeoff(sp, &st, &d.bim_types, laid);
        if st.system.is_none() {
            tk.labels = super::labels::bom(sp, d);
            tk.grounding = super::grounding::takeoff(sp, d);
        }
        let rows = tk.rows(&part);
        let mut t = make(d, at, &rows, &p);
        if let Some(EntityKind::Table(old)) = d.entity(h).map(|e| &e.kind) {
            t.style = old.style.clone();
            t.text_height = old.text_height;
            // Keep the column widths the user set.
            if old.col_widths.len() == t.col_widths.len() {
                t.col_widths = old.col_widths.clone();
            }
        }
        if d.modify_entity(h, |e| e.kind = EntityKind::Table(Box::new(t))).is_ok() {
            n += 1;
        }
    }
    n
}

// ---------------- commands ----------------

fn run_qty(s: &mut Session, p: &Value) -> Result<Value> {
    // The file it writes: never a drawing's name or the open drawing's file, and an existing file
    // only with force: true (checked before anything is worked out).
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = str_param(p, "file").filter(|x| !x.trim().is_empty()) {
        super::exchange::guard_output(s, "mep.qty", p, path)?;
    }
    let (sp, _) = current(s, "mep.qty")?;
    // Several buildings from one set of plans (Q6292): a shared plan's runs once per building.
    let sp = super::buildings::per_building(&sp).unwrap_or(sp);
    let st = settings("mep.qty", p)?;
    if let Some(l) = &st.level
        && sp.level(l).is_none()
    {
        return Err(bad("mep.qty", format!("there is no level named {l}")));
    }
    let laid = built_pieces(s.doc()?, &sp);
    let mut t = takeoff(&sp, &st, &s.doc()?.bim_types, laid.as_deref());
    if st.system.is_none() {
        t.labels = super::labels::bom(&sp, s.doc()?);
        t.grounding = super::grounding::takeoff(&sp, s.doc()?);
    }
    let rows = t.rows("all");
    let mut out = t.to_json(&st);
    out["rows"] = json!(rows.len().saturating_sub(1));
    out["csv"] = json!(csv(&rows));

    if let Some(path) = str_param(p, "file").filter(|x| !x.trim().is_empty()) {
        let format = match str_param(p, "format") {
            Some(f) => f.to_ascii_lowercase(),
            None => std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("csv").to_ascii_lowercase(),
        };
        let bytes = match format.as_str() {
            "csv" => csv(&rows).into_bytes(),
            "xlsx" => super::table::xlsx::write(&rows, "MEP Quantities").map_err(|e| bad("mep.qty", e))?,
            _ => return Err(bad("mep.qty", "`format` is csv or xlsx")),
        };
        out["format"] = json!(format);
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::writefile::write(path, &bytes).map_err(|e| crate::EngineError::Other(format!("{path}: {e}")))?;
            out["path"] = json!(path);
        }
        #[cfg(target_arch = "wasm32")]
        {
            out["data"] = json!(super::file::base64_encode(&bytes));
        }
    }

    if let Some(tp) = p.get("table").filter(|v| !v.is_null()) {
        let at = point_req("mep.qty", tp, "at")?;
        let part = str_param(tp, "part").unwrap_or("all");
        if !PARTS.contains(&part) {
            return Err(bad("mep.qty", format!("table `part` is one of {}", PARTS.join(", "))));
        }
        let rows = t.rows(part);
        let table = make(s.doc()?, at, &rows, p);
        let layer = s.doc()?.header.str("CLAYER", "0");
        let common = Common { layer: layer.into(), xdata: link_xdata(p, part).into(), ..Common::default() };
        let h = s.doc_mut()?.add(&Space::Model, common, EntityKind::Table(Box::new(table)))?;
        out["table"] = json!(h.hex());
    }
    s.echo(format!(
        "MEP quantities: {} ft of duct ({} sq ft, {} lb), {} ft of pipe, {} ft of conduit, {} fittings, {} terminals, {} equipment, {} hangers.",
        out["totals"]["duct_length_ft"],
        out["totals"]["duct_area_sqft"],
        out["totals"]["duct_weight_lb"],
        out["totals"]["pipe_length_ft"],
        out["totals"]["conduit_length_ft"],
        out["totals"]["fittings"],
        out["totals"]["terminals"],
        out["totals"]["equipment"],
        out["totals"]["hangers"]
    ));
    // The pipe a plan-measured check compares apart from the vertical legs (Q6964).
    if out["totals"]["pipe_by_system"].as_object().is_some_and(|o| !o.is_empty()) {
        s.echo(pipe_split_line(&out["totals"]["pipe_by_system"]));
    }
    Ok(out)
}

fn run_refresh(s: &mut Session, _: &Value) -> Result<Value> {
    let (sp, _) = current(s, "mep.qty.refresh")?;
    let sp = super::buildings::per_building(&sp).unwrap_or(sp);
    let n = refresh(s.doc_mut()?, &sp);
    Ok(json!({ "tables": n }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_file_is_replaced_only_with_force() {
        let dir = std::env::temp_dir().join(format!("cadaddy-mepqty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let f = dir.join("qty.csv");
        std::fs::write(&f, "theirs").expect("write");
        let mut s = crate::Session::new();
        s.execute("new", &serde_json::json!({})).expect("new");
        let err = s.execute("mep.qty", &serde_json::json!({"file": f.to_string_lossy()})).expect_err("refused");
        assert!(err.to_string().contains("already exists"), "{err}");
        assert_eq!(std::fs::read_to_string(&f).expect("read"), "theirs");
        // With force it goes on (to what the drawing has: no spec here).
        let forced = s.execute("mep.qty", &serde_json::json!({"file": f.to_string_lossy(), "force": true}));
        assert!(forced.as_ref().is_err_and(|e| !e.to_string().contains("already exists")) || forced.is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sizes_read_as_printed() {
        assert_eq!(inches(0.75), "3/4\"");
        assert_eq!(inches(1.5), "1-1/2\"");
        assert_eq!(inches(10.0), "10\"");
        assert_eq!(inches(f64::NAN), "?");
        assert_eq!(size_label(MepKind::Duct, [24.0, 12.0]), "24x12");
        assert_eq!(size_label(MepKind::Duct, [10.0, 0.0]), "10\"Ø");
        assert_eq!(size_label(MepKind::Pipe, [2.0, 0.0]), "2\"");
        assert_eq!(ft_in(4.5), "4'-6\"");
    }

    #[test]
    fn gauges_by_longer_side_or_diameter() {
        let st = Settings::default();
        assert_eq!(st.gauge([12.0, 8.0]).map(|g| g.gauge), Some(26));
        assert_eq!(st.gauge([8.0, 24.0]).map(|g| g.gauge), Some(24), "the longer side decides");
        assert_eq!(st.gauge([60.0, 20.0]).map(|g| g.gauge), Some(20));
        assert_eq!(st.gauge([120.0, 20.0]).map(|g| g.gauge), Some(18));
        assert_eq!(st.gauge([20.0, 0.0]).map(|g| g.gauge), Some(22), "round: 19–30\" is 22 ga");
    }

    #[test]
    fn a_buried_run_hangs_from_nothing() {
        let mut sp: BuildingSpec = serde_json::from_value(serde_json::json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10}],
            "mep": {"systems": [{"name": "E-UG", "layer": "E-UG", "kind": "conduit", "size_in": [1, 0], "bottom_ft": -2, "show": true}]}
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        let run = |bottom: f64| super::super::printcond::run("E-UG", "L1", "", vec![[0.0, 0.0], [600.0, 0.0]], 1.0, bottom);
        sp.mep.runs = vec![run(-2.0)];
        let types = cadaddy_doc::bimspec::BimTypes::default();
        let buried = takeoff(&sp, &Settings::default(), &types, None);
        assert_eq!(buried.hangers.values().map(|r| r.count).sum::<usize>(), 0);
        sp.mep.runs = vec![run(9.0)];
        let overhead = takeoff(&sp, &Settings::default(), &types, None);
        assert!(overhead.hangers.values().map(|r| r.count).sum::<usize>() > 0);
    }

    #[test]
    fn a_riser_is_as_long_as_it_rises() {
        let sp: BuildingSpec = serde_json::from_value(serde_json::json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10}],
            "mep": {
                "systems": [{"name": "EA", "layer": "M-EXH", "kind": "duct", "size_in": [4, 0], "bottom_ft": 9, "show": true}],
                "runs": [
                    {"system": "EA", "level": "L1", "points": [[0, 0], [120, 0]], "size_in": [4, 0], "bottoms_ft": [9]},
                    {"system": "EA", "level": "L1", "points": [[120, 0]], "size_in": [4, 0], "bottoms_ft": [9], "top_ft": 29}
                ]
            }
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        let t = takeoff(&sp, &Settings::default(), &cadaddy_doc::bimspec::BimTypes::default(), None);
        let ft: f64 = t.ducts.values().map(|r| r.length_ft).sum();
        assert!((ft - 30.0).abs() < 1e-9, "10 ft across and 20 ft up: {ft}");
    }

    /// Q6800: a sloped drain (Q6760) laid as `plumbing::fall_to_outlets` lays it, each segment
    /// starting where the one before it ended, its fall along it. Its takeoff is its length along
    /// the fall, its bend an elbow: the fall is never a drop at each corner (the spec's takeoff
    /// counted each segment's fall again as a rise and bought an offset for the elbow, so a sloped
    /// drawn run grew past what the plans read). The built model measures the same.
    #[test]
    fn a_sloped_drain_is_its_length_along_its_fall_and_its_bend_an_elbow() {
        let fall = 20.0 * 0.25 / 12.0;
        let sp: BuildingSpec = serde_json::from_value(serde_json::json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10}],
            "mep": {
                "systems": [{"name": "SAN", "layer": "P-SAN", "kind": "pipe", "size_in": [2, 0], "bottom_ft": 9, "show": true}],
                "runs": [
                    {"system": "SAN", "level": "L1", "points": [[0, 0], [240, 0], [240, 240]], "size_in": [2, 0],
                     "bottoms_ft": [9.0, 9.0 - fall], "slope_in_per_ft": 0.25},
                    // A level run stepping down at its bend: a real drop.
                    {"system": "SAN", "level": "L1", "points": [[0, 600], [240, 600], [240, 840]], "size_in": [2, 0],
                     "bottoms_ft": [9.0, 8.0]}
                ]
            }
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        let types = cadaddy_doc::bimspec::BimTypes::default();
        let along = 2.0 * 20.0_f64.hypot(fall);
        let mut one = sp.clone();
        one.mep.runs.truncate(1);
        let t = takeoff(&one, &Settings::default(), &types, None);
        let ft: f64 = t.pipes.values().map(|r| r.length_ft).sum();
        assert!((ft - along).abs() < 1e-9, "40 ft along a {fall} ft fall per leg: {ft} (not {})", 40.0 + fall);
        let fits: Vec<(&str, usize)> = t.fittings.iter().map(|((_, _, ty, _), n)| (ty.as_str(), *n)).collect();
        assert_eq!(fits, [("elbow 90°", 1)], "its bend is an elbow, no offset");
        // The step in the level run is still a drop: its rise counted, an offset bought.
        let t2 = takeoff(&sp, &Settings::default(), &types, None);
        let ft2: f64 = t2.pipes.values().map(|r| r.length_ft).sum();
        assert!((ft2 - along - 41.0).abs() < 1e-9, "{ft2}");
        assert_eq!(t2.fittings.iter().filter(|((_, _, ty, _), _)| ty == "offset").map(|(_, n)| *n).sum::<usize>(), 1);
        // Its ends' heights and a point along it: the fall from where each segment starts.
        let r = &one.mep.runs[0];
        assert!((end_bottom(r, false, 12.0) - 9.0).abs() < 1e-12);
        assert!((end_bottom(r, true, 12.0) - (9.0 - 2.0 * fall)).abs() < 1e-12);
        assert!((bottom_along(r, 1, Vec2::new(240.0, 120.0), 12.0) - (9.0 - 1.5 * fall)).abs() < 1e-12);
        // The model built from it measures the same length (Q6804's takeoff of the bodies).
        let mut d = Drawing::default();
        super::super::mep::build_with(&mut d, &one, false);
        let laid = built_pieces(&d, &one);
        assert!(laid.is_some(), "the run is built");
        let tb = takeoff(&one, &Settings::default(), &types, laid.as_deref());
        let ftb: f64 = tb.pipes.values().map(|r| r.length_ft).sum();
        assert!((ftb - along).abs() < 0.01, "built {ftb} vs the spec's {along}");
        assert_eq!(tb.fittings, t.fittings);
    }

    #[test]
    fn hanger_spacing_by_size() {
        let st = Settings::default();
        assert_eq!(st.spacing(MepKind::Pipe, [0.75, 0.0]), 6.0);
        assert_eq!(st.spacing(MepKind::Pipe, [2.0, 0.0]), 8.0);
        assert_eq!(st.spacing(MepKind::Pipe, [4.0, 0.0]), 10.0);
        assert_eq!(st.spacing(MepKind::Pipe, [6.0, 0.0]), 12.0);
        assert_eq!(st.spacing(MepKind::Duct, [24.0, 12.0]), 8.0);
        assert_eq!(st.spacing(MepKind::Duct, [12.0, 0.0]), 10.0);
    }

    #[test]
    fn corners_are_elbows_and_drops() {
        let pts = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0), Vec2::new(30.0, 20.0)];
        let c = corners(&pts, &[9.0, 9.0, 8.0, 8.0], &[]);
        assert!(matches!(c.first(), Some(Corner::Elbow(d)) if (d - 90.0).abs() < 1e-6), "{c:?}");
        assert!(matches!(c.get(1), Some(Corner::Drop(d)) if (d - 1.0).abs() < 1e-9));
        assert!(matches!(c.get(2), Some(Corner::Elbow(d)) if (d - 45.0).abs() < 1e-6));
        assert_eq!(elbow_name(88.0), "elbow 90°");
        assert_eq!(elbow_name(30.0), "elbow 22.5°");
        assert_eq!(elbow_name(10.0), "elbow 22.5°");
        assert_eq!(elbow_name(50.0), "elbow 45°");
        assert_eq!(elbow_name(175.0), "elbow 90°");
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_field("-2.5"), "-2.5");
        assert_eq!(csv_field("@SUM"), "'@SUM");
    }

    #[test]
    fn link_settings_round_trip() {
        let p_in = json!({
            "level": "L2", "system": "SA", "group_by": "system", "allowance_pct": 15.0,
            "gauges": [{"gauge": 20, "lb_per_sqft": 2.0}],
            "round_gauges": [{"max_in": 18, "gauge": 24, "lb_per_sqft": 1.156}, {"gauge": 20, "lb_per_sqft": 1.656}],
            "hanger_spacing_ft": {"duct": 10, "pipe": 8}
        });
        let x = link_xdata(&p_in, "ducts");
        let (p, part) = link_params(&x).unwrap();
        assert_eq!(part, "ducts");
        assert_eq!(p["level"], "L2");
        assert_eq!(p["system"], "SA");
        assert_eq!(p["group_by"], "system");
        assert_eq!(p["allowance_pct"], 15.0);
        // Gauge tables round-trip.
        assert_eq!(p["gauges"][0]["gauge"], 20);
        assert_eq!(p["gauges"][0]["lb_per_sqft"], 2.0);
        assert_eq!(p["round_gauges"].as_array().map(Vec::len), Some(2));
        assert_eq!(p["round_gauges"][0]["max_in"], 18);
        // Hanger spacing round-trips.
        assert_eq!(p["hanger_spacing_ft"]["duct"], 10);
        assert_eq!(p["hanger_spacing_ft"]["pipe"], 8);
        assert!(link_params(&[RawTag { code: 1001, value: "OTHER".into() }]).is_none());
    }

    #[test]
    fn bad_settings_are_refused() {
        assert!(settings("t", &json!({"group_by": "room"})).is_err());
        assert!(settings("t", &json!({"gauges": []})).is_err());
        assert!(settings("t", &json!({"gauges": [{"max_in": 10, "gauge": 99, "lb_per_sqft": 1}]})).is_err());
        assert!(settings("t", &json!({"hanger_spacing_ft": {"pipe": 0}})).is_err());
        assert!(settings("t", &json!({"allowance_pct": 300})).is_err());
        let st = settings("t", &json!({"gauges": [{"gauge": 20, "lb_per_sqft": 1.656}, {"max_in": 20, "gauge": 24, "lb_per_sqft": 1.156}]})).unwrap();
        assert_eq!(st.gauge([10.0, 10.0]).map(|g| g.gauge), Some(24), "sorted by size, no max = any size");
        assert_eq!(st.gauge([40.0, 10.0]).map(|g| g.gauge), Some(20));
    }
}
