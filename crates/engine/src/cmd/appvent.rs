//! Fuel-burning appliance venting (Q6813, `fix-appliance-vent-not-built`).
//!
//! A gas water heater, boiler, furnace or unit heater is vented: its flue (the appliance vent) and,
//! for a direct-vent appliance, its combustion-air intake are their own pipe systems ([`Rules`]
//! `vent` and `air`, rule data `appvent.json`), never the sanitary vent or domestic water. Each
//! runs from the appliance's connection on its top to a termination: a condensing appliance's
//! through the nearest outside wall, sloped back to it; an atmospheric one's up through the roof.
//!
//! The plans draw the runs (a mechanical plan's `3" PVC VENT`, `3" PVC C.A. INTAKE`); what they
//! draw is joined to its appliance and ended at its termination. What no plan draws is built as
//! the field runs it, marked inferred with its basis, so it never passes for engineer-drawn. An
//! appliance this pass can't vent (no outside wall in reach and no roof above it) is reported.

use cadaddy_mepfix::key;
use std::collections::BTreeMap;

use cadaddy_walk3d::{BuildingSpec, Made, MepEquipment, MepKind, MepRun, MepSystem, RunCorrection};
use serde::Deserialize;
use serde_json::{Value, json};

const RULES: &str = include_str!("appvent.json");

/// What the runs and equipment this pass makes carry in their basis / sources (`by`), so a
/// rebuild replaces them instead of adding them again.
pub(crate) const MARK: &str = "appliance venting";
/// Most appliances, runs and boundary samples looked at (hostile specs).
const MAX_APPLIANCES: usize = 2_000;
const MAX_RUNS: usize = 500_000;
const MAX_SAMPLES: usize = 200_000;
/// Most points of a run joined to an appliance.
const MAX_POINTS: usize = 4_096;
/// The appliance height used where its row gives none, feet (only to seat the connection).
const FALLBACK_HEIGHT_FT: f64 = 5.0;

/// One of the two systems: its code, name, layer and colour.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SystemRule {
    pub system: String,
    pub name: String,
    pub layer: String,
    pub color_index: i16,
}

/// How a kind of appliance is vented where nothing sizes or draws it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct VentKind {
    pub material: String,
    pub size_in: f64,
    pub slope_in_per_ft: f64,
    pub basis: String,
}

/// The rule data (`appvent.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub vent: SystemRule,
    pub air: SystemRule,
    pub mechanical_plan_vent_systems: Vec<String>,
    pub mechanical_plan_basis: String,
    pub fuel_words: Vec<String>,
    pub fuel_systems: Vec<String>,
    pub appliance_kinds: Vec<String>,
    pub appliance_words: Vec<String>,
    pub unvented_words: Vec<String>,
    pub direct_vent_words: Vec<String>,
    pub concentric_words: Vec<String>,
    pub condensing_words: Vec<String>,
    pub condensing_efficiency_pct: f64,
    pub efficiency_words: Vec<String>,
    pub size_material_words: Vec<String>,
    pub condensing: VentKind,
    pub atmospheric: VentKind,
    pub connect_reach_in: f64,
    pub connect_basis: String,
    pub rise_ft: f64,
    pub rise_basis: String,
    pub wall_reach_ft: f64,
    pub wall_basis: String,
    pub pipe_spacing_in: f64,
    pub spacing_basis: String,
    pub termination_size_in: f64,
    pub termination_basis: String,
    pub roof_words: Vec<String>,
    pub termination_min_above_grade_ft: f64,
    pub grade_basis: String,
    pub roof_clear_ft: f64,
    pub roof_basis: String,
    pub reclass_rule: String,
}

pub(crate) fn rules() -> Rules {
    serde_json::from_str(RULES).unwrap_or_default()
}

/// Text as whole words: upper case, anything not a letter or digit a space, padded with spaces.
fn spaced(s: &str) -> String {
    let w: Vec<String> = s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect();
    format!(" {} ", w.join(" "))
}

fn has_any(text_spaced: &str, phrases: &[String]) -> bool {
    phrases.iter().map(|p| spaced(p)).any(|p| !p.trim().is_empty() && text_spaced.contains(&p))
}

/// Everything an appliance's row and kind print, as whole words.
fn appliance_text(e: &MepEquipment) -> String {
    let mut t = format!("{} {} ", e.kind.replace('_', " "), e.title);
    for (k, v) in e.properties.iter().take(64) {
        t.push_str(k);
        t.push(' ');
        t.push_str(v);
        t.push(' ');
    }
    spaced(&t)
}

/// What an appliance is, for venting.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Appliance {
    pub condensing: bool,
    pub direct_vent: bool,
    pub concentric: bool,
    /// The vent size its row prints (`3" PVC`), inches.
    pub size_in: Option<f64>,
}

/// The appliance's highest efficiency its row prints (`96% EFF.`), percent.
fn efficiency_pct(e: &MepEquipment, r: &Rules) -> Option<f64> {
    let mut best: Option<f64> = None;
    for (k, v) in e.properties.iter().take(64) {
        let both = spaced(&format!("{k} {v}"));
        if !has_any(&both, &r.efficiency_words) {
            continue;
        }
        let chars: Vec<char> = v.chars().take(4_096).collect();
        for (i, c) in chars.iter().enumerate() {
            if *c != '%' {
                continue;
            }
            let mut j = i;
            while j > 0 && chars.get(j - 1).is_some_and(|c| *c == ' ') {
                j -= 1;
            }
            let end = j;
            while j > 0 && chars.get(j - 1).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                j -= 1;
            }
            let n: String = chars.get(j..end).unwrap_or_default().iter().collect();
            if let Ok(x) = n.parse::<f64>()
                && x.is_finite()
                && x > 0.0
                && x <= 100.0
            {
                best = Some(best.map_or(x, |b: f64| b.max(x)));
            }
        }
    }
    best
}

/// A printed size (`3"`, `1-1/2"`, `2 1/2"` as two words is not handled), inches.
fn inches(w: &str) -> Option<f64> {
    let s = w.strip_suffix('"')?.trim();
    let (whole, frac) = match s.split_once('-') {
        Some((a, b)) if b.contains('/') => (a.parse::<f64>().ok()?, b),
        _ if s.contains('/') => (0.0, s),
        _ => return s.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v <= 24.0),
    };
    let (a, b) = frac.split_once('/')?;
    let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok().filter(|b| *b != 0.0)?);
    Some(whole + a / b).filter(|v| v.is_finite() && *v > 0.0 && *v <= 24.0)
}

/// The vent size an appliance's row prints: a size followed by a vent material or word
/// (`3" PVC`, `4" VENT`).
fn row_size(e: &MepEquipment, r: &Rules) -> Option<f64> {
    for v in e.properties.values().take(64) {
        let up = v.to_ascii_uppercase().replace(['\u{2033}', '\u{201D}', '\u{201C}'], "\"");
        let words: Vec<&str> = up.split_whitespace().take(512).collect();
        for (i, w) in words.iter().enumerate() {
            let Some(size) = inches(w.trim_end_matches([',', ';'])) else { continue };
            let next = words.get(i + 1).map(|n| n.trim_matches(|c: char| !c.is_ascii_alphanumeric())).unwrap_or_default();
            if r.size_material_words.iter().any(|m| m.eq_ignore_ascii_case(next)) {
                return Some(size);
            }
        }
    }
    None
}

/// Whether `e` burns fuel and is vented, and how.
pub(crate) fn appliance(e: &MepEquipment, r: &Rules) -> Option<Appliance> {
    let text = appliance_text(e);
    let fuel = has_any(&text, &r.fuel_words) || e.systems.iter().any(|s| r.fuel_systems.iter().any(|f| f.eq_ignore_ascii_case(s.trim())));
    let kind = r.appliance_kinds.iter().any(|k| k.eq_ignore_ascii_case(e.kind.trim())) || has_any(&text, &r.appliance_words);
    if !fuel || !kind || has_any(&text, &r.unvented_words) {
        return None;
    }
    let concentric = has_any(&text, &r.concentric_words);
    let condensing = has_any(&text, &r.condensing_words) || efficiency_pct(e, r).is_some_and(|p| p >= r.condensing_efficiency_pct);
    Some(Appliance { condensing, direct_vent: concentric || has_any(&text, &r.direct_vent_words), concentric, size_in: row_size(e, r) })
}

/// The pipe system entry of `s` (kind pipe, its layer and colour).
pub(crate) fn system_entry(s: &SystemRule, size_in: f64, bottom_ft: f64) -> MepSystem {
    MepSystem {
        name: s.system.clone(),
        layer: s.layer.clone(),
        kind: MepKind::Pipe,
        size_in: [size_in, 0.0],
        bottom_ft,
        show: true,
        duct_type: None,
        color_index: s.color_index,
    }
}

/// What a mechanical plan's pipe reading keeps: its appliance vent and combustion-air runs, a
/// vent (the sanitary vent's code) read as the appliance vent ([`Rules::mechanical_plan_basis`]).
/// Everything else a mechanical plan's piping reads (condensate, refrigerant) is left to its own
/// readers.
pub(crate) fn mechanical_plan_runs(systems: &[MepSystem], runs: Vec<MepRun>) -> (Vec<MepSystem>, Vec<MepRun>) {
    let r = rules();
    if r.vent.system.is_empty() || r.air.system.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut kept = Vec::new();
    for mut run in runs.into_iter().take(MAX_RUNS) {
        if r.mechanical_plan_vent_systems.iter().any(|v| v.eq_ignore_ascii_case(&run.system)) {
            run.corrections.push(RunCorrection {
                key: key::SYSTEM.into(),
                design: run.system.clone(),
                corrected: r.vent.system.clone(),
                reason: "a vent drawn on a mechanical plan is an appliance's flue".into(),
                rule: r.mechanical_plan_basis.clone(),
            });
            run.system = r.vent.system.clone();
        }
        if run.system == r.vent.system || run.system == r.air.system {
            kept.push(run);
        }
    }
    let mut out: Vec<MepSystem> = Vec::new();
    for rule in [&r.vent, &r.air] {
        if kept.iter().any(|k| k.system == rule.system) {
            let read = systems.iter().find(|s| s.name == rule.system);
            let mut s = system_entry(rule, read.map_or(r.condensing.size_in, |s| s.size_in[0]), read.map_or(0.0, |s| s.bottom_ft));
            if let Some(x) = read {
                s.size_in = x.size_in;
            }
            out.push(s);
        }
    }
    (out, kept)
}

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
fn path_len(pts: &[P]) -> f64 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// Distance from `p` to the box `lo`–`hi` (0 inside).
fn box_dist(p: P, lo: P, hi: P) -> f64 {
    let dx = (lo[0] - p[0]).max(0.0).max(p[0] - hi[0]);
    let dy = (lo[1] - p[1]).max(0.0).max(p[1] - hi[1]);
    dx.hypot(dy)
}

/// The storey's footprint: its shell boxes (`[x0, y0, x1, y1]`), else the box round its walls.
pub(crate) fn footprint(sp: &BuildingSpec, level: &str) -> Vec<[f64; 4]> {
    let ok = |b: &[f64; 4]| b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1];
    if let Some(boxes) = sp.shells.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(level.trim())).map(|(_, v)| v) {
        let b: Vec<[f64; 4]> = boxes.iter().filter(|b| ok(b)).take(10_000).copied().collect();
        if !b.is_empty() {
            return b;
        }
    }
    let mut bb: Option<[f64; 4]> = None;
    for w in sp.walls.iter().filter(|w| w.level.trim().eq_ignore_ascii_case(level.trim())).take(MAX_RUNS) {
        for p in [w.a, w.b] {
            if !(p[0].is_finite() && p[1].is_finite()) {
                continue;
            }
            bb = Some(match bb {
                None => [p[0], p[1], p[0], p[1]],
                Some(b) => [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])],
            });
        }
    }
    bb.filter(ok).into_iter().collect()
}

/// The nearest point of the footprint's outside face to `p` within `reach` (plan units), and
/// its outward direction: a point on a box's edge whose outward ray meets no box (an edge inside
/// the footprint, or facing a wing of the building across a court, is no outside face).
pub(crate) fn nearest_outside(boxes: &[[f64; 4]], p: P, reach: f64, step: f64) -> Option<(P, P)> {
    let clear = |c: P, n: P| -> bool {
        let eps = step * 0.05;
        let o = add(c, mul(n, eps));
        !boxes.iter().any(|b| {
            if n[0] > 0.5 {
                b[2] > o[0] && b[1] <= o[1] && o[1] <= b[3]
            } else if n[0] < -0.5 {
                b[0] < o[0] && b[1] <= o[1] && o[1] <= b[3]
            } else if n[1] > 0.5 {
                b[3] > o[1] && b[0] <= o[0] && o[0] <= b[2]
            } else {
                b[1] < o[1] && b[0] <= o[0] && o[0] <= b[2]
            }
        })
    };
    let mut best: Option<(f64, P, P)> = None;
    let mut samples = 0usize;
    for b in boxes {
        let edges: [(P, P, P); 4] = [
            ([b[0], b[1]], [b[2], b[1]], [0.0, -1.0]),
            ([b[2], b[1]], [b[2], b[3]], [1.0, 0.0]),
            ([b[2], b[3]], [b[0], b[3]], [0.0, 1.0]),
            ([b[0], b[3]], [b[0], b[1]], [-1.0, 0.0]),
        ];
        for (a, e, n) in edges {
            let d = sub(e, a);
            let l = len(d);
            if !(l.is_finite() && l > 0.0) {
                continue;
            }
            let u = mul(d, 1.0 / l);
            // The foot of the perpendicular first (a straight run to the wall), then samples.
            let t0 = ((p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1]).clamp(0.0, l);
            let mut ts = vec![t0];
            let n_s = ((l / step).ceil() as usize).min(2_000);
            ts.extend((0..=n_s).map(|k| (k as f64 * step).min(l)));
            for t in ts {
                samples += 1;
                if samples > MAX_SAMPLES {
                    return best.map(|(_, c, n)| (c, n));
                }
                let c = add(a, mul(u, t));
                let dd = (p[0] - c[0]).abs() + (p[1] - c[1]).abs();
                if dd > reach || best.is_some_and(|(bd, ..)| dd >= bd - 1e-9) || !clear(c, n) {
                    continue;
                }
                best = Some((dd, c, n));
            }
        }
    }
    best.map(|(_, c, n)| (c, n))
}

/// A run from `p` to the outside face point `c` whose outward direction is `n`: straight where
/// `p` faces it, else along the wall first, so the last leg meets the wall square.
fn route(p: P, c: P, n: P, tiny: f64) -> Vec<P> {
    let corner = if n[0].abs() > 0.5 { [p[0], c[1]] } else { [c[0], p[1]] };
    if dist(corner, p) <= tiny || dist(corner, c) <= tiny { vec![p, c] } else { vec![p, corner, c] }
}

/// The bottoms of a run's segments rising from `z0` at its first point by `slope` (in per ft).
fn rising(pts: &[P], z0: f64, slope: f64, upf: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut d = 0.0;
    for w in pts.windows(2) {
        out.push(((z0 + slope / 12.0 * d / upf) * 100.0).round() / 100.0);
        d += dist(w[0], w[1]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn new_run(system: &str, level: &str, points: Vec<P>, size_in: f64, bottoms: Vec<f64>, top: Option<f64>, made: Made, basis: String) -> MepRun {
    MepRun {
        system: system.to_string(),
        level: level.to_string(),
        points,
        size_in: [size_in, 0.0],
        bottoms_ft: bottoms,
        objects: Vec::new(),
        id: String::new(),
        encased: false,
        size_source: String::new(),
        height_source: String::new(),
        reviewed: false,
        edited_by: String::new(),
        top_ft: top,
        source_sheet: String::new(),
        slope_in_per_ft: 0.0,
        made,
        basis,
        corrections: Vec::new(),
        storey_points: Default::default(),
    }
}

/// One appliance's runs and termination, as this pass lays them.
struct Laid {
    runs: Vec<MepRun>,
    terminations: Vec<MepEquipment>,
}

#[allow(clippy::too_many_arguments)]
fn termination(
    app: &MepEquipment,
    kind: &str,
    at: P,
    bottom_ft: f64,
    systems: Vec<String>,
    made: Made,
    basis: &str,
    r: &Rules,
    upf: f64,
) -> MepEquipment {
    let h = r.termination_size_in.max(1.0) / 12.0 * upf / 2.0;
    let mut e = MepEquipment {
        tag: format!("{} {}", app.tag, kind.replace('_', " ")).trim().to_string(),
        kind: kind.to_string(),
        level: app.level.clone(),
        min: [at[0] - h, at[1] - h],
        max: [at[0] + h, at[1] + h],
        bottom_ft,
        height_ft: r.termination_size_in.max(1.0) / 12.0,
        round: true,
        systems,
        confidence: if made.is_drawn() { 1.0 } else { 0.6 },
        ..MepEquipment::default()
    };
    e.sources.insert("by".into(), MARK.into());
    e.sources.insert("position".into(), format!("{}: {basis}", made.as_str()));
    e.sources.insert(key::SERVES.into(), app.tag.clone());
    if !made.is_drawn() {
        e.sources.insert("made".into(), made.as_str().into());
        e.sources.insert("basis".into(), basis.to_string());
    }
    e
}

/// Vent the fuel-burning appliances of `sp`: join the vent and intake runs the plans draw to
/// their appliance and end them at a termination, file a sanitary vent that ends at one as its
/// flue, and build what no plan draws. The counts, and every appliance left unvented.
pub(crate) fn vent_appliances(sp: &mut BuildingSpec) -> Value {
    let r = rules();
    if r.vent.system.is_empty() || r.air.system.is_empty() {
        return json!({"error": "no appliance venting rules"});
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let inch = upf / 12.0;
    // What an earlier build of this pass laid is laid again, never twice.
    sp.mep.runs.retain(|x| !x.basis.starts_with(MARK));
    sp.mep.equipment.retain(|e| e.sources.get("by").map(String::as_str) != Some(MARK));
    let roof_elev = {
        let named = sp
            .levels
            .iter()
            .filter(|l| has_any(&spaced(&l.name), &r.roof_words))
            .map(|l| l.elevation_ft)
            .filter(|v| v.is_finite())
            .fold(f64::NAN, f64::max);
        if named.is_finite() {
            Some(named)
        } else {
            let top = sp.levels.iter().map(|l| l.elevation_ft + l.height_ft).filter(|v| v.is_finite()).fold(f64::NAN, f64::max);
            top.is_finite().then_some(top)
        }
    };
    let grade = {
        let g = sp.levels.iter().map(|l| l.elevation_ft).filter(|v| v.is_finite()).fold(f64::NAN, f64::min);
        g.is_finite().then_some(g)
    };
    let apps: Vec<(usize, Appliance)> = sp
        .mep
        .equipment
        .iter()
        .enumerate()
        .take(MAX_APPLIANCES * 8)
        .filter_map(|(i, e)| appliance(e, &r).map(|a| (i, a)))
        .take(MAX_APPLIANCES)
        .collect();
    let (mut vent_drawn, mut vent_inferred, mut air_drawn, mut air_inferred, mut reclassified) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut added_ft, mut terminations) = (0.0f64, 0usize);
    let mut unvented: Vec<String> = Vec::new();
    let mut open_ends: Vec<String> = Vec::new();
    let mut laid_all: Vec<Laid> = Vec::new();
    let mut joined: Vec<(usize, String)> = Vec::new();
    let reach = r.connect_reach_in.max(0.0) * inch;
    for (ei, a) in &apps {
        let Some(e) = sp.mep.equipment.get(*ei).cloned() else { continue };
        let Some(level) = sp.level(&e.level).cloned() else {
            unvented.push(format!("{} ({}): its level is not in the model", e.tag, e.level));
            continue;
        };
        let kindr = if a.condensing || a.direct_vent { &r.condensing } else { &r.atmospheric };
        let size_in = a.size_in.unwrap_or(kindr.size_in).max(0.5);
        let size_source = if a.size_in.is_some() { format!("schedule: {} row", e.tag) } else { format!("rule: {}", kindr.basis) };
        let slope = if a.condensing { kindr.slope_in_per_ft.max(0.0) } else { 0.0 };
        let center = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
        let height = if e.height_ft.is_finite() && e.height_ft > 0.0 { e.height_ft } else { FALLBACK_HEIGHT_FT };
        let z_top = e.bottom_ft.max(0.0) + height;
        let z_run = z_top + r.rise_ft.max(0.0);
        // A wall termination no lower than the code's height over grade (the lowest storey's
        // floor taken as grade): the run is laid high enough that its end reaches it.
        let min_end = grade.map_or(f64::NEG_INFINITY, |g| g + r.termination_min_above_grade_ft.max(0.0) - level.elevation_ft);
        let start_for = |pts: &[P], slope: f64| z_run.max(min_end - slope / 12.0 * path_len(pts) / upf);
        // The runs the plans draw that end at it (a sanitary vent among them is its flue).
        let mut mine: Vec<(usize, bool)> = Vec::new();
        for (ri, run) in sp.mep.runs.iter().enumerate().take(MAX_RUNS) {
            if !run.level.trim().eq_ignore_ascii_case(e.level.trim()) || run.top_ft.is_some() || run.points.len() < 2 {
                continue;
            }
            let ours = run.system == r.vent.system || run.system == r.air.system;
            let sanitary_vent = r.mechanical_plan_vent_systems.iter().any(|v| v.eq_ignore_ascii_case(&run.system));
            if !ours && !sanitary_vent || joined.iter().any(|(j, _)| *j == ri) {
                continue;
            }
            let (Some(f), Some(l)) = (run.points.first().copied(), run.points.last().copied()) else { continue };
            let (df, dl) = (box_dist(f, e.min, e.max), box_dist(l, e.min, e.max));
            if df.min(dl) > reach {
                continue;
            }
            // A sanitary vent passing by: only one ending at it, its other end away from it.
            if sanitary_vent && df.max(dl) <= reach {
                continue;
            }
            mine.push((ri, dl < df));
        }
        let mut has_vent = false;
        let mut has_air = false;
        let mut lead: Option<(Vec<P>, bool)> = None;
        let mut far_ends: Vec<(P, f64, String)> = Vec::new();
        let mut laid = Laid { runs: Vec::new(), terminations: Vec::new() };
        for (ri, reversed) in mine {
            let Some(run) = sp.mep.runs.get_mut(ri) else { continue };
            joined.push((ri, e.tag.clone()));
            if r.mechanical_plan_vent_systems.iter().any(|v| v.eq_ignore_ascii_case(&run.system)) {
                run.corrections.push(RunCorrection {
                    key: key::SYSTEM.into(),
                    design: run.system.clone(),
                    corrected: r.vent.system.clone(),
                    reason: format!("a vent run that ends at the fuel-burning appliance {} is its flue, not the sanitary vent", e.tag),
                    rule: r.reclass_rule.clone(),
                });
                run.system = r.vent.system.clone();
                reclassified += 1;
            }
            if reversed {
                run.points.reverse();
                run.bottoms_ft.reverse();
            }
            run.points.truncate(MAX_POINTS);
            let is_vent = run.system == r.vent.system;
            if is_vent {
                has_vent = true;
                vent_drawn += 1;
            } else {
                has_air = true;
                air_drawn += 1;
            }
            if matches!(run.size_source.trim(), "" | "default") {
                run.size_in = [size_in, 0.0];
                run.size_source.clone_from(&size_source);
            }
            let fixed_height = matches!(run.height_source.trim(), "tag" | "override");
            let run_slope = if is_vent { slope } else { 0.0 };
            if !fixed_height {
                let z0 = start_for(&run.points, run_slope);
                run.bottoms_ft = rising(&run.points, z0, run_slope, upf);
                run.height_source = if z0 > z_run { format!("rule: {}; {}", r.rise_basis, r.grade_basis) } else { format!("rule: {}", r.rise_basis) };
            }
            if run_slope > 0.0 {
                run.slope_in_per_ft = run_slope;
            }
            let start = run.points.first().copied().unwrap_or(center);
            let b0 = run.bottoms_ft.first().copied().unwrap_or(z_run);
            let sys = run.system.clone();
            let rsize = run.size_in[0];
            // Its far end at the outside face (within the reach of a connection): carried to it.
            let boxes = footprint(sp, &e.level);
            let Some(run) = sp.mep.runs.get_mut(ri) else { continue };
            let end = run.points.last().copied().unwrap_or(start);
            if let Some((c, _)) = nearest_outside(&boxes, end, reach.max(3.0 * upf), upf) {
                if dist(c, end) > inch {
                    let last_b = run.bottoms_ft.last().copied().unwrap_or(b0);
                    run.points.push(c);
                    run.bottoms_ft.push(((last_b + run_slope / 12.0 * dist(end, c) / upf) * 100.0).round() / 100.0);
                }
                let zb = run.bottoms_ft.last().copied().unwrap_or(b0);
                far_ends.push((c, zb, sys.clone()));
            } else {
                open_ends.push(format!("{} ({}): its drawn {} run ends inside the building", e.tag, e.level, sys));
            }
            if lead.is_none() {
                lead = Some((run.points.clone(), is_vent));
            }
            // Its connection: up from the appliance's top to the run.
            laid.runs.push(new_run(
                &sys,
                &e.level,
                vec![start],
                rsize,
                vec![z_top],
                Some(b0.max(z_top)),
                Made::Inferred,
                format!("{MARK}: {}; {}", r.connect_basis, r.rise_basis),
            ));
        }
        // What no plan draws.
        let spacing = r.pipe_spacing_in.max(0.0) * inch;
        let level_name = e.level.clone();
        if !has_vent || (a.direct_vent && !has_air) {
            // The path the missing pipe follows: beside the drawn one, else to the outside wall.
            let (path, beside) = match &lead {
                Some((pts, _)) => (pts.clone(), true),
                None => {
                    let boxes = footprint(sp, &e.level);
                    let wall =
                        if a.condensing || a.direct_vent { nearest_outside(&boxes, center, r.wall_reach_ft.max(0.0) * upf, upf) } else { None };
                    match wall {
                        Some((c, n)) => (route(center, c, n, inch), false),
                        None => (Vec::new(), false),
                    }
                }
            };
            if path.len() >= 2 {
                let last_dir = match (path.iter().rev().nth(1), path.last()) {
                    (Some(a), Some(b)) if len(sub(*b, *a)) > 0.0 => mul(sub(*b, *a), 1.0 / len(sub(*b, *a))),
                    _ => [1.0, 0.0],
                };
                let t = [-last_dir[1], last_dir[0]];
                let straight = path.len() == 2;
                let mut lay = |sys: &SystemRule, off: f64, lift: f64, is_vent: bool, basis: String| {
                    let pts: Vec<P> = path.iter().map(|p| add(*p, mul(t, off))).collect();
                    let run_slope = if is_vent { slope } else { 0.0 };
                    let z = start_for(&pts, run_slope) + lift;
                    let bottoms = rising(&pts, z, run_slope, upf);
                    let zend = ((z + run_slope / 12.0 * path_len(&pts) / upf) * 100.0).round() / 100.0;
                    let mut run = new_run(&sys.system, &level_name, pts.clone(), size_in, bottoms, None, Made::Inferred, basis.clone());
                    run.size_source.clone_from(&size_source);
                    run.height_source =
                        if z > z_run + lift { format!("rule: {}; {}", r.rise_basis, r.grade_basis) } else { format!("rule: {}", r.rise_basis) };
                    run.slope_in_per_ft = run_slope;
                    added_ft += path_len(&pts) / upf;
                    let start = pts.first().copied().unwrap_or(center);
                    laid.runs.push(run);
                    laid.runs.push(new_run(
                        &sys.system,
                        &level_name,
                        vec![start],
                        size_in,
                        vec![z_top],
                        Some(z),
                        Made::Inferred,
                        format!("{MARK}: {}; {}", r.connect_basis, r.rise_basis),
                    ));
                    if let Some(c) = pts.last() {
                        far_ends.push((*c, zend, sys.system.clone()));
                    }
                };
                let wall_basis = if beside { r.spacing_basis.clone() } else { r.wall_basis.clone() };
                if !has_vent {
                    // Beside a drawn intake: on its other side.
                    lay(&r.vent, if beside { -spacing } else { 0.0 }, 0.0, true, format!("{MARK}: {}; {}", kindr.basis, wall_basis));
                    vent_inferred += 1;
                    has_vent = true;
                }
                if a.direct_vent && !has_air {
                    // Beside the vent; an L-shaped run's intake above it, so the two never share a line.
                    let lift = if straight { 0.0 } else { (size_in + r.pipe_spacing_in.max(0.0)) / 12.0 };
                    lay(&r.air, spacing, lift, false, format!("{MARK}: {}; {}", r.spacing_basis, r.termination_basis));
                    air_inferred += 1;
                    has_air = true;
                }
            } else if !has_vent {
                // Up through the roof: an atmospheric appliance, or no outside wall in reach.
                match roof_elev {
                    Some(roof) if roof > level.elevation_ft + z_top => {
                        let top = roof - level.elevation_ft + r.roof_clear_ft.max(0.0);
                        let mut v = new_run(
                            &r.vent.system,
                            &level_name,
                            vec![center],
                            size_in,
                            vec![z_top],
                            Some(top),
                            Made::Inferred,
                            format!("{MARK}: {}; {}", kindr.basis, r.roof_basis),
                        );
                        v.size_source.clone_from(&size_source);
                        v.height_source = format!("rule: {}", r.roof_basis);
                        added_ft += top - z_top;
                        laid.runs.push(v);
                        vent_inferred += 1;
                        has_vent = true;
                        if a.direct_vent && !has_air {
                            let p = add(center, [spacing, 0.0]);
                            let mut c = new_run(
                                &r.air.system,
                                &level_name,
                                vec![p],
                                size_in,
                                vec![z_top],
                                Some(top),
                                Made::Inferred,
                                format!("{MARK}: {}; {}", r.spacing_basis, r.roof_basis),
                            );
                            c.size_source.clone_from(&size_source);
                            added_ft += top - z_top;
                            laid.runs.push(c);
                            air_inferred += 1;
                            has_air = true;
                        }
                        let at = add(center, [spacing / 2.0, 0.0]);
                        let sys = if a.direct_vent { vec![r.vent.system.clone(), r.air.system.clone()] } else { vec![r.vent.system.clone()] };
                        let kind = if a.concentric { "concentric_vent_termination" } else { "vent_termination" };
                        laid.terminations.push(termination(
                            &e,
                            kind,
                            at,
                            top,
                            sys,
                            Made::Inferred,
                            &format!("{}; {}", r.roof_basis, r.termination_basis),
                            &r,
                            upf,
                        ));
                    }
                    _ => unvented.push(format!("{} ({}): no outside wall within {} ft and no roof above it", e.tag, e.level, r.wall_reach_ft)),
                }
            }
        }
        // The terminations at the outside face: one concentric kit for the pair, else one each.
        if !far_ends.is_empty() {
            let vent_end = far_ends.iter().find(|(_, _, s)| *s == r.vent.system).cloned();
            let air_end = far_ends.iter().find(|(_, _, s)| *s == r.air.system).cloned();
            let basis = r.termination_basis.clone();
            match (vent_end, air_end) {
                (Some(v), Some(c)) if a.concentric => {
                    let at = mul(add(v.0, c.0), 0.5);
                    laid.terminations.push(termination(
                        &e,
                        "concentric_vent_termination",
                        at,
                        v.1.min(c.1),
                        vec![r.vent.system.clone(), r.air.system.clone()],
                        Made::Inferred,
                        &basis,
                        &r,
                        upf,
                    ));
                }
                (v, c) => {
                    if let Some(v) = v {
                        laid.terminations.push(termination(
                            &e,
                            "vent_termination",
                            v.0,
                            v.1,
                            vec![r.vent.system.clone()],
                            Made::Inferred,
                            &basis,
                            &r,
                            upf,
                        ));
                    }
                    if let Some(c) = c {
                        laid.terminations.push(termination(
                            &e,
                            "intake_termination",
                            c.0,
                            c.1,
                            vec![r.air.system.clone()],
                            Made::Inferred,
                            &basis,
                            &r,
                            upf,
                        ));
                    }
                }
            }
        }
        if !has_vent && !unvented.iter().any(|u| u.starts_with(&format!("{} (", e.tag))) {
            unvented.push(format!("{} ({}): no vent", e.tag, e.level));
        }
        if let Some(eq) = sp.mep.equipment.get_mut(*ei) {
            for (on, sys) in [(has_vent, &r.vent.system), (has_air, &r.air.system)] {
                if on && !eq.systems.iter().any(|s| s == sys) {
                    eq.systems.push(sys.clone());
                }
            }
        }
        terminations += laid.terminations.len();
        laid_all.push(laid);
    }
    // A vent a mechanical plan drew that ends at no fuel-burning appliance is no appliance's
    // flue (a plumbing vent through the roof the mechanical roof plan letters): the plumbing
    // plans draw it, so it is not built twice.
    let mut dropped = 0usize;
    let mut k = 0usize;
    sp.mep.runs.retain(|run| {
        let i = k;
        k += 1;
        let from_mech_vent = run.made.is_drawn()
            && run.system == r.vent.system
            && run.corrections.iter().any(|c| c.key == key::SYSTEM && c.rule == r.mechanical_plan_basis);
        let keep = !from_mech_vent || joined.iter().any(|(j, _)| *j == i);
        if !keep {
            dropped += 1;
        }
        keep
    });
    let mut any = BTreeMap::new();
    for laid in laid_all {
        for run in laid.runs {
            *any.entry(run.system.clone()).or_insert(0usize) += 1;
            sp.mep.runs.push(run);
        }
        sp.mep.equipment.extend(laid.terminations);
    }
    // The two systems, where any run is on them.
    for rule in [&r.vent, &r.air] {
        if sp.mep.runs.iter().any(|x| x.system == rule.system) && !sp.mep.systems.iter().any(|s| s.name == rule.system) {
            sp.mep.systems.push(system_entry(rule, r.condensing.size_in, 0.0));
        }
    }
    unvented.truncate(200);
    open_ends.truncate(200);
    json!({
        "appliances": apps.len(),
        "vents_drawn": vent_drawn, "vents_inferred": vent_inferred,
        "intakes_drawn": air_drawn, "intakes_inferred": air_inferred,
        "sanitary_vents_refiled": reclassified,
        "mechanical_plan_vents_at_no_appliance": dropped,
        "terminations": terminations,
        "inferred_ft": (added_ft * 10.0).round() / 10.0,
        "runs_added": any,
        "unvented": unvented,
        "open_ends": open_ends,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::Level;

    fn level(name: &str, elev: f64) -> Level {
        Level { name: name.into(), elevation_ft: elev, height_ft: 10.0, ceiling_ft: 9.0, region: None, base: None, attr: None, sheet: None }
    }

    /// A one-storey building 50 ft by 30 ft (inches), its roof a level of its own.
    fn building() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, levels: vec![level("L1", 0.0), level("ROOF", 10.0)], ..BuildingSpec::default() };
        sp.shells.insert("L1".into(), vec![[0.0, 0.0, 600.0, 360.0]]);
        sp
    }

    /// A heater standing 2 ft in from the east wall, its row as a schedule prints it.
    fn heater(tag: &str, at: P, props: &[(&str, &str)]) -> MepEquipment {
        MepEquipment {
            tag: tag.into(),
            kind: "water_heater".into(),
            level: "L1".into(),
            min: [at[0] - 12.0, at[1] - 12.0],
            max: [at[0] + 12.0, at[1] + 12.0],
            bottom_ft: 0.0,
            height_ft: 5.0,
            round: true,
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..MepEquipment::default()
        }
    }

    fn condensing_row() -> Vec<(&'static str, &'static str)> {
        vec![("FIXTURE", "GAS WATER HEATER"), ("DESCRIPTION", "TANK TYPE, 150 MBH, 95% EFF."), ("REMARKS", "PROVIDE CONCENTRIC VENT KIT")]
    }

    fn drawn(system: &str, pts: &[P], label_size: f64) -> MepRun {
        let mut r = new_run(system, "L1", pts.to_vec(), label_size, vec![7.0; pts.len() - 1], None, Made::Drawn, String::new());
        r.size_source = "tag".into();
        r.height_source = "default".into();
        r
    }

    fn of<'a>(sp: &'a BuildingSpec, sys: &str) -> Vec<&'a MepRun> {
        sp.mep.runs.iter().filter(|r| r.system == sys).collect()
    }

    #[test]
    fn appliances_are_known_by_their_rows() {
        let r = rules();
        let a = appliance(&heater("WH-9", [100.0, 100.0], &condensing_row()), &r).unwrap();
        assert!(a.condensing && a.direct_vent && a.concentric, "{a:?}");
        let pvc = heater("B-2", [0.0, 0.0], &[("TYPE", "GAS FIRED BOILER"), ("VENT", "4\" PVC")]);
        assert_eq!(appliance(&pvc, &r).map(|a| a.size_in), Some(Some(4.0)));
        // An electric heater, a vent-free one and a pump burn nothing to vent.
        for e in [
            heater("EWH-1", [0.0, 0.0], &[("FIXTURE", "ELECTRIC WATER HEATER"), ("KW", "4.5")]),
            heater("UH-1", [0.0, 0.0], &[("FIXTURE", "GAS UNIT HEATER"), ("REMARKS", "VENT-FREE")]),
            MepEquipment { kind: "pump".into(), properties: [("FIXTURE".to_string(), "GAS BOOSTER".to_string())].into(), ..MepEquipment::default() },
        ] {
            assert!(appliance(&e, &r).is_none(), "{}", e.tag);
        }
        // An atmospheric heater: vented, not condensing.
        let atm = appliance(&heater("WH-8", [0.0, 0.0], &[("FIXTURE", "GAS WATER HEATER"), ("DESCRIPTION", "80% EFF")]), &r).unwrap();
        assert!(!atm.condensing && !atm.direct_vent);
    }

    /// A direct-vent condensing heater no plan vents: its vent and intake are built to the
    /// nearest outside wall, the vent sloped back to it, one concentric kit at the wall, all
    /// inferred with their basis.
    #[test]
    fn a_heater_no_plan_vents_gets_its_vent_intake_and_termination() {
        let mut sp = building();
        sp.mep.equipment.push(heater("WH-9", [500.0, 180.0], &condensing_row()));
        let out = vent_appliances(&mut sp);
        assert_eq!(out["vents_inferred"], 1, "{out}");
        assert_eq!(out["intakes_inferred"], 1, "{out}");
        assert_eq!(out["unvented"].as_array().map(Vec::len), Some(0), "{out}");
        let flue: Vec<&MepRun> = of(&sp, "FLUE").into_iter().filter(|r| r.top_ft.is_none()).collect();
        assert_eq!(flue.len(), 1);
        let v = flue[0];
        assert_eq!(v.points, vec![[500.0, 180.0], [600.0, 180.0]], "straight to the east wall");
        assert_eq!(v.made, Made::Inferred);
        assert!(v.basis.contains("outside wall"), "{}", v.basis);
        assert_eq!(v.slope_in_per_ft, 0.25);
        assert_eq!(v.size_in[0], 3.0);
        // Its end 7 ft over grade (the code's height), rising 1/4 in/ft from the heater over its
        // 100 in: laid above the 6 ft (1 ft over the heater) it would otherwise turn level at.
        let end = v.bottoms_ft[0] + 0.25 / 12.0 * 100.0 / 12.0;
        assert!((end - 7.0).abs() < 0.01 && v.bottoms_ft[0] > 6.0, "{:?}", v.bottoms_ft);
        assert!(v.height_source.contains("503.8"), "{}", v.height_source);
        let ca: Vec<&MepRun> = of(&sp, "CA").into_iter().filter(|r| r.top_ft.is_none()).collect();
        assert_eq!(ca.len(), 1);
        assert!((ca[0].points[1][0] - 600.0).abs() < 1e-9 && (ca[0].points[1][1] - 180.0).abs() > 5.0, "beside the vent: {:?}", ca[0].points);
        // The connections up from the heater's top.
        let risers: Vec<&MepRun> = sp.mep.runs.iter().filter(|r| r.top_ft.is_some()).collect();
        assert_eq!(risers.len(), 2);
        assert!(risers.iter().all(|r| r.bottoms_ft == [5.0]));
        let kits: Vec<&MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == "concentric_vent_termination").collect();
        assert_eq!(kits.len(), 1);
        assert_eq!(kits[0].sources.get("made").map(String::as_str), Some("inferred"));
        assert!(((kits[0].min[0] + kits[0].max[0]) / 2.0 - 600.0).abs() < 1e-9, "at the outside face");
        assert!(sp.mep.systems.iter().any(|s| s.name == "FLUE" && s.kind == MepKind::Pipe));
        assert!(sp.mep.systems.iter().any(|s| s.name == "CA"));
        // Built again: laid again, never twice.
        let again = vent_appliances(&mut sp);
        assert_eq!(again["vents_inferred"], 1);
        assert_eq!(of(&sp, "FLUE").len(), 2);
        assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "concentric_vent_termination").count(), 1);
    }

    /// The vent and intake a plan draws are joined to the heater (turned to start at it), kept
    /// drawn, sized by their labels, carried to the wall and ended at one concentric kit.
    #[test]
    fn drawn_vent_and_intake_are_joined_and_terminated() {
        let mut sp = building();
        sp.mep.equipment.push(heater("WH-9", [300.0, 180.0], &condensing_row()));
        sp.mep.runs.push(drawn("FLUE", &[[598.0, 186.0], [450.0, 186.0], [320.0, 186.0]], 3.0));
        sp.mep.runs.push(drawn("CA", &[[318.0, 174.0], [598.0, 174.0]], 3.0));
        // The domestic water main beside it stays domestic water.
        sp.mep.runs.push(drawn("CW", &[[290.0, 200.0], [598.0, 200.0]], 2.0));
        let out = vent_appliances(&mut sp);
        assert_eq!((out["vents_drawn"].as_u64(), out["intakes_drawn"].as_u64()), (Some(1), Some(1)), "{out}");
        assert_eq!((out["vents_inferred"].as_u64(), out["intakes_inferred"].as_u64()), (Some(0), Some(0)), "{out}");
        let v = of(&sp, "FLUE").into_iter().find(|r| r.top_ft.is_none()).unwrap();
        assert_eq!(v.made, Made::Drawn);
        assert_eq!(v.points.first(), Some(&[320.0, 186.0]), "starts at the heater");
        assert_eq!(v.points.last(), Some(&[600.0, 186.0]), "carried to the outside face");
        assert!(v.bottoms_ft.windows(2).all(|w| w[1] >= w[0]), "rising to the wall: {:?}", v.bottoms_ft);
        assert_eq!(v.slope_in_per_ft, 0.25);
        assert_eq!(of(&sp, "CW").len(), 1);
        assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "concentric_vent_termination").count(), 1);
        assert!(sp.mep.equipment[0].systems.contains(&"FLUE".to_string()) && sp.mep.equipment[0].systems.contains(&"CA".to_string()));
    }

    /// A vent read as the sanitary vent that ends at a gas heater is its flue: refiled, with the
    /// design system kept beside the corrected one; one only passing by is left alone.
    #[test]
    fn a_sanitary_vent_ending_at_a_gas_appliance_is_its_flue() {
        let mut sp = building();
        sp.mep.equipment.push(heater("WH-9", [300.0, 180.0], &condensing_row()));
        sp.mep.runs.push(drawn("V", &[[320.0, 186.0], [598.0, 186.0]], 3.0));
        sp.mep.runs.push(drawn("V", &[[100.0, 300.0], [500.0, 300.0]], 2.0));
        let out = vent_appliances(&mut sp);
        assert_eq!(out["sanitary_vents_refiled"], 1, "{out}");
        let flue = of(&sp, "FLUE").into_iter().find(|r| r.top_ft.is_none()).unwrap();
        assert_eq!(flue.corrections[0].design, "V");
        assert_eq!(flue.corrections[0].corrected, "FLUE");
        assert_eq!(of(&sp, "V").len(), 1);
        // Its intake, which no plan draws, is built beside it.
        assert_eq!(out["intakes_inferred"], 1, "{out}");
    }

    /// An atmospheric heater goes up through the roof; one with no outside wall in reach and no
    /// roof over it is reported, never silently left.
    #[test]
    fn an_atmospheric_heater_vents_through_the_roof_and_an_unventable_one_is_reported() {
        let mut sp = building();
        sp.mep.equipment.push(heater("WH-7", [300.0, 180.0], &[("FIXTURE", "GAS WATER HEATER"), ("DESCRIPTION", "80% EFF")]));
        let out = vent_appliances(&mut sp);
        assert_eq!(out["vents_inferred"], 1, "{out}");
        let up = of(&sp, "FLUE");
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].top_ft, Some(12.0), "2 ft over the roof");
        assert_eq!(up[0].size_in[0], 4.0);
        // No roof and no wall.
        let mut lone = BuildingSpec { units_per_foot: 12.0, levels: vec![level("L1", 0.0)], ..BuildingSpec::default() };
        lone.levels[0].height_ft = 0.0;
        lone.mep.equipment.push(heater("WH-7", [300.0, 180.0], &[("FIXTURE", "GAS WATER HEATER")]));
        let out = vent_appliances(&mut lone);
        assert_eq!(out["unvented"].as_array().map(Vec::len), Some(1), "{out}");
    }

    /// A mechanical plan's vent is the appliance vent; its other piping is left to its readers.
    #[test]
    fn a_mechanical_plans_vent_and_intake_are_kept_as_appliance_venting() {
        let runs = vec![
            drawn("V", &[[0.0, 0.0], [10.0, 0.0]], 3.0),
            drawn("CA", &[[0.0, 5.0], [10.0, 5.0]], 3.0),
            drawn("CD", &[[0.0, 9.0], [10.0, 9.0]], 1.0),
        ];
        let (systems, kept) = mechanical_plan_runs(&[], runs);
        let names: Vec<&str> = kept.iter().map(|r| r.system.as_str()).collect();
        assert_eq!(names, ["FLUE", "CA"]);
        assert_eq!(kept[0].corrections[0].design, "V");
        assert_eq!(systems.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["FLUE", "CA"]);
        // Built: a mechanical plan's vent that ends at no fuel-burning appliance (a plumbing vent
        // the roof plan letters) is not built as a flue; one at a heater is its flue.
        let mut sp = building();
        sp.mep.equipment.push(heater("WH-9", [300.0, 180.0], &condensing_row()));
        let at_heater = drawn("V", &[[320.0, 180.0], [598.0, 180.0]], 3.0);
        let on_roof = drawn("V", &[[50.0, 50.0], [80.0, 50.0]], 4.0);
        let (_, kept) = mechanical_plan_runs(&[], vec![at_heater, on_roof]);
        sp.mep.runs.extend(kept);
        let out = vent_appliances(&mut sp);
        assert_eq!(out["mechanical_plan_vents_at_no_appliance"], 1, "{out}");
        assert_eq!(out["vents_drawn"], 1, "{out}");
        assert!(sp.mep.runs.iter().all(|r| r.size_in[0] != 4.0));
    }
}
