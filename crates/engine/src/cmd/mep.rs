//! Duct, pipe and conduit runs in 3D, from single-line plans, and the clashes they make.
//!
//! - `mep.read {level?, apply?}`: each system's layers (the spec's `mep.systems`, else systems
//!   drafted from standard layer names: `M-DUCT*`, `M-HVAC-SUPP`… ducts; `P-*`, `M-PIPE*`,
//!   `M-HWS`… pipes; `E-COND*` conduit) are chained into runs (polylines, and lines joined end
//!   to end). Tags beside a segment give its size (`24x12` duct, `10"Ø` / `10" DIA` round,
//!   `2" CW` pipe, `3/4" C` conduit) and height (`BOT @ 10'-0"` bottom, `CL @ 9'-6"` centreline,
//!   `TOP @ 11'-0"` top, `EL 10'-0"`); a segment without one takes its neighbour's (else the
//!   system's). A change of height between two segments is a drop at their corner.
//! - `model.build` makes each run's segments (rectangular boxes or round tubes), fittings at the
//!   turns and the drops, on a layer per system and level (`3D-MEP-<system>-<level>`); a system with `show: false`
//!   is left out.
//! - `model.clashes {tolerance_in?}`: runs hanging below their room's ceiling, reaching into the
//!   floor structure above (the next level's slab), crossing another system's run, or running
//!   through a column, or cutting into an object of an attached IFC model (`ifc.attach`).

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, RawTag, Space};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, DuctType, MepKind, MepRun, MepSystem, level_at};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{feet_inches, texts};
use super::*;
use crate::{Result, Session};

mod clashscope;
mod homerun;
pub(crate) mod linetypes;
mod marks;
mod twinline;

pub(crate) use marks::Marks;

/// Runs and segments handled, at most (hostile drawings).
pub(crate) const MAX_RUNS: usize = 20_000;
/// The build property a terminal's plan-tag type mark goes in (`prop:TYPE MARK=SD-4`).
pub(crate) const TERMINAL_MARK: &str = "TYPE MARK";
/// The build property a terminal's plan-tag airflow goes in (`prop:CFM=260`).
pub(crate) const TERMINAL_CFM: &str = "CFM";
/// The build property saying an air device's outline is drawn dashed (Q6871): above the ceiling
/// or concealed (`prop:CONCEALED=drawn dashed: above the ceiling or concealed`).
pub(crate) const TERMINAL_CONCEALED: &str = "CONCEALED";
const MAX_SEGS: usize = 200_000;
/// The next floor's slab depth under its level, feet (as WALLGEN builds it).
pub(crate) const SLAB_FT: f64 = 0.5;
/// How far above its level's ceiling a run sits at least, feet.
const PLENUM_CLEAR_FT: f64 = 0.25;

/// How far apart (feet) a run is looked at along its length for the ceiling areas it passes under.
const CEILING_STEP_FT: f64 = 2.0;

/// The reflected ceiling plans' areas of each level (by its lowercased name): outline and height.
pub(crate) fn ceiling_areas(sp: &BuildingSpec, more: &[cadaddy_walk3d::CeilingArea]) -> BTreeMap<String, Vec<(Vec<Vec2>, f64)>> {
    let mut out: BTreeMap<String, Vec<(Vec<Vec2>, f64)>> = BTreeMap::new();
    for c in sp.rcp.ceilings.iter().chain(more).filter(|c| c.outline.len() >= 3 && c.height_ft.is_finite() && c.height_ft > 0.0) {
        out.entry(c.level.to_ascii_lowercase()).or_default().push((c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect(), c.height_ft));
    }
    out
}

/// The ceiling height at a plan point: the ceiling area holding it, else its level's ceiling.
fn ceiling_at(areas: &[(Vec<Vec2>, f64)], p: [f64; 2], level_ceiling: f64) -> f64 {
    areas.iter().find(|(o, _)| cadaddy_geom::point_in_polygon(o, Vec2::new(p[0], p[1]))).map_or(level_ceiling, |a| a.1)
}

/// The highest ceiling a run passes under, looked at every `step` along it.
fn ceiling_along(points: &[[f64; 2]], areas: &[(Vec<Vec2>, f64)], level_ceiling: f64, step: f64) -> f64 {
    if areas.is_empty() {
        return level_ceiling;
    }
    let mut high = points.first().map_or(level_ceiling, |p| ceiling_at(areas, *p, level_ceiling));
    for w in points.windows(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let n = ((len / step).ceil() as usize).clamp(1, 500);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let p = [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t];
            high = high.max(ceiling_at(areas, p, level_ceiling));
        }
    }
    high
}

/// Seat the runs whose height the drawings don't give (a default, an estimated route) in their
/// level's plenum: above the highest ceiling they pass under ([`PLENUM_CLEAR_FT`]; the reflected
/// ceiling plans' areas, else the level's ceiling) and under the slab of the floor above
/// ([`SLAB_FT`]), as high as they fit. A duct stays under the structure over its level (Q6554:
/// the floor or roof framing and deck as the documents give them,
/// [`super::ceilingseat::structure_under`]), never up in the joist space: one too deep for the
/// plenum hangs under the structure, below the ceiling (`ceilingseat` marks it for review). Any
/// other run too deep for the plenum sits just above the ceiling (model.clashes reports it into
/// the structure); a run the drawings give a height keeps it
/// unless it is up in the floor above (then it comes under that floor's slab, its height source
/// saying so), and a riser and the roof's keep theirs. An air terminal above the ceiling where it is comes down into it, and
/// a diffuser, register or grille in a ceiling area is at that area's height (it is in the
/// ceiling, not over or under it). How many runs and terminals moved.
pub(crate) fn seat_in_plenum(sp: &mut BuildingSpec) -> usize {
    seat_in_plenum_under(sp, &[])
}

/// [`seat_in_plenum`] with more ceiling areas than the spec's RCP holds (the RCP's height tags
/// read onto the rooms).
pub(crate) fn seat_in_plenum_under(sp: &mut BuildingSpec, more: &[cadaddy_walk3d::CeilingArea]) -> usize {
    let areas = ceiling_areas(sp, more);
    let none: Vec<(Vec<Vec2>, f64)> = Vec::new();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let heights = super::ceilheight::Rule::load();
    let ducts: Vec<&str> = sp.mep.systems.iter().filter(|s| s.kind == MepKind::Duct).map(|s| s.name.as_str()).collect();
    // A duct's top under the structure over its level (feet over its floor; else the slab's).
    let structure: Vec<Option<f64>> = sp
        .mep
        .runs
        .iter()
        .map(|r| if ducts.contains(&r.system.as_str()) { super::ceilingseat::structure_under(sp, &r.level, &heights) } else { None })
        .collect();
    let plenum: Vec<Option<(f64, f64, Option<f64>)>> = sp
        .mep
        .runs
        .iter()
        .map(|r| {
            let l = sp.level(&r.level).filter(|l| !super::wallgen::roof_level(&sp.levels, &l.name))?;
            let here = areas.get(&l.name.to_ascii_lowercase()).unwrap_or(&none);
            let ceiling = ceiling_along(&r.points, here, l.ceiling_ft, CEILING_STEP_FT * upf);
            (ceiling.is_finite() && l.height_ft.is_finite() && l.height_ft > ceiling).then_some((ceiling, l.height_ft))
        })
        .zip(&structure)
        .map(|(p, s)| p.map(|(c, h)| (c, h, *s)))
        .collect();
    let mut moved = 0;
    for (r, p) in sp.mep.runs.iter_mut().zip(plenum) {
        let Some((ceiling, height, structure)) = p else { continue };
        if r.top_ft.is_some() {
            continue;
        }
        let depth = if r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] }.max(0.0) / 12.0;
        let low = ceiling + PLENUM_CLEAR_FT;
        // A duct: never up in the structure, even when that puts it under the ceiling.
        let high = match structure {
            Some(s) => (s - depth).max(0.0),
            None => (height - SLAB_FT - depth).max(low),
        };
        let low = low.min(high);
        if !matches!(r.height_source.trim().replace(' ', "-").as_str(), "" | "default" | "estimated-route") {
            // A height the drawings give stays (one too deep for the plenum is a clash
            // model.clashes reports), unless its bottom is up in the floor above (a misread tag):
            // then it comes down under that floor's slab, marked for review.
            let mut capped = false;
            for b in r.bottoms_ft.iter_mut().filter(|b| b.is_finite() && **b > height - SLAB_FT + 1e-9) {
                *b = high;
                capped = true;
            }
            if capped {
                r.reviewed = false;
                if !r.height_source.contains("capped") {
                    r.height_source = format!("{} (capped under the floor above)", r.height_source.trim());
                }
                moved += 1;
            }
            continue;
        }
        let mut changed = false;
        for b in r.bottoms_ft.iter_mut().filter(|b| b.is_finite()) {
            let seated = b.clamp(low, high);
            if (seated - *b).abs() > 1e-9 {
                *b = seated;
                changed = true;
            }
        }
        moved += usize::from(changed);
    }
    // (The ceiling where it is, and whether that is an RCP area's.)
    let ceilings: Vec<Option<(f64, bool)>> = sp
        .mep
        .terminals
        .iter()
        .map(|t| {
            let l = sp.level(&t.level).filter(|l| !super::wallgen::roof_level(&sp.levels, &l.name))?;
            let here = areas.get(&l.name.to_ascii_lowercase()).unwrap_or(&none);
            let area = here.iter().find(|(o, _)| cadaddy_geom::point_in_polygon(o, Vec2::new(t.at[0], t.at[1]))).map(|a| a.1);
            let c = area.unwrap_or(l.ceiling_ft);
            (c.is_finite() && c > 0.0).then_some((c, area.is_some()))
        })
        .collect();
    // A wall- or duct-mounted terminal (its schedule's mounting) is not set in the ceiling: its
    // height is its mounting's ([`super::airmount`], set as the ceilings are built).
    let side = super::airmount::Rule::load();
    let on_a_side: Vec<bool> = sp.mep.terminals.iter().map(|t| side.on_a_side(&sp.mep.air_device_schedule, t)).collect();
    for ((t, c), on_a_side) in sp.mep.terminals.iter_mut().zip(ceilings).zip(on_a_side) {
        let Some((c, area)) = c.filter(|_| !on_a_side) else { continue };
        let in_ceiling = ["diffuser", "register", "grille"].iter().any(|k| t.terminal_kind.contains(k));
        if t.bottom_ft.is_finite() && (t.bottom_ft > c + 1e-9 || (area && in_ceiling && (t.bottom_ft - c).abs() > 1e-9)) {
            t.bottom_ft = c;
            moved += 1;
        }
    }
    // A manifold (and its valve) the rules hang over the ceiling: just over the ceiling where it
    // is, under the floor above.
    let over: Vec<Option<(f64, f64)>> = sp
        .mep
        .equipment
        .iter()
        .map(|e| {
            if !super::manifolds::seats_in_plenum(e) {
                return None;
            }
            let l = sp.level(&e.level).filter(|l| !super::wallgen::roof_level(&sp.levels, &l.name))?;
            let here = areas.get(&l.name.to_ascii_lowercase()).unwrap_or(&none);
            let mid = Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
            let c = here.iter().find(|(o, _)| cadaddy_geom::point_in_polygon(o, mid)).map_or(l.ceiling_ft, |a| a.1);
            (c.is_finite() && c > 0.0 && l.height_ft.is_finite()).then_some((c, l.height_ft))
        })
        .collect();
    for (e, o) in sp.mep.equipment.iter_mut().zip(over) {
        let Some((c, h)) = o else { continue };
        let seated = (c + PLENUM_CLEAR_FT).min(h - SLAB_FT - e.height_ft.max(0.0)).max(0.0);
        if seated.is_finite() && (seated - e.bottom_ft).abs() > 1e-9 {
            e.bottom_ft = seated;
            moved += 1;
        }
    }
    moved
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("mep.read", "Read MEP Runs", run_read).long().params(
            "{level?: name (default every level), apply?: bool (systems and runs into the spec, replacing those levels' runs)} → {systems: [{name, layer, kind, size_in, bottom_ft}], runs: [{system, level, points, size_in, bottoms_ft, objects}]}",
        ),
        CommandSpec::new("model.clashes", "Model Clashes", run_clashes).long()
            .params("{tolerance_in?: inches (0), references?: bool (clash with attached IFC models; default true), ignore_classes?: [IFC class] (default Space, Zone, SpatialZone, Annotation, Grid, Site), previous?: [earlier clashes with id/status/trade/notes/author] (a re-run: each clash that is still there keeps them, matched by kind, level, systems and plan position), match_ft?: feet (2), same_trade?: bool (built walls overlapping each other; default true), max_clashes?: count of clashes listed (5000, at most 50000)} → {clashes: [{kind: below_ceiling|into_structure|crossing|column|hoistway (through an elevator shaft)|reference|walls_overlap (category same_trade), message, systems, level, at, by_in, handles, reference?: {ref, class, guid, name, level}, id?, status?, trade?, notes?, author?}], total (all found, even past the cap), truncated (the list was cut at max_clashes), gone?: [earlier clashes no longer found]}")
            .noundo(),
        CommandSpec::new("mep.list", "List MEP Items", run_list)
            .params("{level?: name, system?: name, guessed_only?: bool, cursor?: offset (0), limit?: count (50, max 200)} → {items: [{id, system, level, kind, segments, size_in, bottoms_ft, objects, confidence, size_source, height_source, reviewed, edited_by, corrections?: [{key, design, corrected, reason, rule}]}], systems: [...], total, next_cursor?}: the runs as the builds lay them (the spec's MEP edits applied)")
            .noundo(),
        CommandSpec::new("mep.edit", "Edit MEP Item", run_edit)
            .params("{id: run id (e.g. \"R1\"), system?: name, size_in?: [w,h], bottom_ft?: feet, reviewed?: bool, edited_by?: author (default \"agent\"), rebuild?: bool} → {item, rebuilt?, rebuild_error?}"),
    ]
}

/// Systems from standard layer names, for drawings whose spec names none. A layer of
/// annotation (`P-TEXT`, `P-A-TEXT`, `E-ANNO-COND`, `M-DIMS`: the data's
/// `layers.annotation_words`) carries no run. A pipe layer's system is the service its name
/// gives by the layer standard ([`layer_pipe_system`]: `P-N-CW` → `CW`), never the layer's
/// own string.
fn draft_system(layer: &str) -> Option<MepSystem> {
    let up = layer.to_ascii_uppercase();
    let parts: Vec<&str> = up.split(['-', '_', ' ']).filter(|p| !p.is_empty()).collect();
    let has = |w: &str| parts.contains(&w);
    // The discipline: the first part, before a dash, an underscore or a space (`P-`, `p_`).
    let disc = |d: &str| up.strip_prefix(d).is_some_and(|r| r.starts_with(['-', '_', ' ']));
    let annotation = cadaddy_mepfix::wordrules::words("layers.annotation_words");
    if parts.iter().skip(1).any(|p| annotation.iter().any(|a| a.eq_ignore_ascii_case(p))) {
        return None;
    }
    let (kind, size, bottom) = if disc("M") && (has("DUCT") || has("SUPP") || has("RETN") || has("EXHS") || has("HVAC") || has("OA")) {
        (MepKind::Duct, [12.0, 12.0], 10.0)
    } else if disc("P") || (disc("M") && (has("PIPE") || has("HWS") || has("CHWS") || has("CHWR") || has("STEM"))) {
        (MepKind::Pipe, [2.0, 0.0], 10.0)
    } else if disc("E") && (has("TRAY") || has("CT")) {
        (MepKind::Tray, [12.0, 4.0], 10.0)
    } else if disc("E") && (has("COND") || has("CNDT")) {
        (MepKind::Conduit, [1.0, 0.0], 10.0)
    } else {
        return None;
    };
    // Infer duct type from layer name tokens.
    let duct_type = if kind == MepKind::Duct { Some(infer_duct_type(&parts)) } else { None };
    let (name, size, bottom) = match kind {
        MepKind::Pipe => {
            let name = layer_pipe_system(&parts);
            // The system's own default size and height (a sanitary line below the floor).
            match PIPE_SYSTEMS.iter().find(|(_, code, ..)| code.eq_ignore_ascii_case(&name)) {
                Some((_, _, _, d, b)) => (name, [*d, 0.0], *b),
                None => (name, size, bottom),
            }
        }
        _ => (layer.to_string(), size, bottom),
    };
    Some(MepSystem { name, layer: layer.to_string(), kind, size_in: size, bottom_ft: bottom, show: true, duct_type, color_index: 0 })
}

/// The pipe system a layer name gives by the layer standard (discipline, an optional one-letter
/// status, then the service and its modifiers): `P-N-CW` → `CW`, `P-N-VENT` → `V`, `P-HWR` →
/// `HWR`, `P-SANR` → `SAN`. Its parts after the discipline and status, the last first (a
/// modifier is the more particular), as a printed system code ([`system_code`]), a system's
/// name (`pipes.size_label_system_names`: `VENT` → `V`) or a layer standard's service code
/// (`pipes.layer_system_codes`); else those parts as named (`P-N-FV` → `FV`, a service of the
/// job's own legend), else `PIPE`.
fn layer_pipe_system(parts: &[&str]) -> String {
    let mut rest: &[&str] = parts.get(1..).unwrap_or_default();
    let status = cadaddy_mepfix::wordrules::words("layers.status_letters");
    if rest.len() >= 2 && rest.first().is_some_and(|s| status.iter().any(|x| x.eq_ignore_ascii_case(s))) {
        rest = rest.get(1..).unwrap_or_default();
    }
    let named = |w: &str| {
        system_code(w).map(str::to_string).or_else(|| {
            cadaddy_mepfix::wordrules::pairs("pipes.size_label_system_names")
                .iter()
                .chain(cadaddy_mepfix::wordrules::pairs("pipes.layer_system_codes"))
                .find(|(a, _)| a.eq_ignore_ascii_case(w))
                .map(|(_, c)| c.to_string())
        })
    };
    if let Some(code) = rest.iter().rev().find_map(|w| named(w)) {
        return code;
    }
    if rest.is_empty() { "PIPE".to_string() } else { rest.join("-") }
}

/// Infer the duct type from layer-name tokens (supply, return, exhaust, outside air).
fn infer_duct_type(parts: &[&str]) -> DuctType {
    if parts.iter().any(|p| *p == "SUPP" || *p == "SUPPLY" || *p == "SA") {
        DuctType::Supply
    } else if parts.iter().any(|p| *p == "RETN" || *p == "RETURN" || *p == "RA" || *p == "RTN") {
        DuctType::Return
    } else if parts.iter().any(|p| *p == "EXHS" || *p == "EXHAUST" || *p == "EA" || *p == "EXH") {
        DuctType::Exhaust
    } else if parts.iter().any(|p| *p == "OA" || *p == "OUTSIDE" || *p == "FRESH" || *p == "OAIR") {
        DuctType::OutsideAir
    } else {
        DuctType::Other
    }
}

/// A size tag, inches: `24x12` → [24, 12]; `10"Ø`, `10" DIA`, `2" CW`, `3/4" C` → [d, 0].
pub(crate) fn size_tag(t: &str) -> Option<[f64; 2]> {
    let up = t.to_ascii_uppercase().replace('×', "X");
    let num = |s: &str| -> Option<f64> {
        let s = s.trim().trim_end_matches('"');
        match s.split_once('/') {
            Some((a, b)) => {
                let (whole, a) = match a.trim().rsplit_once(' ') {
                    Some((w, a)) => (w.trim().parse::<f64>().ok()?, a),
                    None => (0.0, a),
                };
                Some(whole + a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok().filter(|b| *b != 0.0)?)
            }
            None => s.parse::<f64>().ok(),
        }
    };
    // `24x12` (or `24"x12"`)
    for w in up.split_whitespace() {
        if let Some((a, b)) = w.split_once('X')
            && let (Some(a), Some(b)) = (num(a), num(b))
            && a > 0.0
            && b > 0.0
        {
            return Some([a, b]);
        }
    }
    // `10"Ø`, `10" DIA`, `2" CW`, `3/4" C`: a number in inches.
    let words: Vec<&str> = up.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let round = w.contains('Ø') || w.contains("DIA") || words.get(i + 1).is_some_and(|n| n.starts_with("DIA") || n.starts_with('Ø'));
        let inch = w.contains('"');
        if !(round || inch) || w.contains('\'') {
            continue;
        }
        let digits: String = w.chars().take_while(|c| c.is_ascii_digit() || matches!(*c, '/' | '.' | '-')).collect();
        // `1-1/2"`: a whole number and its fraction joined by a hyphen.
        let joined = match digits.split_once('-') {
            Some((whole, f)) => whole.parse::<f64>().ok().zip(num(f)).map(|(w, f)| w + f),
            None => num(&digits),
        };
        // `1 1/2"`
        let value = match (words.get(i.wrapping_sub(1)).and_then(|p| p.parse::<f64>().ok()).filter(|_| i > 0 && digits.contains('/')), joined) {
            (Some(whole), Some(f)) => Some(whole + f),
            (_, v) => v,
        };
        if let Some(v) = value.filter(|v| *v > 0.0 && *v <= 240.0) {
            return Some([v, 0.0]);
        }
    }
    None
}

/// A height tag, feet, as the run's bottom given its section height (feet).
pub(crate) fn height_tag(t: &str, section_ft: f64) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    // The value after the keyword: a size before it (`2" CW CL @ 10'-6"`) is not a height.
    let after = |keys: &[&str]| {
        keys.iter().filter_map(|k| up.find(k).map(|i| i + k.len())).min().and_then(|i| up.get(i..)).and_then(feet_inches).map(|i| i / 12.0)
    };
    if let Some(v) = after(&["BOT", "BOD", "B.O.", "BOP"]) {
        Some(v)
    } else if let Some(v) = after(&["CL ", "CL@", "C.L.", "CTR", "CENTER", "CENTRE"]) {
        Some(v - section_ft / 2.0)
    } else if let Some(v) = after(&["TOP", "TOD", "T.O."]) {
        Some(v - section_ft)
    } else {
        after(&["EL", "AFF", "A.F.F", "@"])
    }
}

/// The deepest invert note read (feet): deeper is a datum's elevation, not a depth.
const MAX_INVERT_FT: f64 = 20.0;

/// The depth of an invert note by a drain (`24" INVERT`, `INV. 2'-0"`, `IE -4'-0"`), feet below
/// the finished floor. None for an elevation on a site datum (`IE 645.20`: no foot or inch mark;
/// `INV 98'-6"`: deeper than any slab's drain), for a positive elevation (`INV EL 4'-0"` is above
/// the floor or on a datum) and for a legend's row (`IE  INVERT ELEVATION`: no value).
pub(crate) fn invert_tag(t: &str) -> Option<f64> {
    let up = t.trim().to_ascii_uppercase();
    if up.len() > 60 {
        return None;
    }
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').filter(|w| !w.is_empty()).collect();
    let is_key = |w: &str| matches!(w.trim_end_matches('.'), "INVERT" | "INV" | "IE" | "I.E");
    let key = words.iter().copied().find(|w| is_key(w))?;
    // The keyword as a word (`IE` in `SUPPLIES IE 2'` is the second one).
    let at = up.match_indices(key).map(|(i, _)| i).find(|&i| {
        let prev = up.get(..i).and_then(|b| b.chars().next_back());
        let next = up.get(i + key.len()..).and_then(|a| a.chars().next());
        !prev.is_some_and(|c| c.is_ascii_alphanumeric()) && !next.is_some_and(|c| c.is_ascii_alphanumeric())
    })?;
    let (before, after) = (up.get(..at)?, up.get(at + key.len()..)?);
    let elevation = words.iter().any(|w| matches!(w.trim_end_matches('.'), "EL" | "ELEV" | "ELEVATION"));
    // The value after the keyword (`INV 24"`), else before it (`24" INVERT`).
    let (inches, negative) = match feet_inches(after) {
        Some(v) => (v, after.trim_start_matches(|c: char| c == ' ' || c == '.' || c == ':' || c == '=' || c.is_ascii_alphabetic()).starts_with('-')),
        None => (feet_inches(before)?, before.trim_start().starts_with('-')),
    };
    if elevation && !negative {
        return None;
    }
    let ft = inches / 12.0;
    (ft.is_finite() && ft > 0.0 && ft <= MAX_INVERT_FT).then_some(ft)
}

/// Chains of segments joined end to end (polylines stay whole), with their source objects.
fn chains(ents: &[&Arc<Entity>]) -> Vec<(Vec<Vec2>, Vec<Handle>)> {
    let mut pieces: Vec<(Vec<Vec2>, Vec<Handle>)> = Vec::new();
    for e in ents {
        let pts: Vec<Vec2> = match &e.kind {
            EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
            EntityKind::LwPolyline(p) => {
                let mut v: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                if p.closed
                    && let Some(f) = v.first().copied()
                {
                    v.push(f);
                }
                v
            }
            _ => continue,
        };
        if pts.len() >= 2 && pts.iter().all(|p| p.is_finite()) {
            pieces.push((pts, vec![e.handle]));
        }
        if pieces.len() >= MAX_SEGS {
            break;
        }
    }
    // Join pieces sharing an end.
    let tol = 1e-6;
    let mut out: Vec<(Vec<Vec2>, Vec<Handle>)> = Vec::new();
    while let Some(mut cur) = (!pieces.is_empty()).then(|| pieces.remove(0)) {
        while let (Some(&head), Some(&tail)) = (cur.0.first(), cur.0.last()) {
            let Some(i) = pieces.iter().position(|(p, _)| {
                p.first().is_some_and(|q| q.dist(tail) < tol || q.dist(head) < tol)
                    || p.last().is_some_and(|q| q.dist(tail) < tol || q.dist(head) < tol)
            }) else {
                break;
            };
            let (mut p, hs) = pieces.remove(i);
            if p.first().is_some_and(|q| q.dist(tail) < tol) {
                cur.0.extend(p.into_iter().skip(1));
            } else if p.last().is_some_and(|q| q.dist(tail) < tol) {
                p.reverse();
                cur.0.extend(p.into_iter().skip(1));
            } else if p.last().is_some_and(|q| q.dist(head) < tol) {
                p.pop();
                p.extend(cur.0);
                cur.0 = p;
            } else {
                p.reverse();
                p.pop();
                p.extend(cur.0);
                cur.0 = p;
            }
            cur.1.extend(hs);
        }
        out.push(cur);
        if out.len() >= MAX_RUNS {
            break;
        }
    }
    out
}

/// Chains whose dashes run on in line across short gaps joined into one line: a dashed pipe (a
/// vent, a line below the floor) is one run as long as it is drawn, not a dash per piece too
/// short to be a pipe. Only chains of one pen join (`pen`: the pen of a chain's first object),
/// only end to end, only where at least one of the two is a dash ([`DASH_MAX_FT`]), and only
/// where the gap carries straight on from both ([`DASH_TURN_DEG`]) and is no wider than
/// [`DASH_GAP_FT`] and [`DASH_GAP_PER_DASH`] times the longer dash. A line broken round a label
/// lettered in line with it (`breaks`: [`label_breaks`]; `—CW—`, a dash-dot line's service
/// letters) carries on across the break, however long its pieces either side (Q6744). `one_pen`:
/// the chains are all one service's (its layers'), so pieces of any length in line across a
/// dash's gap are one line (a long-dash line's dashes, a line broken where another crosses it).
/// With each line: its line type, read off its pieces ([`linetypes::classify`]: solid, dashed,
/// dash-dot, dash-dot-dot; a solid line broken where others cross it stays solid, Q6891).
#[allow(clippy::type_complexity)]
fn join_dashes(
    chains: Vec<(Vec<Vec2>, Vec<Handle>)>,
    pen: &dyn Fn(&Handle) -> Option<String>,
    upf: f64,
    breaks: &[([Vec2; 2], f64)],
    one_pen: bool,
) -> (Vec<(Vec<Vec2>, Vec<Handle>)>, Vec<linetypes::Pattern>) {
    let n = chains.len();
    if n < 2 || !(upf.is_finite() && upf > 0.0) {
        return (chains, vec![linetypes::Pattern::default(); n]);
    }
    let length = |pts: &[Vec2]| pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>();
    let (gap_max, dash_max) = (DASH_GAP_FT * upf, DASH_MAX_FT * upf);
    let break_max = if breaks.is_empty() { 0.0 } else { LABEL_BREAK_MAX_FT * upf };
    let cos_tol = DASH_TURN_DEG.to_radians().cos();
    let unit = |a: Vec2, b: Vec2| {
        let d = a.dist(b);
        (d > 1e-12).then(|| (b - a) * (1.0 / d))
    };
    // Each chain's end (`2i` its start, `2i + 1` its end): where it is and the way it heads out.
    let end = |i: usize, e: usize| -> Option<(Vec2, Vec2)> {
        let pts = &chains.get(i)?.0;
        let (p, q) = if e == 0 {
            let p = *pts.first()?;
            (p, *pts.iter().find(|q| q.dist(p) > 1e-12)?)
        } else {
            let p = *pts.last()?;
            (p, *pts.iter().rev().find(|q| q.dist(p) > 1e-12)?)
        };
        Some((p, unit(q, p)?))
    };
    let pens: Vec<Option<String>> = chains.iter().map(|(_, hs)| hs.first().and_then(pen)).collect();
    let lens: Vec<f64> = chains.iter().map(|(pts, _)| length(pts)).collect();
    let cell = gap_max.max(break_max).max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for i in 0..n {
        for e in 0..2 {
            if let Some((p, _)) = end(i, e) {
                grid.entry(key(p)).or_default().push(2 * i + e);
            }
        }
    }
    // The labels by where their middles are, in the same cells.
    let mut break_grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    if break_max > 0.0 {
        for (k, ([a, b], _)) in breaks.iter().enumerate() {
            let mid = (*a + *b) * 0.5;
            if mid.is_finite() {
                break_grid.entry(key(mid)).or_default().push(k);
            }
        }
    }
    let mut links: Vec<(f64, usize, usize)> = Vec::new();
    // (In line across a gap no dash's: joined only across one no wider than its pen's dash.)
    let mut solid_links: Vec<(f64, usize, usize)> = Vec::new();
    // (Short pieces in line across a gap wider than they are long: joined only where the gaps
    // either side are as wide, Q6971.)
    let mut dot_links: Vec<(f64, usize, usize)> = Vec::new();
    for i in 0..n {
        let Some(pi) = pens.get(i).cloned().flatten() else { continue };
        let li = lens.get(i).copied().unwrap_or(0.0);
        for e in 0..2 {
            let Some((p, out)) = end(i, e) else { continue };
            let (kx, ky) = key(p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for &node in grid.get(&(kx + dx, ky + dy)).map(Vec::as_slice).unwrap_or_default() {
                        let j = node / 2;
                        if j <= i || pens.get(j).is_none_or(|pj| pj.as_deref() != Some(pi.as_str())) {
                            continue;
                        }
                        let lj = lens.get(j).copied().unwrap_or(0.0);
                        let Some((q, out_q)) = end(j, node % 2) else { continue };
                        let d = p.dist(q);
                        // Both carry straight on: across the gap, and into each other.
                        let in_line =
                            out.dot(out_q * -1.0) >= cos_tol && unit(p, q).is_none_or(|g| out.dot(g) >= cos_tol && g.dot(out_q * -1.0) >= cos_tol);
                        if !in_line {
                            continue;
                        }
                        let dash_gap = (one_pen || li.min(lj) <= dash_max) && d <= gap_max && d <= DASH_GAP_PER_DASH * li.max(lj);
                        // (The labels whose middles are within a cell of the gap's start: a
                        // label in the gap is no further from it than the gap is wide.)
                        let label_gap = !dash_gap && d <= break_max && {
                            let (bx, by) = key(p);
                            (-1..=1).any(|dx| {
                                (-1..=1).any(|dy| {
                                    let near = break_grid.get(&(bx + dx, by + dy)).map(Vec::as_slice).unwrap_or_default();
                                    lettered_in_break(p, q, near.iter().filter_map(|k| breaks.get(*k)))
                                })
                            })
                        };
                        if dash_gap || label_gap {
                            links.push((d, 2 * i + e, node));
                        } else if d <= gap_max {
                            solid_links.push((d, 2 * i + e, node));
                            // (Two short pieces across a gap wider than they are long: a
                            // dash-dot-dot line's dots, joined below where their pattern says so.)
                            if li.max(lj) <= dash_max {
                                dot_links.push((d, 2 * i + e, node));
                            }
                        }
                    }
                }
            }
        }
    }
    if links.is_empty() {
        return (chains, vec![linetypes::Pattern::default(); n]);
    }
    // The dots a dash-dot line may be drawn with (zero-length marks), by cell: counted in the
    // gaps they sit in.
    let dot_max = DOT_MAX_FT * upf;
    let mut dots: std::collections::HashMap<(i64, i64), Vec<Vec2>> = std::collections::HashMap::new();
    for (i, (pts, _)) in chains.iter().enumerate() {
        if lens.get(i).is_some_and(|l| *l <= dot_max)
            && let Some(p) = pts.first()
            && p.is_finite()
        {
            dots.entry(key(*p)).or_default().push(*p);
        }
    }
    let dots_between = |p: Vec2, q: Vec2| -> usize {
        let d = p.dist(q);
        if dots.is_empty() || d.is_nan() || d <= 1e-12 {
            return 0;
        }
        let u = (q - p) * (1.0 / d);
        let mid = (p + q) * 0.5;
        let (kx, ky) = key(mid);
        let mut k = 0;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for x in dots.get(&(kx + dx, ky + dy)).map(Vec::as_slice).unwrap_or_default() {
                    let along = (*x - p).dot(u);
                    let off = (u.x * (x.y - p.y) - u.y * (x.x - p.x)).abs();
                    if along > 1e-9 && along < d - 1e-9 && off <= 0.25 * d.max(dot_max) {
                        k += 1;
                    }
                }
            }
        }
        k
    };
    links.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Each end joins once, nearest first, never round into a loop.
    let mut partner: Vec<Option<usize>> = vec![None; 2 * n];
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
    let link = |a: usize, b: usize, partner: &mut [Option<usize>], parent: &mut [usize]| {
        if partner.get(a).is_none_or(Option::is_some) || partner.get(b).is_none_or(Option::is_some) {
            return false;
        }
        let (ra, rb) = (root(parent, a / 2), root(parent, b / 2));
        if ra == rb {
            return false;
        }
        if let Some(x) = parent.get_mut(ra) {
            *x = rb;
        }
        if let Some(x) = partner.get_mut(a) {
            *x = Some(b);
        }
        if let Some(x) = partner.get_mut(b) {
            *x = Some(a);
        }
        true
    };
    let mut gaps: Vec<(usize, f64)> = Vec::new();
    // (The lines joined so are solid lines, however short some of their pieces.)
    let mut solid_joined = vec![false; n];
    // Each end's gap to the piece it joins.
    let mut end_gap: Vec<Option<f64>> = vec![None; 2 * n];
    for (d, a, b) in links {
        if link(a, b, &mut partner, &mut parent) {
            gaps.push((a / 2, d));
            for x in [a, b] {
                if let Some(slot) = end_gap.get_mut(x) {
                    *slot = Some(d);
                }
            }
        }
    }
    // A dash-dot-dot line's dots (two or more short pieces between its long dashes, Q6971): the
    // gap between two dots is as wide as the gap from each to its dash (a line type's gaps are of
    // one length), though wider than the dots are long. So two short pieces in line join where
    // the gap on the far side of either, to the piece it joins already, is as wide as the gap
    // between them (within [`linetypes::Rules::tight_ratio`]); dot by dot inward from the dashes.
    if !dot_links.is_empty() {
        dot_links.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ratio = linetypes::rules().tight_ratio.max(1.0);
        for _ in 0..linetypes::rules().max_shorts.max(1) {
            let mut joined = false;
            for &(d, a, b) in &dot_links {
                let even = [a ^ 1, b ^ 1].iter().any(|x| end_gap.get(*x).copied().flatten().is_some_and(|g| d <= ratio * g && g <= ratio * d));
                if even && link(a, b, &mut partner, &mut parent) {
                    gaps.push((a / 2, d));
                    for x in [a, b] {
                        if let Some(slot) = end_gap.get_mut(x) {
                            *slot = Some(d);
                        }
                    }
                    joined = true;
                }
            }
            if !joined {
                break;
            }
        }
    }
    // A solid line's pieces in line across a gap no wider than its pen's dash (a dash and its
    // gap, as the plan draws that pen's dashed lines) are one line: a main broken where a ring
    // or a fitting is drawn on it (Q6948). Not a dashed line's, not a pen the plan draws nothing
    // dashed in, and only pieces of [`VOTE_MIN_FT`] or more (as joined so far).
    if !solid_links.is_empty() {
        let mut groups: std::collections::HashMap<usize, (usize, f64, f64)> = std::collections::HashMap::new();
        for i in 0..n {
            let g = groups.entry(root(&mut parent, i)).or_default();
            g.0 += 1;
            g.1 += lens.get(i).copied().unwrap_or(0.0);
        }
        for (i, d) in gaps {
            groups.entry(root(&mut parent, i)).or_default().2 += d;
        }
        let is_dashed = |g: &(usize, f64, f64)| g.0 >= DASHED_MIN_PIECES && g.1 <= dash_max * g.0 as f64;
        let mut periods: std::collections::HashMap<&str, Vec<f64>> = std::collections::HashMap::new();
        for i in 0..n {
            let r = root(&mut parent, i);
            if r != i {
                continue;
            }
            if let (Some(g), Some(Some(pen))) = (groups.get(&r).filter(|g| is_dashed(g)), pens.get(i)) {
                periods.entry(pen.as_str()).or_default().push((g.1 + g.2) / g.0 as f64);
            }
        }
        let period: std::collections::HashMap<&str, f64> = periods
            .into_iter()
            .filter_map(|(pen, mut v)| {
                v.sort_by(f64::total_cmp);
                Some((pen, *v.get(v.len() / 2)?))
            })
            .collect();
        let dashed_group: std::collections::HashSet<usize> = groups.iter().filter(|(_, g)| is_dashed(g)).map(|(r, _)| *r).collect();
        // (Each side a run in its own right: a dot or a fitting's mark in line joins nothing.)
        let solid = |i: usize, parent: &mut [usize]| {
            let r = root(parent, i);
            !dashed_group.contains(&r) && groups.get(&r).is_some_and(|g| g.1 >= VOTE_MIN_FT * upf)
        };
        solid_links.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (d, a, b) in solid_links {
            let pen = pens.get(a / 2).cloned().flatten();
            if pen.as_deref().and_then(|p| period.get(p)).is_some_and(|w| d <= *w)
                && solid(a / 2, &mut parent)
                && solid(b / 2, &mut parent)
                && link(a, b, &mut partner, &mut parent)
            {
                for i in [a / 2, b / 2] {
                    if let Some(x) = solid_joined.get_mut(i) {
                        *x = true;
                    }
                }
            }
        }
    }
    // Walk each joined line from an end that joins nothing.
    let mut slots: Vec<Option<(Vec<Vec2>, Vec<Handle>)>> = chains.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(n);
    let mut dashed = Vec::with_capacity(n);
    for start in 0..n {
        let free_end = (0..2).find(|e| partner.get(2 * start + e).is_some_and(Option::is_none));
        let Some(e0) = free_end.filter(|_| slots.get(start).is_some_and(Option::is_some)) else { continue };
        let (mut i, mut from) = (start, e0);
        let mut line: (Vec<Vec2>, Vec<Handle>) = (Vec::new(), Vec::new());
        // Its pieces' lengths, the gaps between them and the dots in each gap; whether it is a
        // solid line joined across a ring or a fitting drawn on it (Q6948).
        let (mut pieces, mut gaps, mut dotted, mut solid): (Vec<f64>, Vec<f64>, Vec<usize>, bool) = (Vec::new(), Vec::new(), Vec::new(), false);
        while let Some((mut pts, hs)) = slots.get_mut(i).and_then(Option::take) {
            pieces.push(lens.get(i).copied().unwrap_or(0.0));
            solid |= solid_joined.get(i).copied().unwrap_or(false);
            if from == 1 {
                pts.reverse();
            }
            if let (Some(a), Some(b)) = (line.0.last().copied(), pts.first().copied()) {
                gaps.push(a.dist(b));
                dotted.push(dots_between(a, b));
            }
            line.0.extend(pts);
            line.1.extend(hs);
            match partner.get(2 * i + (1 - from)).copied().flatten() {
                Some(next) => {
                    i = next / 2;
                    from = next % 2;
                }
                None => break,
            }
        }
        out.push(line);
        // Dashed: dashes of a pattern, not a solid line broken at a fitting or two, nor where
        // other lines cross it (pieces of every length), nor one joined as solid.
        dashed.push(if solid {
            linetypes::Pattern::default()
        } else {
            linetypes::classify(&pieces, &gaps, &dotted, DASHED_MIN_PIECES, linetypes::rules().min_periods, dash_max)
        });
    }
    // (A loop can't form; anything left is kept as it was.)
    for c in slots.into_iter().flatten() {
        out.push(c);
        dashed.push(linetypes::Pattern::default());
    }
    (out, dashed)
}

/// A line's points without those it runs straight on through (within [`STRAIGHT_ON_DEG`]) or
/// repeats: a dashed line joined across its gaps is one leg from turn to turn.
fn straight_on(pts: Vec<Vec2>) -> Vec<Vec2> {
    let cos_tol = STRAIGHT_ON_DEG.to_radians().cos();
    let mut out: Vec<Vec2> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_some_and(|q| q.dist(p) <= 1e-9) {
            continue;
        }
        if let [.., a, b] = out.as_slice() {
            let (u, v) = (*b - *a, p - *b);
            let (lu, lv) = (u.dot(u).sqrt(), v.dot(v).sqrt());
            if lu > 1e-12 && lv > 1e-12 && u.dot(v) / (lu * lv) >= cos_tol {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// The short labels a plan letters in line with its lines (a service's letters, a size): where
/// each lies ([`label_line`]) and its height. A line broken round one of them is one line
/// ([`join_dashes`]).
fn label_breaks(notes: &[(Handle, String, Vec2, f64)], by_handle: &std::collections::HashMap<Handle, &Entity>) -> Vec<([Vec2; 2], f64)> {
    notes
        .iter()
        .filter(|(_, t, at, h)| {
            let t = t.trim();
            h.is_finite()
                && *h > 0.0
                && at.is_finite()
                && !t.is_empty()
                && t.chars().count() <= BREAK_LABEL_MAX_CHARS
                && t.split_whitespace().count() <= 2
        })
        .take(MAX_BREAK_LABELS)
        .map(|(hd, t, at, h)| (label_line(by_handle.get(hd).copied(), *at, *h, t.trim().chars().count()), *h))
        .collect()
}

/// Whether a label lies in the break from `p` to `q` of a line: its middle between them, at most
/// [`LABEL_ON_LINE`] of its height off the line, its lettering along it, and the break no
/// wider than the label and a margin of [`BREAK_MARGIN_H`] heights each side.
fn lettered_in_break<'a>(p: Vec2, q: Vec2, mut breaks: impl Iterator<Item = &'a ([Vec2; 2], f64)>) -> bool {
    let d = p.dist(q);
    if !(d.is_finite() && d > 1e-9) {
        return false;
    }
    let u = (q - p) * (1.0 / d);
    breaks.any(|([a, b], h)| {
        let mid = (*a + *b) * 0.5;
        let along = (mid - p).dot(u);
        let off = (u.x * (mid.y - p.y) - u.y * (mid.x - p.x)).abs();
        let len = a.dist(*b);
        let parallel = len <= 1e-9 || {
            let v = (*b - *a) * (1.0 / len);
            (u.x * v.y - u.y * v.x).abs() <= LABEL_PARALLEL_SIN
        };
        along > 0.0 && along < d && off <= LABEL_ON_LINE * h && parallel && d <= len + 2.0 * BREAK_MARGIN_H * h
    })
}

/// Each line's service by the labels lettered on it or in a break of it ([`label_host`]): the
/// system most of them name (more than half), where that is not the system its layer gives.
fn label_systems(
    lines: &[(usize, Vec<Vec2>, Vec<Handle>)],
    systems: &[MepSystem],
    notes: &[(Handle, String, Vec2, f64)],
    by_handle: &std::collections::HashMap<Handle, &Entity>,
) -> Vec<Option<&'static str>> {
    let mut out = vec![None; lines.len()];
    let pipe = |si: usize| systems.get(si).is_some_and(|sy| sy.kind == MepKind::Pipe);
    if !lines.iter().any(|(si, ..)| pipe(*si)) {
        return out;
    }
    let paths: Vec<&[Vec2]> = lines.iter().map(|(si, pts, _)| if pipe(*si) { pts.as_slice() } else { &[] }).collect();
    let mut votes: Vec<BTreeMap<&'static str, usize>> = vec![BTreeMap::new(); lines.len()];
    for (hd, t, at, h) in notes {
        let code = match parse_pipe_tag(t) {
            Some((_, sys, None)) => Some(sys),
            Some(_) => None,
            None => Some(t.trim()).filter(|c| size_only_code(c)).and_then(system_code),
        };
        let Some(code) = code.filter(|c| !c.is_empty()) else { continue };
        let line = label_line(by_handle.get(hd).copied(), *at, *h, t.chars().count());
        if let Some(v) = label_host(line, *h, &paths).and_then(|ci| votes.get_mut(ci)) {
            *v.entry(code).or_default() += 1;
        }
    }
    for ((slot, v), (si, ..)) in out.iter_mut().zip(votes).zip(lines) {
        let n: usize = v.values().sum();
        let drawn = systems.get(*si).map_or("", |sy| sy.name.as_str());
        *slot = v.into_iter().max_by_key(|(_, c)| *c).filter(|(code, c)| 2 * *c > n && !code.eq_ignore_ascii_case(drawn)).map(|(code, _)| code);
    }
    out
}

/// Whether a chain closes round on itself (it ends within [`LOOP_CLOSE_IN`] of where it
/// started) inside a box no more than [`OPEN_BOX_MAX_FT`] across: a tag's oval, a fixture's or a
/// unit's outline.
fn small_loop(pts: &[Vec2], upf: f64) -> bool {
    let (Some(a), Some(b)) = (pts.first(), pts.last()) else { return false };
    if pts.len() < 4 || a.dist(*b) > LOOP_CLOSE_IN / 12.0 * upf {
        return false;
    }
    let (mut lo, mut hi) = (*a, *a);
    for p in pts {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    (hi.x - lo.x).max(hi.y - lo.y) <= OPEN_BOX_MAX_FT * upf
}

/// The box `[x0, y0, x1, y1]` round `pts` (none when empty or not finite).
fn points_box(pts: impl Iterator<Item = Vec2>) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for p in pts.filter(|p| p.x.is_finite() && p.y.is_finite()) {
        b = Some(match b {
            Some([x0, y0, x1, y1]) => [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
            None => [p.x, p.y, p.x, p.y],
        });
    }
    b
}

/// A frame drawn round a plan this share of its width and height or more is the sheet's or its
/// view's border.
const FRAME_SHARE: f64 = 0.9;

/// Whether a chain is the frame round the plan whose linework spans `plan`: it closes round on
/// itself (within [`LOOP_CLOSE_IN`]) round at least [`FRAME_SHARE`] of the plan's width and
/// height. No pipe comes back round the whole plan to where it started.
fn frames(pts: &[Vec2], plan: &Option<[f64; 4]>, upf: f64) -> bool {
    let (Some(a), Some(b), Some(plan)) = (pts.first(), pts.last(), plan) else { return false };
    if pts.len() < 4 || a.dist(*b) > LOOP_CLOSE_IN / 12.0 * upf {
        return false;
    }
    let Some([x0, y0, x1, y1]) = points_box(pts.iter().copied()) else { return false };
    let (w, h) = (plan[2] - plan[0], plan[3] - plan[1]);
    w > 0.0 && h > 0.0 && x1 - x0 >= FRAME_SHARE * w && y1 - y0 >= FRAME_SHARE * h
}

/// Which chains are a ruled table's (a schedule printed on the plan's sheet): its rules are at
/// least [`TABLE_MIN_RULES`] lines along x or y of one extent (ends within [`TABLE_END_IN`]),
/// each the next no more than [`TABLE_ROW_FT`] on, closed at both ends by a rule across them all
/// (its frame: parallel mains of one extent are no table), and its chains are whatever lies wholly in
/// the box of those rules and a row past them (the frame, the column rules). A rule is the
/// pieces of the chains on one line joined where they meet: a table's row is drawn in pieces
/// between its columns, often traced into one zigzag with them. A table's sizes (`4"` in a
/// column) name no pipe.
fn table_rules(chains: &[(Vec<Vec2>, Vec<Handle>)], upf: f64) -> Vec<bool> {
    let boxes = table_boxes(chains, upf);
    chains.iter().map(|(pts, _)| !pts.is_empty() && pts.iter().all(|p| in_table(*p, &boxes, upf))).collect()
}

/// Whether `p` lies in one of the tables' `boxes` ([`table_boxes`]).
fn in_table(p: Vec2, boxes: &[[f64; 4]], upf: f64) -> bool {
    let tol = TABLE_END_IN / 12.0 * upf;
    boxes.iter().any(|b| p.x >= b[0] - tol && p.x <= b[2] + tol && p.y >= b[1] - tol && p.y <= b[3] + tol)
}

/// The boxes of the ruled tables among `chains` (see [`table_rules`]): `[x0, y0, x1, y1]`.
fn table_boxes(chains: &[(Vec<Vec2>, Vec<Handle>)], upf: f64) -> Vec<[f64; 4]> {
    let tol = TABLE_END_IN / 12.0 * upf;
    let step = TABLE_ROW_FT * upf;
    // (along x?, across, start along, end along) of each axis piece, then of each rule.
    let mut pieces: Vec<(bool, f64, f64, f64)> = Vec::new();
    'all: for (pts, _) in chains {
        for w in pts.windows(2) {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
            if (a.y - b.y).abs() <= tol && (a.x - b.x).abs() > tol {
                pieces.push((true, (a.y + b.y) / 2.0, a.x.min(b.x), a.x.max(b.x)));
            } else if (a.x - b.x).abs() <= tol && (a.y - b.y).abs() > tol {
                pieces.push((false, (a.x + b.x) / 2.0, a.y.min(b.y), a.y.max(b.y)));
            }
            if pieces.len() >= MAX_SEGS {
                break 'all;
            }
        }
    }
    pieces.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.total_cmp(&q.1)).then(p.2.total_cmp(&q.2)));
    let mut rules: Vec<(bool, f64, f64, f64)> = Vec::new();
    for (along, at, lo, hi) in pieces {
        match rules.last_mut() {
            Some(l) if l.0 == along && (at - l.1).abs() <= tol && lo <= l.3 + tol => l.3 = l.3.max(hi),
            _ => rules.push((along, at, lo, hi)),
        }
    }
    // (Any rule may close a table's end; its rows are the long ones.)
    let ends = rules.clone();
    rules.retain(|l| l.3 - l.2 >= 2.0 * step.max(tol));
    // Rules of one extent, in order across, a row apart: a table's box.
    rules.sort_by(|p, q| p.0.cmp(&q.0).then(p.2.total_cmp(&q.2)).then(p.1.total_cmp(&q.1)));
    let mut boxes: Vec<[f64; 4]> = Vec::new();
    let mut used = vec![false; rules.len()];
    for i in 0..rules.len() {
        let Some(&(along, _, lo, hi)) = rules.get(i).filter(|_| !used.get(i).copied().unwrap_or(true)) else { continue };
        let mut same: Vec<usize> = (i..rules.len())
            .take_while(|j| rules.get(*j).is_some_and(|l| l.0 == along && l.2 - lo <= tol))
            .filter(|j| rules.get(*j).is_some_and(|l| (l.3 - hi).abs() <= tol))
            .collect();
        same.sort_by(|p, q| rules.get(*p).map_or(0.0, |l| l.1).total_cmp(&rules.get(*q).map_or(0.0, |l| l.1)));
        let mut group: Vec<usize> = Vec::new();
        for j in same.into_iter().chain(std::iter::once(usize::MAX)) {
            let at = rules.get(j).map(|l| l.1);
            let breaks = at.is_none_or(|at| group.last().and_then(|g| rules.get(*g)).is_some_and(|l| at - l.1 > step));
            let across: Vec<f64> = group.iter().filter_map(|g| rules.get(*g).map(|l| l.1)).collect();
            let (a0, a1) = (across.iter().copied().fold(f64::INFINITY, f64::min), across.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            // Closed at both ends by a rule across every row (its frame): parallel mains of one
            // extent are no table.
            let closed = |at: f64| ends.iter().any(|r| r.0 != along && (r.1 - at).abs() <= tol && r.2 <= a0 + tol && r.3 >= a1 - tol);
            if breaks && group.len() >= TABLE_MIN_RULES && closed(lo) && closed(hi) {
                // (A row on past its outer rules: the frame's.)
                let row = (a1 - a0) / (across.len().max(2) - 1) as f64;
                let (a0, a1) = (a0 - row, a1 + row);
                boxes.push(if along { [lo, a0, hi, a1] } else { [a0, lo, a1, hi] });
                for g in &group {
                    if let Some(u) = used.get_mut(*g) {
                        *u = true;
                    }
                }
            }
            if breaks {
                group.clear();
            }
            if at.is_some() {
                group.push(j);
            }
        }
    }
    boxes
}

/// Whether most of the length of `segs` (those at least [`WALL_FACE_MIN_FT`] long) lies along
/// another of them parallel and a wall's thickness off ([`WALL_FACES_IN`]): walls drawn by their
/// two faces, not single lines.
fn faced(segs: &[super::perceive::geometry::Seg], upf: f64) -> bool {
    let long: Vec<&super::perceive::geometry::Seg> = segs.iter().filter(|g| g.a.dist(g.b) >= WALL_FACE_MIN_FT * upf).take(MAX_FACE_SEGS).collect();
    let (lo, hi) = (WALL_FACES_IN[0] / 12.0 * upf, WALL_FACES_IN[1] / 12.0 * upf);
    let (mut all, mut paired) = (0.0, 0.0);
    for (i, g) in long.iter().enumerate() {
        let len = g.a.dist(g.b);
        let u = (g.b - g.a) * (1.0 / len);
        all += len;
        let partnered = long.iter().enumerate().any(|(j, h)| {
            let hl = h.a.dist(h.b);
            if j == i || hl <= 1e-9 || ((h.b - h.a) * (1.0 / hl)).cross(u).abs() > LABEL_PARALLEL_SIN {
                return false;
            }
            let off = (h.a - g.a).cross(u).abs();
            let (s0, s1) = ((h.a - g.a).dot(u), (h.b - g.a).dot(u));
            let overlap = s0.max(s1).min(len) - s0.min(s1).max(0.0);
            (lo..=hi).contains(&off) && overlap >= 0.5 * len.min(hl)
        });
        if partnered {
            paired += len;
        }
    }
    all > 0.0 && paired >= 0.5 * all
}

/// Which of `chains` (those `grey`: the screened background's) are a wall's face: most of their
/// length (pieces at least [`WALL_FACE_MIN_FT`] long) runs along another grey piece parallel and
/// a wall's thickness off ([`WALL_FACES_IN`]). Read off all of a plan's linework, a wall by a tag
/// is no pipe.
fn wall_faces(chains: &[(Vec<Vec2>, Vec<Handle>)], grey: &[bool], upf: f64) -> Vec<bool> {
    let (lo, hi) = (WALL_FACES_IN[0] / 12.0 * upf, WALL_FACES_IN[1] / 12.0 * upf);
    let min = WALL_FACE_MIN_FT * upf;
    let cell = (2.0 * min).max(hi).max(1e-9);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut pieces: Vec<(Vec2, Vec2)> = Vec::new();
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (k, (pts, _)) in chains.iter().enumerate() {
        if !grey.get(k).copied().unwrap_or(false) {
            continue;
        }
        for w in pts.windows(2) {
            let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
            if a.dist(*b) < min || pieces.len() >= MAX_SEGS {
                continue;
            }
            let i = pieces.len();
            pieces.push((*a, *b));
            // Indexed at its points every cell along it.
            let n = (a.dist(*b) / cell).ceil().min(MAX_FACE_SEGS as f64) as usize;
            for t in 0..=n {
                let p = *a + (*b - *a) * (t as f64 / n.max(1) as f64);
                let list = grid.entry(key(p)).or_default();
                if list.last() != Some(&i) {
                    list.push(i);
                }
            }
        }
    }
    let partnered = |a: Vec2, b: Vec2| {
        let len = a.dist(b);
        let u = (b - a) * (1.0 / len);
        let (kx, ky) = key((a + b) * 0.5);
        let mut seen = std::collections::HashSet::new();
        for dx in -2..=2 {
            for dy in -2..=2 {
                for &j in grid.get(&(kx + dx, ky + dy)).map(Vec::as_slice).unwrap_or_default() {
                    let Some(&(c, d)) = pieces.get(j).filter(|_| seen.insert(j)) else { continue };
                    let hl = c.dist(d);
                    if hl <= 1e-9 || ((d - c) * (1.0 / hl)).cross(u).abs() > LABEL_PARALLEL_SIN {
                        continue;
                    }
                    let off = (c - a).cross(u).abs();
                    let (s0, s1) = ((c - a).dot(u), (d - a).dot(u));
                    if (lo..=hi).contains(&off) && s0.max(s1).min(len) - s0.min(s1).max(0.0) >= 0.5 * len.min(hl) {
                        return true;
                    }
                }
            }
        }
        false
    };
    chains
        .iter()
        .enumerate()
        .map(|(k, (pts, _))| {
            if !grey.get(k).copied().unwrap_or(false) {
                return false;
            }
            let (mut all, mut faced) = (0.0, 0.0);
            for w in pts.windows(2) {
                let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
                let l = a.dist(*b);
                all += l;
                if l >= min && partnered(*a, *b) {
                    faced += l;
                }
            }
            all > 0.0 && faced >= 0.5 * all
        })
        .collect()
}

/// Whether a plan draws its pipes double (its `twin` middles) by its labels (`at`): when more of
/// them lie within `reach` of its double lines than are lettered on (within `on` of) its single
/// lines (`single`, at least `reach` long, none of them a double line's edge), or none lies by
/// either. Else it is single-line (a riser diagram or a fixture drawn double beside single-line
/// piping; one label each way, Q6756).
fn twin_by_labels(twin: &[(Vec<Vec2>, Vec<Handle>)], single: &[(Vec<Vec2>, Vec<Handle>)], at: &[Vec2], reach: f64, on: f64) -> bool {
    let edges: std::collections::HashSet<Handle> = twin.iter().flat_map(|(_, hs)| hs.iter().copied()).collect();
    let near = |p: Vec2, pts: &[Vec2], d: f64| pts.windows(2).any(|w| matches!(w, [a, b] if seg_dist(p, *a, *b) <= d));
    let long = |pts: &[Vec2]| pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() >= reach;
    let singles: Vec<&[Vec2]> =
        single.iter().filter(|(pts, hs)| long(pts) && !hs.iter().all(|h| edges.contains(h))).map(|(pts, _)| pts.as_slice()).collect();
    let on_twin = at.iter().filter(|p| twin.iter().any(|(pts, _)| near(**p, pts, reach))).count();
    let on_single = at.iter().filter(|p| !twin.iter().any(|(pts, _)| near(**p, pts, reach)) && singles.iter().any(|pts| near(**p, pts, on))).count();
    // More of its labels on its double lines, or none on either (the drawing's own way). A tie is
    // no double-line plan: read so, its single lines (a gas pipe and its label beside one riser
    // drawn double) would all be dropped (Q6756).
    on_twin > on_single || (on_twin == 0 && on_single == 0)
}
use crate::cmd::helpers::seg_dist;

/// The distance between two segments (0 where they cross).
fn seg_seg_dist(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let cross = |o: Vec2, p: Vec2, q: Vec2| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    seg_dist(a, c, d).min(seg_dist(b, c, d)).min(seg_dist(c, a, b)).min(seg_dist(d, a, b))
}

/// The line a label is lettered along: a run longer than the label (and two letters' height),
/// with a stretch parallel to its lettering, at most
/// [`LABEL_ON_LINE`] of its height off its middle line, and beside it lengthwise (within a
/// letter's height of its ends: a label in a break of the line). The nearest such run; a label
/// of one point (a leader's arrow) is on the run its point touches. None: the label is beside
/// no line of its own.
fn label_host(line: [Vec2; 2], h: f64, paths: &[&[Vec2]]) -> Option<usize> {
    if !(h.is_finite() && h > 0.0) {
        return None;
    }
    let [a, b] = line;
    let len = a.dist(b);
    // The line runs past its label (not the label's own strokes, a tick, a fitting).
    let need = len.max(2.0 * h);
    let mut best: Option<(f64, usize)> = None;
    for (ci, pts) in paths.iter().enumerate() {
        if pts.windows(2).filter_map(|w| Some(w.first()?.dist(*w.get(1)?))).sum::<f64>() < need {
            continue;
        }
        for w in pts.windows(2) {
            let (Some(&p), Some(&q)) = (w.first(), w.get(1)) else { continue };
            let off = if len <= 1e-9 {
                let d = seg_dist(a, p, q);
                (d <= 0.5 * h).then_some(d)
            } else {
                let (u, v) = ((b - a) * (1.0 / len), q - p);
                let lv = v.dot(v).sqrt();
                if lv <= 1e-9 || (u.x * v.y - u.y * v.x).abs() / lv > LABEL_PARALLEL_SIN {
                    continue;
                }
                // Off the segment's line, from the label's middle; overlap along it.
                let mid = (a + b) * 0.5;
                let n = Vec2::new(-v.y / lv, v.x / lv);
                let off = (mid - p).dot(n).abs();
                let (s0, s1) = ((a - p).dot(v) / lv, (b - p).dot(v) / lv);
                let (lo, hi) = (s0.min(s1), s0.max(s1));
                let gap = (lo - lv).max(-hi).max(0.0);
                (off <= LABEL_ON_LINE * h && gap <= h).then_some(off)
            };
            if let Some(d) = off
                && best.is_none_or(|(bd, _)| d < bd)
            {
                best = Some((d, ci));
            }
        }
    }
    best.map(|(_, ci)| ci)
}

/// A pipe label more than this many times the plan's usual label height is outsized.
const LABEL_OUTSIZED: f64 = 2.0;
/// How far off a line a label lettered on it may sit, as a share of its height.
const LABEL_ON_LINE: f64 = 0.75;
/// Lettering parallel to a line: the sine of the angle between them at most this (10°).
const LABEL_PARALLEL_SIN: f64 = 0.174;

/// How far a label is from a line: along its lettering from a line parallel to it (a label set
/// beside or in its pipe), from its middle for a line across it (not a line off its end).
fn label_dist(line: [Vec2; 2], a: Vec2, b: Vec2) -> f64 {
    let [p, q] = line;
    let (u, v) = (q - p, b - a);
    let (lu, lv) = (u.dot(u).sqrt(), v.dot(v).sqrt());
    if lu <= 1e-9 || lv <= 1e-9 {
        return seg_dist((p + q) * 0.5, a, b);
    }
    if (u.x * v.y - u.y * v.x).abs() / (lu * lv) <= LABEL_PARALLEL_SIN { seg_seg_dist(p, q, a, b) } else { seg_dist((p + q) * 0.5, a, b) }
}

/// How wide a character of lettering is, as a share of its height (a typical drafting font's
/// average advance).
const LABEL_CHAR_W: f64 = 0.7;

/// Where a label's lettering lies: the middle line of its first row, from its first character to
/// its last. A label set in a break of the pipe it names lies along that pipe, wherever its
/// insertion point is. A label of unknown shape (or a point) is its point.
fn label_line(e: Option<&Entity>, at: Vec2, h: f64, chars: usize) -> [Vec2; 2] {
    let ok = |v: f64| v.is_finite();
    let (rot, wf, col, row, span) = match e.map(|e| &e.kind) {
        Some(EntityKind::Text(t)) => {
            use cadaddy_doc::{HAlign, VAlign};
            let span = match (t.halign, t.align_pt) {
                (HAlign::Aligned | HAlign::Fit, Some(b)) => Some((t.insert.xy(), b.xy())),
                _ => None,
            };
            let col = match t.halign {
                HAlign::Left | HAlign::Aligned | HAlign::Fit => 0.0,
                HAlign::Center | HAlign::Middle => 0.5,
                HAlign::Right => 1.0,
            };
            let row = match (t.halign, t.valign) {
                (HAlign::Middle, _) | (_, VAlign::Middle) => 0.0,
                (_, VAlign::Top) => -0.5,
                _ => 0.5,
            };
            (t.rotation, t.width_factor, col, row, span)
        }
        Some(EntityKind::MText(t)) => {
            let k = f64::from(t.attach.clamp(1, 9) - 1);
            (t.rotation, 1.0, (k % 3.0) * 0.5, (k / 3.0).floor() * 0.5 - 0.5, None)
        }
        _ => return [at, at],
    };
    if !(ok(rot) && ok(h) && h > 0.0 && ok(at.x) && ok(at.y)) {
        return [at, at];
    }
    let dir = Vec2::new(rot.cos(), rot.sin());
    let up = Vec2::new(-dir.y, dir.x);
    if let Some((a, b)) = span.filter(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 0.0) {
        let mid = up * (0.5 * h);
        return [a + mid, b + mid];
    }
    let wf = if ok(wf) && wf > 0.0 { wf.min(4.0) } else { 1.0 };
    let w = LABEL_CHAR_W * h * wf * chars.min(200) as f64;
    let start = at - dir * (col * w) + up * (row * h);
    [start, start + dir * w]
}

/// The runs of the plan: systems (the spec's, else drafted from layer names) and their runs.
pub(crate) fn read(s: &Session, sp: &BuildingSpec, only: Option<&str>) -> Result<(Vec<MepSystem>, Vec<MepRun>)> {
    read_with(s, sp, only, PlanTitle::default())
}

/// What a plumbing plan's titles say of its piping ([`plan_system`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct PlanTitle {
    /// The one system of all its untagged piping: a sanitary plan's `SAN`.
    pub system: Option<&'static str>,
    /// A waste and vent plan: its dashed piping is the vent (drafting convention), where its
    /// tags give that pen no system of its own.
    pub dashed_vent: bool,
    /// The family of services its titles name (water, drainage, gas: rules data
    /// `linetypes.json`), when they name one.
    pub family: Option<&'static linetypes::Family>,
    /// Its titles say it is below the floor (an underground plan): its drainage is at least 2".
    pub below_floor: bool,
    /// The set's piping legend line types (its legend sheets'), read after the plan's own (Q6891).
    pub line_types: Vec<linetypes::LegendLine>,
    /// The service letters the set's legend gives its line types (Q6872: `—— D —— CONDENSATE
    /// LINE (D)`), taken for the codes it decides.
    pub legend: super::linelegend::LineLegend,
}

/// [`read`], with what the plan's titles say of its piping: the system of its untagged piping
/// when the plan is of one system (a sanitary plan's: `SAN`; see [`plan_system`]).
pub(crate) fn read_with(s: &Session, sp: &BuildingSpec, only: Option<&str>, title: PlanTitle) -> Result<(Vec<MepSystem>, Vec<MepRun>)> {
    read_with_marks(s, sp, only, title).map(|(systems, runs, ..)| (systems, runs))
}

/// [`read_with`], and what a printed plan's pipe reading left out of its linework as the plan's
/// marks (Q6890: clouds, rings round tags, leaders), with the plan's self-check when its pipe was
/// read off its tags over a screened background ([`PenCheck`], Q6889).
pub(crate) fn read_with_marks(
    s: &Session,
    sp: &BuildingSpec,
    only: Option<&str>,
    title: PlanTitle,
) -> Result<(Vec<MepSystem>, Vec<MepRun>, Marks, Option<PenCheck>)> {
    let plan = super::verify::plan_session(s)?;
    let d: &Drawing = plan.doc()?;
    let ents = plan_objects(d);
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut systems = sp.mep.systems.clone();
    // A system drafted from layer names: the layers its runs are drawn on (several layers give
    // one service: `P-N-HWR` and `P-HWR` are both hot water return).
    let mut drafted_layers: Vec<Vec<String>> = Vec::new();
    if systems.is_empty() {
        let mut layers: Vec<String> = ents.iter().map(|e| e.common.layer.to_string()).collect();
        layers.sort();
        layers.dedup();
        for l in &layers {
            let Some(sy) = draft_system(l) else { continue };
            match systems.iter().position(|o| o.kind == sy.kind && o.name.eq_ignore_ascii_case(&sy.name)) {
                Some(i) => {
                    if let Some(ls) = drafted_layers.get_mut(i) {
                        ls.push(l.clone());
                    }
                }
                None => {
                    systems.push(sy);
                    drafted_layers.push(vec![l.clone()]);
                }
            }
        }
    }
    let notes = texts(&ents);
    // (What the layers' runs ask of the titles after the tag reading takes them, Q6963.)
    let (below_floor, legend) = (title.below_floor, title.legend.clone());
    let mut runs = Vec::new();
    let mut marks = Marks::default();
    let mut check = None;

    // When no MEP-standard layers are found (e.g. a PDF import with generic PDF-* layers),
    // detect piping from text tags: scan all line entities, find those near pipe-system text
    // tags (e.g. "2\" CW", "4\" SAN") and create pipe runs from them.
    if systems.is_empty() {
        // For PDF imports, the model units are paper inches. Detect this and use the right
        // units_per_foot for length computation and tag reach.
        let effective_upf = detect_paper_upf(d, upf);
        let (tag_systems, tag_runs, tag_marks, tag_check) = read_pipes_checked(&ents, &notes, sp, effective_upf, only, title);
        marks = tag_marks;
        check = tag_check;
        if !tag_systems.is_empty() {
            systems = tag_systems;
            runs = tag_runs;
        }
    }

    // Whether a layer is one system's (by index): a drafted system's own layers, else the spec's
    // layer pattern.
    let patterns: Vec<String> = systems.iter().map(|sy| sy.layer.clone()).collect();
    let on_layer = |si: usize, layer: &str| match drafted_layers.get(si) {
        Some(ls) => ls.iter().any(|l| l.eq_ignore_ascii_case(layer)),
        None => patterns.get(si).is_some_and(|p| super::qselect::wildcard(p, layer)),
    };
    let by_handle: std::collections::HashMap<Handle, &Entity> = ents.iter().map(|e| (e.handle, e.as_ref())).collect();
    // The short labels lettered in line with the plan's lines (where a line is broken round its
    // service letters).
    let breaks = label_breaks(&notes, &by_handle);
    let mine_of: Vec<Vec<&Arc<Entity>>> =
        (0..systems.len()).map(|si| ents.iter().copied().filter(|e| on_layer(si, &e.common.layer)).collect()).collect();
    // Each system's lines; a pipe's dashes, and its pieces either side of a label lettered in a
    // break of it, joined into one line (a dashed line is one run as long as it is drawn).
    let mut lines: Vec<(usize, Vec<Vec2>, Vec<Handle>)> = Vec::new();
    for (si, (sy, mine)) in systems.iter().zip(&mine_of).enumerate() {
        let cs = chains(mine);
        let cs = if sy.kind == MepKind::Pipe {
            // (One straight leg where its dashes run on in line: fittings and hangers by the
            // run's legs, not its dashes.)
            join_dashes(cs, &|_| Some(String::new()), upf, &breaks, true).0.into_iter().map(|(pts, hs)| (straight_on(pts), hs)).collect()
        } else {
            cs
        };
        lines.extend(cs.into_iter().map(|(pts, hs)| (si, pts, hs)));
    }
    // A pipe's service from the label lettered on it (or in a break of it) before its layer's: a
    // line of the cold water layer lettered `FV` is the filtered water.
    let line_system = label_systems(&lines, &systems, &notes, &by_handle);
    for (k, code) in line_system.iter().enumerate() {
        let Some(code) = code else { continue };
        if systems.iter().any(|o| o.kind == MepKind::Pipe && o.name.eq_ignore_ascii_case(code)) {
            continue;
        }
        let layer = lines.get(k).and_then(|(si, ..)| systems.get(*si)).map(|o| o.layer.clone()).unwrap_or_default();
        let (_, _, _, size, bottom) = PIPE_SYSTEMS.iter().find(|(_, c, ..)| c == code).copied().unwrap_or(("", "", "", 2.0, 10.0));
        systems.push(MepSystem {
            name: code.to_string(),
            layer,
            kind: MepKind::Pipe,
            size_in: [size, 0.0],
            bottom_ft: bottom,
            show: true,
            duct_type: None,
            color_index: 0,
        });
    }
    for ((drawn_si, pts, handles), code) in lines.iter().zip(&line_system) {
        let drawn_si = *drawn_si;
        let si = match code {
            Some(c) => systems.iter().position(|o| o.kind == MepKind::Pipe && o.name.eq_ignore_ascii_case(c)).unwrap_or(drawn_si),
            None => drawn_si,
        };
        let (Some(sy), Some(mine)) = (systems.get(si), mine_of.get(drawn_si)) else { continue };
        let drawn_name = systems.get(drawn_si).map_or("", |o| o.name.as_str());
        {
            let Some(first) = pts.first() else { continue };
            let Some(level) = level_at(&sp.levels, first.x, first.y) else { continue };
            if only.is_some_and(|o| !o.eq_ignore_ascii_case(&level.name)) {
                continue;
            }
            let segs: Vec<(Vec2, Vec2)> = pts
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some((*a, *b)),
                    _ => None,
                })
                .collect();
            let reach = 4.0 * upf;
            // Each tag goes to its nearest segment of this run (within reach).
            let mut size: Option<[f64; 2]> = None;
            let mut heights: Vec<Option<(f64, String)>> = vec![None; segs.len()];
            // The pipe tags within reach and the services they name, by distance (Q6963).
            let mut near_tags: Vec<(f64, &'static str, &str)> = Vec::new();
            for (_, t, at, _) in &notes {
                let near = segs.iter().enumerate().map(|(i, (a, b))| (i, seg_dist(*at, *a, *b))).min_by(|x, y| x.1.total_cmp(&y.1));
                let Some((i, dist)) = near.filter(|(_, dd)| *dd <= reach) else { continue };
                // Not nearer to another system's run.
                let other_nearer = ents
                    .iter()
                    .filter(|e| !mine.iter().any(|m| m.handle == e.handle))
                    .filter(|e| (0..mine_of.len()).any(|oi| systems.get(oi).is_some_and(|o| o.name != drawn_name) && on_layer(oi, &e.common.layer)))
                    .any(|e| super::perceive::geometry::segments(&[e]).iter().any(|g| seg_dist(*at, g.a, g.b) < dist - 1e-9));
                if other_nearer {
                    continue;
                }
                // (The services it names: its own codes, else the set's legend's, Q6872.)
                if let Some((_, sy, also)) = parse_pipe_tag(t) {
                    near_tags.extend(std::iter::once(sy).chain(also).map(|sy| (dist, sy, t.as_str())));
                } else if let Some((_, sy)) = legend_tag(t, &legend) {
                    near_tags.push((dist, sy, t.as_str()));
                }
                if let Some(sz) = size_tag(t) {
                    size.get_or_insert(sz);
                }
                if height_tag(t, 0.0).is_some()
                    && let Some(slot) = heights.get_mut(i)
                {
                    match slot {
                        None => *slot = Some((dist, t.clone())),
                        Some((prev_d, _)) if dist < *prev_d => *slot = Some((dist, t.clone())),
                        _ => {}
                    }
                }
            }
            let size_from_tag = size.is_some();
            let size = size.unwrap_or(sy.size_in);
            // A line of a vent's layer sized by a tag smaller than any vent is no vent (Q6963): the
            // service of the nearest tag that size allows, else left untyped and reported. (A
            // layer is its line type: no legend pattern is read here.)
            let (system, corrections) =
                match least_vent_fix(&sy.name, size[0], below_floor, None, &near_tags).filter(|_| size_from_tag && sy.kind == MepKind::Pipe) {
                    Some(VentFix::Typed(to, c)) => (to.to_string(), vec![c]),
                    Some(VentFix::Untyped) => {
                        marks.untyped_ft += pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() / upf;
                        continue;
                    }
                    None => (sy.name.clone(), Vec::new()),
                };
            let section_ft = if size[1] > 0.0 { size[1] } else { size[0] } / 12.0;
            let mut bottoms: Vec<Option<f64>> = heights.iter().map(|h| h.as_ref().and_then(|(_, t)| height_tag(t, section_ft))).collect();
            let has_height_tag = bottoms.iter().any(|b| b.is_some());
            // Untagged segments take their neighbour's height (forward, then back), else the system's.
            let mut last = None;
            for b in bottoms.iter_mut() {
                match b {
                    Some(v) => last = Some(*v),
                    None => *b = last,
                }
            }
            let mut next = None;
            for b in bottoms.iter_mut().rev() {
                match b {
                    Some(v) => next = Some(*v),
                    None => *b = next,
                }
            }
            let round = |v: f64| (v * 9600.0).round() / 9600.0;
            runs.push(MepRun {
                system,
                level: level.name.clone(),
                points: pts.iter().map(|p| [p.x, p.y]).collect(),
                size_in: size,
                bottoms_ft: bottoms.into_iter().map(|b| round(b.unwrap_or(sy.bottom_ft))).collect(),
                objects: handles.iter().map(|h| h.hex()).collect(),
                id: String::new(),
                encased: false,
                size_source: if size_from_tag { "tag" } else { "default" }.to_string(),
                height_source: if has_height_tag { "tag" } else { "default" }.to_string(),
                reviewed: false,
                edited_by: String::new(),
                top_ft: None,
                source_sheet: String::new(),
                slope_in_per_ft: 0.0,
                made: Default::default(),
                basis: String::new(),
                corrections,
                storey_points: Default::default(),
            });
            if runs.len() >= MAX_RUNS {
                break;
            }
        }
    }
    // The services the least vent typed lines of a vent's layer as (Q6963), where no layer gave one.
    for r in &runs {
        if r.corrections.is_empty() || systems.iter().any(|o| o.kind == MepKind::Pipe && o.name.eq_ignore_ascii_case(&r.system)) {
            continue;
        }
        let (_, _, _, size, bottom) =
            PIPE_SYSTEMS.iter().find(|(_, c, ..)| c.eq_ignore_ascii_case(&r.system)).copied().unwrap_or(("", "", "", 2.0, 10.0));
        systems.push(MepSystem {
            name: r.system.clone(),
            layer: format!("P-{}", r.system),
            kind: MepKind::Pipe,
            size_in: [size, 0.0],
            bottom_ft: bottom,
            show: true,
            duct_type: None,
            color_index: pipe_system_color(&r.system),
        });
    }
    Ok((systems, runs, marks, check))
}

/// Pipe system abbreviations: (abbreviation, canonical code, full name, default size inches,
/// default bottom feet).
const PIPE_SYSTEMS: &[(&str, &str, &str, f64, f64)] = &[
    ("CW", "CW", "Cold Water", 1.0, 10.0),
    ("HW", "HW", "Hot Water", 0.75, 10.0),
    ("HWR", "HWR", "Hot Water Return", 0.5, 10.0),
    ("HWC", "HWR", "Hot Water Return", 0.5, 10.0),
    ("SAN", "SAN", "Sanitary", 3.0, 0.0),
    ("SS", "SAN", "Sanitary", 3.0, 0.0),
    // Soil / sanitary: the one-letter code plumbing legends give the sanitary line (`6" S`).
    ("S", "SAN", "Sanitary", 3.0, 0.0),
    ("W", "SAN", "Sanitary Waste", 3.0, 0.0),
    ("V", "V", "Vent", 2.0, 10.0),
    // Filtered water (a drink station's, an ice maker's): a domestic water service of its own
    // (Q6744); alone, its letters only in a break of its line (`pipes.size_only_letters`).
    ("FV", "FV", "Filtered Water", 0.5, 10.0),
    ("G", "G", "Gas", 1.0, 10.0),
    ("GAS", "G", "Gas", 1.0, 10.0),
    ("NG", "G", "Natural Gas", 1.0, 10.0),
    ("FP", "FP", "Fire Protection", 2.0, 10.0),
    ("SP", "FP", "Fire Protection", 2.0, 10.0),
    ("ST", "ST", "Storm", 4.0, 0.0),
    ("SD", "ST", "Storm Drain", 4.0, 0.0),
    ("RD", "ST", "Roof Drain", 4.0, 0.0),
    ("CHW", "CHW", "Chilled Water", 2.0, 10.0),
    ("CHWR", "CHWR", "Chilled Water Return", 2.0, 10.0),
    ("FCU", "FCU", "Fan Coil Unit", 1.0, 10.0),
    ("CD", "CD", "Condensate", 0.75, 10.0),
    // A fuel-burning appliance's flue and combustion-air intake (Q6813, rule data
    // `appvent.json`): their own systems, never the sanitary vent or domestic water.
    ("FLUE", "FLUE", "Appliance Vent", 3.0, 7.0),
    // (Printed `C.A.`; never a bare `CA`, which a plumbing legend gives compressed air.)
    ("C.A", "CA", "Combustion Air", 3.0, 7.0),
];

/// The system a printed code names: ours ([`PIPE_SYSTEMS`]), else the rules data's printed
/// letters (`pipes.system_letters`: `DCW` → `CW`, `GW` → `SAN`), when the code they give is ours.
pub(crate) fn system_code(w: &str) -> Option<&'static str> {
    let s = w.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    if let Some(c) = PIPE_SYSTEMS.iter().find(|(abbr, ..)| abbr.eq_ignore_ascii_case(s)).map(|(_, code, ..)| *code) {
        return Some(c);
    }
    let code = cadaddy_mepfix::wordrules::pairs("pipes.system_letters").iter().find(|(a, _)| a.eq_ignore_ascii_case(s)).map(|(_, c)| *c)?;
    PIPE_SYSTEMS.iter().find(|(_, c, ..)| c.eq_ignore_ascii_case(code)).map(|(_, c, ..)| *c)
}

/// Whether a code names a system only after a size (`1" G`, `4"GW`): too short, or a word of
/// its own, to be a tag alone (a grid label, a note's word); the rules data's
/// `pipes.size_only_letters`.
pub(crate) fn size_only_code(w: &str) -> bool {
    cadaddy_mepfix::wordrules::words("pipes.size_only_letters").iter().any(|a| a.eq_ignore_ascii_case(w))
}

/// A label's text as the tag readers compare it: upper case, the inch mark as a print's lettering
/// may set it (a double prime, a closing or opening double quote, two single quotes: `6” S`,
/// `6'' S`) made `"`, and the diameter sign a size may carry (`4"ø SS`, `1/2"øCW`) dropped.
fn tag_text(t: &str) -> String {
    t.to_ascii_uppercase()
        .replace(['\u{2033}', '\u{201D}', '\u{201C}'], "\"")
        .replace("''", "\"")
        .replace(['\u{00F8}', '\u{00D8}', '\u{2300}', '\u{2205}'], "")
}

/// A size printed alone (`4"`, `3/4"`, `1 1/2"`, `0.75"`, `2" BELOW GRADE`): its inches. Never a
/// dimension (`4'-6"`), a size among other figures (`41"W x 20"D`), a note (more than
/// [`SIZE_LABEL_MAX_WORDS`] words) or a size the rules data says is no pipe's
/// (`pipes.size_label_not_pipe_words`: `24" CLEAR`, `18" AFF`).
fn parse_size_label(t: &str) -> Option<f64> {
    let up = tag_text(t);
    let words: Vec<&str> = up.split_whitespace().collect();
    if words.is_empty() || words.len() > SIZE_LABEL_MAX_WORDS || up.contains('\'') {
        return None;
    }
    // `1 1/2"`: a whole number, then the fraction with the mark.
    let (size, rest) = match words.as_slice() {
        [w, rest @ ..] if w.ends_with('"') => (w.trim_end_matches('"').to_string(), rest),
        [whole, f, rest @ ..] if whole.chars().all(|c| c.is_ascii_digit()) && f.ends_with('"') && f.contains('/') => {
            (format!("{whole} {}", f.trim_end_matches('"')), rest)
        }
        _ => return None,
    };
    if size.chars().any(|c| !(c.is_ascii_digit() || matches!(c, '/' | '.' | ' ' | '-'))) {
        return None;
    }
    let not_pipe = cadaddy_mepfix::wordrules::words("pipes.size_label_not_pipe_words");
    if rest.iter().any(|w| {
        w.chars().any(|c| c.is_ascii_digit() || c == '"')
            || not_pipe.iter().any(|n| n.eq_ignore_ascii_case(w.trim_matches(|c: char| !c.is_ascii_alphanumeric())))
    }) {
        return None;
    }
    // `1-1/2"`: the hyphen a whole number and its fraction may be joined by.
    parse_pipe_size_str(&size.replacen('-', " ", 1)).filter(|v| v.is_finite() && *v > 0.0 && *v <= 24.0)
}

/// Parse a pipe system code from a text tag. Returns (size_in, system_code, second system) if
/// found: a tag can name two systems run side by side (`1/2" HW & CW TO LAVATORY`, `HW/CW`), and
/// a size can be written against its system (`1/2"CW`).
fn parse_pipe_tag(t: &str) -> Option<(Option<f64>, &'static str, Option<&'static str>)> {
    // The inch mark as a print's lettering may set it: a double prime, a closing or opening
    // double quote, two single quotes (`6” S`, `6'' S`).
    let up = tag_text(t);
    let words: Vec<&str> = up.split_whitespace().collect();
    // Skip texts that are too long to be pipe tags (schedules, notes, titles).
    if words.len() > 8 {
        return None;
    }
    let code = system_code;
    // A system, or two joined (`HW/CW`, `HW&CW`), then perhaps `& CW` / `AND CW` after it.
    let systems = |w: &str, rest: &[&str]| -> Option<(&'static str, Option<&'static str>)> {
        if let Some((a, b)) = w.split_once(['/', '&', '+'])
            && let (Some(a), Some(b)) = (code(a), code(b))
        {
            return Some((a, (a != b).then_some(b)));
        }
        let a = code(w)?;
        let b = match rest {
            [j, w2, ..] if matches!(*j, "&" | "AND" | "/" | "+") => code(w2).filter(|b| *b != a),
            _ => None,
        };
        Some((a, b))
    };
    // Pattern 1: `N" SYS` (e.g. "2\" CW", "4\" SAN", "3/4\" HW", "1/2\"CW", "1/2\" HW & CW")
    for (i, w) in words.iter().enumerate() {
        if !w.contains('"') || w.contains('\'') {
            continue;
        }
        // (`1-1/2"`: a whole number and its fraction joined by a hyphen.)
        let digits: String = w.chars().take_while(|c| c.is_ascii_digit() || matches!(*c, '/' | '.' | '-')).collect();
        let value = parse_pipe_size_str(&digits.replacen('-', " ", 1));
        // Check for whole-number prefix: `1 1/2"`
        let value = match (i > 0 && digits.contains('/'), value) {
            (true, Some(frac)) => words.get(i.wrapping_sub(1)).and_then(|p| p.parse::<f64>().ok()).map(|w| w + frac).or(Some(frac)),
            (_, v) => v,
        };
        if let Some(v) = value.filter(|v| *v > 0.0 && *v <= 24.0) {
            // System code after the size (or written against it): any abbreviation is valid
            // here (even single-letter).
            let glued = w.split_once('"').map(|(_, r)| r).filter(|r| !r.is_empty());
            let (sys, rest) = match glued {
                Some(g) => (Some(g), words.get(i + 1..).unwrap_or_default()),
                None => (words.get(i + 1).copied(), words.get(i + 2..).unwrap_or_default()),
            };
            if let Some((a, b)) = sys.and_then(|sys| systems(sys, rest)) {
                return Some((Some(v), a, b));
            }
            // The system written out after its size (`8" SANITARY MAIN`, `4" STORM`, `2"
            // CIRCUIT VENT`): the names of the rules data, the next word, or among the next few
            // of a label that starts with its size (not a note's: `TO 7" WC. REF GAS LOAD`).
            let starts = i == 0 || (i == 1 && digits.contains('/') && words.first().is_some_and(|w| w.parse::<f64>().is_ok()));
            let after = words.get(i + 1..).unwrap_or_default();
            let named = || after.iter().take(SIZE_NAME_WORDS).find_map(|w| system_name(w)).filter(|_| starts);
            if let Some(a) = sys.and_then(system_name).or_else(named) {
                return Some((Some(v), a, None));
            }
            // Size without a system: skip (could be any dimension on the drawing).
            return None;
        }
    }
    // Pattern 2: bare system label (e.g. "CW", "SAN", "HW UP"). Only accept multi-char
    // abbreviations to avoid matching grid labels, room numbers, etc.
    for (i, w) in words.iter().enumerate() {
        let s = w.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
        if size_only_code(s) || s.split(['/', '&', '+']).any(size_only_code) {
            // Codes too short (or too like a word) to be a tag alone need a size.
            continue;
        }
        if let Some((a, b)) = systems(s, words.get(i + 1..).unwrap_or_default()) {
            return Some((None, a, b));
        }
    }
    None
}

/// The system a word that writes a piping system out names (`SANITARY` → `SAN`), by the rules
/// data's `pipes.size_label_system_names`: only after a size (a plan's title says `SANITARY` too).
pub(crate) fn system_name(w: &str) -> Option<&'static str> {
    let s = w.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    let code =
        cadaddy_mepfix::wordrules::pairs("pipes.size_label_system_names").iter().find(|(name, _)| name.eq_ignore_ascii_case(s)).map(|(_, c)| *c)?;
    PIPE_SYSTEMS.iter().find(|(_, c, ..)| c.eq_ignore_ascii_case(code)).map(|(_, c, ..)| *c)
}

fn parse_pipe_size_str(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('"');
    if let Some((a, b)) = s.split_once('/') {
        let (whole, a) = match a.trim().rsplit_once(' ') {
            Some((w, a)) => (w.trim().parse::<f64>().ok()?, a),
            None => (0.0, a),
        };
        Some(whole + a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok().filter(|b| *b != 0.0)?)
    } else {
        s.parse::<f64>().ok()
    }
}

/// A size with a code the set's legend decides after it (`3/4" D`, `3/4"D`, Q6872): its inches
/// and the legend's system. None for any other label (`1" CW & G` is the trade's two systems),
/// and with no legend.
fn legend_tag(t: &str, legend: &super::linelegend::LineLegend) -> Option<(f64, &'static str)> {
    if legend.is_empty() {
        return None;
    }
    let up = tag_text(t);
    let up = up.trim();
    let (size, code) = match up.rsplit_once(char::is_whitespace) {
        Some((size, code)) => (size.trim().to_string(), code),
        None => up.split_once('"').map(|(a, b)| (format!("{a}\""), b))?,
    };
    let system = legend.system(code)?;
    // (The size alone before the code: figures, its fraction and its inch mark.)
    if !size.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '.' | ' ' | '-' | '"')) {
        return None;
    }
    parse_size_label(&size).map(|z| (z, system))
}

/// A drainage line printed smaller than the least drain (plumbing rules data `least_drain`: no
/// trap or fixture drain is under 1-1/4"): the service its pen draws that small instead (a
/// condensate, an indirect waste), and the correction that says so beside what was read.
fn least_drain_fix(code: &'static str, size_in: f64) -> Option<(&'static str, cadaddy_walk3d::RunCorrection)> {
    let r = super::plumbing::least_drain();
    if !(size_in.is_finite() && size_in > 0.0 && size_in < r.size_in - 1e-9 && r.systems.iter().any(|s| s.eq_ignore_ascii_case(code))) {
        return None;
    }
    let to = system_code(&r.service).filter(|to| *to != code)?;
    let (size, least) = (super::printmep::size_label(size_in), super::printmep::size_label(r.size_in));
    Some((
        to,
        cadaddy_walk3d::RunCorrection {
            key: key::SYSTEM.into(),
            design: format!("{code} {size}"),
            corrected: format!("{to} {size}"),
            reason: format!("read as {code} drainage at {size}: no drainage line is under {least}, so a line that small in its pen is {to}"),
            rule: r.source.clone(),
        },
    ))
}

/// What a line read as vent but sized smaller than any vent is ([`least_vent_fix`], Q6963).
#[derive(Debug)]
enum VentFix {
    /// The service the line type or a tag gives it, and the correction that says so.
    Typed(&'static str, cadaddy_walk3d::RunCorrection),
    /// None: no line type or tag gives it a service that size allows. Left untyped, reported.
    Untyped,
}

/// Whether a line of `code` may be `size_in`: no smaller than the least vent (plumbing rules
/// data `least_vent`) nor than its service's least size (`linetypes.json` `min_sizes`).
fn size_allows(code: &str, size_in: f64, below_floor: bool) -> bool {
    let v = super::plumbing::least_vent();
    let vent_ok = !v.systems.iter().any(|s| s.eq_ignore_ascii_case(code)) || size_in >= v.size_in - 1e-9;
    vent_ok && linetypes::min_size(code, below_floor).is_none_or(|(m, _)| size_in >= m - 1e-9)
}

/// A line read as vent but sized (by a tag) smaller than the least vent (plumbing rules data
/// `least_vent`: no vent is under 1-1/4", Q6963) is no vent. Its service: its line type's by the
/// legend (`by_type`), else that of the nearest of `tags` (each a tag's distance from the line,
/// a service it names and its text) whose service that size allows; never a guess, else it is
/// left untyped. None: the line is no vent, or no smaller than the least vent.
fn least_vent_fix(code: &str, size_in: f64, below_floor: bool, by_type: Option<&'static str>, tags: &[(f64, &'static str, &str)]) -> Option<VentFix> {
    let v = super::plumbing::least_vent();
    if !(size_in.is_finite() && size_in > 0.0 && size_in < v.size_in - 1e-9 && v.systems.iter().any(|s| s.eq_ignore_ascii_case(code))) {
        return None;
    }
    let (size, least) = (super::printmep::size_label(size_in), super::printmep::size_label(v.size_in));
    let by_tag = || {
        tags.iter()
            .filter(|(d, to, _)| d.is_finite() && !to.eq_ignore_ascii_case(code) && size_allows(to, size_in, below_floor))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, to, text)| (*to, format!("the nearest tag of a service that size can be, `{}`", text.trim())))
    };
    let typed = by_type
        .filter(|to| !to.eq_ignore_ascii_case(code) && size_allows(to, size_in, below_floor))
        .map(|to| (to, "its line type in the legend".to_string()))
        .or_else(by_tag);
    let Some((to, by)) = typed else { return Some(VentFix::Untyped) };
    Some(VentFix::Typed(
        to,
        cadaddy_walk3d::RunCorrection {
            key: key::SYSTEM.into(),
            design: format!("{code} {size}"),
            corrected: format!("{to} {size}"),
            reason: format!("read as {code} at {size}: no vent is under {least}, so a line that small is no vent; typed {to} by {by}"),
            rule: v.source.clone(),
        },
    ))
}

/// Whether a label is a piece of equipment's mark (`AHU-1`, `AHU` in its hexagon, `WH-2`): its
/// first word one of the rules data's `pipes.equipment_outline_marks`.
fn equipment_mark(t: &str) -> bool {
    let up = t.trim();
    if up.is_empty() || up.chars().count() > EQUIPMENT_MARK_MAX_CHARS {
        return false;
    }
    let head = up.split(['-', ' ']).next().unwrap_or("");
    cadaddy_mepfix::wordrules::words("pipes.equipment_outline_marks").iter().any(|w| w.eq_ignore_ascii_case(head))
}

/// Whether a chain goes round an equipment mark (its outline): it winds at least
/// [`OUTLINE_WIND`] of a turn round one of `marks` inside its box, the box no more than the
/// following rules' `equipment_outline_max_ft` across, and it comes back to within
/// [`OUTLINE_GAP_SHARE`] of the box's side of where it started (a pipe carried round three sides
/// of a unit ends a side away).
fn rings_equipment(pts: &[Vec2], marks: &[Vec2], upf: f64) -> bool {
    let (Some(a), Some(b)) = (pts.first(), pts.last()) else { return false };
    if pts.len() < 4 || marks.is_empty() {
        return false;
    }
    let (mut lo, mut hi) = (*a, *a);
    for p in pts.iter().take(MAX_OUTLINE_POINTS) {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let side = (hi.x - lo.x).max(hi.y - lo.y);
    let most = super::pipefollow::rules().equipment_outline_max_ft * upf;
    if !(side.is_finite() && side > 0.0 && side <= most) || a.dist(*b) > OUTLINE_GAP_SHARE * side {
        return false;
    }
    marks.iter().filter(|m| m.x > lo.x && m.x < hi.x && m.y > lo.y && m.y < hi.y).any(|m| {
        let turn: f64 = pts
            .windows(2)
            .take(MAX_OUTLINE_POINTS)
            .map(|w| {
                let (u, v) = (w[0] - *m, w[1] - *m);
                (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y)
            })
            .filter(|a| a.is_finite())
            .sum();
        turn.abs() >= OUTLINE_WIND * std::f64::consts::TAU
    })
}

/// The longest equipment mark looked at (`AHU-12A`).
const EQUIPMENT_MARK_MAX_CHARS: usize = 8;

/// How much of a turn round an equipment mark makes a chain its outline (three sides).
const OUTLINE_WIND: f64 = 0.75;

/// How near its start an equipment outline ends (of its box's side): the gap where a pipe
/// joins it, a corner symbol.
const OUTLINE_GAP_SHARE: f64 = 0.5;

/// Whether a chain of linework is an outline, not a pipe: it comes back to (within 6") a point it
/// passed, having gone round an area at least 3' across both ways (a callout's box, a shape's
/// edges). A pipe's run, branches and all, never closes round an area.
pub(crate) fn is_outline(pts: &[Vec2], upf: f64) -> bool {
    let near = 0.5 * upf;
    let across = OUTLINE_ACROSS_FT * upf;
    let n = pts.len().min(MAX_OUTLINE_POINTS);
    for i in 0..n {
        let Some(a) = pts.get(i) else { continue };
        let (mut lo, mut hi) = (*a, *a);
        for j in i + 1..n {
            let Some(b) = pts.get(j) else { continue };
            lo = Vec2::new(lo.x.min(b.x), lo.y.min(b.y));
            hi = Vec2::new(hi.x.max(b.x), hi.y.max(b.y));
            if j > i + 2 && b.dist(*a) <= near && hi.x - lo.x >= across && hi.y - lo.y >= across {
                return true;
            }
        }
    }
    false
}

/// Whether a chain goes round three sides of a box: it turns one way only (left, or right), by
/// [`OPEN_BOX_TURN_DEG`] or more in all, inside a box [`OPEN_BOX_MIN_FT`] to [`OPEN_BOX_MAX_FT`]
/// across both ways. A pipe's jog or offset turns back the other way; a return bend is a loop
/// joined at both ends ([`read_pipes_checked`] keeps a box that meets another pipe).
pub(crate) fn open_box(pts: &[[f64; 2]], upf: f64) -> bool {
    let mut dirs: Vec<[f64; 2]> = Vec::new();
    for w in pts.windows(2).take(MAX_OUTLINE_POINTS) {
        let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
        if d[0].hypot(d[1]) > 1e-6 * upf.max(1e-9) {
            dirs.push(d);
        }
    }
    if dirs.len() < 3 || !pts.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
        return false;
    }
    let (mut left, mut right) = (0.0f64, 0.0f64);
    for w in dirs.windows(2) {
        let (a, b) = (w[0], w[1]);
        let t = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]).to_degrees();
        if t > 1.0 {
            left += t;
        } else if t < -1.0 {
            right -= t;
        }
    }
    let (lo, hi) = pts
        .iter()
        .fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
    let (w, h) = ((hi[0] - lo[0]) / upf, (hi[1] - lo[1]) / upf);
    let one_way = left.min(right) <= 1e-9 && left.max(right) >= OPEN_BOX_TURN_DEG;
    one_way && w.min(h) >= OPEN_BOX_MIN_FT && w.max(h) <= OPEN_BOX_MAX_FT
}

/// [`open_box`]: the turn (degrees) and the box (feet: up to a tub's length; a drain run round
/// three sides of a larger space between two fixtures is kept).
const OPEN_BOX_TURN_DEG: f64 = 170.0;
const OPEN_BOX_MIN_FT: f64 = 0.5;
const OPEN_BOX_MAX_FT: f64 = 6.0;
/// A plan whose linework is at least this share (by length) screened is a trade's plan over its
/// screened architecture: its dark linework is the trade's pen, whatever layer the import put it
/// on (a heavy line on the walls' layer, a short one on annotation's).
const TRADE_OVER_SCREEN_SHARE: f64 = 0.5;
/// A dash of a dashed pipe line is at most this long (feet, on the plan) ...
const DASH_MAX_FT: f64 = 2.0;
/// ... and the next dash carries on in line with it across a gap no wider than this (feet) ...
const DASH_GAP_FT: f64 = 1.0;
/// ... nor wider than this many times the longer dash.
const DASH_GAP_PER_DASH: f64 = 1.5;
/// A line joined across gaps is drawn dashed when it is at least this many pieces, as long as
/// a dash ([`DASH_MAX_FT`]) on average: a solid line broken at its fittings is not.
const DASHED_MIN_PIECES: usize = 3;
/// A piece no longer than this (feet, on the plan) is a dot: a dash-dot line's dot.
const DOT_MAX_FT: f64 = 0.02;
/// A line of fewer pieces than [`DASHED_MIN_PIECES`] shorter than this (feet, on the plan) says
/// no line type: a tag nearest it votes for none.
const FRAGMENT_FT: f64 = 2.5;
/// A line type of a pen is a service by its tags when at least this many of them (most of them
/// one service's) are on its lines: fewer leave it to the pen's.
const LINE_TYPE_MIN_VOTES: usize = 3;
/// How far (degrees) a dash and the gap to the next may turn from each other.
const DASH_TURN_DEG: f64 = 10.0;
/// A joined line runs straight on through a point where it turns less than this (degrees).
const STRAIGHT_ON_DEG: f64 = 2.0;
/// A line broken round a label lettered in line with it carries on across a break at most this
/// wide (feet, on the plan) ...
const LABEL_BREAK_MAX_FT: f64 = 4.0;
/// ... no wider than the label and this many of its heights each side of it ...
const BREAK_MARGIN_H: f64 = 1.5;
/// ... a label of at most this many characters and two words (a service's letters, a size).
const BREAK_LABEL_MAX_CHARS: usize = 8;
/// Most labels a plan's line breaks are looked for at.
const MAX_BREAK_LABELS: usize = 50_000;
/// A size printed alone names the line it is lettered on (or its leader points at) this near
/// (feet, on the plan).
const SIZE_LABEL_REACH_FT: f64 = 1.0;
/// A ruled table is at least this many rules of one extent ...
const TABLE_MIN_RULES: usize = 4;
/// ... their ends this near (inches) ...
const TABLE_END_IN: f64 = 3.0;
/// ... each the next no more than this far on (feet, on the plan).
const TABLE_ROW_FT: f64 = 3.0;
/// Walls drawn by their two faces: lines at least this long (feet) ...
const WALL_FACE_MIN_FT: f64 = 2.0;
/// ... with another parallel this far off (inches, the thickness of a wall) ...
const WALL_FACES_IN: [f64; 2] = [2.0, 14.0];
/// ... looked at, at most this many lines.
const MAX_FACE_SEGS: usize = 4_000;
/// A tag's leader ends on a line this near it (feet, on the plan).
const LEADER_ON_FT: f64 = 0.25;
/// A tag names by nearness (its pen's system: [`read_pipes_checked`]'s step 2b) only a run at
/// least this long (feet, on the plan): a piece shorter, on its own, is a leader's shoulder, a
/// break mark or a symbol's stroke.
const VOTE_MIN_FT: f64 = 1.5;
/// A pen is a system's by at least this many of its tags (one tag by a line is no pen's say).
const PEN_MIN_VOTES: usize = 2;
/// A chain ending this near (inches) where it started is closed.
const LOOP_CLOSE_IN: f64 = 1.0;
/// A size lettered this many of its heights from a tag symbol's base point and marks (its
/// visible attributes) is the symbol's: a drain's tag drawn as a block, its mark over its size.
const SYMBOL_SIZE_REACH_H: f64 = 1.5;
/// A size printed alone is at most this many words (`2" BELOW GRADE`): more is a note.
const SIZE_LABEL_MAX_WORDS: usize = 4;
/// The words after a size that say what else it can be named by (`2" CIRCUIT VENT`): at most
/// this many are looked at.
const SIZE_NAME_WORDS: usize = 3;

/// How near (feet) a branch's end comes to the line of the pipe it comes off (its tee drawn between).
const TEE_REACH_FT: f64 = 1.0;
/// How near (feet) a callout's bubble its box's linework (its leader) comes.
const CALLOUT_REACH_FT: f64 = 3.0;
/// How far across both ways (feet) a loop of linework must go to be an outline, not a pipe's
/// offset or a fitting drawn round.
const OUTLINE_ACROSS_FT: f64 = 3.0;
/// The points of a chain looked at for a loop, at most (the check is quadratic).
const MAX_OUTLINE_POINTS: usize = 2_000;

/// Whether a colour is a print's screening: the grey the background (the architecture under a
/// trade's work) is printed in. A light, even grey (true colour, or the grey ACI indexes 8, 9,
/// 250–254); black, white and the trades' colours are not.
pub(crate) fn screened(c: &cadaddy_doc::color::Color) -> bool {
    match c {
        cadaddy_doc::color::Color::True(rgb) => {
            let (lo, hi) = (rgb.0.min(rgb.1).min(rgb.2), rgb.0.max(rgb.1).max(rgb.2));
            lo >= 110 && hi - lo <= 24 && hi < 250
        }
        cadaddy_doc::color::Color::Index(i) => matches!(i, 8 | 9 | 250..=254),
        _ => false,
    }
}

/// The darkest grey a plan's background may be screened in beside a darker pen ([`plan_screens`]):
/// a grey this dark or darker is a pen (black, a dark grey trade pen).
const SCREEN_DARK_MAX: u8 = 80;
/// Most greys a plan's screen is looked for among.
const MAX_SCREEN_GREYS: usize = 16;

/// The greys a plan screens its architecture in beyond [`screened`]'s light ones: a neutral grey
/// lighter than [`SCREEN_DARK_MAX`] and no heavier than the plan's dark pen (black, or a grey at
/// most that dark), where the plan has that dark pen and its greys hold at least
/// [`TRADE_OVER_SCREEN_SHARE`] of its drawing (by length). A plan printed over a 60% screen
/// (grey 102) draws its trade in black: its grey is the architecture. With no darker pen a grey
/// is the plan's own pen. (Lettering, title block, fills and masks are not weighed, nor the
/// leaders.)
fn plan_screens(ents: &[&Arc<Entity>], leaders: &std::collections::HashSet<Handle>) -> Vec<cadaddy_doc::color::Color> {
    use cadaddy_doc::color::Color;
    let grey_of = |c: &Color| match c {
        Color::True(rgb) => {
            let (lo, hi) = (rgb.0.min(rgb.1).min(rgb.2), rgb.0.max(rgb.1).max(rgb.2));
            (hi - lo <= 24).then_some(lo)
        }
        Color::Index(7 | 250) => Some(0),
        _ => None,
    };
    let weight = |e: &Entity| match e.common.lineweight {
        cadaddy_doc::Lineweight::Mm100(w) => Some(w),
        _ => None,
    };
    let (mut all, mut light, mut dark) = (0.0, 0.0, 0.0);
    let mut dark_weight: Option<u16> = None;
    // Each candidate grey: its length and its heaviest weight.
    let mut greys: Vec<(Color, f64, Option<u16>)> = Vec::new();
    for e in ents.iter().filter(|e| matches!(&e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) && !leaders.contains(&e.handle)) {
        if cadaddy_io::pdf_read::is_non_drawing_layer(&e.common.layer) {
            continue;
        }
        let l: f64 = super::perceive::geometry::segments(&[e]).iter().map(|g| g.a.dist(g.b)).filter(|l| l.is_finite()).sum();
        all += l;
        let c = e.common.color;
        if screened(&c) {
            light += l;
            continue;
        }
        match grey_of(&c) {
            Some(lo) if lo <= SCREEN_DARK_MAX => {
                dark += l;
                dark_weight = dark_weight.max(weight(e));
            }
            Some(_) => {
                if let Some(g) = greys.iter_mut().find(|g| g.0 == c) {
                    g.1 += l;
                    g.2 = g.2.max(weight(e));
                } else if greys.len() < MAX_SCREEN_GREYS {
                    greys.push((c, l, weight(e)));
                }
            }
            None => {}
        }
    }
    greys.retain(|g| match (g.2, dark_weight) {
        (Some(w), Some(d)) => w <= d,
        _ => true,
    });
    let grey: f64 = greys.iter().map(|g| g.1).sum();
    if dark > 0.0 && all > 0.0 && light + grey >= TRADE_OVER_SCREEN_SHARE * all { greys.into_iter().map(|g| g.0).collect() } else { Vec::new() }
}

/// The system a plumbing plan's title says all its untagged piping is: a sanitary (waste,
/// soil, drainage) plan's `SAN`, a storm plan's `ST`, a gas plan's `G`, a vent plan's `V`. A plan
/// of several systems (water: cold, hot and return) names none: its pipes need their tags.
pub(crate) fn plan_system(title: &str) -> Option<&'static str> {
    let up = title.to_ascii_uppercase();
    let has = |w: &str| up.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w);
    let systems: Vec<&'static str> = [
        (cadaddy_mepfix::wordrules::words("pipes.sanitary_title_words").iter().any(|w| has(w)) || (has("DRAINAGE") && !has("STORM")), "SAN"),
        (has("STORM"), "ST"),
        (has("GAS"), "G"),
        (has("VENT") && !has("WASTE") && !has("SANITARY"), "V"),
        (has("WATER") || has("DOMESTIC"), "water"),
    ]
    .into_iter()
    .filter_map(|(on, s)| on.then_some(s))
    .collect();
    match systems[..] {
        [one] if one != "water" => Some(one),
        _ => None,
    }
}

/// The middle lines of a plan that draws its pipes as two lines ([`twinline`]), joined into runs,
/// with the objects they came from and each run's drawn width (drawing units); `None` when the
/// plan draws its pipes as single lines.
#[allow(clippy::type_complexity)]
fn twin_chains(linework: &[&Arc<Entity>], upf: f64) -> Option<(Vec<(Vec<Vec2>, Vec<Handle>)>, Vec<Option<f64>>)> {
    let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
    let mut owner: Vec<Handle> = Vec::new();
    for e in linework {
        let pts: Vec<Vec2> = match &e.kind {
            EntityKind::Line(l) => vec![l.a.xy(), l.b.xy()],
            EntityKind::LwPolyline(p) => {
                let mut v: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                if p.closed
                    && let Some(f) = v.first().copied()
                {
                    v.push(f);
                }
                v
            }
            _ => continue,
        };
        for w in pts.windows(2) {
            if let [a, b] = w
                && a.is_finite()
                && b.is_finite()
                && a.dist(*b) > 0.0
            {
                segs.push((*a, *b));
                owner.push(e.handle);
            }
        }
        if segs.len() >= MAX_SEGS {
            break;
        }
    }
    let mids = twinline::middles(&segs, upf);
    if mids.is_empty() {
        return None;
    }
    let mut chains = Vec::new();
    let mut widths = Vec::new();
    for (pts, took) in twinline::paths(&mids, upf) {
        let mut hs: Vec<Handle> = took.iter().filter_map(|i| mids.get(*i)).flat_map(|m| m.edges).filter_map(|k| owner.get(k).copied()).collect();
        hs.sort_unstable_by_key(|h| h.0);
        hs.dedup();
        // The run's width: its longest middle's.
        let width = took.iter().filter_map(|i| mids.get(*i)).max_by(|a, b| a.a.dist(a.b).total_cmp(&b.a.dist(b.b))).map(|m| m.width);
        chains.push((pts, hs));
        widths.push(width);
    }
    Some((chains, widths))
}

/// The lines and short polylines that may be leaders, and the shapes that may be their
/// arrowheads (filled triangles: hatches, solids, small closed polylines).
struct LeaderMarks {
    /// Each line's or short polyline's points, and its entity.
    strokes: Vec<homerun::Stroke>,
    handles: Vec<Handle>,
    /// The boxes of the shapes that may be arrowheads.
    arrows: Vec<[Vec2; 2]>,
    /// Of them, the triangles: three corners, and their entities.
    heads: Vec<[Vec2; 3]>,
    head_handles: Vec<Handle>,
}

/// The three corners of a shape drawn as a triangle (its closing point repeated or not).
fn triangle(pts: &mut dyn Iterator<Item = Vec2>) -> Option<[Vec2; 3]> {
    let mut v: Vec<Vec2> = Vec::new();
    for p in pts.take(6) {
        if !p.is_finite() {
            return None;
        }
        if v.last().is_none_or(|q| q.dist(p) > 1e-9) {
            v.push(p);
        }
    }
    if v.len() == 4 && v.first().zip(v.last()).is_some_and(|(a, b)| a.dist(*b) <= 1e-9) {
        v.pop();
    }
    match v.as_slice() {
        [a, b, c] => Some([*a, *b, *c]),
        _ => None,
    }
}

fn leaders_and_arrows(ents: &[&Arc<Entity>]) -> LeaderMarks {
    let mut m = LeaderMarks { strokes: Vec::new(), handles: Vec::new(), arrows: Vec::new(), heads: Vec::new(), head_handles: Vec::new() };
    let bbox = |pts: &mut dyn Iterator<Item = Vec2>| {
        pts.filter(|p| p.is_finite()).fold(None, |b: Option<[Vec2; 2]>, p| {
            Some(b.map_or([p, p], |[lo, hi]| [Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y))]))
        })
    };
    for e in ents {
        let mut stroke = |pts: Vec<Vec2>| {
            m.strokes.push(pts);
            m.handles.push(e.handle);
        };
        match &e.kind {
            EntityKind::Line(l) => stroke(vec![l.a.xy(), l.b.xy()]),
            EntityKind::LwPolyline(p) if p.closed && p.vertices.len() <= 5 => {
                m.arrows.extend(bbox(&mut p.vertices.iter().map(|v| v.p)));
                if p.vertices.iter().all(|v| v.bulge.abs() < 1e-9)
                    && let Some(t) = triangle(&mut p.vertices.iter().map(|v| v.p))
                {
                    m.heads.push(t);
                    m.head_handles.push(e.handle);
                }
            }
            EntityKind::LwPolyline(p) if !p.closed && (2..=4).contains(&p.vertices.len()) => {
                // (An open arrowhead drawn round to where it started: a triangle too.)
                if p.vertices.len() == 4
                    && p.vertices.iter().all(|v| v.bulge.abs() < 1e-9)
                    && let Some(t) = triangle(&mut p.vertices.iter().map(|v| v.p))
                {
                    m.arrows.extend(bbox(&mut t.iter().copied()));
                    m.heads.push(t);
                    m.head_handles.push(e.handle);
                }
                stroke(p.vertices.iter().map(|v| v.p).collect())
            }
            EntityKind::Hatch(h) => {
                m.arrows.extend(bbox(&mut h.loops.iter().flat_map(|l| l.vertices.iter().map(|v| v.p))));
                if let [l] = h.loops.as_slice()
                    && l.vertices.iter().all(|v| v.bulge.abs() < 1e-9)
                    && let Some(t) = triangle(&mut l.vertices.iter().map(|v| v.p))
                {
                    m.heads.push(t);
                    m.head_handles.push(e.handle);
                }
            }
            EntityKind::Solid(s) => {
                m.arrows.extend(bbox(&mut s.corners.iter().map(|c| c.xy())));
                if let Some(t) = triangle(&mut s.corners.iter().map(|c| c.xy())) {
                    m.heads.push(t);
                    m.head_handles.push(e.handle);
                }
            }
            _ => {}
        }
        if m.strokes.len() >= MAX_SEGS {
            break;
        }
    }
    m
}

/// A followed chain's points, carried on from `from` (the end it was followed from) at its
/// nearer end: the run is unbroken across the dash's gap or the fitting it was followed over.
/// An end farther than `reach` from it (the chain was followed by a stretch in its middle) is
/// left as drawn.
fn bridged(pts: &[Vec2], from: Option<Vec2>, reach: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
    let (Some(first), Some(last), Some(from)) = (pts.first(), pts.last(), from) else { return out };
    let (d0, d1) = (first.dist(from), last.dist(from));
    if d0 <= d1 {
        if d0 > 1e-9 && d0 <= reach {
            out.insert(0, [from.x, from.y]);
        }
    } else if d1 > 1e-9 && d1 <= reach {
        out.push([from.x, from.y]);
    }
    out
}

/// The chains that continue the tag-read runs (Q6181, [`super::pipefollow`]): (chain, the
/// run it continues, the point it carries on from). A run is followed from when its chain is the one nearest its tag (the
/// tag's own line, not something else in its reach); a chain any tag reaches is never taken.
#[allow(clippy::too_many_arguments)]
fn follow_tagged(
    ents: &[&Arc<Entity>],
    notes: &[(Handle, String, Vec2, f64)],
    chains: &[(Vec<Vec2>, Vec<Handle>)],
    run_of: &[Option<usize>],
    tag_of_run: &[Option<usize>],
    tags: &[(Vec2, String, Option<usize>)],
    runs: &[MepRun],
    reach: f64,
    upf: f64,
    over_screen: bool,
    blocked: &[bool],
    line_types: &[String],
) -> Vec<(usize, usize, Option<Vec2>)> {
    use super::pipefollow::{Line, Pen, Seed, follow};
    let by: BTreeMap<Handle, &Arc<Entity>> = ents.iter().map(|e| (e.handle, *e)).collect();
    // (A tag lettered on another line names that line: it stops no following here.)
    let near_tags = |ci: usize, pts: &[Vec2]| -> Vec<String> {
        tags.iter()
            .filter(|(at, _, host)| host.is_none_or(|h| h == ci) && pts.windows(2).any(|w| matches!(w, [a, b] if seg_dist(*at, *a, *b) < reach)))
            .map(|(_, k, _)| k.clone())
            .collect()
    };
    let lines: Vec<Line> = chains
        .iter()
        .enumerate()
        .map(|(ci, (pts, hs))| Line {
            pts,
            // (On a plan whose one pen draws several services by line type, a line's type is
            // part of its pen: a vent's run never follows on along the water, Q6971.)
            pen: hs.first().and_then(|h| by.get(h)).map(|e| {
                let mut p = Pen::of(e);
                if let Some(t) = line_types.get(ci) {
                    p.pattern = format!("{}|{t}", p.pattern);
                }
                p
            }),
            run: run_of.get(ci).copied().flatten().is_some() || blocked.get(ci).copied().unwrap_or(false),
            near_tags: near_tags(ci, pts),
            trade_pen: over_screen
                && hs.first().and_then(|h| by.get(h)).is_some_and(|e| {
                    !screened(&e.common.color) && super::pipefollow::rules().trade_pen_layers.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer))
                }),
        })
        .collect();
    // Each tag's nearest chain among those it gave a run.
    let mut nearest: BTreeMap<usize, (f64, usize)> = BTreeMap::new();
    for (ci, ri) in run_of.iter().enumerate().filter_map(|(ci, r)| r.map(|r| (ci, r))) {
        let (Some(ti), Some((pts, _))) = (tag_of_run.get(ri).copied().flatten(), chains.get(ci)) else { continue };
        let Some((at, _, _)) = tags.get(ti) else { continue };
        let d = pts.windows(2).filter_map(|w| if let [a, b] = w { Some(seg_dist(*at, *a, *b)) } else { None }).fold(f64::INFINITY, f64::min);
        if nearest.get(&ti).is_none_or(|(bd, _)| d < *bd) {
            nearest.insert(ti, (d, ci));
        }
    }
    let rules = super::pipefollow::rules();
    let seeds: Vec<Seed> = nearest
        .iter()
        .map(|(ti, (_, ci))| (*ti, *ci))
        .filter(|(_, ci)| {
            let Some(l) = lines.get(*ci) else { return false };
            let layer_ok = l.trade_pen
                || l.pen.as_ref().is_some_and(|p| !rules.never_layers.iter().any(|w| !w.is_empty() && p.layer.contains(&w.to_ascii_uppercase())));
            layer_ok && !is_outline(l.pts, upf)
        })
        .map(|(ti, chain)| {
            let kind = tags.get(ti).map(|(_, k, _)| k.clone()).unwrap_or_default();
            let size_in = kind.split_whitespace().nth(1).and_then(|z| z.parse::<f64>().ok()).filter(|z| z.is_finite()).unwrap_or(0.0);
            Seed { chain, kind, size_in }
        })
        .collect();
    follow(ents, &lines, &seeds, notes, upf)
        .into_iter()
        .filter_map(|f| seeds.get(f.seed).and_then(|sd| run_of.get(sd.chain).copied().flatten()).map(|ri| (f.line, ri, f.from)))
        .filter(|(_, ri, _)| runs.get(*ri).is_some())
        .collect()
}

/// [`read_pipes_checked`] without its self-check.
#[cfg(test)]
fn read_pipes_from_tags(
    ents: &[&Arc<Entity>],
    notes: &[(Handle, String, Vec2, f64)],
    sp: &BuildingSpec,
    upf: f64,
    only: Option<&str>,
    title: PlanTitle,
) -> (Vec<MepSystem>, Vec<MepRun>, Marks) {
    let (systems, runs, marks, _) = read_pipes_checked(ents, notes, sp, upf, only, title);
    (systems, runs, marks)
}

/// A plumbing plan's self-check, read over its screened background: how much of the pipe read
/// lies on its pipe pen (the dark linework over the screen) and how long that pen is. The pipe is
/// kept when at least [`PEN_ON_SHARE`] of it lies within [`PEN_REACH_IN`] of the pen and it is no
/// more than [`PEN_OVER_MAX`] times the pen's length; else it was read off the background (walls
/// traced as pipe) and nothing is built from the plan.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PenCheck {
    /// The pipe read (feet).
    pub read_ft: f64,
    /// The part of it on the pipe pen (feet).
    pub on_pen_ft: f64,
    /// The pipe pen's linework (feet).
    pub pen_ft: f64,
    /// Whether the plan's pipe is kept.
    pub kept: bool,
}

/// The share of a plan's pipe that must lie on its pipe pen ([`PenCheck`]) ...
const PEN_ON_SHARE: f64 = 0.8;
/// ... within this (inches, on the plan: 6 pt at a quarter-inch scale) ...
const PEN_REACH_IN: f64 = 4.0;
/// ... and the most it may be, times the pen's length.
const PEN_OVER_MAX: f64 = 1.3;
/// A run is looked at every this far along (feet) ...
const PEN_SAMPLE_FT: f64 = 0.5;
/// ... at most this many points on a plan.
const MAX_PEN_SAMPLES: usize = 400_000;

impl PenCheck {
    /// The check of `runs` read off a plan whose pipe pen is `pen` (`upf` units per foot).
    /// (`pen`: its lines, a dashed line's dashes joined: [`join_dashes`].)
    pub(crate) fn of(runs: &[MepRun], pen: &[Vec<Vec2>], upf: f64) -> Self {
        let segs: Vec<(Vec2, Vec2)> = pen.iter().flat_map(|pts| pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?)))).collect();
        let pen_ft = segs.iter().map(|(a, b)| a.dist(*b)).filter(|l| l.is_finite()).sum::<f64>() / upf;
        let reach = PEN_REACH_IN / 12.0 * upf;
        let cell = (4.0 * reach).max(1e-9);
        let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        for (k, (a, b)) in segs.iter().enumerate() {
            let (lo, hi) = (key(Vec2::new(a.x.min(b.x) - reach, a.y.min(b.y) - reach)), key(Vec2::new(a.x.max(b.x) + reach, a.y.max(b.y) + reach)));
            // (A piece crossing more cells than a plan has is no drawing's: left out.)
            if (hi.0 - lo.0 + 1).saturating_mul(hi.1 - lo.1 + 1) > 10_000 {
                continue;
            }
            for x in lo.0..=hi.0 {
                for y in lo.1..=hi.1 {
                    grid.entry((x, y)).or_default().push(k);
                }
            }
        }
        let near = |p: Vec2| grid.get(&key(p)).is_some_and(|ks| ks.iter().any(|k| segs.get(*k).is_some_and(|(a, b)| seg_dist(p, *a, *b) <= reach)));
        let (mut read, mut on, mut samples) = (0.0, 0.0, 0usize);
        for r in runs {
            for w in r.points.windows(2) {
                let (Some(a), Some(b)) = (w.first(), w.get(1)) else { continue };
                let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
                let len = a.dist(b);
                if !len.is_finite() {
                    continue;
                }
                read += len;
                let n = ((len / (PEN_SAMPLE_FT * upf)).ceil() as usize).clamp(1, MAX_PEN_SAMPLES);
                let mut hit = 0usize;
                for i in 0..n {
                    if samples >= MAX_PEN_SAMPLES {
                        break;
                    }
                    samples += 1;
                    let t = (i as f64 + 0.5) / n as f64;
                    if near(a + (b - a) * t) {
                        hit += 1;
                    }
                }
                on += len * hit as f64 / n as f64;
            }
        }
        let (read_ft, on_pen_ft) = (read / upf, on / upf);
        let kept = read_ft <= 0.0 || (on_pen_ft >= PEN_ON_SHARE * read_ft && read_ft <= PEN_OVER_MAX * pen_ft);
        Self { read_ft, on_pen_ft, pen_ft, kept }
    }

    /// The check's line for a sheet's report.
    pub(crate) fn line(&self, sheet: &str) -> String {
        let share = if self.read_ft > 0.0 { 100.0 * self.on_pen_ft / self.read_ft } else { 100.0 };
        format!(
            "{sheet}: pipe self-check: {:.0} ft read, {share:.0}% on the pipe pen ({:.0} ft of it): {}",
            self.read_ft,
            self.pen_ft,
            if self.kept { "kept" } else { "pipe read off the background: nothing built from this plan" }
        )
    }
}

/// Read pipe runs from text tags when no MEP-standard layers exist (PDF imports).
/// Finds pipe system tags in the drawing text, then associates nearby line chains as runs.
fn read_pipes_checked(
    ents: &[&Arc<Entity>],
    notes: &[(Handle, String, Vec2, f64)],
    sp: &BuildingSpec,
    upf: f64,
    only: Option<&str>,
    title: PlanTitle,
) -> (Vec<MepSystem>, Vec<MepRun>, Marks, Option<PenCheck>) {
    // An OCR reading kept for review only (strokes the import read as no word: a tangle of
    // freehand tubing, a corner, a hatch) is no label of the plan: never a pipe's tag, nor one a
    // line is broken round (Q6968: misreadings over a manifold's tubing joined its pieces across
    // the room into thousands of runs). (It is still lettering a ring may be drawn round.)
    let review: std::collections::HashSet<Handle> =
        ents.iter().filter(|e| e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_REVIEW_LAYER)).map(|e| e.handle).collect();
    let label = |hd: &Handle| !review.contains(hd);
    let untagged = title.system;
    let legend = &title.legend;
    // Step 1: find all pipe-system text tags and their positions.
    struct PipeTag {
        at: Vec2,
        /// Where its lettering lies (see [`label_line`]); its leader's arrow when it has one.
        line: [Vec2; 2],
        system: &'static str,
        /// The second system of a tag that names two (`1/2" HW & CW`).
        also: Option<&'static str>,
        size_in: Option<f64>,
        text: String,
        /// Its lettering, by index in `notes`.
        note: usize,
    }
    let mut pipe_tags: Vec<PipeTag> = Vec::new();
    let mut lettering: Vec<(f64, usize)> = Vec::new();
    let by_handle: std::collections::HashMap<Handle, &Entity> = ents.iter().map(|e| (e.handle, e.as_ref())).collect();
    for (note, (hd, t, at, h)) in notes.iter().enumerate().filter(|(_, (hd, ..))| label(hd)) {
        // (A size with a code the set's legend decides: `3/4" D` is condensate where its legend
        // says so.)
        if let Some((sz, sys, also)) = legend_tag(t, legend).map(|(z, sys)| (Some(z), sys, None)).or_else(|| parse_pipe_tag(t))
            && !sys.is_empty()
        {
            // A sized label is lettered along its pipe; a bare code may be a word's fragment.
            let line = if sz.is_some() { label_line(by_handle.get(hd).copied(), *at, *h, t.chars().count()) } else { [*at, *at] };
            pipe_tags.push(PipeTag { at: *at, line, system: sys, also, size_in: sz, text: t.clone(), note });
            lettering.push((*h, t.chars().count()));
        }
    }
    // Sizes printed alone (`4"`, `3/4"`, `1 1/2"`): a pipe's when lettered on a line (or its leader
    // points at one) whose pen the plan's tags, or its title, give a system (step 2b).
    let mut size_tags: Vec<PipeTag> = Vec::new();
    let mut size_lettering: Vec<(f64, usize)> = Vec::new();
    for (note, (hd, t, at, h)) in notes.iter().enumerate().filter(|(_, (hd, ..))| label(hd)) {
        if let Some(z) = parse_size_label(t)
            && parse_pipe_tag(t).is_none()
            && legend_tag(t, legend).is_none()
        {
            let line = label_line(by_handle.get(hd).copied(), *at, *h, t.chars().count());
            size_tags.push(PipeTag { at: *at, line, system: "", also: None, size_in: Some(z), text: t.clone(), note });
            size_lettering.push((*h, t.chars().count()));
        }
    }
    // The plan's piping legend line types (Q6891), then the set's: how a line no tag names is
    // typed by its line type, and the letters a legend prints in a line (`—— D ——`).
    let line_types: Vec<linetypes::LegendLine> = {
        let mut l = linetypes::read_legend(ents, notes);
        l.extend(title.line_types.iter().cloned());
        l
    };
    let legend_letters = |code: &str| -> Option<&'static str> {
        line_types.iter().find(|l| l.lettered && !l.letters.is_empty() && l.letters.eq_ignore_ascii_case(code)).map(|l| l.code)
    };
    // A code too short to be a tag alone (`V`, `G`, `GW`), or one the set's legend gives a line
    // type (`D`: its condensate, Q6872): its line's when lettered in a break of it (`—V—`, step
    // 2b). (Not fire protection's `F`: the sprinkler reader's, and a lone letter.)
    let mut letter_tags: Vec<(PipeTag, (f64, usize))> = Vec::new();
    // (Of them, the letters a legend prints in a line: each names its own line, not its pen.)
    let mut by_legend_letters: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (note, (hd, t, at, h)) in notes.iter().enumerate().filter(|(_, (hd, ..))| label(hd)) {
        let code = t.trim();
        let by_legend = legend.system(code).or_else(|| legend_letters(code));
        let by_code = || if size_only_code(code) { system_code(code).filter(|s| *s != "FP") } else { None };
        if by_code().is_none() && parse_pipe_tag(t).is_none() && legend_letters(code).is_some() {
            by_legend_letters.insert(code.to_ascii_uppercase());
        }
        if parse_pipe_tag(t).is_none()
            && let Some(system) = by_legend.filter(|s| *s != "FP").or_else(by_code)
        {
            let line = label_line(by_handle.get(hd).copied(), *at, *h, code.chars().count());
            letter_tags.push((PipeTag { at: *at, line, system, also: None, size_in: None, text: t.clone(), note }, (*h, code.chars().count())));
        }
    }
    // Lettering far taller than the plan's pipe labels (a mis-sized copy the import made): where
    // it starts, not along a line it can't be said to lie on.
    let usual_h = {
        let mut hs: Vec<f64> = lettering.iter().map(|(h, _)| *h).filter(|h| h.is_finite() && *h > 0.0).collect();
        hs.sort_by(f64::total_cmp);
        hs.get(hs.len() / 2).copied()
    };
    let outsized = |h: f64| usual_h.is_some_and(|u| h > LABEL_OUTSIZED * u);
    for (t, (h, _)) in pipe_tags.iter_mut().zip(&lettering) {
        if outsized(*h) {
            t.line = [t.at, t.at];
        }
    }
    // A tag with a leader of its own is where its arrow points.
    let mut marks = leaders_and_arrows(ents);
    if !pipe_tags.is_empty() {
        let (strokes, arrows) = (&marks.strokes, &marks.arrows);
        let tips: Vec<Vec<Vec2>> =
            pipe_tags.iter().zip(&lettering).map(|(tag, (h, chars))| homerun::leader_tips(tag.at, *h, *chars, strokes, arrows)).collect();
        let heights: Vec<f64> = lettering.iter().map(|(h, _)| *h).collect();
        for (tag, tip) in pipe_tags.iter_mut().zip(homerun::sure_tips(&tips, &heights)) {
            if let Some(tip) = tip {
                tag.at = tip;
                tag.line = [tip, tip];
            }
        }
    }
    if !size_tags.is_empty() {
        let (strokes, arrows) = (&marks.strokes, &marks.arrows);
        let tips: Vec<Vec<Vec2>> =
            size_tags.iter().zip(&size_lettering).map(|(tag, (h, chars))| homerun::leader_tips(tag.at, *h, *chars, strokes, arrows)).collect();
        let heights: Vec<f64> = size_lettering.iter().map(|(h, _)| *h).collect();
        for (tag, tip) in size_tags.iter_mut().zip(homerun::sure_tips(&tips, &heights)) {
            if let Some(tip) = tip {
                tag.at = tip;
                tag.line = [tip, tip];
            }
        }
    }
    if pipe_tags.is_empty() && size_tags.is_empty() && letter_tags.is_empty() && untagged.is_none() {
        return (Vec::new(), Vec::new(), Marks::default(), None);
    }

    // The leaders of every tag and note, arrowheads and all: a line from lettering to an arrowhead
    // is no pipe, though its tag names one (the slant from `1/2" CW TO LAVATORY` to the fixture
    // it points at).
    // (Lettering at the plan's usual height: a mis-sized copy the import made is no note's.)
    let mut back_leaders: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    let leaders: std::collections::HashSet<Handle> = {
        let usual = usual_h.or_else(|| {
            let mut hs: Vec<f64> = notes.iter().map(|n| n.3).filter(|h| h.is_finite() && *h > 0.0).collect();
            hs.sort_by(f64::total_cmp);
            hs.get(hs.len() / 2).copied()
        });
        let lettering: Vec<(Vec2, f64, usize)> =
            notes.iter().filter(|n| usual.is_some_and(|u| n.3 <= LABEL_OUTSIZED * u)).map(|(_, t, at, h)| (*at, *h, t.chars().count())).collect();
        let (strokes, heads) = homerun::leader_strokes(&lettering, &marks.strokes, &marks.heads, false);
        // (Those drawn to the back of an open arrowhead, Q6948: left to the marks' pass, which
        // finds where they point by their shape, and taken out after it.)
        let backs: std::collections::HashSet<usize> =
            homerun::leader_strokes(&lettering, &marks.strokes, &marks.heads, true).0.difference(&strokes).copied().collect();
        back_leaders.extend(backs.into_iter().filter_map(|i| marks.handles.get(i).copied()));
        strokes
            .into_iter()
            .filter_map(|i| marks.handles.get(i).copied())
            .chain(heads.into_iter().filter_map(|i| marks.head_handles.get(i).copied()))
            .collect()
    };
    let heads = std::mem::take(&mut marks.heads);
    let head_handles: std::collections::HashSet<Handle> = marks.head_handles.iter().copied().collect();
    drop(marks);

    // The short labels lettered in line with the plan's lines: a line broken round its own
    // letters is one line (Q6744).
    let labels: Vec<(Handle, String, Vec2, f64)> = notes.iter().filter(|(hd, ..)| label(hd)).cloned().collect();
    let breaks = label_breaks(&labels, &by_handle);

    // Step 2: collect line chains, excluding layers that are known to carry non-pipe geometry
    // (architecture walls, fills, title-block borders, masks) on content-mode PDF imports, and the
    // leaders.
    // A trade's plan printed over its screened architecture: its dark linework is the trade's
    // pen, a heavy pipe line the import put on the walls' layer included.
    // (A plan screens its architecture in a light grey, or in a darker one under a darker, heavier
    // pen: see [`plan_screens`].)
    let screens = plan_screens(ents, &leaders);
    let screened_here = |c: &cadaddy_doc::color::Color| screened(c) || screens.contains(c);
    let over_screen = {
        let (mut grey, mut all) = (0.0, 0.0);
        let mut screen_segs: Vec<super::perceive::geometry::Seg> = Vec::new();
        for e in ents.iter().filter(|e| matches!(&e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) && !leaders.contains(&e.handle)) {
            // (Not what the import found is no drawing: lettering and its strokes, the title
            // block, fills, masks. A title block's frame or a hatch weighed in tips the share.)
            if cadaddy_io::pdf_read::is_non_drawing_layer(&e.common.layer) {
                continue;
            }
            let segs = super::perceive::geometry::segments(&[e]);
            let l: f64 = segs.iter().map(|g| g.a.dist(g.b)).filter(|l| l.is_finite()).sum();
            all += l;
            if screened_here(&e.common.color) {
                grey += l;
                if screen_segs.len() < MAX_SEGS {
                    screen_segs.extend(segs);
                }
            }
        }
        // ... and its dark lines on the walls' layer are not walls drawn dark (their two faces).
        // (A schedule's rows the import put there are no wall's faces; nor are lines in a
        // pattern, dashed or dash-dot side by side: a trade's pen the import put on the walls'
        // layer, Q6891.)
        let dark_walls: Vec<&Arc<Entity>> = {
            let all: Vec<&Arc<Entity>> = ents
                .iter()
                .copied()
                .filter(|e| e.common.layer.eq_ignore_ascii_case("A-WALL") && !screened_here(&e.common.color) && !leaders.contains(&e.handle))
                .collect();
            let same_pen = |_: &Handle| Some(String::new());
            let (joined, kinds) = join_dashes(chains(&all), &same_pen, upf, &[], false);
            let patterned: std::collections::HashSet<Handle> =
                joined.iter().zip(&kinds).filter(|(_, k)| k.patterned()).flat_map(|((_, hs), _)| hs.iter().copied()).collect();
            all.into_iter().filter(|e| !patterned.contains(&e.handle)).collect()
        };
        let dark_lines: Vec<&Arc<Entity>> = ents
            .iter()
            .copied()
            .filter(|e| {
                matches!(&e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))
                    && !screened_here(&e.common.color)
                    && !leaders.contains(&e.handle)
                    && !e.common.layer.eq_ignore_ascii_case("PDF-SHX-SOURCE")
            })
            .collect();
        let wall_tables = table_boxes(&chains(&dark_lines), upf);
        let wall_segs: Vec<super::perceive::geometry::Seg> = super::perceive::geometry::segments(&dark_walls)
            .into_iter()
            .filter(|g| !(in_table(g.a, &wall_tables, upf) && in_table(g.b, &wall_tables, upf)))
            .collect();
        // A plan draws its walls once: where its screen draws them (its grey lines paired a
        // wall's thickness apart), dark lines side by side on the walls' layer are the trade's
        // pen, not walls drawn twice (cold, hot and hot water return run 10" apart, Q6946).
        all > 0.0 && grey >= TRADE_OVER_SCREEN_SHARE * all && (!faced(&wall_segs, upf) || faced(&screen_segs, upf))
    };
    let linework: Vec<&Arc<Entity>> = ents
        .iter()
        .copied()
        .filter(|e| {
            if !matches!(&e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)) || leaders.contains(&e.handle) {
                return false;
            }
            let up = e.common.layer.to_ascii_uppercase();
            if up == "A-WALL" && over_screen && !screened_here(&e.common.color) {
                return true;
            }
            !matches!(up.as_str(), "A-WALL" | "HATCH" | "TEXT" | "TITLEBLOCK" | "PDF-MASK" | "DEFPOINTS" | "E-DEVICE")
        })
        .collect();
    // The plan's marks are no pipe (Q6890): its revision clouds and other curves, the rings round
    // its lettering (a fixture tag's pill, a keynote's hexagon) and the leaders from them.
    let mut ringed: Vec<([Vec2; 2], f64, usize)> = notes
        .iter()
        .map(|(hd, t, at, h)| (label_line(by_handle.get(hd).copied(), *at, *h, t.trim().chars().count()), *h, t.trim().chars().count()))
        .collect();
    // (A mark the sheet repeats is a symbol's attribute: each hose bibb's `HB-2` in its pill.)
    for e in ents {
        let EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().filter(|a| !a.invisible && !a.text.value.trim().is_empty()).take(4) {
            let chars = a.text.value.trim().chars().count();
            let t = Entity { handle: e.handle, common: e.common.clone(), kind: EntityKind::Text(a.text.clone()) };
            ringed.push((label_line(Some(&t), a.text.justify_point(), a.text.height, chars), a.text.height, chars));
        }
    }
    let unmarked = marks::strip(&linework, &ringed, upf);
    // A size boxed with another label (a drain's tag: its mark over its size, `C` over `4"`) is
    // that tag's, never a pipe's (Q6947: a roof plan's drain tags sized the gas beside them). Its
    // box is a ring round the lettering, or a tag symbol the import made a block of: its base
    // point and its marks (visible attributes) beside the size.
    let symbols: Vec<[Vec2; 2]> = ents
        .iter()
        .filter_map(|e| {
            let EntityKind::Insert(ins) = &e.kind else { return None };
            let marks: Vec<Vec2> = ins
                .attribs
                .iter()
                .filter(|a| !a.invisible && !a.text.value.trim().is_empty() && parse_size_label(&a.text.value).is_none())
                .take(4)
                .map(|a| a.text.justify_point())
                .collect();
            (!marks.is_empty()).then(|| {
                let at = ins.insert.xy();
                marks.iter().fold([at, at], |[lo, hi], p| [Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y))])
            })
        })
        .filter(|[lo, hi]| lo.is_finite() && hi.is_finite())
        .take(MAX_OUTLINE_POINTS)
        .collect();
    if !size_tags.is_empty() && (!unmarked.rings.is_empty() || !symbols.is_empty()) {
        let mid = |k: usize| ringed.get(k).map(|([a, b], ..)| (*a + *b) * 0.5);
        let inside = |p: Vec2, [lo, hi]: &[Vec2; 2], r: f64| p.x >= lo.x - r && p.x <= hi.x + r && p.y >= lo.y - r && p.y <= hi.y + r;
        let tag_size = |k: usize| {
            let Some((c, h)) = mid(k).zip(ringed.get(k).map(|l| l.1)) else { return false };
            let ring = unmarked
                .rings
                .iter()
                .filter(|b| inside(c, b, 0.0))
                .any(|b| (0..ringed.len()).any(|j| j != k && mid(j).is_some_and(|q| inside(q, b, 0.0))));
            ring || symbols.iter().any(|b| inside(c, b, SYMBOL_SIZE_REACH_H * h))
        };
        let keep: Vec<bool> = size_tags.iter().map(|t| !tag_size(t.note)).collect();
        if keep.iter().any(|k| !k) {
            let (tags, lettering): (Vec<PipeTag>, Vec<(f64, usize)>) = std::mem::take(&mut size_tags)
                .into_iter()
                .zip(std::mem::take(&mut size_lettering))
                .zip(&keep)
                .filter(|(_, k)| **k)
                .map(|(pair, _)| pair)
                .unzip();
            size_tags = tags;
            size_lettering = lettering;
        }
    }
    // A tag whose own leader ends on no arrowhead (a dot, a symbol on the pipe) names the pipe it
    // points at.
    for t in pipe_tags.iter_mut().chain(size_tags.iter_mut()) {
        // (Not one its arrowhead's leader took there already.)
        if notes.get(t.note).is_some_and(|n| n.2.dist(t.at) <= 1e-9)
            && let Some(tip) = unmarked.tips.get(t.note).copied().flatten()
        {
            t.at = tip;
            t.line = [tip, tip];
        }
    }
    // A leader drawn to the back of its arrowhead points where the arrowhead does (Q6948).
    for t in pipe_tags.iter_mut().chain(size_tags.iter_mut()) {
        if let Some((_, _, at, h)) = notes.get(t.note)
            && at.dist(t.at) > 1e-9
            && let Some(p) = homerun::arrow_point(t.at, *h, &heads)
        {
            t.at = p;
            t.line = [p, p];
        }
    }
    let linework: Vec<&Arc<Entity>> = unmarked.linework.iter().filter(|e| !back_leaders.contains(&e.handle)).collect();
    let pen_of =
        |h: &Handle| by_handle.get(h).map(|e| format!("{}|{:?}|{}|{:?}", e.common.layer, e.common.lineweight, e.common.linetype, e.common.color));
    // The pen a dash is joined by: none for the strokes the import took for lettering (a word's
    // strokes in line are no dashed pipe).
    let dash_pen = |h: &Handle| by_handle.get(h).filter(|e| !e.common.layer.eq_ignore_ascii_case("PDF-SHX-SOURCE")).and_then(|_| pen_of(h));
    // A plan that draws its pipes as two lines, in the trade's pen over the screened background
    // (the architecture printed grey under it): each pipe's middle line, as wide as it is drawn.
    // Not the strokes the import took for lettering (their pairs are letters' sides).
    let dark: Vec<&Arc<Entity>> =
        linework.iter().copied().filter(|e| !screened_here(&e.common.color) && !e.common.layer.eq_ignore_ascii_case("PDF-SHX-SOURCE")).collect();
    // Drawn double only when the plan's labels are on its double lines (a riser diagram or a
    // fixture's outline drawn double beside single-line piping is not the plan's way).
    // (Not the sizes and tags in a schedule on the sheet: a table's are no pipe's.)
    let tables = table_boxes(&chains(&dark), upf);
    let tag_points: Vec<Vec2> = pipe_tags.iter().chain(&size_tags).map(|t| t.at).filter(|at| !in_table(*at, &tables, upf)).collect();
    // (Pipes drawn double are read off the plan's own linework: the walls' layer stays out, as a
    // single-line trade pen on it is no pipe's two lines.)
    let twin_lines: Vec<&Arc<Entity>> = dark.iter().copied().filter(|e| !e.common.layer.eq_ignore_ascii_case("A-WALL")).collect();
    // Read off all its linework (its tags off its dark pen): the screened walls' faces stay out.
    let mut all_lines = false;
    // (A plan read as double lines is typed only by its tags and title: with none, its single
    // lines are read, which their line types may type, Q6891.)
    let typed_by_tags = !(pipe_tags.is_empty() && letter_tags.is_empty() && untagged.is_none());
    let twin_read = twin_chains(&twin_lines, upf)
        .filter(|_| typed_by_tags)
        .filter(|(c, _)| {
            twin_by_labels(c, &join_dashes(chains(&dark), &dash_pen, upf, &breaks, false).0, &tag_points, 2.0 * upf, SIZE_LABEL_REACH_FT * upf)
        })
        .map(|(c, w)| {
            let n = c.len();
            (c, w, vec![linetypes::Pattern::default(); n])
        });
    let (all_chains, widths, dashed) = twin_read.unwrap_or_else(|| {
        // Single lines: the trade's pen, not the grey background, when most of the plan's tags
        // have its lines near them (a pipe printed dark over the screened architecture); else
        // every line, as a plan printed all in one pen has to be read.
        let pen: Vec<&Arc<Entity>> = linework.iter().copied().filter(|e| !screened_here(&e.common.color)).collect();
        let (pen_chains, pen_dashed) = join_dashes(chains(&pen), &dash_pen, upf, &breaks, false);
        let reach = 2.0 * upf;
        // (Its labels: tags and sizes printed alone.)
        let labels = pipe_tags.len() + size_tags.len();
        let near = pipe_tags
            .iter()
            .chain(&size_tags)
            .filter(|t| {
                pen_chains.iter().any(|(pts, _)| {
                    pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() >= reach && pts.windows(2).any(|w| seg_dist(t.at, w[0], w[1]) <= reach)
                })
            })
            .count();
        let (c, d) = if labels > 0 && 2 * near >= labels && pen.len() < linework.len() {
            (pen_chains, pen_dashed)
        } else {
            all_lines = true;
            // (A screened background's pieces stay as drawn: a wall's run on past a door is no dash.)
            let dark_pen = |h: &Handle| by_handle.get(h).filter(|e| !screened_here(&e.common.color)).and_then(|_| dash_pen(h));
            join_dashes(chains(&linework), &dark_pen, upf, &breaks, false)
        };
        // A run drawn in a pattern (a tube's zigzag) is its middle line.
        let c: Vec<(Vec<Vec2>, Vec<Handle>)> = c.into_iter().map(|(pts, hs)| (homerun::centreline(&pts, upf).unwrap_or(pts), hs)).collect();
        let n = c.len();
        (c, vec![None; n], d)
    });
    let twin = widths.iter().any(Option::is_some);

    // Step 2b: the plan's pens. A single-line plan draws each system in a pen of its own (its
    // legend's line type): a pen is of the system most of the tags lettered on its lines (or
    // pointing at them) name. A size printed alone names its line: of its pen's system, else the
    // one the plan's title gives (a waste and vent plan's dashed lines are its vent, its solid
    // ones its waste).
    let label_reach = SIZE_LABEL_REACH_FT * upf;
    // A ruled table's rules (a schedule on the plan's sheet) are no pipe: no tag names them.
    let mut table = table_rules(&all_chains, upf);
    // Nor is a piece of equipment's outline round its mark, drawn in a pipe's pen (an air
    // handler's cassette round its `AHU-1` hexagon, Q6872): no tag names it, and no pipe is
    // followed on along it.
    if !twin {
        let marks: Vec<Vec2> = notes
            .iter()
            .filter(|(_, t, ..)| equipment_mark(t))
            .map(|(hd, t, at, h)| {
                let [a, b] = label_line(by_handle.get(hd).copied(), *at, *h, t.trim().chars().count());
                (a + b) * 0.5
            })
            .take(MAX_OUTLINE_POINTS)
            .collect();
        for (slot, (pts, _)) in table.iter_mut().zip(&all_chains) {
            if !*slot && rings_equipment(pts, &marks, upf) {
                *slot = true;
            }
        }
    }
    let walls = if all_lines {
        let grey: Vec<bool> =
            all_chains.iter().map(|(_, hs)| hs.first().and_then(|h| by_handle.get(h)).is_some_and(|e| screened_here(&e.common.color))).collect();
        wall_faces(&all_chains, &grey, upf)
    } else {
        Vec::new()
    };
    let chain_dist = |line: [Vec2; 2], ci: usize| {
        all_chains.get(ci).filter(|_| !table.get(ci).copied().unwrap_or(false)).map_or(f64::INFINITY, |(pts, _)| {
            pts.windows(2).filter_map(|w| Some(label_dist(line, *w.first()?, *w.get(1)?))).fold(f64::INFINITY, f64::min)
        })
    };
    // The line a tag names by nearness: a run of at least [`VOTE_MIN_FT`] (a leader's shoulder,
    // a break mark or a symbol's stroke left alone is no run, nor is a wall's face, Q6948).
    let vote_min = VOTE_MIN_FT * upf;
    let nearest = |line: [Vec2; 2]| {
        (0..all_chains.len())
            .filter(|ci| {
                !walls.get(*ci).copied().unwrap_or(false)
                    && all_chains.get(*ci).is_some_and(|(pts, _)| pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() >= vote_min)
            })
            .map(|ci| (ci, chain_dist(line, ci)))
            .filter(|(_, d)| *d <= label_reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(ci, _)| ci)
    };
    // Each line's line type (Q6891): read off its pieces, else its line type's name (`DASHED`).
    let patterns: Vec<linetypes::Pattern> = all_chains
        .iter()
        .zip(dashed.iter().copied().chain(std::iter::repeat(linetypes::Pattern::default())))
        .map(|((_, hs), p)| {
            let named = hs.first().and_then(|h| by_handle.get(h)).is_some_and(|e| {
                let lt = e.common.linetype.to_ascii_uppercase();
                lt.contains("DASH") || lt.contains("HIDDEN")
            });
            if named && !p.patterned() { linetypes::Pattern::dashed_by_name() } else { p }
        })
        .collect();
    let type_keys = linetypes::keys(&patterns);
    // A line's pen: its layer, weight, line type name and colour, and the type its pieces draw
    // (solid, dashed, dash-dot: lines of one pen in several types are several services, Q6891).
    let pen_key = |ci: usize| -> Option<(String, bool)> {
        let first = all_chains.get(ci)?.1.first()?;
        let dash = patterns.get(ci).is_some_and(linetypes::Pattern::patterned);
        Some((format!("{}|{}", pen_of(first)?, type_keys.get(ci)?), dash))
    };
    // The short codes lettered in a break of a line (it runs on past both ends of them).
    {
        let paths: Vec<&[Vec2]> = all_chains.iter().map(|(pts, _)| pts.as_slice()).collect();
        for (t, l) in std::mem::take(&mut letter_tags) {
            if label_host(t.line, l.0, &paths).is_some() {
                pipe_tags.push(t);
                lettering.push(l);
            }
        }
    }
    let mut pen_system: std::collections::HashMap<String, &'static str> = std::collections::HashMap::new();
    // The pens typed by the legend's line types, and why (each run of them says so).
    let mut legend_why: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut legend_pen: std::collections::HashMap<String, &'static str> = std::collections::HashMap::new();
    // The pen and whether it is drawn in a pattern, as a key: the system most of its tags give
    // it, where its line types' own tags ([`LINE_TYPE_MIN_VOTES`] and more, `pen_system`) don't
    // give one (Q6891: a pen drawing several services tells them apart by line type).
    let coarse_key = |ci: usize| -> Option<String> {
        let first = all_chains.get(ci)?.1.first()?;
        Some(format!("{}|{}", pen_of(first)?, patterns.get(ci).is_some_and(linetypes::Pattern::patterned)))
    };
    let mut coarse_system: std::collections::HashMap<String, &'static str> = std::collections::HashMap::new();
    // The tags from here on are sizes printed alone, given the system of the pen they lie on.
    let mut sized_from = usize::MAX;
    // Of them, those given it by the legend's line type of the line they were read on (Q6971),
    // by index in `pipe_tags`: that line's pen key.
    let mut size_by_legend: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    // A line of a dash-dot kind: its own line type, which no vote of its pen's other patterned
    // lines speaks for (the pen's long-dash waste tags give a dash-dot-dot hot water no system,
    // Q6971): typed by its own tags, else by the legend's row of its type, before its pen's.
    let dotted_kind = |ci: usize| patterns.get(ci).is_some_and(|p| matches!(p.kind, linetypes::Kind::DashDot | linetypes::Kind::DashDotDot));
    // A piece too short to say its line type (a dash or two by a label) votes for none.
    let fragment = |ci: usize| {
        all_chains
            .get(ci)
            .is_some_and(|(pts, hs)| hs.len() < DASHED_MIN_PIECES && pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() < FRAGMENT_FT * upf)
            && !patterns.get(ci).is_some_and(linetypes::Pattern::patterned)
    };
    if !twin {
        // (Most of at least `least` tags, `most` of them or more giving it.)
        let majority = |votes: std::collections::HashMap<String, BTreeMap<&'static str, usize>>,
                        into: &mut std::collections::HashMap<String, &'static str>,
                        least: usize,
                        most: usize| {
            for (k, v) in votes {
                let n: usize = v.values().sum();
                if let Some((sys, _)) = v.into_iter().max_by_key(|(_, c)| *c).filter(|(_, c)| 2 * *c > n && n >= least && *c >= most) {
                    into.insert(k, sys);
                }
            }
        };
        let mut votes: std::collections::HashMap<String, BTreeMap<&'static str, usize>> = std::collections::HashMap::new();
        let mut fine: std::collections::HashMap<String, BTreeMap<&'static str, usize>> = std::collections::HashMap::new();
        for t in pipe_tags.iter().filter(|t| !by_legend_letters.contains(&t.text.trim().to_ascii_uppercase())) {
            let Some(ci) = nearest(t.line) else { continue };
            if let Some(k) = coarse_key(ci) {
                *votes.entry(k).or_default().entry(t.system).or_default() += 1;
            }
            // (Only a dash-dot kind's: a solid or dashed line is the pen's as it always was.)
            let dotted = patterns.get(ci).is_some_and(|p| matches!(p.kind, linetypes::Kind::DashDot | linetypes::Kind::DashDotDot));
            if let Some((k, _)) = pen_key(ci).filter(|_| dotted && !fragment(ci)) {
                *fine.entry(k).or_default().entry(t.system).or_default() += 1;
            }
        }
        let voted: std::collections::HashSet<String> = fine.keys().cloned().collect();
        majority(votes, &mut coarse_system, 1, PEN_MIN_VOTES);
        majority(fine, &mut pen_system, LINE_TYPE_MIN_VOTES, 1);
        // A pen no tag names, whose lines carry sizes: the service of its line type by the
        // plan's piping legend, else the set's (Q6891). Not the screened background's.
        let mut sizes_of: std::collections::HashMap<String, Vec<f64>> = std::collections::HashMap::new();
        for t in &size_tags {
            if let (Some((k, _)), Some(z)) = (nearest(t.line).and_then(pen_key), t.size_in) {
                sizes_of.entry(k).or_default().push(z);
            }
        }
        // (A pen its tags name, even by no majority, is theirs: the legend types only pens no tag
        // names, and never over a tag: tags outrank the pattern.)
        if !sizes_of.is_empty() && !line_types.is_empty() {
            {
                for ci in 0..all_chains.len() {
                    let Some((k, _)) = pen_key(ci) else { continue };
                    if voted.contains(&k)
                        || legend_pen.contains_key(&k)
                        || (coarse_key(ci).is_some_and(|c| coarse_system.contains_key(&c)) && !dotted_kind(ci))
                        || table.get(ci).copied().unwrap_or(false)
                        || walls.get(ci).copied().unwrap_or(false)
                    {
                        continue;
                    }
                    let Some(sizes) = sizes_of.get(&k).filter(|z| z.len() >= LEGEND_MIN_SIZES) else { continue };
                    let first = all_chains.get(ci).and_then(|(_, hs)| hs.first()).and_then(|h| by_handle.get(h));
                    if first.is_some_and(|e| screened(&e.common.color)) {
                        continue;
                    }
                    let (Some(p), w) = (patterns.get(ci).copied(), first.and_then(|e| linetypes::weight(e))) else { continue };
                    if let Some((sys, why)) = linetypes::legend_system(&line_types, p, w, title.family, sizes) {
                        legend_pen.insert(k.clone(), sys);
                        legend_why.insert(k, why);
                    }
                }
            }
        }
        // A waste and vent plan's dashed lines no tag names: the vent, the heavy long-dash
        // waste below the slab beside a thinner, shorter dashed vent (drafting convention).
        let heavy_dash: Option<String> = title.dashed_vent.then(|| heavy_long_dash(&all_chains, &patterns, &pen_key, &by_handle)).flatten();
        sized_from = pipe_tags.len();
        for (t, l) in std::mem::take(&mut size_tags).into_iter().zip(std::mem::take(&mut size_lettering)) {
            let Some(ci) = nearest(t.line) else { continue };
            let Some((k, dash)) = pen_key(ci) else { continue };
            let dwv = |k: &str| if heavy_dash.as_deref() == Some(k) { linetypes::rules().dwv_heavy_dash.system.as_str() } else { "V" };
            let own_legend = if dotted_kind(ci) { legend_pen.get(&k).copied() } else { None };
            let by_tags = pen_system
                .get(&k)
                .copied()
                .or_else(|| own_legend.is_none().then(|| coarse_key(ci).and_then(|c| coarse_system.get(&c).copied())).flatten());
            let by_legend = by_tags.is_none().then(|| legend_pen.get(&k).copied()).flatten();
            let Some(system) = by_tags.or(by_legend).or_else(|| if dash && title.dashed_vent { system_code(dwv(&k)) } else { untagged }) else {
                continue;
            };
            if by_legend.is_some() {
                size_by_legend.insert(pipe_tags.len(), k);
            }
            pipe_tags.push(PipeTag { system, ..t });
            lettering.push(l);
        }
    }
    let chain_pen_system: Vec<Option<&'static str>> = (0..all_chains.len())
        .map(|ci| {
            let k = pen_key(ci).map(|(k, _)| k);
            // (A dash-dot kind the legend types: not its pen's coarse vote, its own tags and line
            // type, below.)
            let own_legend = dotted_kind(ci) && k.as_ref().is_some_and(|k| legend_pen.contains_key(k));
            k.as_ref()
                .and_then(|k| pen_system.get(k).copied())
                .or_else(|| if own_legend { None } else { coarse_key(ci).and_then(|c| coarse_system.get(&c).copied()) })
        })
        .collect();

    // The numbered tag bubbles: a sheet-number-shaped tag (`P-7`, `P-2`: a callout's, a fixture's;
    // lettered or a symbol's attribute) with a number (one or two digits) just over it.
    let digits: Vec<(Vec2, f64)> = notes
        .iter()
        .filter(|(_, t, _, _)| (1..=2).contains(&t.trim().len()) && t.trim().chars().all(|c| c.is_ascii_digit()))
        .map(|(_, _, at, h)| (*at, *h))
        .take(MAX_OUTLINE_POINTS)
        .collect();
    let mut sheet_refs: Vec<(Vec2, f64)> =
        notes.iter().filter(|(_, t, _, _)| cadaddy_mepfix::sheet_facts::is_sheet_number(t.trim())).map(|(_, _, at, h)| (*at, *h)).collect();
    for e in ents.iter() {
        if let EntityKind::Insert(ins) = &e.kind {
            sheet_refs.extend(
                ins.attribs
                    .iter()
                    .take(4)
                    .filter(|a| cadaddy_mepfix::sheet_facts::is_sheet_number(a.text.value.trim()))
                    .map(|a| (a.text.insert.xy(), a.text.height)),
            );
        }
        if sheet_refs.len() >= MAX_OUTLINE_POINTS {
            break;
        }
    }
    let bubbles: Vec<Vec2> = sheet_refs
        .iter()
        .filter(|(at, h)| {
            let h = h.max(1e-6);
            digits.iter().any(|(d, dh)| (d.x - at.x).abs() <= 3.0 * h.max(*dh) && d.y > at.y && d.y - at.y <= 4.0 * h.max(*dh))
        })
        .map(|(at, _)| *at)
        .collect();

    // Step 3: for each chain, find the nearest pipe tag. If within reach, assign it as a pipe run.
    // Content-mode imports (no PDF-BLACK layers) mix pipe geometry with walls and annotation on
    // generic layers; use a tighter reach to avoid associating walls near pipe tags.
    let has_pen_layers = ents.iter().any(|e| e.common.layer.to_ascii_uppercase().starts_with("PDF-BLACK"));
    let reach = if has_pen_layers { 6.0 * upf } else { 2.0 * upf }; // 6 or 2 feet
    // 2 feet minimum on content mode; a twin-drawn pipe's middle is a pipe from its first length.
    let min_chain_len = if has_pen_layers || twin { 0.0 } else { 2.0 * upf };
    let mut systems_seen: BTreeMap<&str, bool> = BTreeMap::new();
    let mut runs = Vec::new();

    // A tag lettered along a line (on it, or in a break of it) names that line: no other run takes
    // it for its own, however near (a stacked pair of mains, each labelled on itself).
    // (Not an arrowhead's outline, which its leader's point lies on: the line it points at.)
    let hosts: Vec<Option<usize>> = {
        let paths: Vec<&[Vec2]> = all_chains
            .iter()
            .map(|(pts, hs)| if !hs.is_empty() && hs.iter().all(|h| head_handles.contains(h)) { &[] } else { pts.as_slice() })
            .collect();
        pipe_tags.iter().zip(&lettering).map(|(t, (h, _))| if outsized(*h) { None } else { label_host(t.line, *h, &paths) }).collect()
    };
    // The nearest tag within reach of a run, of the tags it may take.
    // `any`: also the tags lettered on other lines, by where each starts (a run with no tag
    // nearer, nor one it comes off: as it was read before the lines labels lie on were known).
    // (By where it starts, not a tag whose leader ends on a line of its own for a line running
    // along beside that one: the tag names the line it points at, not the main beside it, Q6948.)
    // Each such tag's way along its line where it points.
    let pointed: Vec<Option<Vec2>> = pipe_tags
        .iter()
        .zip(&hosts)
        .map(|(t, h)| {
            if t.line[0].dist(t.line[1]) > 1e-9 || notes.get(t.note).is_none_or(|n| n.2.dist(t.at) <= 1e-9) {
                return None;
            }
            let pts = &all_chains.get((*h)?)?.0;
            pts.windows(2).min_by(|a, b| seg_dist(t.at, a[0], a[1]).total_cmp(&seg_dist(t.at, b[0], b[1]))).and_then(|w| {
                let d = w[1] - w[0];
                let l = d.dot(d).sqrt();
                (l > 1e-12).then(|| d * (1.0 / l))
            })
        })
        .collect();
    let beside = |k: usize, ci: usize, pts: &[Vec2]| {
        let (Some(Some(u)), Some(t)) = (pointed.get(k), pipe_tags.get(k)) else { return false };
        hosts.get(k).copied().flatten() != Some(ci)
            && pts.windows(2).min_by(|a, b| seg_dist(t.at, a[0], a[1]).total_cmp(&seg_dist(t.at, b[0], b[1]))).is_some_and(|w| {
                let d = w[1] - w[0];
                let l = d.dot(d).sqrt();
                l > 1e-12 && (u.x * d.y - u.y * d.x).abs() / l <= LABEL_PARALLEL_SIN
            })
    };
    let near = |ci: usize, pts: &[Vec2], any: bool| {
        pipe_tags
            .iter()
            .enumerate()
            .filter(|(k, _)| if any { !beside(*k, ci, pts) } else { hosts.get(*k).copied().flatten().is_none_or(|h| h == ci) })
            .map(|(k, t)| {
                let line = if any { [t.at, t.at] } else { t.line };
                (k, pts.windows(2).filter_map(|w| Some(label_dist(line, *w.first()?, *w.get(1)?))).fold(f64::INFINITY, f64::min))
            })
            .filter(|(_, d)| *d < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    };
    // On a plan that draws its pipes as two lines, a run with no tag of its own takes the tag of
    // the run it comes off (a branch off a tagged main).
    let spread: Vec<Option<usize>> = if twin {
        let seed: Vec<Option<usize>> = all_chains.iter().enumerate().map(|(ci, (pts, _))| near(ci, pts, false)).collect();
        let paths: Vec<Vec<Vec2>> = all_chains.iter().map(|(pts, _)| pts.clone()).collect();
        twinline::spread(&paths, &seed, TEE_REACH_FT * upf)
    } else {
        Vec::new()
    };
    // Each run's own tag: the nearest within reach (of the runs long enough to be pipe).
    // Last of all, a run with neither: the nearest tag of any line.
    let own_tags: Vec<(Option<usize>, Option<usize>)> = all_chains
        .iter()
        .enumerate()
        .map(|(ci, (pts, _))| {
            if min_chain_len > 0.0 && pts.windows(2).map(|w| w[0].dist(w[1])).sum::<f64>() < min_chain_len {
                return (None, None);
            }
            match near(ci, pts, false) {
                Some(k) => (Some(k), None),
                None => (None, near(ci, pts, true)),
            }
        })
        .collect();
    // Tubes under a tag naming two systems: each its manifold's, else shared between the two.
    let paired = homerun::resolve_pairs(
        &all_chains.iter().map(|(pts, _)| pts.clone()).collect::<Vec<_>>(),
        &own_tags.iter().map(|(own, any)| own.or(*any)).collect::<Vec<_>>(),
        &pipe_tags.iter().map(|t| homerun::Tag { at: t.at, system: t.system, also: t.also }).collect::<Vec<_>>(),
        upf,
    );
    // The box of the plan's linework (a frame round it is no pipe: [`frames`]).
    let plan_box = points_box(all_chains.iter().flat_map(|(pts, _)| pts.iter().copied()));
    // Which run each chain became, and which tag gave it (a run of the plan's own system, untagged: none).
    let mut run_of: Vec<Option<usize>> = vec![None; all_chains.len()];
    let mut tag_of_run: Vec<Option<usize>> = Vec::new();
    // The lines left untyped (drawing units): see below.
    let mut untyped_ft = 0.0f64;
    // The long dash of the dash-dot kinds the legend types on this plan (their median), and
    // each line's longest piece: a line of no pieces longer than such a dash may be (a dash-dot
    // kind's long dash, [`linetypes::Rules::long_dash_max`] times it at most, Q6971) is a piece
    // of such a line cut short, not a line drawn solid.
    let typed_dash = {
        let mut d: Vec<f64> = (0..all_chains.len())
            .filter(|ci| dotted_kind(*ci) && pen_key(*ci).is_some_and(|(k, _)| legend_pen.contains_key(&k)))
            .filter_map(|ci| patterns.get(ci).map(|p| p.dash))
            .filter(|d| d.is_finite() && *d > 0.0)
            .collect();
        d.sort_by(f64::total_cmp);
        d.get(d.len() / 2).copied()
    };
    let piece_len: std::collections::HashMap<Handle, f64> = if typed_dash.is_some() {
        linework
            .iter()
            .map(|e| (e.handle, super::perceive::geometry::segments(&[*e]).iter().map(|g| g.a.dist(g.b)).filter(|l| l.is_finite()).sum::<f64>()))
            .collect()
    } else {
        std::collections::HashMap::new()
    };
    let piece_of_pattern = |ci: usize| {
        typed_dash.is_some_and(|dash| {
            all_chains
                .get(ci)
                .is_some_and(|(_, hs)| hs.iter().all(|h| piece_len.get(h).is_some_and(|l| *l <= linetypes::rules().long_dash_max * dash)))
        })
    };
    // Two passes: first the lines a tag names for certain (lettered on them, its leader at them,
    // their pen's) or the plan's own evidence does (pairs, the branches of mains drawn double,
    // its title), followed on past their tags; then a line only near a tag takes that tag, when
    // no tagged line was followed onto it (the main a vent's tag stands beside is the waste's).
    for pass in 0..2 {
        for (ci, ((pts, handles), width)) in all_chains.iter().zip(&widths).enumerate() {
            if pts.len() < 2 || run_of.get(ci).is_some_and(Option::is_some) {
                continue;
            }
            // Skip chains shorter than the minimum (filters out annotation/symbol segments on
            // content-mode imports where pipe and non-pipe geometry share generic layers).
            if min_chain_len > 0.0 {
                let chain_len: f64 = pts.windows(2).map(|w| w[0].dist(w[1])).sum();
                if chain_len < min_chain_len {
                    continue;
                }
            }
            let Some(first) = pts.first() else { continue };
            let Some(level) = level_at(&sp.levels, first.x, first.y) else { continue };
            if only.is_some_and(|o| !o.eq_ignore_ascii_case(&level.name)) {
                continue;
            }
            // Linework that comes back round on itself through a tagged area (a detail callout's box
            // and leader, the fixtures of a bath pair round their tag bubbles): an outline, not a pipe.
            if !bubbles.is_empty() && pts.iter().any(|p| bubbles.iter().any(|b| b.dist(*p) <= CALLOUT_REACH_FT * upf)) && is_outline(pts, upf) {
                continue;
            }

            // A small closed shape (a tag's oval, a fixture's or a unit's outline) is no pipe: a pipe
            // never comes back round to where it started.
            // Nor is the frame round the sheet or its view: a closed line round the whole plan.
            if small_loop(pts, upf)
                || frames(pts, &plan_box, upf)
                || table.get(ci).copied().unwrap_or(false)
                || walls.get(ci).copied().unwrap_or(false)
            {
                continue;
            }
            let segs: Vec<(Vec2, Vec2)> = pts
                .windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some((*a, *b)),
                    _ => None,
                })
                .collect();
            if segs.is_empty() {
                continue;
            }

            // The nearest pipe tag to this chain (one lettered on another line only when the chain
            // takes none from the run it comes off).
            let (own, any) = own_tags.get(ci).copied().unwrap_or((None, None));
            let spread_tag = spread.get(ci).copied().flatten();
            let tag_index = own.or(any.filter(|_| spread_tag.is_none()));
            let best_tag = tag_index.and_then(|k| pipe_tags.get(k));
            // Untagged: the tag of the run it comes off, else the plan's own system (a sanitary
            // plan's piping), else not a pipe.
            let pair = paired.get(ci).copied().flatten();
            // A tube from a manifold, tagged by the manifold's tag, is not the manifold's size.
            let own_tag = best_tag.filter(|t| t.also.is_some() || !pair.is_some_and(|(_, from)| from));
            let best_tag = best_tag.or_else(|| spread_tag.and_then(|k| pipe_tags.get(k)));
            // A line in a pen the plan's tags give a system is that system's, whatever tag lies
            // nearest it: a tag of another system not lettered on it (nor its leader ending on it) labels the
            // line beside (a vent's tag over the waste main it runs along). Its size: the nearest
            // tag of its own system within reach.
            let on_line = |k: usize| {
                hosts.get(k).copied().flatten() == Some(ci)
                    || pipe_tags.get(k).is_some_and(|t| t.line[0].dist(t.line[1]) <= 1e-9 && chain_dist(t.line, ci) <= LEADER_ON_FT * upf)
            };
            let pen_sys =
                chain_pen_system.get(ci).copied().flatten().filter(|ps| {
                    pair.is_none() && best_tag.is_some_and(|t| t.system != *ps && t.also != Some(*ps)) && !tag_index.is_some_and(on_line)
                });
            let (tag_index, best_tag, own_tag) = match pen_sys {
                Some(ps) => {
                    let k = pipe_tags
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.system == ps)
                        .map(|(k, t)| (k, chain_dist(t.line, ci)))
                        .filter(|(_, d)| *d < reach)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(k, _)| k);
                    (k, k.and_then(|k| pipe_tags.get(k)), k.and_then(|k| pipe_tags.get(k)))
                }
                None => (tag_index, best_tag, own_tag),
            };
            // (Only a plan that draws its pipes to scale says which of its untagged lines are pipes.)
            let Some(sys_code) = pen_sys.or(pair.map(|(s, _)| s)).or(best_tag.map(|t| t.system)).or(untagged.filter(|_| twin)) else { continue };
            // A line the legend types by its own line type is that service, whatever a size
            // printed alone near it says: the size's system is only that of the line it was read
            // on, perhaps the one beside (a hot water line beside the vent its `1.5"` names, Q6971).
            let own_key = pen_key(ci).map(|(k, _)| k);
            let legend_sys = own_key.as_ref().and_then(|k| legend_pen.get(k).copied());
            let sys_code = match legend_sys {
                Some(ls) if pen_sys.is_none() && pair.is_none() && tag_index.is_some_and(|k| k >= sized_from) => ls,
                _ => sys_code,
            };
            // A size whose system is only the legend's line type of the line it was read on types
            // no piece of another line cut short (at a valve, a tee: too short to show its type,
            // no piece of it longer than a dash-dot kind's dash): with no tag or line type of its
            // own, such a piece is left untyped and reported, never taken for its neighbour's
            // service (Q6971). A line drawn solid (a long piece) is read as before.
            if legend_sys.is_none()
                && pen_sys.is_none()
                && pair.is_none()
                && tag_index.and_then(|k| size_by_legend.get(&k)).is_some_and(|from| own_key.as_ref() != Some(from))
                && piece_of_pattern(ci)
            {
                if pass == 1 {
                    untyped_ft += segs.iter().map(|(a, b)| a.dist(*b)).filter(|l| l.is_finite()).sum::<f64>();
                }
                continue;
            }
            // (A line its pen names, with no tag of that system in reach: the size of the pipe
            // followed onto it, else its system's.)
            let loose = !twin
                && pair.is_none()
                && match pen_sys {
                    Some(_) => tag_index.is_none(),
                    None => tag_index.and_then(|k| pipe_tags.get(k)).is_some_and(|t| chain_dist(t.line, ci) > label_reach),
                };
            // (A dashed line takes only a tag lettered on it: its own letters name it. Short
            // pieces on average, as a dashed line's are: a long-dash line with a few short pieces
            // is still its pen's, Q6953.)
            if loose && patterns.get(ci).is_some_and(|p| p.short_pieces(DASH_MAX_FT * upf)) {
                continue;
            }
            if pass == 0 && loose {
                continue;
            }
            // The tag it was read from, when the run is that tag's system.
            let tag_index = tag_index.filter(|k| pipe_tags.get(*k).is_some_and(|t| t.system == sys_code));
            // A line its legend types by its own line type takes no size from a tag of another
            // service (one lettered on the line beside it, or whose leader ends on that line):
            // that tag sizes its own line. Its size: the nearest tag of its own service within
            // reach, else its service's (Q6981).
            let own_tag = match own_tag {
                Some(t) if legend_sys == Some(sys_code) && t.system != sys_code && t.also != Some(sys_code) => pipe_tags
                    .iter()
                    .filter(|o| o.system == sys_code)
                    .map(|o| (o, chain_dist(o.line, ci)))
                    .filter(|(_, d)| *d < reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(o, _)| o),
                o => o,
            };
            // Its own tag's size (a branch is not the size of the main whose tag it took).
            let tag_size = own_tag.and_then(|t| t.size_in);
            // A drainage line printed smaller than any drain is the other service its pen draws
            // (a condensate, an indirect waste), kept beside what was read (Q6872). Not below a
            // floor (its plan's title or its tag says so): no condensate runs there, and the
            // size check after the read types it by its line type, else as water (Q6953).
            let below_floor = title.below_floor || own_tag.is_some_and(|t| linetypes::below_floor_title(std::slice::from_ref(&t.text)));
            let drain_fix = tag_size.filter(|_| !below_floor).and_then(|z| least_drain_fix(sys_code, z));
            let sys_code = drain_fix.as_ref().map_or(sys_code, |(code, _)| *code);
            systems_seen.insert(sys_code, true);

            let (_, _, _, default_size, default_bottom) =
                PIPE_SYSTEMS.iter().find(|(_, code, ..)| *code == sys_code).copied().unwrap_or(("", sys_code, "", 2.0, 10.0));
            // A pipe drawn to scale is its size: its outside diameter, as wide as it is drawn.
            let drawn = width.and_then(|w| twinline::nominal_from_width(w / upf * 12.0));
            let size_in = tag_size.or(drawn).unwrap_or(default_size);
            let size_source = if tag_size.is_some() {
                "tag"
            } else if drawn.is_some() {
                "drawn width"
            } else {
                "default"
            };
            let section_ft = size_in / 12.0;

            // Check for height tags near this run.
            let mut heights: Vec<Option<f64>> = vec![None; segs.len()];
            for (_, t, at, _) in notes {
                let near = segs.iter().enumerate().map(|(i, (a, b))| (i, seg_dist(*at, *a, *b))).min_by(|x, y| x.1.total_cmp(&y.1));
                if let Some((i, dist)) = near.filter(|(_, dd)| *dd <= reach)
                    && heights.get(i).is_some_and(|h| h.is_none())
                    && let Some(h) = height_tag(t, section_ft)
                    && let Some(slot) = heights.get_mut(i)
                    && dist < reach
                {
                    *slot = Some(h);
                }
            }
            let has_height_tag = heights.iter().any(|h| h.is_some());
            // Fill gaps forward then back.
            let mut last = None;
            for b in heights.iter_mut() {
                match b {
                    Some(v) => last = Some(*v),
                    None => *b = last,
                }
            }
            let mut next = None;
            for b in heights.iter_mut().rev() {
                match b {
                    Some(v) => next = Some(*v),
                    None => *b = next,
                }
            }

            let round = |v: f64| (v * 9600.0).round() / 9600.0;
            runs.push(MepRun {
                system: sys_code.to_string(),
                level: level.name.clone(),
                points: pts.iter().map(|p| [p.x, p.y]).collect(),
                size_in: [size_in, 0.0],
                bottoms_ft: heights.into_iter().map(|b| round(b.unwrap_or(default_bottom))).collect(),
                objects: handles.iter().map(|h| h.hex()).collect(),
                id: String::new(),
                encased: false,
                size_source: size_source.to_string(),
                height_source: if has_height_tag { "tag" } else { "default" }.to_string(),
                reviewed: false,
                edited_by: String::new(),
                top_ft: None,
                source_sheet: String::new(),
                slope_in_per_ft: 0.0,
                made: Default::default(),
                basis: String::new(),
                corrections: drain_fix.map(|(_, c)| vec![c]).unwrap_or_default(),
                storey_points: Default::default(),
            });
            if let Some(slot) = run_of.get_mut(ci) {
                *slot = Some(runs.len() - 1);
            }
            tag_of_run.push(tag_index);
            if runs.len() >= MAX_RUNS {
                break;
            }
        }

        // Step 4 (Q6181): the drawn pipe past its tag's reach. Each tag's own line (the tagged
        // chain nearest it) is followed on along untagged linework of its pen.
        let followed = follow_tagged(
            ents,
            notes,
            &all_chains,
            &run_of,
            &tag_of_run,
            &pipe_tags
                .iter()
                .zip(&hosts)
                .map(|(t, h)| (t.at, format!("{} {}", t.system, t.size_in.map_or_else(String::new, |z| z.to_string())), h.filter(|_| !twin)))
                .collect::<Vec<_>>(),
            &runs,
            reach,
            upf,
            over_screen && !twin,
            &table,
            if legend_pen.is_empty() { &[] } else { &type_keys },
        );
        let fr = super::pipefollow::rules();
        let bridge = (fr.gap_ft + fr.join_in / 12.0) * upf;
        for (ci, ri, from) in followed {
            let (Some((pts, handles)), Some(seed), Some(tag)) =
                (all_chains.get(ci), runs.get(ri), tag_of_run.get(ri).copied().flatten().and_then(|t| pipe_tags.get(t)))
            else {
                continue;
            };
            if runs.len() >= MAX_RUNS {
                break;
            }
            let source = format!("followed from {}", tag.text.trim());
            let bottom = seed.bottoms_ft.first().copied().unwrap_or(0.0);
            let points = bridged(pts, from, bridge);
            let bottoms_ft = vec![bottom; points.len().saturating_sub(1).max(1)];
            runs.push(MepRun {
                system: seed.system.clone(),
                level: seed.level.clone(),
                points,
                size_in: seed.size_in,
                bottoms_ft,
                objects: handles.iter().map(|h| h.hex()).collect(),
                id: String::new(),
                encased: false,
                size_source: source.clone(),
                height_source: if seed.height_source == "tag" { source } else { seed.height_source.clone() },
                reviewed: false,
                edited_by: String::new(),
                top_ft: None,
                source_sheet: String::new(),
                slope_in_per_ft: seed.slope_in_per_ft,
                made: Default::default(),
                basis: String::new(),
                corrections: seed.corrections.clone(),
                storey_points: Default::default(),
            });
            tag_of_run.push(None);
            if let Some(slot) = run_of.get_mut(ci) {
                *slot = Some(runs.len() - 1);
            }
        }
    }

    // The runs of a pen the legend's line types gave a system say so; and a run too small for
    // the drainage it was read as is water (Q6891: a 3/4" line can't be sanitary), one too small
    // for a vent no vent (Q6963). The runs left with no service: not built, their length reported.
    let mut untyped: Vec<bool> = vec![false; runs.len()];
    {
        let mut chain_of: Vec<Option<usize>> = vec![None; runs.len()];
        for (ci, ri) in run_of.iter().enumerate() {
            if let Some(slot) = ri.and_then(|ri| chain_of.get_mut(ri)) {
                *slot = Some(ci);
            }
        }
        for (ri, r) in runs.iter_mut().enumerate() {
            let ci = chain_of.get(ri).copied().flatten();
            let key = ci.and_then(pen_key).map(|(k, _)| k);
            if let Some(why) = key.as_ref().and_then(|k| legend_why.get(k))
                && key.as_ref().and_then(|k| legend_pen.get(k)).is_some_and(|s| *s == r.system)
                && r.basis.is_empty()
            {
                r.basis = format!("{LEGEND_BASIS}: {why}");
            }
            let labelled = !matches!(r.size_source.as_str(), "default" | "drawn width");
            let tag_text = tag_of_run.get(ri).copied().flatten().and_then(|k| pipe_tags.get(k)).map(|t| t.text.clone()).unwrap_or_default();
            let below = title.below_floor || linetypes::below_floor_title(&[tag_text]);
            // A vent sized smaller than any vent is no vent (Q6963): typed by its line type, else
            // by the nearest tag of a service that size allows, else left untyped.
            if labelled {
                let first = ci.and_then(|ci| all_chains.get(ci)).and_then(|(_, hs)| hs.first()).and_then(|h| by_handle.get(h));
                let by_type = ci
                    .and_then(|ci| patterns.get(ci).copied())
                    .and_then(|p| linetypes::legend_system(&line_types, p, first.and_then(|e| linetypes::weight(e)), None, &[r.size_in[0]]))
                    .map(|(c, _)| c);
                let tags: Vec<(f64, &'static str, &str)> = match ci {
                    Some(ci) => pipe_tags
                        .iter()
                        .map(|t| (chain_dist(t.line, ci), t))
                        .filter(|(d, _)| *d < reach)
                        .flat_map(|(d, t)| std::iter::once(t.system).chain(t.also).map(move |sy| (d, sy, t.text.as_str())))
                        .collect(),
                    None => Vec::new(),
                };
                match least_vent_fix(&r.system, r.size_in[0], below, by_type, &tags) {
                    Some(VentFix::Typed(to, c)) => {
                        r.corrections.push(c);
                        r.system = to.to_string();
                        systems_seen.insert(to, true);
                        continue;
                    }
                    Some(VentFix::Untyped) => {
                        if let Some(slot) = untyped.get_mut(ri) {
                            *slot = true;
                        }
                        continue;
                    }
                    None => {}
                }
            }
            let Some((min, rule)) = linetypes::min_size(&r.system, below).filter(|(m, _)| labelled && r.size_in[0] > 0.0 && r.size_in[0] < *m - 1e-9)
            else {
                continue;
            };
            let water = linetypes::rules().families.iter().find(|f| f.name == "water");
            let first = ci.and_then(|ci| all_chains.get(ci)).and_then(|(_, hs)| hs.first()).and_then(|h| by_handle.get(h));
            let by_type = ci
                .and_then(|ci| patterns.get(ci).copied())
                .and_then(|p| linetypes::legend_system(&line_types, p, first.and_then(|e| linetypes::weight(e)), water, &[r.size_in[0]]));
            let typed = by_type.is_some();
            let Some(to) = by_type.map(|(c, _)| c).or_else(|| system_code(&linetypes::rules().small_drain_water.system)) else { continue };
            let size = super::printmep::size_label(r.size_in[0]);
            r.corrections.push(cadaddy_walk3d::RunCorrection {
                key: key::SYSTEM.into(),
                design: r.system.clone(),
                corrected: to.to_string(),
                reason: format!(
                    "a {size} line can't be {}: {} is at least {}{}; typed {to} by {}",
                    r.system,
                    r.system,
                    super::printmep::size_label(min),
                    if below { " below a floor" } else { "" },
                    if typed { "its line type in the legend" } else { "the usual service of that size" }
                ),
                rule: rule.to_string(),
            });
            r.system = to.to_string();
            systems_seen.insert(to, true);
        }
    }

    let undersized_ft: f64 = runs
        .iter()
        .zip(&untyped)
        .filter(|(_, u)| **u)
        .map(|(r, _)| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf)
        .sum();
    {
        let mut k = 0;
        runs.retain(|_| {
            k += 1;
            !untyped.get(k - 1).copied().unwrap_or(false)
        });
    }
    // A run that turns one way only round three sides of a small box, meeting no other pipe at
    // either end, is a shape's outline under a tag (a tub's or a box's edges), not a pipe.
    let ends_free = |i: usize, r: &MepRun| {
        let reach = TEE_REACH_FT * upf;
        [r.points.first(), r.points.last()].into_iter().flatten().all(|e| {
            let e = Vec2::new(e[0], e[1]);
            !runs
                .iter()
                .enumerate()
                .any(|(j, o)| j != i && o.points.windows(2).any(|w| seg_dist(e, Vec2::new(w[0][0], w[0][1]), Vec2::new(w[1][0], w[1][1])) <= reach))
        })
    };
    let lone: Vec<bool> = runs.iter().enumerate().map(|(i, r)| open_box(&r.points, upf) && ends_free(i, r)).collect();
    let mut k = 0;
    runs.retain(|_| {
        k += 1;
        !lone.get(k - 1).copied().unwrap_or(false)
    });

    // Build system entries for the seen codes.
    let systems: Vec<MepSystem> = systems_seen
        .keys()
        .map(|code| {
            let (_, _, _name, size, bottom) = PIPE_SYSTEMS.iter().find(|(_, c, ..)| c == code).copied().unwrap_or(("", code, code, 2.0, 10.0));
            MepSystem {
                name: code.to_string(),
                layer: format!("P-{code}"),
                kind: MepKind::Pipe,
                size_in: [size, 0.0],
                bottom_ft: bottom,
                show: true,
                duct_type: None,
                color_index: pipe_system_color(code),
            }
        })
        .collect();

    // The plan's self-check (over a screened background): its pipe lies on its pipe pen, and is
    // no longer than that pen draws; else it was read off the background, and nothing is built
    // from it. (A plan with no dark pen over its screen is drawn all in its grey: no check.)
    // Both kinds of line left untyped: a vent sized smaller than any vent (Q6963) and a piece
    // of a line typed by its line type, cut short (Q6971).
    let marks = Marks { untyped_ft: undersized_ft + untyped_ft / upf, ..unmarked.marks };
    if over_screen && !dark.is_empty() {
        let pen: Vec<Vec<Vec2>> = join_dashes(chains(&dark), &dash_pen, upf, &breaks, false).0.into_iter().map(|(pts, _)| pts).collect();
        let check = PenCheck::of(&runs, &pen, upf);
        if !check.kept {
            return (Vec::new(), Vec::new(), marks, Some(check));
        }
        return (systems, runs, marks, Some(check));
    }
    (systems, runs, marks, None)
}

/// The start of the basis of a run whose system its line type gave by the piping legend.
pub(crate) const LEGEND_BASIS: &str = "system from the plan's line type";

/// A pen is typed by the legend's line types when at least this many sizes are lettered on its
/// lines (the plan draws pipe in it).
const LEGEND_MIN_SIZES: usize = 2;

/// On a waste and vent plan, the key ([`read_pipes_from_tags`]'s pen key) of its heavy long-dash
/// line beside a thinner, shorter dashed one: the waste below the slab (the other the vent).
fn heavy_long_dash(
    chains: &[(Vec<Vec2>, Vec<Handle>)],
    patterns: &[linetypes::Pattern],
    pen_key: &dyn Fn(usize) -> Option<(String, bool)>,
    by_handle: &std::collections::HashMap<Handle, &Entity>,
) -> Option<String> {
    let mut seen: BTreeMap<String, (f64, u16)> = BTreeMap::new();
    for (ci, (_, hs)) in chains.iter().enumerate() {
        let Some(p) = patterns.get(ci).filter(|p| p.kind == linetypes::Kind::Dashed && p.dash > 0.0) else { continue };
        let Some(e) = hs.first().and_then(|h| by_handle.get(h)) else { continue };
        if screened(&e.common.color) {
            continue;
        }
        let Some((k, _)) = pen_key(ci) else { continue };
        let w = linetypes::weight(e).unwrap_or(0);
        seen.entry(k).or_insert((p.dash, w));
    }
    if seen.len() < 2 {
        return None;
    }
    let (k, (dash, w)) = seen.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0))?;
    let others = seen.iter().filter(|(o, _)| *o != k);
    let ratio = linetypes::rules().cluster_ratio;
    others.clone().all(|(_, (d, ow))| *dash >= ratio * d && w > ow).then(|| k.clone())
}

/// Detect if the drawing is at paper scale (a PDF import) and return the effective
/// units_per_foot. Paper-scale drawings have small extents (typically 36"–48" wide).
/// At 1/8" = 1' scale, units_per_foot ≈ 0.125.
fn detect_paper_upf(d: &Drawing, default_upf: f64) -> f64 {
    let ext = d.extents(&Space::Model);
    let w = ext.max.x - ext.min.x;
    let h = ext.max.y - ext.min.y;
    let diag = (w * w + h * h).sqrt();
    // Paper-scale: typical sheet is 36"×24" to 48"×36", diagonal ≈ 43–60".
    // Real-scale DWG: hundreds to thousands of units.
    if diag < 80.0 && diag > 10.0 {
        // This is a paper-scale drawing. The most common plumbing plan scales:
        // 1/8" = 1' → 0.125 model inches per foot → building is diag/0.125 feet
        // 1/4" = 1' → 0.25 model inches per foot
        // Estimate using 1/8" = 1' as the most common scale for plumbing.
        0.125
    } else {
        default_upf
    }
}

/// ACI colour per pipe system code (matches the trade colour table).
fn pipe_system_color(code: &str) -> i16 {
    match code {
        "CW" => 5,   // blue
        "HW" => 1,   // red
        "HWR" => 14, // dark red
        "SAN" => 30, // orange
        "V" => 3,    // green
        "G" => 50,   // yellow
        "FP" => 6,   // magenta
        "ST" => 150, // purple
        "CHW" => 4,  // cyan
        "CHWR" => 140,
        "FLUE" => 8, // grey
        "CA" => 9,   // light grey
        _ => 7,      // white
    }
}

fn run_read(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "mep.read")?;
    let only = str_param(p, key::LEVEL).map(str::to_string);
    if let Some(l) = only.as_deref().filter(|l| sp.level(l).is_none()) {
        return Err(bad("mep.read", format!("there is no level named {l}")));
    }
    let (systems, mut runs) = read(s, &sp, only.as_deref())?;
    let apply = bool_or(p, "apply", false);
    let out = json!({
        "systems": serde_json::to_value(&systems).unwrap_or(Value::Null),
        "runs": serde_json::to_value(&runs).unwrap_or(Value::Null),
        "applied": apply,
    });
    if apply {
        // For PDF-imported drawings at paper scale, correct the spec's units_per_foot so
        // that `mep.qty` computes real pipe lengths (not paper-inch lengths).
        if let Ok(d) = s.doc() {
            let corrected = detect_paper_upf(d, sp.units_per_foot);
            if corrected < sp.units_per_foot {
                sp.units_per_foot = corrected;
            }
        }
        if sp.mep.systems.is_empty() {
            sp.mep.systems = systems;
        }
        let levels: Vec<String> = match &only {
            Some(l) => vec![l.clone()],
            None => sp.levels.iter().map(|l| l.name.clone()).collect(),
        };
        // Collect override/reviewed state from runs being replaced, keyed by source objects.
        struct Preserved {
            size_in: [f64; 2],
            size_source: String,
            bottoms_ft: Vec<f64>,
            height_source: String,
            reviewed: bool,
            edited_by: String,
            id: String,
        }
        let preserved: Vec<(Vec<String>, Preserved)> = sp
            .mep
            .runs
            .iter()
            .filter(|r| levels.iter().any(|l| l.eq_ignore_ascii_case(&r.level)))
            .filter(|r| r.size_source == "override" || r.height_source == "override" || r.reviewed)
            .map(|r| {
                (
                    r.objects.clone(),
                    Preserved {
                        size_in: r.size_in,
                        size_source: r.size_source.clone(),
                        bottoms_ft: r.bottoms_ft.clone(),
                        height_source: r.height_source.clone(),
                        reviewed: r.reviewed,
                        edited_by: r.edited_by.clone(),
                        id: r.id.clone(),
                    },
                )
            })
            .collect();
        sp.mep.runs.retain(|r| !levels.iter().any(|l| l.eq_ignore_ascii_case(&r.level)));
        // Carry overrides forward to matching new runs (same source objects).
        for r in &mut runs {
            if let Some((_, p)) = preserved.iter().find(|(objs, _)| !r.objects.is_empty() && !objs.is_empty() && *objs == r.objects) {
                if p.size_source == "override" {
                    r.size_in = p.size_in;
                    r.size_source = "override".to_string();
                }
                if p.height_source == "override" {
                    r.bottoms_ft.clone_from(&p.bottoms_ft);
                    r.height_source = "override".to_string();
                }
                r.reviewed = p.reviewed;
                r.edited_by.clone_from(&p.edited_by);
                if !p.id.is_empty() {
                    r.id.clone_from(&p.id);
                }
            }
        }
        sp.mep.runs.extend(runs);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        // Re-apply resolved review decisions so that cited answers survive the re-read.
        super::agentready::reapply_decisions(s);
    }
    Ok(out)
}

// ---------------- list and edit for the review palette ----------------

/// An item in the MEP review list: one run, with the confidence and source of its size and
/// height, and whether it has been reviewed.  `id` is the run's stable id (`R1`, `R2`…).
fn item_json(r: &MepRun, sy: Option<&MepSystem>, sp: &BuildingSpec) -> Value {
    let segments = r.points.len().saturating_sub(1);
    let size_source = if r.size_source.is_empty() { "default" } else { r.size_source.as_str() };
    let height_source = if r.height_source.is_empty() { "default" } else { r.height_source.as_str() };
    let confidence = match (size_source != "default", height_source != "default") {
        (true, true) => "high",
        (true, false) | (false, true) => "medium",
        (false, false) => "low",
    };
    let kind = sy.map_or("unknown", |s| match s.kind {
        MepKind::Duct => "duct",
        MepKind::Pipe => "pipe",
        MepKind::Conduit => "conduit",
        MepKind::Tray => "tray",
        MepKind::Cable => "cable",
    });
    let level_elev = sp.level(&r.level).map_or(0.0, |l| l.elevation_ft);
    let mut v = json!({
        "id": r.id,
        key::SYSTEM: r.system,
        key::LEVEL: r.level,
        key::KIND: kind,
        "segments": segments,
        "size_in": r.size_in,
        "bottoms_ft": r.bottoms_ft,
        "objects": &r.objects,
        key::CONFIDENCE: confidence,
        "size_source": size_source,
        "height_source": height_source,
        "reviewed": r.reviewed,
        "edited_by": &r.edited_by,
        "level_elevation_ft": level_elev,
    });
    // What an edit changed: the documents' value beside the value installed, and why.
    if !r.corrections.is_empty() {
        v["corrections"] = serde_json::to_value(&r.corrections).unwrap_or(Value::Null);
    }
    v
}

fn run_list(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "mep.list")?;
    // Ensure every run has a stable id (assigned once, persisted).
    let mut id_n = sp.mep.runs.iter().filter_map(|r| r.id.strip_prefix('R').and_then(|s| s.parse::<usize>().ok())).max().unwrap_or(0);
    let mut assigned_ids = false;
    for r in &mut sp.mep.runs {
        if r.id.is_empty() {
            id_n += 1;
            r.id = format!("R{id_n}");
            assigned_ids = true;
        }
        // Migrate legacy "reviewed" sentinel from objects list to the bool field.
        if r.objects.last().is_some_and(|o| o == "reviewed") {
            r.objects.retain(|o| o != "reviewed");
            r.reviewed = true;
            assigned_ids = true; // need to persist
        }
    }
    if assigned_ids {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // Listed as the builds lay them: the spec's MEP edits applied (a moved run, an approved clash
    // fix: Q6381), the documents' values in each run's corrections.
    let _ = super::mepedit::apply(&mut sp);

    let only_level = str_param(p, key::LEVEL).map(str::to_string);
    let only_system = str_param(p, key::SYSTEM).map(str::to_string);
    let guessed_only = bool_or(p, "guessed_only", false);

    // Collect matching runs as (system, level, id, index) for sorting.
    let mut matching: Vec<(usize, &str, &str, &str)> = Vec::new();
    for (i, r) in sp.mep.runs.iter().enumerate() {
        if only_level.as_deref().is_some_and(|l| !l.eq_ignore_ascii_case(&r.level)) {
            continue;
        }
        if only_system.as_deref().is_some_and(|s| !s.eq_ignore_ascii_case(&r.system)) {
            continue;
        }
        let src = if r.size_source.is_empty() { "default" } else { r.size_source.as_str() };
        let hsrc = if r.height_source.is_empty() { "default" } else { r.height_source.as_str() };
        if guessed_only && (src != "default" || hsrc != "default") {
            continue;
        }
        matching.push((i, &r.system, &r.level, &r.id));
    }
    // Sort by (system, level, id) for stable grouping.
    matching.sort_by(|a, b| a.1.cmp(b.1).then_with(|| a.2.cmp(b.2)).then_with(|| a.3.cmp(b.3)));

    let total = matching.len();

    // Paging: cursor (0-based offset) and limit (default 50, cap 200).
    let cursor = p.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = p.get("limit").and_then(Value::as_u64).map(|l| (l as usize).min(200)).unwrap_or(50);
    let page = &matching[cursor.min(matching.len())..];
    let page_len = page.len().min(limit);
    let page = &page[..page_len];
    let next_cursor = if cursor + page_len < total { Some(cursor + page_len) } else { None };

    let items: Vec<Value> = page
        .iter()
        .filter_map(|(i, ..)| {
            let r = sp.mep.runs.get(*i)?;
            let sy = sp.mep.systems.iter().find(|s| s.name == r.system);
            Some(item_json(r, sy, &sp))
        })
        .collect();

    let systems = serde_json::to_value(&sp.mep.systems).unwrap_or(Value::Null);
    let mut result = json!({ "items": items, "systems": systems, "total": total });
    if let Some(nc) = next_cursor {
        result["next_cursor"] = json!(nc);
    }
    Ok(result)
}

/// How far under its floor an edited run may sit (under the slab), feet.
const MAX_UNDER_FLOOR_FT: f64 = 10.0;
/// How high over its floor an edited run may be at least (the building's top when it is higher), feet.
const MAX_EDIT_STOREY_FT: f64 = 100.0;
/// The largest duct or pipe an edit may give, inches.
const MAX_EDIT_SIZE_IN: f64 = 240.0;

fn run_edit(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "mep.edit")?;
    let id_str = str_param(p, "id")
        .or_else(|| p.get("id").and_then(Value::as_u64).map(|_| ""))
        .ok_or_else(|| bad("mep.edit", "id is required (the run's stable id, e.g. \"R1\")"))?;
    if id_str.is_empty() {
        return Err(bad("mep.edit", "id must be a string run id (e.g. \"R1\"), not an index"));
    }

    // Validate system name before mutating.
    let new_system = str_param(p, key::SYSTEM).map(str::to_string);
    if let Some(sys) = &new_system
        && !sp.mep.systems.iter().any(|s| s.name.eq_ignore_ascii_case(sys))
    {
        return Err(bad("mep.edit", format!("unknown system {sys}")));
    }

    // A height in its storey and a real size, or refused (not stored as an override: a conduit
    // 50' under its floor, or a billion feet up).
    {
        let run = sp.mep.runs.iter().find(|r| r.id == id_str).ok_or_else(|| bad("mep.edit", format!("no run with id {id_str}")))?;
        // Up to the top of the building above this floor, and never under 100' (a double-height
        // space, or storey heights set short, doesn't refuse a real height; a billion feet is).
        let floor = sp.level(&run.level).map(|l| l.elevation_ft).filter(|e| e.is_finite());
        let top = sp.levels.iter().map(|l| l.elevation_ft + l.height_ft).filter(|t| t.is_finite()).fold(f64::NEG_INFINITY, f64::max);
        let storey = floor.filter(|_| top.is_finite()).map_or(MAX_EDIT_STOREY_FT, |f| (top - f).max(MAX_EDIT_STOREY_FT));
        if let Some(v) = p.get("bottom_ft").filter(|v| !v.is_null()) {
            let b = v.as_f64().filter(|b| b.is_finite()).ok_or_else(|| bad("mep.edit", "`bottom_ft` must be a number of feet"))?;
            if !(-MAX_UNDER_FLOOR_FT..=storey).contains(&b) {
                return Err(bad(
                    "mep.edit",
                    format!(
                        "`bottom_ft` is feet above {}'s floor: from -{MAX_UNDER_FLOOR_FT} (under the slab) to {storey} (the building's top, or 100'), not {b}",
                        run.level
                    ),
                ));
            }
        }
        if let Some(v) = p.get("size_in").filter(|v| !v.is_null()) {
            // [width, height], or a pipe's [diameter] / [diameter, 0].
            let inches = |x: &Value| x.as_f64().filter(|x| x.is_finite() && (0.0..=MAX_EDIT_SIZE_IN).contains(x));
            let ok = v.as_array().is_some_and(|a| {
                (1..=2).contains(&a.len()) && a.iter().all(|x| inches(x).is_some()) && a.first().and_then(inches).is_some_and(|w| w > 0.0)
            });
            if !ok {
                return Err(bad(
                    "mep.edit",
                    format!("`size_in` is [width, height] or [diameter] in inches: the first above 0, each at most {MAX_EDIT_SIZE_IN}"),
                ));
            }
        }
        for key in ["reviewed", "rebuild"] {
            bool_param("mep.edit", p, key)?;
        }
    }

    let edited_by = str_param(p, "edited_by").unwrap_or("agent").to_string();

    // Apply mutations: find run by stable id.
    {
        let run = sp.mep.runs.iter_mut().find(|r| r.id == id_str).ok_or_else(|| bad("mep.edit", format!("no run with id {id_str}")))?;
        if let Some(sys) = &new_system {
            run.system = sys.clone();
        }
        if let Some(sz) = p.get("size_in").and_then(Value::as_array) {
            let w = sz.first().and_then(Value::as_f64).unwrap_or(0.0);
            let h = sz.get(1).and_then(Value::as_f64).unwrap_or(0.0);
            if w > 0.0 {
                run.size_in = [w, h];
                run.size_source = "override".to_string();
                run.edited_by.clone_from(&edited_by);
            }
        }
        if let Some(b) = p.get("bottom_ft").and_then(Value::as_f64).filter(|v| v.is_finite()) {
            run.bottoms_ft.fill(b);
            run.height_source = "override".to_string();
            run.edited_by.clone_from(&edited_by);
        }
        if let Some(reviewed) = p.get("reviewed").and_then(Value::as_bool) {
            run.reviewed = reviewed;
        }
    }

    // Build the item JSON from the (now immutable) spec.
    let run = sp.mep.runs.iter().find(|r| r.id == id_str).ok_or_else(|| bad("mep.edit", format!("no run with id {id_str}")))?;
    let sy = sp.mep.systems.iter().find(|sy| sy.name == run.system);
    let item = item_json(run, sy, &sp);

    let do_rebuild = bool_or(p, "rebuild", false);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();

    if do_rebuild {
        match s.execute("model.build", &json!({})) {
            Ok(_) => Ok(json!({ "item": item, "rebuilt": true })),
            Err(e) => Ok(json!({ "item": item, "rebuilt": false, "rebuild_error": format!("{e}") })),
        }
    } else {
        Ok(json!({ "item": item }))
    }
}

// ---------------- in 3D ----------------

/// What kind of piece of a run it is: a straight segment, or a fitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FittingKind {
    Segment,
    Elbow,
    Drop,
    /// Where a run meets another's side, or three runs meet end to end.
    Tee,
    /// Four or more runs at one point.
    Cross,
    /// A change of size between two runs meeting end to end (rectangular on either side).
    Transition,
    /// A change of size between two round runs.
    Reducer,
}

/// A run's pieces, sheet units: straight segments and fittings, each `(a, b, z0)` along the
/// plan with its bottom (risers: a == b, with `z1`).
#[derive(Clone, Copy, Debug)]
struct Piece {
    a: Vec2,
    b: Vec2,
    z0: f64,
    z1: f64,
    /// A segment's fall from `a` to `b` (drawing units): a gravity drain's slope (Q6760).
    fall: f64,
    kind: FittingKind,
    /// The size, inches `[w, h]`.
    size_a: [f64; 2],
    /// For elbows: the incoming and outgoing directions (unit vectors) at the turn; drops: the
    /// direction the duct comes in.
    dir_in: Vec2,
    dir_out: Vec2,
}

impl Piece {
    fn segment(a: Vec2, b: Vec2, z0: f64, z1: f64, size: [f64; 2]) -> Self {
        let d = if a.dist(b) > 1e-9 { (b - a) * (1.0 / a.dist(b)) } else { Vec2::new(1.0, 0.0) };
        Piece { a, b, z0, z1, fall: 0.0, kind: FittingKind::Segment, size_a: size, dir_in: d, dir_out: d }
    }
    /// The segment falling `fall` (drawing units) from `a` to `b`.
    fn falling(mut self, fall: f64) -> Self {
        self.fall = if fall.is_finite() { fall.max(0.0) } else { 0.0 };
        self
    }
    fn fitting(center: Vec2, z0: f64, z1: f64, kind: FittingKind, size: [f64; 2], dir_in: Vec2, dir_out: Vec2) -> Self {
        Piece { a: center, b: center, z0, z1, fall: 0.0, kind, size_a: size, dir_in, dir_out }
    }
    fn is_fitting(&self) -> bool {
        self.kind != FittingKind::Segment
    }
    fn is_round(&self) -> bool {
        self.size_a[1] <= 0.0
    }
}

/// The depth of a section, inches: a rectangle's height, a round one's diameter.
fn depth_in(size: [f64; 2]) -> f64 {
    if size[1] > 0.0 { size[1] } else { size[0] }
}

/// A unit vector from `a` to `b`, if they differ.
fn unit(a: Vec2, b: Vec2) -> Option<Vec2> {
    let l = a.dist(b);
    (l > 1e-9).then(|| (b - a) * (1.0 / l))
}

/// Turning enough to be an elbow (about 5° or more).
fn turns(u: Vec2, v: Vec2) -> bool {
    u.cross(v).abs() > 0.09 || u.dot(v) < 0.0
}

/// The run as pieces: its segments, and at each corner a fitting the size of the section: an
/// elbow where it turns in plan, a drop where its height changes by 1/16" or more (a zero-length segment is a
/// vertical one: a riser between the heights around it). No elbow at `skip` (a tee is there).
/// Returns `(pieces, counts)`.
/// A built piece's tags with its elevation (Q6592): its body's bottom above its level's floor
/// `floor` (and its top, `vertical` for a riser or a stub), measured off its own mesh as it is
/// built, so every rebuild writes it again.
fn with_elevation(x: Vec<RawTag>, m: &Mesh, floor: f64, upf: f64, vertical: bool, run: Option<&MepRun>) -> Vec<RawTag> {
    let Some((z0, z1)) = super::mepatoms::build::z_range(m) else { return x };
    // Where its height came from: its run's height source (a default stays a default, never a
    // reading, as `bim.props.fill` says it), else computed.
    let src = run.map_or_else(cadaddy_doc::props::Source::computed, |r| super::propfill::source_said(&r.height_source, &r.source_sheet));
    let found = super::mepatoms::build::elevation_props(z0, z1, floor, upf, vertical, &src);
    if found.is_empty() {
        return x;
    }
    let mut ps = cadaddy_doc::props::read(&x);
    for (key, p) in found {
        ps.set(key, p);
    }
    cadaddy_doc::props::write(&x, &ps)
}

/// A sloped drain's piece (Q6760): its fall per foot and its inverts where it starts (upstream)
/// and ends (feet above its level's floor), from its run, so the field sees how it falls.
fn with_fall(x: Vec<RawTag>, run: &MepRun, upf: f64) -> Vec<RawTag> {
    use super::propfill::WithNote;
    let s = run.slope_in_per_ft;
    if !(s.is_finite() && s > 0.0) || run.top_ft.is_some() || run.points.len() < 2 || super::plumbing::bottoms_carry_fall(run) {
        return x;
    }
    let k = run.points.len() - 2;
    let l = match (run.points.get(k), run.points.get(k + 1)) {
        (Some(a), Some(b)) => (b[0] - a[0]).hypot(b[1] - a[1]),
        _ => 0.0,
    };
    let start = run.bottoms_ft.first().copied().unwrap_or(0.0);
    let end = run.bottoms_ft.get(k).or(run.bottoms_ft.last()).copied().unwrap_or(start) - super::plumbing::segment_fall_ft(run, l, upf);
    if !(start.is_finite() && end.is_finite()) {
        return x;
    }
    let src = super::propfill::source_said(&run.height_source, &run.source_sheet);
    let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
    let mut ps = cadaddy_doc::props::read(&x);
    ps.set("slope", cadaddy_doc::props::Prop::new(s, src.clone()).with_unit("in/ft").with_note("falls toward its outlet"));
    ps.set("invert_start", cadaddy_doc::props::Prop::new(r3(start), src.clone()).with_unit("ft").with_note("upstream invert, above the level"));
    ps.set("invert_end", cadaddy_doc::props::Prop::new(r3(end), src).with_unit("ft").with_note("downstream invert, above the level"));
    cadaddy_doc::props::write(&x, &ps)
}

/// A drainage pipe's invert on its built segment (Q6761): `invert` the inside bottom of the bore
/// at its upstream end, `invert_end` at its downstream end where that is lower, feet above its
/// level's floor, where its height came from. A run's bottom is its bore's bottom, so a printed
/// invert (`IE`, `INV`) is the run's bottom as printed and the pipe's centreline is the invert
/// plus half the bore, never the invert itself. A pressure pipe has no invert.
fn with_invert(x: Vec<RawTag>, r: &MepRun) -> Vec<RawTag> {
    let drainage =
        r.slope_in_per_ft > 0.0 || super::ugplan::is_drainage(&r.system) || r.system.rsplit('-').next().is_some_and(super::ugplan::is_drainage);
    let (Some(first), Some(last)) = (r.bottoms_ft.first().copied(), r.bottoms_ft.last().copied()) else { return x };
    if !drainage || r.top_ft.is_some() || !first.is_finite() || !last.is_finite() {
        return x;
    }
    use super::propfill::WithNote;
    let src = super::propfill::source_said(&r.height_source, &r.source_sheet);
    let ft = |v: f64| (v * 100.0).round() / 100.0;
    let mut ps = cadaddy_doc::props::read(&x);
    ps.set(
        "invert",
        cadaddy_doc::props::Prop::new(ft(first), src.clone())
            .with_unit("ft")
            .with_note("inside bottom of the bore at its upstream end; its centreline the invert plus half its bore"),
    );
    if ft(last) < ft(first) {
        ps.set(
            "invert_end",
            cadaddy_doc::props::Prop::new(ft(last), src).with_unit("ft").with_note("inside bottom of the bore at its downstream end"),
        );
    }
    cadaddy_doc::props::write(&x, &ps)
}
fn pieces(run: &MepRun, base_z: f64, upf: f64, skip: &[Vec2]) -> (Vec<Piece>, PieceCounts) {
    let h = depth_in(run.size_in) / 12.0 * upf;
    let pts: Vec<Vec2> = run.points.iter().take(MAX_SEGS).map(|p| Vec2::new(p[0], p[1])).collect();
    let nseg = pts.len().saturating_sub(1);
    let bottom = |i: usize| base_z + run.bottoms_ft.get(i).copied().unwrap_or(0.0) * upf;
    let at = |i: usize| pts.get(i).copied().unwrap_or(Vec2::ZERO);
    let dir = |i: usize| unit(at(i), at(i + 1));
    // A gravity drain's segment falls along it (Q6760): its end that much under its start.
    let fall = |i: usize| super::plumbing::segment_fall_ft(run, at(i).dist(at(i + 1)), upf) * upf;
    let end = |i: usize| bottom(i) - fall(i);
    let skipped = |p: Vec2| skip.iter().any(|q| q.dist(p) <= 1e-6 * upf.max(1.0));
    let mut out = Vec::new();
    let mut counts = PieceCounts::default();
    for i in 0..nseg {
        if dir(i).is_some() {
            let z = bottom(i);
            out.push(Piece::segment(at(i), at(i + 1), z, z + h, run.size_in).falling(fall(i)));
        }
    }
    let mut corner = |out: &mut Vec<Piece>, p: Vec2, zs: &[f64], din: Option<Vec2>, dout: Option<Vec2>| {
        let lo = zs.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let (u, v) = match (din, dout) {
            (Some(u), Some(v)) => (u, v),
            (Some(u), None) => (u, u),
            (None, Some(v)) => (v, v),
            (None, None) => (Vec2::X, Vec2::X),
        };
        // Under a sixteenth of an inch is the same height (the numbers' rounding).
        if hi - lo > upf / 192.0 {
            counts.drops += 1;
            out.push(Piece::fitting(p, lo, hi + h, FittingKind::Drop, run.size_in, u, v));
        } else if din.is_some() && dout.is_some() && turns(u, v) && !skipped(p) {
            counts.elbows += 1;
            out.push(Piece::fitting(p, lo, lo + h, FittingKind::Elbow, run.size_in, u, v));
        }
    };
    let mut i = 0;
    while i < nseg {
        if dir(i).is_none() {
            // Vertical: the zero-length segments i..j, between the segments around them.
            let mut j = i;
            while j < nseg && dir(j).is_none() {
                j += 1;
            }
            let mut zs: Vec<f64> = (i..j).map(bottom).collect();
            let before = i.checked_sub(1);
            let after = (j < nseg).then_some(j);
            zs.extend(before.map(end));
            zs.extend(after.map(bottom));
            corner(&mut out, at(i), &zs, before.and_then(dir), after.and_then(dir));
            i = j;
            continue;
        }
        if i + 1 < nseg && dir(i + 1).is_some() {
            corner(&mut out, at(i + 1), &[end(i), bottom(i + 1)], dir(i), dir(i + 1));
        }
        i += 1;
    }
    (out, counts)
}

#[derive(Clone, Copy, Debug, Default)]
struct PieceCounts {
    elbows: usize,
    drops: usize,
}

// ---- where runs meet ----

/// One end of a run where it joins others: its plan point, height span (sheet units), size and
/// the direction into the run (none for a vertical end).
#[derive(Clone, Copy, Debug)]
struct RunEnd {
    run: usize,
    at: Vec2,
    z0: f64,
    z1: f64,
    size: [f64; 2],
    into: Option<Vec2>,
}

/// A fitting where runs meet: a tee, cross, transition or reducer, with the ends it joins.
#[derive(Clone, Debug)]
struct Joint {
    kind: FittingKind,
    at: Vec2,
    /// The run it is drawn with (its system's layer and source): the main run of a tee.
    owner: usize,
    ends: Vec<RunEnd>,
}

/// A run's geometry for finding its joints: the run (its sizes and bottoms), its plan points and
/// its level's floor (sheet units).
struct RunGeo<'a> {
    run: &'a MepRun,
    pts: Vec<Vec2>,
    base_z: f64,
    /// A riser's piece: whether the riser goes on under its foot and over its head (a piece of a
    /// riser cut at the floors it passes, Q6493), so a branch at a cut still leaves its side.
    goes_on: [bool; 2],
}

impl RunGeo<'_> {
    fn bottom(&self, i: usize, upf: f64) -> f64 {
        self.base_z + self.run.bottoms_ft.get(i).copied().unwrap_or(0.0) * upf
    }
    /// The bottom at `q` on segment `i`: a gravity drain's fallen from the segment's start.
    fn bottom_at(&self, i: usize, q: Vec2, upf: f64) -> f64 {
        let along = self.pts.get(i).map_or(0.0, |a| a.dist(q));
        self.bottom(i, upf) - super::plumbing::segment_fall_ft(self.run, along, upf) * upf
    }
    fn h(&self, upf: f64) -> f64 {
        depth_in(self.run.size_in) / 12.0 * upf
    }
    /// A riser's plan point and height span (sheet units), none for a run in plan.
    fn riser(&self, upf: f64) -> Option<(Vec2, f64, f64)> {
        let (Some(top), [p]) = (self.run.top_ft, self.pts.as_slice()) else { return None };
        let (z0, z1) = (self.bottom(0, upf), self.base_z + top * upf);
        (top.is_finite() && z1 > z0 && p.is_finite()).then_some((*p, z0, z1))
    }
    /// The run's two ends (one for a single point).
    fn ends(&self, idx: usize, upf: f64) -> Vec<RunEnd> {
        let n = self.pts.len();
        if n < 2 {
            return Vec::new();
        }
        let nseg = n - 1;
        let first_dir = (0..nseg).find_map(|i| unit(self.pts.get(i).copied()?, self.pts.get(i + 1).copied()?));
        let last_dir = (0..nseg).rev().find_map(|i| unit(self.pts.get(i + 1).copied()?, self.pts.get(i).copied()?));
        let h = self.h(upf);
        let last = self.pts.last().copied().unwrap_or(Vec2::ZERO);
        let (b0, b1) = (self.bottom(0, upf), self.bottom_at(nseg - 1, last, upf));
        let mut out = Vec::new();
        // Each end at its own segment's height; a vertical end (zero-length segments) has no
        // direction.
        if let Some(p) = self.pts.first() {
            out.push(RunEnd {
                run: idx,
                at: *p,
                z0: b0,
                z1: b0 + h,
                size: self.run.size_in,
                into: first_dir.filter(|_| self.pts.get(1).is_some_and(|q| unit(*p, *q).is_some())),
            });
        }
        // A vertical run that stays within its own height: one end, not two at the same place.
        let stub = first_dir.is_none() && overlaps(b0, b0 + h, b1, b1 + h, 0.0);
        if let Some(p) = self.pts.last().filter(|_| !stub) {
            let into = last_dir.filter(|_| self.pts.get(nseg - 1).is_some_and(|q| unit(*p, *q).is_some()));
            out.push(RunEnd { run: idx, at: *p, z0: b1, z1: b1 + h, size: self.run.size_in, into });
        }
        out
    }
}

/// Height spans overlapping (an inch of slack).
fn overlaps(a0: f64, a1: f64, b0: f64, b1: f64, upf: f64) -> bool {
    a0 <= b1 + upf / 12.0 && b0 <= a1 + upf / 12.0
}

fn seg_near(p: Vec2, a: Vec2, b: Vec2) -> (f64, Vec2) {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-18 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = a + ab * t;
    (p.dist(q), q)
}

/// The joints of one service's runs on one level (the systems that are one service,
/// [`cadaddy_walk3d::mepties`]: a main and its branches drawn as two systems still meet): a run
/// ending on another's side (a tee; two ending at the same point there, a cross), a run leaving a
/// riser's side between its foot and its head (a tee; two at one height, a cross), and runs ending
/// at the same point: two of different sizes a transition (a reducer when both are round), two at
/// an angle an elbow, three a tee, four or more a cross. Ends must also meet in height. Also, per
/// run, the points where a tee sits on it (no elbow is drawn there).
fn joints(geo: &[RunGeo], upf: f64) -> (Vec<Joint>, Vec<Vec<Vec2>>, Vec<(usize, usize)>) {
    let inch = upf / 12.0;
    let half = |s: [f64; 2]| s[0] / 2.0 * inch;
    let ends: Vec<RunEnd> = geo.iter().enumerate().flat_map(|(i, g)| g.ends(i, upf)).collect();
    // Segments in a grid of 10' cells, so ends look only near them.
    let cell = (10.0 * upf).max(1e-6);
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<(usize, usize)>> = std::collections::HashMap::new();
    for (ri, g) in geo.iter().enumerate() {
        for (si, w) in g.pts.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            if a.dist(b) <= 1e-9 {
                continue;
            }
            let pad = half(g.run.size_in) + inch;
            let (k0, k1) = (key(Vec2::new(a.x.min(b.x) - pad, a.y.min(b.y) - pad)), key(Vec2::new(a.x.max(b.x) + pad, a.y.max(b.y) + pad)));
            let cells = (k1.0 - k0.0 + 1).saturating_mul(k1.1 - k0.1 + 1);
            if !(1..=4096).contains(&cells) {
                continue;
            }
            for x in k0.0..=k1.0 {
                for y in k0.1..=k1.1 {
                    grid.entry((x, y)).or_default().push((ri, si));
                }
            }
        }
    }
    let mut used = vec![false; ends.len()];
    let mut joints: Vec<Joint> = Vec::new();
    let mut skip: Vec<Vec<Vec2>> = vec![Vec::new(); geo.len()];
    // Runs meeting end to end with no fitting between them (a straight run on, a riser's end).
    let mut meets: Vec<(usize, usize)> = Vec::new();
    // On another run's side.
    let mut side: Vec<(usize, Vec2, Vec<usize>)> = Vec::new();
    for (ei, e) in ends.iter().enumerate() {
        let own = half(e.size) + inch;
        let mut best: Option<(f64, usize, Vec2)> = None;
        for &(ri, si) in grid.get(&key(e.at)).map(Vec::as_slice).unwrap_or_default() {
            let Some(g) = geo.get(ri).filter(|_| ri != e.run) else { continue };
            let (Some(a), Some(b)) = (g.pts.get(si), g.pts.get(si + 1)) else { continue };
            let (dist, q) = seg_near(e.at, *a, *b);
            let z = g.bottom_at(si, q, upf);
            if dist > half(g.run.size_in) + inch || !overlaps(e.z0, e.z1, z, z + g.h(upf), upf) {
                continue;
            }
            // At (or beyond) the other's end, the runs meet end to end, not on its side.
            let at_end = [g.pts.first(), g.pts.last()].into_iter().flatten().any(|p| p.dist(e.at) <= own || p.dist(q) <= own);
            if at_end {
                continue;
            }
            if best.is_none_or(|(d, _, _)| dist < d) {
                best = Some((dist, ri, q));
            }
        }
        let Some((_, main, q)) = best else { continue };
        if let Some(u) = used.get_mut(ei) {
            *u = true;
        }
        match side.iter_mut().find(|(m, p, _)| *m == main && p.dist(q) <= own) {
            Some((_, _, list)) => list.push(ei),
            None => side.push((main, q, vec![ei])),
        }
    }
    // Leaving a riser's side: an end at its plan point whose height the riser passes, under it
    // and over it (at the riser's foot or head the two meet end to end).
    for (ri, g) in geo.iter().enumerate() {
        let Some((p, rz0, rz1)) = g.riser(upf) else { continue };
        let own = half(g.run.size_in) + inch;
        // Ends by the height they leave at: (lowest, highest, ends).
        let mut at: Vec<(f64, f64, Vec<usize>)> = Vec::new();
        for (ei, e) in ends.iter().enumerate() {
            if e.run == ri || e.into.is_none() || used.get(ei).copied().unwrap_or(true) || e.at.dist(p) > own {
                continue;
            }
            let under = g.goes_on[0] || rz0 < e.z0 - inch / 2.0;
            let over = g.goes_on[1] || rz1 > e.z1 + inch / 2.0;
            if !(under && over && overlaps(e.z0, e.z1, rz0, rz1, upf)) {
                continue;
            }
            if let Some(u) = used.get_mut(ei) {
                *u = true;
            }
            match at.iter_mut().find(|(lo, hi, _)| overlaps(*lo, *hi, e.z0, e.z1, upf)) {
                Some((lo, hi, list)) => {
                    (*lo, *hi) = (lo.min(e.z0), hi.max(e.z1));
                    list.push(ei);
                }
                None => at.push((e.z0, e.z1, vec![ei])),
            }
        }
        for (lo, hi, list) in at {
            // The riser's own piece of the fitting: past the branches by their size and 2".
            let reach = list.iter().filter_map(|e| ends.get(*e)).map(|e| e.size[0] / 2.0).fold(0.0_f64, f64::max) * inch + 2.0 * inch;
            let (z0, z1) = ((lo - reach).max(rz0), (hi + reach).min(rz1));
            let mut je = vec![RunEnd { run: ri, at: p, z0, z1, size: g.run.size_in, into: None }];
            je.extend(list.iter().filter_map(|e| ends.get(*e)).map(|e| RunEnd { at: p, ..*e }));
            let kind = if list.len() >= 2 { FittingKind::Cross } else { FittingKind::Tee };
            joints.push(Joint { kind, at: p, owner: ri, ends: je });
        }
    }
    for (main, q, list) in side {
        let Some(g) = geo.get(main) else { continue };
        // The main run on both sides of the point.
        let Some(si) = g.pts.windows(2).position(|w| w[0].dist(w[1]) > 1e-9 && seg_near(q, w[0], w[1]).0 <= 1e-6 * upf.max(1.0)) else { continue };
        let (a, b) = (g.pts.get(si).copied().unwrap_or(q), g.pts.get(si + 1).copied().unwrap_or(q));
        let z = g.bottom_at(si, q, upf);
        let mut je: Vec<RunEnd> = Vec::new();
        for d in [unit(q, b).or_else(|| unit(a, b)), unit(q, a).or_else(|| unit(b, a))] {
            je.push(RunEnd { run: main, at: q, z0: z, z1: z + g.h(upf), size: g.run.size_in, into: d });
        }
        je.extend(list.iter().filter_map(|e| ends.get(*e)).map(|e| RunEnd { at: q, ..*e }));
        if let Some(s) = skip.get_mut(main) {
            s.push(q);
            // A tee on a corner of the main run: the vertex itself.
            if let Some(v) = g.pts.iter().find(|p| p.dist(q) <= half(g.run.size_in)) {
                s.push(*v);
            }
        }
        let kind = if list.len() >= 2 { FittingKind::Cross } else { FittingKind::Tee };
        joints.push(Joint { kind, at: q, owner: main, ends: je });
    }
    // End to end.
    for ei in 0..ends.len() {
        if used.get(ei).copied().unwrap_or(true) {
            continue;
        }
        let Some(e) = ends.get(ei).copied() else { continue };
        let mut at = vec![ei];
        for (ej, f) in ends.iter().enumerate().skip(ei + 1) {
            let tol = half(e.size).min(half(f.size)) + inch;
            if f.run == e.run || used.get(ej).copied().unwrap_or(true) || f.at.dist(e.at) > tol || !overlaps(e.z0, e.z1, f.z0, f.z1, upf) {
                continue;
            }
            // One end of each run: the one nearest in height (a riser's two ends are at one point).
            match at.iter_mut().find(|k| ends.get(**k).is_some_and(|g| g.run == f.run)) {
                Some(k) => {
                    if ends.get(*k).is_some_and(|g| (g.z0 - e.z0).abs() > (f.z0 - e.z0).abs()) {
                        *k = ej;
                    }
                }
                None => at.push(ej),
            }
        }
        if at.len() < 2 {
            continue;
        }
        for k in &at {
            if let Some(u) = used.get_mut(*k) {
                *u = true;
            }
        }
        let je: Vec<RunEnd> = at.iter().filter_map(|k| ends.get(*k)).copied().collect();
        let kind = match je.as_slice() {
            // A riser's end: the drop is its fitting.
            [a, b] if a.into.is_none() || b.into.is_none() => {
                meets.push((a.run, b.run));
                continue;
            }
            [a, b] => {
                let turn = matches!((a.into, b.into), (Some(u), Some(v)) if turns(u, v * -1.0));
                if turn {
                    FittingKind::Elbow
                } else if (a.size[0] - b.size[0]).abs() > 1e-6 || (a.size[1] - b.size[1]).abs() > 1e-6 {
                    if a.size[1] > 0.0 || b.size[1] > 0.0 { FittingKind::Transition } else { FittingKind::Reducer }
                } else {
                    meets.push((a.run, b.run));
                    continue;
                }
            }
            [_, _, _] => FittingKind::Tee,
            _ => FittingKind::Cross,
        };
        // Drawn with the largest run.
        let owner = je.iter().max_by(|a, b| (a.size[0] * a.size[1].max(1.0)).total_cmp(&(b.size[0] * b.size[1].max(1.0)))).map_or(e.run, |x| x.run);
        joints.push(Joint { kind, at: e.at, owner, ends: je });
    }
    (joints, skip, meets)
}

// ---- mesh generation for pieces ----

/// The number of subdivisions for round duct cross-sections.
const ROUND_SIDES: u32 = 12;

/// Add a straight round duct/pipe segment to the mesh (n-sided tube).
fn add_round_segment(m: &mut Mesh, a: Vec2, b: Vec2, radius: f64, z0: f64, z1: f64) {
    add_round_segment_falling(m, a, b, radius, z0, z1, 0.0);
}

/// [`add_round_segment`] with its `b` end `fall` lower than its `a` end (a sloped drain).
pub(crate) fn add_round_segment_falling(m: &mut Mesh, a: Vec2, b: Vec2, radius: f64, z0: f64, z1: f64, fall: f64) {
    let len = a.dist(b);
    if len <= 1e-9 || radius <= 1e-9 {
        return;
    }
    let u = (b - a) * (1.0 / len);
    let n = Vec2::new(-u.y, u.x);
    let zc = (z0 + z1) / 2.0;
    let fall = if fall.is_finite() { fall } else { 0.0 };
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    let sides = ROUND_SIDES;
    for (end, dz) in [(a, 0.0), (b, fall)] {
        for k in 0..sides {
            let t = f64::from(k) * std::f64::consts::TAU / f64::from(sides);
            let q = end + n * (radius * t.cos());
            m.vertices.push(Vec3::new(q.x, q.y, zc - dz + radius * t.sin()));
        }
    }
    for k in 0..sides {
        let j = (k + 1) % sides;
        m.faces.push(MeshFace { v: vec![base + k, base + j, base + sides + j, base + sides + k], hidden: 0 });
    }
    cap_ends(m, base, base + sides, sides);
}

/// The flat end caps of a tube of `sides`-cornered rings starting at `first` and `last`: each
/// a fan of triangles from its ring's first corner, facing out of the tube's ends. Only a cap's
/// rim draws: the fan's diagonals are seams inside the one flat cap (the first triangle's edge
/// to corner 1 and the last one's to corner `sides - 1` are rim).
fn cap_ends(m: &mut Mesh, first: u32, last: u32, sides: u32) {
    let end = sides.saturating_sub(2);
    // Hidden bits: `to_next` the edge from the fan's corner to k + 1, `to_k` the edge with k.
    let fan = |k: u32, to_next: u32, to_k: u32| (if k == end { 0 } else { 1u64 << to_next }) | (if k == 1 { 0 } else { 1u64 << to_k });
    for k in 1..sides.saturating_sub(1) {
        m.faces.push(MeshFace { v: vec![first, first + k + 1, first + k], hidden: fan(k, 0, 2) });
        m.faces.push(MeshFace { v: vec![last, last + k, last + k + 1], hidden: fan(k, 2, 0) });
    }
}

/// The centreline of an elbow at `corner` turning from `dir_in` to `dir_out`: an arc of radius
/// `radius` tangent to both segments, as `n + 1` points with their tangents. None when it
/// hardly turns or turns right back.
fn elbow_arc(corner: Vec2, dir_in: Vec2, dir_out: Vec2, radius: f64, n: u32) -> Option<Vec<(Vec2, Vec2)>> {
    let angle = dir_in.cross(dir_out).atan2(dir_in.dot(dir_out));
    if angle.abs() < 0.01 || angle.abs() > std::f64::consts::PI - 0.01 || radius <= 1e-9 {
        return None;
    }
    let sign = angle.signum();
    let t = radius * (angle.abs() / 2.0).tan();
    let start = corner - dir_in * t;
    let centre = start + dir_in.perp() * (sign * radius);
    Some(
        (0..=n)
            .map(|k| {
                let phi = angle * f64::from(k) / f64::from(n);
                (centre + (start - centre).rotate(phi), dir_in.rotate(phi))
            })
            .collect(),
    )
}

/// An elbow fitting: the bend at the corner, its centreline an arc of radius half the duct's
/// width joining the two segments. Rectangular: boxes as wide as the duct along the arc; round:
/// a bent tube. Turning right back: a post.
fn add_elbow(m: &mut Mesh, center: Vec2, w: f64, z0: f64, z1: f64, dir_in: Vec2, dir_out: Vec2, round: bool) {
    const N_ARC: u32 = 6;
    let half_w = w / 2.0;
    match elbow_arc(center, dir_in, dir_out, half_w, N_ARC) {
        Some(arc) if round => add_elbow_round(m, &arc, half_w, z0, z1),
        Some(arc) => {
            let last = arc.len().saturating_sub(2);
            for (k, w2) in arc.windows(2).enumerate() {
                let [(p0, t0), (p1, _)] = [w2[0], w2[1]];
                // Lengthened a little where boxes meet, so the outside of the bend has no notches.
                let Some(u) = unit(p0, p1) else { continue };
                let ext = half_w * (t0.cross(u).abs().asin()).tan();
                let (e0, e1) = (if k == 0 { 0.0 } else { ext }, if k == last { 0.0 } else { ext });
                super::wallgen::add_box(m, p0 - u * e0, p1 + u * e1, w, z0, z1);
            }
        }
        None if dir_in.dot(dir_out) < 0.0 => super::wallgen::add_box(m, center - dir_in * half_w, center + dir_in * half_w, w, z0, z1),
        None => {}
    }
}

/// A round elbow: rings across the arc's tangent, joined by quads.
fn add_elbow_round(m: &mut Mesh, arc: &[(Vec2, Vec2)], radius: f64, z0: f64, z1: f64) {
    let zc = (z0 + z1) / 2.0;
    let sides = ROUND_SIDES;
    let Ok(rings) = u32::try_from(arc.len()) else { return };
    if rings < 2 {
        return;
    }
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for (c, tangent) in arc {
        let n = tangent.perp();
        for k in 0..sides {
            let theta = f64::from(k) * std::f64::consts::TAU / f64::from(sides);
            let q = *c + n * (radius * theta.cos());
            m.vertices.push(Vec3::new(q.x, q.y, zc + radius * theta.sin()));
        }
    }
    for r in 0..rings - 1 {
        for k in 0..sides {
            let j = (k + 1) % sides;
            let (r0, r1) = (base + r * sides, base + (r + 1) * sides);
            m.faces.push(MeshFace { v: vec![r0 + k, r0 + j, r1 + j, r1 + k], hidden: 0 });
        }
    }
    cap_ends(m, base, base + (rings - 1) * sides, sides);
}

/// A drop (riser) fitting: vertical from z0 to z1. Round: an upright tube of the duct's
/// diameter; rectangular: a box as wide as the duct across the way it comes in and as deep as
/// it along it.
fn add_drop_fitting(m: &mut Mesh, center: Vec2, w: f64, depth: f64, z0: f64, z1: f64, dir_in: Vec2, round: bool) {
    if round {
        add_upright_cylinder(m, center, w / 2.0, z0, z1);
    } else {
        let u = if dir_in.len() > 1e-9 { dir_in.normalized() } else { Vec2::X };
        super::wallgen::add_box(m, center - u * (depth / 2.0), center + u * (depth / 2.0), w, z0, z1);
    }
}

/// A short straight piece of a section, from `a` to `b` (a stub of a tee).
fn add_section(m: &mut Mesh, a: Vec2, b: Vec2, size_in: [f64; 2], z0: f64, upf: f64) {
    let w = size_in[0] / 12.0 * upf;
    if size_in[1] <= 0.0 {
        add_round_segment(m, a, b, w / 2.0, z0, z0 + w);
    } else {
        super::wallgen::add_box(m, a, b, w, z0, z0 + size_in[1] / 12.0 * upf);
    }
}

/// A loft from one section at `a` to another at `b` (a transition or reducer): rings of the
/// same count, round sections as polygons, rectangles as four corners repeated.
fn add_loft(m: &mut Mesh, a: Vec2, b: Vec2, (sa, za): ([f64; 2], f64), (sb, zb): ([f64; 2], f64), upf: f64) {
    let Some(u) = unit(a, b) else { return };
    let n = u.perp();
    let ring = |c: Vec2, s: [f64; 2], z0: f64| -> Vec<Vec3> {
        let w = s[0] / 12.0 * upf;
        if s[1] <= 0.0 {
            let r = w / 2.0;
            (0..ROUND_SIDES)
                .map(|k| {
                    let t = f64::from(k) * std::f64::consts::TAU / f64::from(ROUND_SIDES);
                    let q = c + n * (r * t.cos());
                    Vec3::new(q.x, q.y, z0 + r + r * t.sin())
                })
                .collect()
        } else {
            let (hw, h) = (w / 2.0, s[1] / 12.0 * upf);
            // Corners in the same turning order as the round ring, spread over its points.
            let corners = [(hw, h / 2.0), (-hw, h / 2.0), (-hw, -h / 2.0), (hw, -h / 2.0)];
            (0..ROUND_SIDES)
                .map(|k| {
                    let (x, y) = corners.get((k * 4 / ROUND_SIDES) as usize).copied().unwrap_or((hw, h / 2.0));
                    let q = c + n * x;
                    Vec3::new(q.x, q.y, z0 + h / 2.0 + y)
                })
                .collect()
        }
    };
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.extend(ring(a, sa, za));
    m.vertices.extend(ring(b, sb, zb));
    let s = ROUND_SIDES;
    for k in 0..s {
        let j = (k + 1) % s;
        m.faces.push(MeshFace { v: vec![base + k, base + j, base + s + j, base + s + k], hidden: 0 });
    }
    cap_ends(m, base, base + s, s);
}

/// A joint's mesh. A tee or cross: a stub of each run from the point, each as long as the widest
/// other run's half-width and 2" more (vertical ends are their risers' own). A transition or
/// reducer: a foot-long loft between the two sections centred on the point. An end-to-end elbow:
/// the bend between the two.
fn joint_mesh(m: &mut Mesh, j: &Joint, upf: f64) {
    let inch = upf / 12.0;
    match j.kind {
        FittingKind::Transition | FittingKind::Reducer => {
            let [a, b] = [j.ends.first(), j.ends.get(1)];
            let (Some(a), Some(b)) = (a, b) else { return };
            let half = upf / 2.0;
            let da = a.into.or_else(|| b.into.map(|v| v * -1.0)).unwrap_or(Vec2::X);
            let db = b.into.unwrap_or(da * -1.0);
            add_loft(m, j.at + da * half, j.at + db * half, (a.size, a.z0), (b.size, b.z0), upf);
        }
        FittingKind::Elbow => {
            let [a, b] = [j.ends.first(), j.ends.get(1)];
            let (Some(a), Some(b)) = (a, b) else { return };
            let (Some(u), Some(v)) = (a.into, b.into) else { return };
            add_elbow(m, j.at, a.size[0] * inch, a.z0, a.z1, u * -1.0, v, a.size[1] <= 0.0);
        }
        _ => {
            for e in &j.ends {
                let Some(d) = e.into else {
                    // A riser's piece of its tee: upright, its own size, over the branches' height.
                    if e.run == j.owner {
                        let w = e.size[0] * inch;
                        if e.size[1] > 0.0 {
                            let half = Vec2::new(w / 2.0, 0.0);
                            super::wallgen::add_box(m, j.at - half, j.at + half, e.size[1] * inch, e.z0, e.z1);
                        } else {
                            add_upright_cylinder(m, j.at, w / 2.0, e.z0, e.z1);
                        }
                    }
                    continue;
                };
                let reach = j.ends.iter().filter(|o| !std::ptr::eq(*o, e)).map(|o| o.size[0] / 2.0).fold(0.0_f64, f64::max) + 2.0;
                add_section(m, j.at, j.at + d * (reach * inch), e.size, e.z0, upf);
            }
        }
    }
}

/// Add a terminal or box as a simple shape, 6" tall: a box (rectangular) or an upright squat
/// cylinder (round).
fn add_terminal_mesh(m: &mut Mesh, center: Vec2, size_in: [f64; 2], z0: f64, upf: f64) {
    let w = size_in[0] / 12.0 * upf;
    let h = 6.0 / 12.0 * upf;
    if size_in[1] <= 0.0 {
        add_upright_cylinder(m, center, w / 2.0, z0, z0 + h);
    } else {
        let d = size_in[1] / 12.0 * upf;
        let half = Vec2::new(w / 2.0, 0.0);
        super::wallgen::add_box(m, center - half, center + half, d, z0, z0 + h);
    }
}

/// A sprinkler head at its deflector height `z0`: a 1" body and a 2" deflector disc, the body
/// above the deflector for pendent and sidewall heads (they hang from their pipe), below it for
/// upright heads (they stand on theirs).
fn add_sprinkler_mesh(m: &mut Mesh, center: Vec2, kind: &str, z0: f64, upf: f64) {
    let inch = upf / 12.0;
    let body = 2.5 * inch;
    let disc = 0.25 * inch;
    if kind == "sprinkler_upright" {
        add_upright_cylinder(m, center, 0.5 * inch, z0 - body, z0);
        add_upright_cylinder(m, center, 1.0 * inch, z0, z0 + disc);
    } else {
        add_upright_cylinder(m, center, 0.5 * inch, z0, z0 + body);
        add_upright_cylinder(m, center, 1.0 * inch, z0 - disc, z0);
    }
}

/// An upright 16-sided cylinder (a tank) from z0 to z1.
pub(crate) fn add_upright_cylinder(m: &mut Mesh, c: Vec2, r: f64, z0: f64, z1: f64) {
    if !(r > 1e-9 && z1 > z0) {
        return;
    }
    const N: u32 = 16;
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for z in [z0, z1] {
        for i in 0..N {
            let a = f64::from(i) * std::f64::consts::TAU / f64::from(N);
            m.vertices.push(Vec3::new(c.x + r * a.cos(), c.y + r * a.sin(), z));
        }
    }
    let f = |v: Vec<u32>| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.push(f((0..N).rev().collect()));
    m.faces.push(f((N..2 * N).collect()));
    for i in 0..N {
        let j = (i + 1) % N;
        m.faces.push(f(vec![i, j, N + j, N + i]));
    }
}

/// A run's piece as a mesh: a box (rectangular) or a tube (round) segment, an elbow or a drop.
fn piece_mesh(m: &mut Mesh, p: &Piece, upf: f64) {
    let w = p.size_a[0] / 12.0 * upf;
    match p.kind {
        FittingKind::Segment if p.is_round() => add_round_segment_falling(m, p.a, p.b, w / 2.0, p.z0, p.z1, p.fall),
        FittingKind::Segment if p.fall > 0.0 => add_box_falling(m, p.a, p.b, w, p.z0, p.z1, p.fall),
        FittingKind::Segment => super::wallgen::add_box(m, p.a, p.b, w, p.z0, p.z1),
        FittingKind::Elbow => add_elbow(m, p.a, w, p.z0, p.z1, p.dir_in, p.dir_out, p.is_round()),
        FittingKind::Drop => add_drop_fitting(m, p.a, w, depth_in(p.size_a) / 12.0 * upf, p.z0, p.z1, p.dir_in, p.is_round()),
        FittingKind::Tee | FittingKind::Cross | FittingKind::Transition | FittingKind::Reducer => {}
    }
}

/// A box `t` wide from `a` to `b`, `z0` to `z1` at `a` and `fall` lower at `b` (a sloped
/// rectangular drain).
fn add_box_falling(m: &mut Mesh, a: Vec2, b: Vec2, t: f64, z0: f64, z1: f64, fall: f64) {
    let len = a.dist(b);
    if !(len > 1e-9 && t > 1e-9 && z1 > z0 && fall.is_finite()) {
        return;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp() * (t / 2.0);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for z in [z0, z1] {
        for (p, dz) in [(a - n, 0.0), (b - n, fall), (b + n, fall), (a + n, 0.0)] {
            m.vertices.push(Vec3::new(p.x, p.y, z - dz));
        }
    }
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}

/// The spec's equipment as model elements: a box (or an upright cylinder) per scheduled item,
/// tagged with its kind, tag, systems and schedule row for IFC; `only` (upper-case tags) limits it
/// to those (gear added to a built model). The handles built.
pub(crate) fn build_equipment(d: &mut Drawing, sp: &BuildingSpec, only: Option<&std::collections::BTreeSet<String>>) -> Vec<Handle> {
    build_equipment_indexed(d, sp, only).into_iter().map(|(_, h)| h).collect()
}

/// [`build_equipment`], each handle with the place of its item in the spec's equipment.
pub(crate) fn build_equipment_indexed(d: &mut Drawing, sp: &BuildingSpec, only: Option<&std::collections::BTreeSet<String>>) -> Vec<(usize, Handle)> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // -- Equipment: a box (or an upright cylinder) per scheduled item, tagged with its kind,
    // tag, systems and schedule row for IFC. --
    let mut built: Vec<(usize, Handle)> = Vec::new();
    let t = |code: i32, v: String| RawTag { code, value: v };
    // Equipment on a housekeeping pad stands on it.
    let pads = super::concrete::elements(sp, &d.bim_types);
    let on_pad = |e: &cadaddy_walk3d::MepEquipment| super::concrete::pad_top(&pads, &e.tag).map_or(e.bottom_ft, |t| e.bottom_ft.max(t));
    // A panel hangs in or on a wall: the built walls, for putting it on its wall's face.
    let panel = |k: &str| matches!(k.to_ascii_lowercase().as_str(), "panel" | "panelboard" | "load_center");
    // (Where the plans draw them, as the spec's positions are: a rebuild comes after the stacking.)
    // A through-wall unit (a PTAC) goes through the outside wall it is drawn against, in its
    // sleeve (Q6546, M-THROUGH-WALL): the walls, and the floors that say which are outside.
    let tw = super::throughwall::Rule::load();
    let through = |e: &cadaddy_walk3d::MepEquipment| !e.round && tw.names(&e.kind);
    let any_through = sp.mep.equipment.iter().any(|e| through(e) && only.is_none_or(|o| o.contains(&e.tag.to_ascii_uppercase())));
    let walls =
        if sp.mep.equipment.iter().any(|e| panel(&e.kind)) || any_through { super::propfill::wall_footprints_on_plans(d) } else { Vec::new() };
    let fps = any_through.then(|| super::propfill::Footprints::of(d, sp));
    // The walls' cavities, for a recessed panel the wall can't hold (Q6560).
    let cav = if walls.is_empty() { super::recess::Cavities::none() } else { super::recess::Cavities::of(d, sp) };
    // Each seated unit's sleeve opening, cut in its wall once every unit is built.
    let mut sleeves: Vec<(super::throughwall::Seat, f64, f64)> = Vec::new();
    for (k, e) in sp.mep.equipment.iter().enumerate().take(MAX_RUNS).filter(|(_, e)| only.is_none_or(|o| o.contains(&e.tag.to_ascii_uppercase()))) {
        let Some(level) = sp.level(&e.level) else { continue };
        let ok = e.min.iter().chain(&e.max).chain([&e.bottom_ft, &e.height_ft]).all(|v| v.is_finite());
        if !ok || e.height_ft <= 0.0 || e.height_ft > 100.0 {
            continue;
        }
        let layer = format!("3D-MEP-EQUIP-{}", sanitise(&level.name, 16));
        ensure_layer(d, &layer, 30);
        let (lo, hi) = (Vec2::new(e.min[0].min(e.max[0]), e.min[1].min(e.max[1])), Vec2::new(e.min[0].max(e.max[0]), e.min[1].max(e.max[1])));
        let z0 = (level.elevation_ft + on_pad(e)) * upf;
        let z1 = z0 + e.height_ft * upf;
        let mut m = super::wallgen::empty_mesh();
        let (mut seated, mut review) = (None, None);
        let at = if through(e) {
            match super::throughwall::seat(&tw, e, &level.name, &walls, fps.as_ref(), upf, (z0 + z1) * 0.5) {
                super::throughwall::Seated::In(st) => {
                    let p = EquipmentPlan { a: st.unit.a, b: st.unit.b, depth: st.unit.depth, face: None, correction: None };
                    seated = Some(*st);
                    p
                }
                super::throughwall::Seated::Review(why) => {
                    review = Some(why);
                    equipment_plan(e, &level.name, &walls, upf, z0, z1, &cav)
                }
            }
        } else {
            equipment_plan(e, &level.name, &walls, upf, z0, z1, &cav)
        };
        let face = at.face;
        if face.is_none() && e.round {
            add_upright_cylinder(&mut m, (lo + hi) * 0.5, (hi.x - lo.x).min(hi.y - lo.y) / 2.0, z0, z1);
        } else {
            super::wallgen::add_box(&mut m, at.a, at.b, at.depth, z0, z1);
        }
        if m.faces.is_empty() {
            continue;
        }
        let cap = |v: String| -> String { v.chars().take(250).collect() };
        let mut xdata = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, "mep".into()),
            t(1000, level.name.clone()),
            t(1000, Handle(0).hex()),
            t(1000, "kind:equipment".into()),
            t(1000, cap(format!("part:equipment:{}", sanitise(&e.kind, 40)))),
            t(1000, cap(format!("tag:{}", e.tag))),
        ];
        for sy in e.systems.iter().take(32) {
            xdata.push(t(1000, cap(format!("system:{sy}"))));
        }
        // Whose it is (Q6528): the trade its takeoff line and the model tree go by.
        xdata.push(t(1000, format!("trade:{}", equipment_trade(sp, e))));
        if !e.title.is_empty() {
            xdata.push(t(1000, cap(format!("title:{}", e.title))));
        }
        for (k, v) in e.properties.iter().take(64) {
            // A mounting corrected for the field is the one installed (its design value is kept
            // by the correction).
            let v = at.correction.as_ref().filter(|c| c.key == *k).map_or(v, |c| &c.corrected);
            xdata.push(t(1000, cap(format!("prop:{k}={v}"))));
        }
        for (k, v) in e.sources.iter().take(8) {
            xdata.push(t(1000, cap(format!("prop:SOURCE {k}={v}"))));
        }
        match &face {
            Some(f) => {
                xdata.push(t(1000, format!("prop:HOST_WALL={}", f.wall.hex())));
                xdata.push(t(1000, format!("prop:HOST_FACE={:.3},{:.3}", f.out.x, f.out.y)));
            }
            None if panel(&e.kind) => xdata.push(t(1000, "prop:PLACEMENT=review: no wall within 3' of where it was read".into())),
            None => {}
        }
        // Through its outside wall: its host wall and face, its sleeve, where its place and depth
        // came from (derived: the plan's place along the wall and the rule).
        if let Some(st) = &seated {
            for (k, v) in super::throughwall::seat_props(st, upf) {
                xdata.push(t(1000, cap(format!("prop:{k}={v}"))));
            }
        }
        if let Some(why) = &review {
            xdata.push(t(1000, cap(format!("prop:PLACEMENT={why}"))));
        }
        // An item an edit added: what it is by the documents and why (Q6502).
        let edited = e.sources.get("made").and_then(|m| cadaddy_walk3d::Made::parse(m)).filter(|m| !m.is_drawn());
        if let Some(made) = edited {
            xdata.extend(super::provenance::tags(made, e.sources.get("basis").map_or("", String::as_str)));
        } else if seated.is_some() {
            // Drawn, its place derived: along the wall from the plan, through it by the rule.
            xdata.extend(super::provenance::tags(
                cadaddy_walk3d::Made::Derived,
                &super::provenance::rule(super::throughwall::RULE).basis_for("its place along the wall from the plan"),
            ));
        }
        // What an edit changed on it, the documents' value beside it, and its type mark (Q6502);
        // a through-wall unit's drawn place beside its seated one.
        let mut corrections = e.corrections.clone();
        corrections.extend(seated.as_ref().and_then(|st| super::throughwall::location_correction(st, upf)));
        corrections.extend(at.correction.clone());
        let mut xdata = super::provenance::with_corrections(xdata, &corrections);
        if !e.type_mark.trim().is_empty() {
            xdata.extend(cadaddy_doc::bimspec::type_mark_xdata(&cap(e.type_mark.trim().to_string())));
        }
        if let Ok(h) = d.add(&Space::Model, Common { layer: layer.clone().into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)) {
            built.push((k, h));
            if let Some(st) = seated {
                super::throughwall::build_parts(d, &layer, &level.name, e, &st, z0, z1, upf);
                sleeves.push((st, z0, z1));
            }
        }
    }
    // Each seated unit's sleeve opening in its wall.
    let _ = super::throughwall::cut_sleeves(d, &sleeves);
    built
}

/// Whether a panel's mounting (its schedule's `MOUNTING`) sets it into its wall: recessed or
/// flush (the words as data), its front at the wall's face; else it hangs on the face.
pub(crate) fn mounted_in_wall(e: &cadaddy_walk3d::MepEquipment) -> bool {
    let words = cadaddy_mepfix::wordrules::words("equipment.in_wall_mounting_words");
    e.properties.get("MOUNTING").is_some_and(|m| {
        let u = m.to_ascii_uppercase();
        words.iter().any(|w| u.contains(&w.to_ascii_uppercase()))
    })
}

/// Where a piece of equipment stands in plan as [`build_equipment`] builds it: its box's middle
/// line (`a` to `b`), its depth across that line, and the wall face it is set on.
pub(crate) struct EquipmentPlan {
    pub a: Vec2,
    pub b: Vec2,
    pub depth: f64,
    pub face: Option<super::propfill::WallFace>,
    /// Its mounting corrected for the field: recessed by its data in a wall that can't hold it,
    /// on the face instead ([`super::recess`]).
    pub correction: Option<cadaddy_walk3d::RunCorrection>,
}

/// Whether a panel whose box is `dp` deep (drawing units) goes into the wall of face `f`: its
/// mounting sets it there and the wall's cavity holds it ([`super::recess`]); else on the face,
/// with the correction where its mounting said recessed.
pub(crate) fn into_wall(
    e: &cadaddy_walk3d::MepEquipment,
    f: &super::propfill::WallFace,
    dp: f64,
    upf: f64,
    cav: &super::recess::Cavities,
) -> (bool, Option<cadaddy_walk3d::RunCorrection>) {
    if !mounted_in_wall(e) {
        return (false, None);
    }
    let inches = |v: f64| v / upf * 12.0;
    match cav.fit(e, f.wall, inches(f.thick), inches(dp)) {
        super::recess::Fit::InWall => (true, None),
        super::recess::Fit::OnFace(c) => (false, Some(c)),
    }
}

/// [`EquipmentPlan`] of `e` on `level` (heights `z0`..`z1`, drawing units): a panel on the face
/// of the wall nearest it (`walls`: [`super::propfill::wall_footprints_on_plans`]), recessed (its front
/// flush, its back in the wall) when its mounting says so, else on the face, turned with the
/// wall; anything else (and a panel no wall is near) its spec box. A recessed panel deeper than
/// its wall's cavity (`cav`) goes on the face, its mounting corrected.
pub(crate) fn equipment_plan(
    e: &cadaddy_walk3d::MepEquipment,
    level: &str,
    walls: &[super::propfill::WallPiece],
    upf: f64,
    z0: f64,
    z1: f64,
    cav: &super::recess::Cavities,
) -> EquipmentPlan {
    let panel = matches!(e.kind.to_ascii_lowercase().as_str(), "panel" | "panelboard" | "load_center");
    let (lo, hi) = (Vec2::new(e.min[0].min(e.max[0]), e.min[1].min(e.max[1])), Vec2::new(e.min[0].max(e.max[0]), e.min[1].max(e.max[1])));
    let face = if panel && !e.round {
        super::propfill::wall_face(walls, level, (lo + hi) * 0.5, super::propfill::HOST_SNAP_FT * upf, Some((z0 + z1) * 0.5))
    } else {
        None
    };
    match face {
        Some(f) => {
            let (w, dp) = ((hi.x - lo.x).max(hi.y - lo.y), (hi.x - lo.x).min(hi.y - lo.y));
            let (recessed, correction) = into_wall(e, &f, dp, upf, cav);
            let along = f.along * (w / 2.0);
            // The box's middle line, half its depth from the face (into the wall when recessed).
            let mid = if recessed { f.at - f.out * (dp / 2.0) } else { f.at + f.out * (dp / 2.0) };
            EquipmentPlan { a: mid - along, b: mid + along, depth: dp, face: Some(f), correction }
        }
        None => {
            // A drawn manifold bar: turned with its bar, its drawn length.
            if let Some((len, depth, deg)) = super::manifolds::drawn_axis(e, upf) {
                let (c, d) = ((lo + hi) * 0.5, Vec2::from_angle(deg.to_radians()));
                return EquipmentPlan { a: c - d * (len / 2.0), b: c + d * (len / 2.0), depth, face: None, correction: None };
            }
            let cy = (lo.y + hi.y) / 2.0;
            EquipmentPlan { a: Vec2::new(lo.x, cy), b: Vec2::new(hi.x, cy), depth: hi.y - lo.y, face: None, correction: None }
        }
    }
}

/// Sanitise a name for use in a layer name (alphanumeric, dash, underscore only).
pub(crate) fn sanitise(name: &str, max: usize) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(max).collect()
}

/// Ensure the layer exists; create it with the given ACI colour if not.
pub(crate) fn ensure_layer(d: &mut Drawing, layer: &str, color: i16) {
    if d.layer(layer).is_none() {
        let ci = u8::try_from(color.clamp(1, 255)).unwrap_or(7);
        d.layers.push(cadaddy_doc::Layer { name: layer.to_string(), color: cadaddy_doc::color::Color::Index(ci), ..cadaddy_doc::Layer::default() });
    }
}

/// The xdata kind string for IFC export.
/// The trade of a spec's piece of equipment (Q6528, [`super::elemtrade::of_equipment`]): its
/// own TRADE property, its kind's, else the trade of the systems it is on.
pub(crate) fn equipment_trade(sp: &BuildingSpec, e: &cadaddy_walk3d::MepEquipment) -> &'static str {
    let on: Vec<Option<&'static str>> = e
        .systems
        .iter()
        .take(32)
        .map(|x| sp.mep.systems.iter().find(|y| y.name == *x).and_then(|y| super::elemtrade::of_system(kind_str(y.kind), x)))
        .collect();
    super::elemtrade::of_equipment(&e.kind, e.properties.get("TRADE").map_or("", String::as_str), &on)
}

pub(crate) fn kind_str(kind: MepKind) -> &'static str {
    match kind {
        MepKind::Duct => "duct",
        MepKind::Pipe => "pipe",
        MepKind::Conduit => "conduit",
        MepKind::Tray => "tray",
        MepKind::Cable => "cable",
    }
}

/// The xdata tag for a fitting's type (for IFC: IfcDuctFitting, etc).
fn fitting_kind_str(fk: FittingKind) -> &'static str {
    match fk {
        FittingKind::Segment => "segment",
        FittingKind::Elbow => "elbow",
        FittingKind::Drop => "drop",
        FittingKind::Tee => "tee",
        FittingKind::Cross => "cross",
        FittingKind::Transition => "transition",
        FittingKind::Reducer => "reducer",
    }
}

/// A size in inches as tagged: `24x12` rectangular, `10` round.
fn size_text(s: [f64; 2]) -> String {
    let n = |v: f64| {
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if s[1] > 0.0 { format!("{}x{}", n(s[0]), n(s[1])) } else { n(s[0]) }
}

/// What a run's generated objects are known by from one build to the next: the plan object it
/// was read from (else its revision id) and where it starts.
pub(crate) fn run_base(r: &MepRun) -> String {
    let src = r.objects.iter().find(|o| o.as_str() != "reviewed").map_or(r.id.as_str(), String::as_str);
    let at = r.points.first().map_or(String::new(), |p| format!("{:.2},{:.2}", p[0], p[1]));
    format!("{src}@{at}")
}

/// A feeder's raceway where it comes in through a gear's entry plate: one of `conduits` in rows
/// across the gear from one corner (what doesn't fit runs past its edge, so a crowded plate
/// shows), up to the ceiling (a top entry) or down into the slab.
pub(crate) struct FeederStub {
    /// The feeder (`Feeder::tag`), its index, and the gear it enters.
    pub feeder: String,
    pub index: usize,
    pub gear: String,
    pub level: String,
    pub at: Vec2,
    /// From and to, sheet units; `gear_end_low`: the end at the gear is `z0` (a top entry).
    pub z0: f64,
    pub z1: f64,
    pub gear_end_low: bool,
    pub trade_in: f64,
    pub od_in: f64,
}

/// The feeders' raceways at the gear they enter (both ends of each feeder).
pub(crate) fn feeder_stubs(sp: &BuildingSpec, types: &cadaddy_doc::bimspec::BimTypes, upf: f64) -> Vec<FeederStub> {
    let rules = super::gear::Rules::of(sp);
    let pads = super::concrete::elements(sp, types);
    let on_pad = |e: &cadaddy_walk3d::MepEquipment| super::concrete::pad_top(&pads, &e.tag).map_or(e.bottom_ft, |t| e.bottom_ft.max(t));
    let mut out = Vec::new();
    for (fi, f) in sp.mep.feeders.iter().enumerate().take(MAX_RUNS) {
        if !(f.conduit_in.is_finite() && f.conduit_in > 0.0) || f.conduits == 0 {
            continue;
        }
        for (tag, side) in
            [(&f.to, f.entry.as_str()), (&f.from, if f.from_entry.trim().is_empty() { f.entry.as_str() } else { f.from_entry.as_str() })]
        {
            let Some(g) = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(tag.trim())) else { continue };
            let Some(level) = sp.level(&g.level) else { continue };
            let top = side.trim().eq_ignore_ascii_case("top");
            let lo = Vec2::new(g.min[0].min(g.max[0]), g.min[1].min(g.max[1]));
            let hi = Vec2::new(g.min[0].max(g.max[0]), g.min[1].max(g.max[1]));
            let z_floor = level.elevation_ft * upf;
            let z_top = (level.elevation_ft + on_pad(g) + g.height_ft) * upf;
            let (z0, z1) = if top {
                (z_top, ((level.elevation_ft + level.height_ft.max(on_pad(g) + g.height_ft + 1.0)) * upf).max(z_top + upf))
            } else {
                (z_floor - upf, (level.elevation_ft + on_pad(g)) * upf)
            };
            if !(z0.is_finite() && z1.is_finite() && z1 > z0) {
                continue;
            }
            // Where this feeder's raceways start on the plate: after the ones placed before it.
            let before: u32 = sp
                .mep
                .feeders
                .iter()
                .take_while(|x| !std::ptr::eq(*x, f))
                .filter(|x| {
                    let here_to = x.to.trim().eq_ignore_ascii_case(tag.trim()) && x.entry.trim().eq_ignore_ascii_case(side.trim());
                    let xs = if x.from_entry.trim().is_empty() { &x.entry } else { &x.from_entry };
                    let here_from = x.from.trim().eq_ignore_ascii_case(tag.trim()) && xs.trim().eq_ignore_ascii_case(side.trim());
                    here_to || here_from
                })
                .fold(0u32, |a, x| a.saturating_add(x.conduits.min(400)));
            let pitch = (rules.od(f.conduit_in) + rules.spacing_in) / 12.0 * upf;
            let per_row = (((hi.x - lo.x) / pitch).floor() as u32).max(1);
            for k in 0..f.conduits.min(400) {
                let n = before.saturating_add(k);
                let c = Vec2::new(lo.x + pitch * (f64::from(n % per_row) + 0.5), lo.y + pitch * (f64::from(n / per_row) + 0.5));
                out.push(FeederStub {
                    feeder: f.tag.clone(),
                    index: fi,
                    gear: g.tag.clone(),
                    level: level.name.clone(),
                    at: c,
                    z0,
                    z1,
                    gear_end_low: top,
                    trade_in: f.conduit_in,
                    od_in: rules.od(f.conduit_in),
                });
            }
        }
    }
    out
}

/// WALLGEN's tag on each storey's piece of a riser through several (Q6493): the riser's name,
/// the same on every piece.
pub(crate) const RISER_TAG: &str = "riser";

/// The tags of a riser's piece in one storey (Q6493): the riser it is a piece of (`riser:`), and
/// as properties which piece it is, the level the riser is given on and the floors it passes
/// (each a penetration with its firestop).
fn riser_tags(c: &super::risercut::StoreyCut) -> Vec<RawTag> {
    let t = |v: String| RawTag { code: 1000, value: v };
    let mut x = vec![
        t(format!("{RISER_TAG}:{}", c.riser.chars().take(200).collect::<String>())),
        t(format!("prop:RISER_PIECE={} of {}", c.index + 1, c.count)),
        t(format!("prop:RISER_LEVEL={}", c.given_level.chars().take(64).collect::<String>())),
    ];
    if !c.floors.is_empty() {
        x.push(t(format!("prop:{FLOOR_PENETRATION}={}", c.floors.join(", ").chars().take(200).collect::<String>())));
    }
    x
}

/// The property naming the floors a riser's piece passes (Q6493): each a floor penetration.
pub(crate) const FLOOR_PENETRATION: &str = "FLOOR_PENETRATION";

/// Build the layer name for a system on a level: `3D-MEP-<system>-<level>`.
pub(crate) fn mep_layer_name(system: &str, level: &str) -> String {
    let sys = sanitise(system, 40);
    let lvl = sanitise(level, 16);
    format!("3D-MEP-{sys}-{lvl}")
}

/// The shown systems' runs into model space (sheet units), one mesh per run on its system's
/// layer per level. The counts.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    build_with(d, sp, false)
}

/// [`build`]; with `atoms`, conduit and cable runs are left to [`super::mepatoms`], which makes
/// each of their pieces an element of its own.
pub(crate) fn build_with(d: &mut Drawing, sp: &BuildingSpec, atoms: bool) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut total_runs = 0usize;
    let mut total_elbows = 0usize;
    let mut total_drops = 0usize;
    let mut total_fittings = 0usize;
    let mut total_terminals = 0usize;
    let (mut total_tees, mut total_crosses, mut total_transitions, mut total_reducers) = (0usize, 0usize, 0usize, 0usize);
    let t = |code: i32, v: String| RawTag { code, value: v };

    // -- Runs: per system and level, first where they meet (tees, crosses, transitions,
    // reducers), then each run's segments and every fitting as an object of its own. --
    struct Shown<'a> {
        run: &'a MepRun,
        sy: &'a MepSystem,
        level: String,
        base_z: f64,
        /// A riser's piece in one storey of those it passes (Q6493).
        cut: Option<&'a super::risercut::StoreyCut>,
    }
    // A riser through several storeys is built a piece per storey, each on its own level (Q6493).
    let given = sp.mep.runs.get(..sp.mep.runs.len().min(MAX_RUNS)).unwrap_or_default();
    let storeys = super::risercut::all_storey_runs(sp, given, MAX_RUNS);
    let shown: Vec<Shown> = storeys
        .iter()
        .filter_map(|(_, st)| {
            let r: &MepRun = &st.run;
            let sy = sp.mep.systems.iter().find(|s| s.name == r.system).filter(|s| s.show)?;
            if atoms && matches!(sy.kind, MepKind::Conduit | MepKind::Cable) {
                return None;
            }
            let level = sp.level(&r.level)?;
            Some(Shown { run: r, sy, level: level.name.clone(), base_z: level.elevation_ft * upf, cut: st.cut.as_ref() })
        })
        .collect();
    // Per service and level (Q6598): the systems that are one service (a main and its branches,
    // a riser and its floor branches, drawn as systems of their own) meet; risers with them.
    let mut groups: BTreeMap<(String, &str), Vec<usize>> = BTreeMap::new();
    for (i, s) in shown.iter().enumerate() {
        groups.entry((cadaddy_walk3d::mepties::service_key(s.sy), s.level.as_str())).or_default().push(i);
    }
    let mut all_joints: Vec<Joint> = Vec::new();
    let mut all_meets: Vec<(usize, usize)> = Vec::new();
    let mut skip_at: Vec<Vec<Vec2>> = vec![Vec::new(); shown.len()];
    for members in groups.values() {
        let geo: Vec<RunGeo> = members
            .iter()
            .filter_map(|i| shown.get(*i))
            .map(|s| RunGeo {
                run: s.run,
                pts: s.run.points.iter().take(MAX_SEGS).map(|p| Vec2::new(p[0], p[1])).collect(),
                base_z: s.base_z,
                goes_on: s.cut.map_or([false, false], |c| [c.index > 0, c.index + 1 < c.count]),
            })
            .collect();
        let (js, sk, mt) = joints(&geo, upf);
        let global = |k: usize| members.get(k).copied().unwrap_or(usize::MAX);
        all_meets.extend(mt.into_iter().map(|(a, b)| (global(a), global(b))));
        for (k, pts) in sk.into_iter().enumerate() {
            if let Some(s) = skip_at.get_mut(global(k)) {
                *s = pts;
            }
        }
        all_joints.extend(js.into_iter().map(|mut j| {
            j.owner = global(j.owner);
            for e in &mut j.ends {
                e.run = global(e.run);
            }
            j
        }));
    }
    let source_of = |objects: &[String]| objects.first().and_then(|h| u64::from_str_radix(h, 16).ok()).map_or(Handle(0), Handle);
    let duct_type_str = |sy: &MepSystem| {
        sy.duct_type.map(|dt| match dt {
            DuctType::Supply => "supply",
            DuctType::Return => "return",
            DuctType::Exhaust => "exhaust",
            DuctType::OutsideAir => "outside_air",
            DuctType::Other => "other",
        })
    };
    // The tags of a generated MEP object: its level, source, system, kind, part, sizes and an
    // id of its own (`model.revise` keeps hand edits by it).
    let tags = |level: &str, source: Handle, sy: &MepSystem, part: String, sizes: &[[f64; 2]], id: String| -> Vec<RawTag> {
        let mut x = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, "mep".into()),
            t(1000, level.to_string()),
            t(1000, source.hex()),
            t(1000, format!("system:{}", sy.name)),
            t(1000, format!("kind:{}", kind_str(sy.kind))),
            t(1000, part),
        ];
        if let Some(dt) = duct_type_str(sy) {
            x.push(t(1000, format!("duct_type:{dt}")));
        }
        // What a pipe carries, by its system's name and layer (Q6492): its trade in the model
        // tree, the clash trades and the takeoff.
        if sy.kind == MepKind::Pipe {
            let service = cadaddy_walk3d::pipeservice::pipe_service(&sy.name, &sy.layer);
            if !service.is_empty() {
                x.push(t(1000, format!("carries:{service}")));
            }
        }
        for (k, s) in sizes.iter().enumerate().take(2) {
            if s[0] > 0.0 && s[0].is_finite() {
                x.push(t(1000, format!("{}:{}", if k == 0 { "size" } else { "size2" }, size_text(*s))));
            }
        }
        x.push(t(1000, format!("mepid:{}", id.chars().take(200).collect::<String>())));
        x
    };
    // Every run's provenance on its pieces (Q6216): `status` and, when no plan draws it, its
    // basis. A pipe or duct no plan draws (derived from another floor's, or inferred from a rule)
    // is also on a layer of its own, apart from the drawn.
    let filled = |r: &MepRun, sy: &MepSystem| {
        let p = super::provenance::made_of_run(r);
        (matches!(sy.kind, MepKind::Pipe | MepKind::Duct) && !p.is_drawn()).then_some(p.as_str())
    };
    let layer_of = |r: &MepRun, sy: &MepSystem, level: &str| match filled(r, sy) {
        Some(p) => mep_layer_name(&format!("{}-{}", sy.name, p.to_ascii_uppercase()), level),
        None => mep_layer_name(&sy.name, level),
    };
    let mark = |r: &MepRun, _sy: &MepSystem, mut x: Vec<RawTag>| {
        let (made, basis) = super::provenance::of_run(r);
        x.extend(super::provenance::tags(made, &basis));
        x
    };
    // What is laid, for joining the ducts and pipes (`bim.chain` walks them, Q6502).
    let mut seg_of: Vec<Option<Handle>> = vec![None; shown.len()];
    let mut fittings_of: Vec<Vec<Handle>> = vec![Vec::new(); shown.len()];
    let mut joint_handles: Vec<(Handle, Vec<usize>)> = Vec::new();
    let mut terminal_handles: Vec<(Handle, &cadaddy_walk3d::MepTerminal)> = Vec::new();
    for (i, s) in shown.iter().enumerate() {
        let (r, sy) = (s.run, s.sy);
        let layer = layer_of(r, sy, &s.level);
        ensure_layer(d, &layer, sy.aci_color());
        let source = source_of(&r.objects);
        let base = run_base(r);
        // Vertical runs (risers): an upright cylinder from bottoms_ft[0] to top_ft.
        if let Some(top) = r.top_ft {
            let Some(&pt) = r.points.first() else { continue };
            let bot = r.bottoms_ft.first().copied().unwrap_or(0.0);
            if top.partial_cmp(&bot) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let (z0, z1) = (s.base_z + bot * upf, s.base_z + top * upf);
            let radius = r.size_in[0] / 2.0 / 12.0 * upf;
            let mut seg_mesh = super::wallgen::empty_mesh();
            add_upright_cylinder(&mut seg_mesh, Vec2::new(pt[0], pt[1]), radius, z0, z1);
            if !seg_mesh.faces.is_empty() {
                // A riser's piece (Q6493): the riser's name on every piece, which piece it is and
                // the floor it passes; the lowest keeps the id the whole riser had.
                let id = match s.cut {
                    Some(c) if c.index > 0 => format!("{}/segment:{}", c.riser, s.level),
                    Some(c) => format!("{}/segment", c.riser),
                    None => format!("{base}/segment"),
                };
                let mut x = mark(r, sy, tags(&s.level, source, sy, "part:segment".into(), &[r.size_in], id));
                if let Some(c) = s.cut {
                    x.extend(riser_tags(c));
                }
                let x = with_elevation(super::provenance::with_run_corrections(x, r), &seg_mesh, s.base_z, upf, true, Some(r));
                if let Ok(h) =
                    d.add(&Space::Model, Common { layer: layer.as_str().into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(seg_mesh))
                {
                    total_runs += 1;
                    if let Some(x) = seg_of.get_mut(i) {
                        *x = Some(h);
                    }
                }
            }
            continue;
        }
        let (ps, counts) = pieces(r, s.base_z, upf, skip_at.get(i).map(Vec::as_slice).unwrap_or_default());
        let mut seg_mesh = super::wallgen::empty_mesh();
        for p in ps.iter().filter(|p| !p.is_fitting()) {
            piece_mesh(&mut seg_mesh, p, upf);
        }
        if !seg_mesh.faces.is_empty() {
            // What the build corrected in the run (its route past gear), the design value beside it.
            let x = super::provenance::with_run_corrections(
                mark(r, sy, tags(&s.level, source, sy, "part:segment".into(), &[r.size_in], format!("{base}/segment"))),
                r,
            );
            let x = with_elevation(x, &seg_mesh, s.base_z, upf, false, Some(r));
            // Its invert (Q6761), then its fall (Q6760): a sloped piece's downstream invert is
            // where its last segment ends, past the bottom it starts at.
            let x = if matches!(sy.kind, MepKind::Pipe) { with_fall(with_invert(x, r), r, upf) } else { with_fall(x, r, upf) };
            if let Ok(h) =
                d.add(&Space::Model, Common { layer: layer.as_str().into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(seg_mesh))
            {
                total_runs += 1;
                if let Some(x) = seg_of.get_mut(i) {
                    *x = Some(h);
                }
            }
        }
        // Each fitting its own object, tagged with its kind.
        let mut nth: BTreeMap<&str, usize> = BTreeMap::new();
        for p in ps.iter().filter(|p| p.is_fitting()) {
            let mut m = super::wallgen::empty_mesh();
            piece_mesh(&mut m, p, upf);
            if m.faces.is_empty() {
                continue;
            }
            let ks = fitting_kind_str(p.kind);
            let n = nth.entry(ks).or_default();
            *n += 1;
            let x = mark(r, sy, tags(&s.level, source, sy, format!("part:fitting:{ks}"), &[p.size_a], format!("{base}/{ks}{n}")));
            let x = with_elevation(x, &m, s.base_z, upf, false, Some(r));
            if let Ok(h) = d.add(&Space::Model, Common { layer: layer.as_str().into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)) {
                total_fittings += 1;
                if let Some(f) = fittings_of.get_mut(i) {
                    f.push(h);
                }
            }
        }
        total_elbows += counts.elbows;
        total_drops += counts.drops;
    }
    // Where runs meet.
    for j in all_joints.iter().take(MAX_SEGS) {
        let Some(s) = shown.get(j.owner) else { continue };
        let mut m = super::wallgen::empty_mesh();
        joint_mesh(&mut m, j, upf);
        if m.faces.is_empty() {
            continue;
        }
        let layer = layer_of(s.run, s.sy, &s.level);
        ensure_layer(d, &layer, s.sy.aci_color());
        let ks = fitting_kind_str(j.kind);
        // The main size, then the smallest other one (a tee's branch, a transition's other end).
        let main = j.ends.iter().find(|e| e.run == j.owner).map_or(s.run.size_in, |e| e.size);
        let other = j
            .ends
            .iter()
            .filter(|e| e.size != main)
            .min_by(|a, b| (a.size[0] * a.size[1].max(1.0)).total_cmp(&(b.size[0] * b.size[1].max(1.0))))
            .map(|e| e.size);
        let sizes: Vec<[f64; 2]> = std::iter::once(main).chain(other).collect();
        let x = mark(
            s.run,
            s.sy,
            tags(&s.level, source_of(&s.run.objects), s.sy, format!("part:fitting:{ks}"), &sizes, format!("{ks}@{:.2},{:.2}", j.at.x, j.at.y)),
        );
        let x = with_elevation(x, &m, s.base_z, upf, false, Some(s.run));
        if let Ok(h) = d.add(&Space::Model, Common { layer: layer.into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)) {
            total_fittings += 1;
            joint_handles.push((h, j.ends.iter().map(|e| e.run).collect()));
            match j.kind {
                FittingKind::Tee => total_tees += 1,
                FittingKind::Cross => total_crosses += 1,
                FittingKind::Transition => total_transitions += 1,
                FittingKind::Reducer => total_reducers += 1,
                FittingKind::Elbow => total_elbows += 1,
                _ => {}
            }
        }
    }

    // -- Terminals: a ceiling one a flat box in the ceiling; a wall- or duct-mounted one (its
    // schedule's mounting, Q6849) a vertical face on its wall, soffit or duct. --
    let side = super::airmount::Rule::load();
    let hosts = if sp.mep.terminals.iter().take(MAX_RUNS).any(|t| side.on_a_side(&sp.mep.air_device_schedule, t)) {
        super::airmount::Hosts::of(d)
    } else {
        super::airmount::Hosts::none()
    };
    for term in sp.mep.terminals.iter().take(MAX_RUNS) {
        let Some(sy) = sp.mep.systems.iter().find(|s| s.name == term.system).filter(|s| s.show) else { continue };
        let Some(level) = sp.level(&term.level) else { continue };
        let layer = mep_layer_name(&sy.name, &level.name);
        ensure_layer(d, &layer, sy.aci_color());

        let center = Vec2::new(term.at[0], term.at[1]);
        let z0 = (level.elevation_ft + term.bottom_ft) * upf;
        let mut m = super::wallgen::empty_mesh();
        let mount = side.mount(&sp.mep.air_device_schedule, term);
        let mut placed = None;
        if term.terminal_kind.starts_with("sprinkler") {
            add_sprinkler_mesh(&mut m, center, &term.terminal_kind, z0, upf);
        } else if mount != super::airmount::Mount::Ceiling {
            let p = super::airmount::place(&side, &hosts, sp, term, mount, level.elevation_ft * upf, upf);
            super::wallgen::add_box(&mut m, p.a, p.b, p.depth, p.z0, p.z1);
            placed = Some(p);
        } else {
            add_terminal_mesh(&mut m, center, term.size_in, z0, upf);
        }

        if !m.faces.is_empty() {
            let source = source_of(&term.objects);
            // A terminal read from no plan object is known by where it is.
            let id = format!("{}/terminal@{:.2},{:.2}", term.objects.first().map_or("", String::as_str), term.at[0], term.at[1]);
            let mut x = tags(&level.name, source, sy, format!("part:terminal:{}", term.terminal_kind), &[term.size_in], id);
            // The sheet its symbol was read from, as equipment says it, and its provenance (Q6216):
            // drawn, else derived or inferred with its basis.
            if !term.source_sheet.is_empty() {
                x.push(t(1000, format!("prop:SOURCE sheet={}", term.source_sheet.chars().take(64).collect::<String>())));
            }
            // What its plan tag says it is (Q6318): its type mark and airflow.
            if !term.tag.trim().is_empty() {
                x.push(t(1000, format!("prop:{TERMINAL_MARK}={}", sanitise(term.tag.trim(), 24))));
            }
            if let Some(c) = term.cfm.filter(|c| c.is_finite() && *c > 0.0) {
                x.push(t(1000, format!("prop:{TERMINAL_CFM}={c}")));
            }
            if term.concealed {
                x.push(t(1000, format!("prop:{TERMINAL_CONCEALED}=drawn dashed: above the ceiling or concealed")));
            }
            // On its wall, soffit or duct (Q6849): its mounting, the face it throws from, its host
            // and the rule that set it there.
            if let Some(p) = &placed {
                x.push(t(1000, format!("prop:MOUNTING={}", mount.as_str())));
                x.push(t(1000, format!("prop:THROW={:.3},{:.3}", p.out.x, p.out.y)));
                match &p.host {
                    Some(h) => {
                        x.push(t(1000, format!("prop:HOST={}", h.kind())));
                        match h {
                            super::airmount::Host::Wall(w) => x.push(t(1000, format!("prop:HOST_WALL={}", w.hex()))),
                            super::airmount::Host::Soffit(w) => x.push(t(1000, format!("prop:HOST_SOFFIT={}", w.hex()))),
                            super::airmount::Host::Duct => {}
                        }
                    }
                    None => {
                        x.push(t(1000, format!("prop:PLACEMENT=review: no wall, soffit or duct within {:.0}' of where it was read", side.reach(1.0))))
                    }
                }
                let what = format!("{} mounted, on its {}", mount.as_str(), p.host.as_ref().map_or("tag's place", |h| h.kind()));
                x.push(t(1000, format!("prop:MOUNT_BASIS={}", side.basis_for(&what))));
            }
            x.extend(super::provenance::tags(term.made, &term.basis));
            // What an edit changed on it, the documents' value beside it (Q6502).
            let x = super::provenance::with_corrections(x, &term.corrections);
            if let Ok(h) = d.add(&Space::Model, Common { layer: layer.into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)) {
                total_terminals += 1;
                terminal_handles.push((h, term));
            }
        }
    }

    let equipment_built = build_equipment_indexed(d, sp, None);
    let total_equipment = equipment_built.len();
    // The ducts and pipes joined: runs that meet, their fittings, terminals and units (Q6502).
    let net = super::mepedit::Net {
        runs: shown
            .iter()
            .enumerate()
            .map(|(i, s)| super::mepedit::NetRun {
                run: s.run,
                kind: s.sy.kind,
                service: cadaddy_walk3d::mepties::service_key(s.sy),
                level: s.level.clone(),
                floor_ft: s.base_z / upf,
                seg: seg_of.get(i).copied().flatten(),
                fittings: fittings_of.get(i).cloned().unwrap_or_default(),
            })
            .collect(),
        joints: joint_handles,
        meets: all_meets,
        terminals: terminal_handles,
        equipment: equipment_built.iter().filter_map(|(k, h)| sp.mep.equipment.get(*k).map(|e| (*h, e))).collect(),
    };
    let total_joined = super::mepedit::join(d, &net, upf);

    // -- Feeders: their raceways where they come in through each gear's entry plates (rows
    // across the gear from one corner; what doesn't fit runs past its edge, so a crowded plate
    // shows), up to the ceiling or down into the slab. --
    let mut total_stubs = 0usize;
    let stubs = if atoms { Vec::new() } else { feeder_stubs(sp, &d.bim_types, upf) };
    for st in stubs {
        let layer = format!("3D-ELEC-RACEWAY-{}", sanitise(&st.level, 16));
        ensure_layer(d, &layer, 1);
        let mut m = super::wallgen::empty_mesh();
        add_upright_cylinder(&mut m, st.at, st.od_in / 24.0 * upf, st.z0, st.z1);
        if m.faces.is_empty() {
            continue;
        }
        let xdata = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, "mep".into()),
            t(1000, st.level.clone()),
            t(1000, Handle(0).hex()),
            t(1000, format!("system:{}", st.feeder.chars().take(60).collect::<String>())),
            t(1000, "kind:conduit".into()),
            t(1000, "part:segment".into()),
        ];
        let floor = sp.level(&st.level).map_or(0.0, |l| l.elevation_ft * upf);
        let xdata = with_elevation(xdata, &m, floor, upf, true, None);
        if d.add(&Space::Model, Common { layer: layer.clone().into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok() {
            total_stubs += 1;
        }
    }

    // -- Grounding: conductors along their routes (drawn an inch thick to be seen), rods, the
    // concrete-encased electrode in its footing, rings and busbars. --
    let mut total_ground = 0usize;
    if let Some(g) = &sp.mep.grounding {
        let inch = upf / 12.0;
        let mut add_ground = |d: &mut Drawing, level: &str, tag: &str, part: &str, m: Mesh| {
            if m.faces.is_empty() {
                return;
            }
            let layer = "3D-GROUNDING".to_string();
            ensure_layer(d, &layer, 3);
            let xdata = vec![
                t(1001, super::wallgen::APP.into()),
                t(1000, "mep".into()),
                t(1000, level.to_string()),
                t(1000, Handle(0).hex()),
                t(1000, "system:grounding".into()),
                t(1000, "kind:grounding".into()),
                t(1000, format!("part:{}", sanitise(part, 40))),
                t(1000, format!("tag:{}", tag.chars().take(60).collect::<String>())),
            ];
            if d.add(&Space::Model, Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok() {
                total_ground += 1;
            }
        };
        let conductor = |path: &[[f64; 3]]| -> Mesh {
            let mut m = super::wallgen::empty_mesh();
            for w in path.windows(2).take(1000) {
                let [a, b] = w else { continue };
                if !(a.iter().chain(b.iter()).all(|v| v.is_finite())) {
                    continue;
                }
                let (pa, pb) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
                if pa.dist(pb) > 1e-9 {
                    super::wallgen::add_box(&mut m, pa, pb, inch, a[2].min(b[2]) * upf - inch / 2.0, a[2].max(b[2]) * upf + inch / 2.0);
                } else if (a[2] - b[2]).abs() > 1e-9 {
                    add_upright_cylinder(&mut m, pa, inch / 2.0, a[2].min(b[2]) * upf, a[2].max(b[2]) * upf);
                }
            }
            m
        };
        for e in g.electrodes.iter().take(MAX_RUNS) {
            add_ground(d, &e.level, &e.tag, "gec", conductor(&e.path));
            let at = Vec2::new(e.at[0], e.at[1]);
            let z = e.z_ft * upf;
            let mut m = super::wallgen::empty_mesh();
            match e.kind.to_ascii_lowercase().as_str() {
                "ground_rod" => {
                    for k in 0..e.count.clamp(1, 50) {
                        let c = at + Vec2::new(f64::from(k) * 6.0 * upf, 0.0);
                        let len = if e.rod_length_ft.is_finite() { e.rod_length_ft.clamp(1.0, 100.0) } else { 10.0 };
                        add_upright_cylinder(&mut m, c, inch * 0.3125, z - len * upf, z);
                    }
                }
                "concrete_encased" if e.length_ft.is_finite() && e.length_ft > 0.0 => {
                    let a = e.angle_deg.to_radians();
                    let end = at + Vec2::new(a.cos(), a.sin()) * (e.length_ft.min(1000.0) * upf);
                    super::wallgen::add_box(&mut m, at, end, inch, z - inch / 2.0, z + inch / 2.0);
                }
                "ground_ring" if e.ring_length_ft.is_finite() && e.ring_length_ft > 0.0 => {
                    let side = e.ring_length_ft.min(4000.0) / 4.0 * upf;
                    let c = [at, at + Vec2::new(side, 0.0), at + Vec2::new(side, side), at + Vec2::new(0.0, side)];
                    for k in 0..4 {
                        let (Some(p), Some(q)) = (c.get(k), c.get((k + 1) % 4)) else { continue };
                        super::wallgen::add_box(&mut m, *p, *q, inch, z - inch / 2.0, z + inch / 2.0);
                    }
                }
                _ => {}
            }
            add_ground(d, &e.level, &e.tag, &e.kind, m);
        }
        for b in g.bonds.iter().take(MAX_RUNS) {
            add_ground(d, &b.level, &b.tag, &format!("bond:{}", b.kind), conductor(&b.path));
        }
        for b in g.busbars.iter().take(MAX_RUNS) {
            let Some(level) = sp.level(&b.level) else { continue };
            let z = if b.z_ft != 0.0 { b.z_ft } else { level.elevation_ft + 7.0 } * upf;
            let at = Vec2::new(b.at[0], b.at[1]);
            let mut m = super::wallgen::empty_mesh();
            super::wallgen::add_box(&mut m, at - Vec2::new(6.0 * inch, 0.0), at + Vec2::new(6.0 * inch, 0.0), inch, z - 2.0 * inch, z + 2.0 * inch);
            add_ground(d, &b.level, &b.tag, "busbar", m);
        }
    }

    json!({
        "mepRuns": total_runs, "elbows": total_elbows, "drops": total_drops, "tees": total_tees, "crosses": total_crosses,
        "transitions": total_transitions, "reducers": total_reducers, "fittings": total_fittings, "terminals": total_terminals, "mepEquipment": total_equipment, "feederRaceways": total_stubs,
        "grounding": total_ground, "mepConnections": total_joined,
    })
}

// ---------------- clashes ----------------

/// How far (feet) a point may be from a room's built ceiling and still be under it: the gap a
/// wall leaves between two rooms' ceilings.
const WALL_GAP_FT: f64 = 1.0;

/// How far (inches) past a wall's face a piece of wiring or pipe may run and still be at the
/// wall: a raceway along the face out of its box (under a wall unit, to the next stud bay).
const WALL_FACE_IN: f64 = 2.0;

/// Heights (feet) a riser's foot or top may miss its floor by and still stand on it or reach it.
const PASS_EPS_FT: f64 = 1.0 / 96.0;

pub(crate) fn run_clashes(s: &mut Session, p: &Value) -> Result<Value> {
    // The runs as the builds lay them: the spec's MEP edits applied (a moved run, an approved
    // clash fix: Q6381).
    let (mut sp, _) = current(s, "model.clashes")?;
    let _ = super::mepedit::apply(&mut sp);
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let tol = p.get("tolerance_in").and_then(Value::as_f64).filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(0.0) / 12.0 * upf;
    let d = s.doc()?;
    let mut out: Vec<Value> = Vec::new();
    let r6 = |v: f64| (v * 1000.0).round() / 1000.0;
    // Every run's pieces, with its system and room.
    struct Item<'a> {
        run: &'a MepRun,
        piece: Piece,
        w: f64,
        /// A conduit or cable dropping down a wall to its device, or a riser's piece through
        /// its storey (Q6493): below the ceiling by design.
        drop: bool,
        /// A riser's piece that runs on through the floor over it into the next storey's piece
        /// (Q6493): in the floor structure by design (its penetration).
        through_up: bool,
    }
    let wiring = |sys: &str| {
        sp.mep
            .systems
            .iter()
            .find(|x| x.name == sys)
            .is_some_and(|x| matches!(x.kind, cadaddy_walk3d::MepKind::Conduit | cadaddy_walk3d::MepKind::Cable))
    };
    let mut items: Vec<Item> = Vec::new();
    // A riser through several storeys is a piece per storey, each in its own level's scope (Q6493).
    let given = sp.mep.runs.get(..sp.mep.runs.len().min(MAX_RUNS)).unwrap_or_default();
    let storeys = super::risercut::all_storey_runs(&sp, given, MAX_RUNS);
    for (_, st) in &storeys {
        let r: &MepRun = &st.run;
        let Some(level) = sp.level(&r.level) else { continue };
        let w = r.size_in[0] / 12.0 * upf;
        // Vertical runs (risers): a single-point piece spanning bottom to top.
        if let Some(top) = r.top_ft {
            if let Some(&pt) = r.points.first() {
                let bot = r.bottoms_ft.first().copied().unwrap_or(0.0);
                let z0 = (level.elevation_ft + bot) * upf;
                let z1 = (level.elevation_ft + top) * upf;
                let at = Vec2::new(pt[0], pt[1]);
                // Ending at a device's height above its floor (an outlet, a switch), not on it.
                // A riser drawn a storey at a time (Q6505): standing on its floor (or coming up
                // through it) and reaching the floor over it (with no floor over it, past its
                // ceiling: up through the roof) passes through the storey, below the ceiling and
                // through the floor structure by design.
                let above = sp
                    .levels
                    .iter()
                    .map(|l| l.elevation_ft)
                    .filter(|e| e.is_finite() && *e > level.elevation_ft + 1e-6)
                    .fold(f64::INFINITY, f64::min);
                // Reaching the floor over it: the next level's floor, or the storey's own floor to
                // floor where the levels give one (a stack drawn up to the storey's height).
                let next = if above.is_finite() { above - level.elevation_ft } else { level.ceiling_ft };
                let own = Some(level.height_ft).filter(|h| h.is_finite() && *h > 0.0);
                let reach = own.map_or(next, |h| if next.is_finite() { next.min(h) } else { h });
                let passes = bot <= PASS_EPS_FT && top.is_finite() && reach.is_finite() && top >= reach - PASS_EPS_FT;
                // Wiring standing below the ceiling goes to or from a device or gear down or up
                // its wall (or out of the floor into the gear, a stub-up out of the ground):
                // where it belongs (Q6386).
                let drop = st.cut.is_some() || passes || (wiring(&r.system) && bot < level.ceiling_ft);
                let through_up = passes || st.cut.as_ref().is_some_and(|c| c.index + 1 < c.count);
                items.push(Item { run: r, piece: Piece::segment(at, at, z0, z1, r.size_in), w, drop, through_up });
            }
            continue;
        }
        let (ps, _) = pieces(r, level.elevation_ft * upf, upf, &[]);
        items.extend(ps.into_iter().filter(|p| !p.is_fitting()).map(|piece| Item { run: r, piece, w, drop: false, through_up: false }));
    }
    // The built model the pieces are measured against: ceilings, walls and the runs' own built
    // objects, each on its own level's plan (Q6386).
    let scope = clashscope::Scope::of(d);
    // The objects a clash names (Q6386): the run's built pieces beside it (what the model shows
    // and selects), then the plan objects it was read from.
    let plan_handles = |r: &MepRun| r.objects.iter().filter(|o| u64::from_str_radix(o, 16).is_ok()).take(5).cloned().collect::<Vec<String>>();
    let handles = |it: &Item, near: Vec2| {
        let mut hs: Vec<String> = scope
            .named(&it.run.system, &it.run.level, it.piece.a, it.piece.b, it.piece.z0, it.piece.z1, it.w, near, upf)
            .into_iter()
            .map(|h| h.hex())
            .collect();
        for o in plan_handles(it.run) {
            if !hs.contains(&o) {
                hs.push(o);
            }
        }
        hs
    };
    // A whole run's (a hoistway's, an attached model's clash): its built pieces nearest `near`.
    let run_handles = |r: &MepRun, near: Vec2| {
        // At whatever height it runs (under the slab, up a riser): its level and system scope it.
        let (z0, z1) = (f64::NEG_INFINITY, f64::INFINITY);
        let pts: Vec<Vec2> = r.points.iter().take(MAX_SEGS).map(|p| Vec2::new(p[0], p[1])).collect();
        let w = r.size_in[0] / 12.0 * upf;
        let seg = pts
            .windows(2)
            .filter_map(|s| Some((*s.first()?, *s.get(1)?)))
            .min_by(|x, y| clashscope::point_seg(near, x.0, x.1).total_cmp(&clashscope::point_seg(near, y.0, y.1)));
        let (a, b) = seg.or_else(|| pts.first().map(|p| (*p, *p))).unwrap_or((near, near));
        let mut hs: Vec<String> = scope.named(&r.system, &r.level, a, b, z0, z1, w, near, upf).into_iter().map(|h| h.hex()).collect();
        for o in plan_handles(r) {
            if !hs.contains(&o) {
                hs.push(o);
            }
        }
        hs
    };
    // The ceiling over a plan point of a level: the smallest built one round it, else the level's.
    let ceiling_of = |level: &cadaddy_walk3d::Level, p: Vec2| {
        scope.ceiling_at(&level.name, p, WALL_GAP_FT * upf).unwrap_or((level.elevation_ft + level.ceiling_ft) * upf)
    };
    for it in &items {
        let Some(level) = sp.level(&it.run.level) else { continue };
        let mid = (it.piece.a + it.piece.b) * 0.5;
        // Below the ceiling of the room it passes through (else the level's). A piece under its
        // own floor (a drain under the slab, a duct in the floor/ceiling space under it) is
        // measured against the storey under it, if there is one (underground otherwise); a piece
        // of wiring or pipe inside built walls (or along a wall's face to its box) runs concealed
        // in them; a roof has no ceiling (Q6386).
        let floor = level.elevation_ft * upf;
        let roof = super::wallgen::roof_level(&sp.levels, &level.name);
        let hung = if it.drop || (roof && it.piece.z0 >= floor - tol) {
            None
        } else if it.piece.z0 < floor - tol {
            storey_under(&sp, level).and_then(|under| {
                let p = super::risercut::carry(&sp, [mid.x, mid.y], &level.name, &under.name);
                let ceiling = ceiling_of(under, Vec2::new(p[0], p[1]));
                (it.piece.z0 < ceiling - tol).then_some((ceiling, Some(under.name.as_str())))
            })
        } else {
            let ceiling = ceiling_of(level, mid);
            let concealed = it.run.source_sheet == super::conduitroute::IN_WALL
                || (in_wall_kind(&sp, &it.run.system) && scope.in_walls(&level.name, it.piece.a, it.piece.b, it.w / 2.0 + WALL_FACE_IN / 12.0 * upf));
            (it.piece.z0 < ceiling - tol && !concealed).then_some((ceiling, None))
        };
        if let Some((ceiling, under)) = hung {
            let by = (ceiling - it.piece.z0) / upf * 12.0;
            let message = match under {
                Some(u) => {
                    format!("{} hangs {} below the ceiling of {u} (under the floor of {})", it.run.system, cadaddy_walk3d::inches(by), it.run.level)
                }
                None => format!("{} hangs {} below the ceiling", it.run.system, cadaddy_walk3d::inches(by)),
            };
            out.push(json!({
                key::KIND: "below_ceiling", "systems": [it.run.system], key::LEVEL: under.unwrap_or(&it.run.level),
                "message": message,
                "at": [r6(mid.x), r6(mid.y)], "by_in": r6(by), "handles": handles(it, mid),
            }));
        }
        let above = sp.levels.iter().map(|l| l.elevation_ft).filter(|e| *e > level.elevation_ft + 1e-6).fold(f64::INFINITY, f64::min);
        if above.is_finite() && !it.through_up {
            let structure = (above - SLAB_FT) * upf;
            if it.piece.z1 > structure + tol {
                out.push(json!({
                    key::KIND: "into_structure", "systems": [it.run.system], key::LEVEL: it.run.level,
                    "message": format!("{} reaches {} into the floor structure above", it.run.system, cadaddy_walk3d::inches((it.piece.z1 - structure) / upf * 12.0)),
                    "at": [r6(mid.x), r6(mid.y)], "by_in": r6((it.piece.z1 - structure) / upf * 12.0), "handles": handles(it, mid),
                }));
            }
        }
    }
    // Runs of two systems crossing: plan distance under their half-widths, heights overlapping.
    let n = items.len().min(20_000);
    for i in 0..n {
        for j in i + 1..n {
            let (Some(a), Some(b)) = (items.get(i), items.get(j)) else { continue };
            if a.run.system == b.run.system || a.run.level != b.run.level {
                continue;
            }
            let zo = a.piece.z1.min(b.piece.z1) - a.piece.z0.max(b.piece.z0);
            if zo <= tol {
                continue;
            }
            let dist = seg_seg(a.piece.a, a.piece.b, b.piece.a, b.piece.b);
            let clear = (a.w + b.w) / 2.0;
            if dist + tol < clear {
                let at = closest_mid(a.piece.a, a.piece.b, b.piece.a, b.piece.b);
                out.push(json!({
                    key::KIND: "crossing", "systems": [a.run.system, b.run.system], key::LEVEL: a.run.level,
                    "message": format!("{} crosses {} ({} overlap in height)", a.run.system, b.run.system, cadaddy_walk3d::inches(zo / upf * 12.0)),
                    "at": [r6(at.x), r6(at.y)], "by_in": r6(zo / upf * 12.0),
                    "handles": handles(a, at).into_iter().chain(handles(b, at)).collect::<Vec<_>>(),
                }));
            }
        }
    }
    // Through a column (its outline taken back onto its own level's plan, as the runs are).
    let columns: Vec<(Handle, String, cadaddy_geom::Bounds2, f64, f64)> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("column"))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.z), hi.max(v.z)));
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            let off = super::bspec::stacked_by(e);
            let b = cadaddy_geom::Bounds2 { min: b.min - off, max: b.max - off };
            Some((e.handle, super::bspec::made_level(e).unwrap_or_default(), b, z0, z1))
        })
        .collect();
    for it in &items {
        for (h, clevel, b, z0, z1) in &columns {
            if !clevel.is_empty() && !clevel.eq_ignore_ascii_case(&it.run.level) {
                continue;
            }
            let inside = b.expand(it.w / 2.0 - tol);
            let hits = (0..=20).any(|k| inside.contains(it.piece.a + (it.piece.b - it.piece.a) * (f64::from(k) / 20.0)));
            if hits && it.piece.z0 < *z1 && it.piece.z1 > *z0 {
                out.push(json!({
                    key::KIND: "column", "systems": [it.run.system], key::LEVEL: it.run.level,
                    "message": format!("{} runs through a column", it.run.system),
                    "at": [r6(b.center().x), r6(b.center().y)], "by_in": 0.0,
                    "handles": handles(it, b.center()).into_iter().chain([h.hex()]).collect::<Vec<_>>(),
                }));
            }
        }
    }
    // Through an elevator hoistway: the shaft is closed floor to roof, nothing runs through it.
    for r in sp.mep.runs.iter().take(MAX_RUNS) {
        let Some(shaft) = super::guided::hoistway_crossed(r, &sp.circulation, upf) else { continue };
        let n = shaft.rects.len().max(1) as f64;
        let mid = shaft.rects.iter().fold([0.0, 0.0], |m, [a, b]| [m[0] + (a[0] + b[0]) / 2.0 / n, m[1] + (a[1] + b[1]) / 2.0 / n]);
        out.push(json!({
            key::KIND: "hoistway", "systems": [r.system], key::LEVEL: r.level,
            "message": format!("{} runs through the elevator hoistway ({})", r.system, shaft.name),
            "at": [r6(mid[0]), r6(mid[1])], "by_in": 0.0, "handles": run_handles(r, Vec2::new(mid[0], mid[1])),
        }));
    }
    // Into the objects of attached IFC models (architecture, structure from other programs), in
    // building coordinates: each level's plan base taken off.
    if p.get("references").and_then(Value::as_bool).unwrap_or(true) && !super::ifcref::ref_names(d).is_empty() {
        let bases = cadaddy_walk3d::level_bases(d, &sp.to_rules());
        let ignore: Option<Vec<String>> =
            p.get("ignore_classes").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).take(64).map(str::to_string).collect());
        let mut pieces_ref = Vec::new();
        for (ri, r) in sp.mep.runs.iter().enumerate().take(MAX_RUNS) {
            let Some(level) = sp.level(&r.level) else { continue };
            let base = bases.iter().find(|(n, _)| n.eq_ignore_ascii_case(&level.name)).map_or(Vec2::ZERO, |(_, b)| *b);
            let base = if base.is_finite() { base } else { Vec2::ZERO };
            let (ps, _) = pieces(r, level.elevation_ft * upf, upf, &[]);
            let w = r.size_in[0] / 12.0 * upf;
            for pc in ps.into_iter().filter(|p| !p.is_fitting()) {
                if pieces_ref.len() >= MAX_SEGS {
                    break;
                }
                pieces_ref.push(super::ifcref::RunPiece {
                    system: &r.system,
                    run: ri,
                    a: pc.a - base,
                    b: pc.b - base,
                    z0: pc.z0,
                    z1: pc.z1,
                    w,
                    handles: run_handles(r, (pc.a + pc.b) * 0.5),
                    base,
                });
            }
        }
        out.extend(super::ifcref::clashes(d, &pieces_ref, tol, upf, ignore.as_deref()));
    }
    // Same-trade clashes: built walls overlapping each other (model.issues lists them too).
    if p.get("same_trade").and_then(Value::as_bool).unwrap_or(true) {
        for o in super::verify::wall_overlaps(d) {
            out.push(json!({
                key::KIND: "walls_overlap", "category": "same_trade", "systems": ["architecture"], key::LEVEL: o.level,
                "message": format!("two walls overlap over {:.1} sq ft (model.issues kind walls_overlap)", o.area / (upf * upf)),
                "at": [r6(o.at.x), r6(o.at.y)], "by_in": 0.0, "handles": o.handles.iter().map(|h| h.hex()).collect::<Vec<_>>(),
            }));
        }
    }
    let cap = p.get("max_clashes").and_then(Value::as_u64).map(|v| v as usize).unwrap_or(5_000).min(50_000);
    let total = out.len();
    let truncated = total > cap;
    out.truncate(cap);
    // A re-run: what was decided about each clash last time carries over to the same clash now.
    if let Some(prev) = p.get("previous").and_then(Value::as_array) {
        let radius = p.get("match_ft").and_then(Value::as_f64).filter(|f| f.is_finite() && *f >= 0.0).unwrap_or(2.0).min(100.0) * upf;
        let prev: Vec<&Value> = prev.iter().take(MAX_PREVIOUS).collect();
        let gone = carry_previous(&mut out, &prev, radius);
        return Ok(json!({ "total": total, "truncated": truncated, "clashes": out, "gone": gone }));
    }
    Ok(json!({ "total": total, "truncated": truncated, "clashes": out }))
}

/// The storey under `level`: the highest level below its floor (none: it stands on the ground).
fn storey_under<'a>(sp: &'a BuildingSpec, level: &cadaddy_walk3d::Level) -> Option<&'a cadaddy_walk3d::Level> {
    sp.levels
        .iter()
        .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && l.elevation_ft < level.elevation_ft - 1e-6)
        .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
}

/// A system whose runs may run concealed inside a wall (Q6386): conduit, cable and pipe (a
/// raceway along the studs, a pipe in a chase wall), not duct.
fn in_wall_kind(sp: &BuildingSpec, system: &str) -> bool {
    sp.mep.systems.iter().find(|x| x.name == system).is_some_and(|x| matches!(x.kind, MepKind::Conduit | MepKind::Cable | MepKind::Pipe))
}

/// The most earlier clashes a re-run matches against (the detector's own cap).
const MAX_PREVIOUS: usize = 5_000;
/// What a person decided about a clash, carried from one run to the next.
const TRIAGE_FIELDS: [&str; 5] = ["id", "status", "trade", "notes", "author"];

/// The key a clash keeps from one run to the next: what kind it is, the level, the systems
/// involved (in any order) and the attached model's element for a reference clash, never the
/// objects' handles (rebuilding the model or re-reading the prints gives them new ones).
pub fn clash_match_key(c: &Value) -> String {
    let kind = c.get(key::KIND).and_then(Value::as_str).unwrap_or("");
    let level = c.get(key::LEVEL).and_then(Value::as_str).or_else(|| c.pointer("/reference/level").and_then(Value::as_str)).unwrap_or("");
    let mut systems: Vec<String> =
        c.get("systems").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_ascii_uppercase).collect();
    systems.sort();
    let guid = c.pointer("/reference/guid").and_then(Value::as_str).unwrap_or("");
    format!("{kind}|{}|{}|{guid}", level.to_ascii_uppercase(), systems.join("+"))
}

fn clash_at(c: &Value) -> Option<Vec2> {
    let a = c.get("at").and_then(Value::as_array)?;
    let v = Vec2::new(a.first().and_then(Value::as_f64)?, a.get(1).and_then(Value::as_f64)?);
    v.is_finite().then_some(v)
}

/// Match a run's clashes with the previous run's: the same key ([`clash_match_key`]) and within
/// `radius` drawing units on the plan, the closest pairs first. A matched clash takes the earlier
/// one's id, status, trade, notes and author; the earlier clashes nothing matched (fixed, or
/// moved further than `radius`) are returned.
fn carry_previous(out: &mut [Value], prev: &[&Value], radius: f64) -> Vec<Value> {
    let keys: Vec<String> = out.iter().map(clash_match_key).collect();
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (pi, pc) in prev.iter().enumerate() {
        let (pk, Some(pa)) = (clash_match_key(pc), clash_at(pc)) else { continue };
        for (ni, nc) in out.iter().enumerate() {
            if keys.get(ni) != Some(&pk) {
                continue;
            }
            if let Some(na) = clash_at(nc) {
                let d = pa.dist(na);
                if d <= radius {
                    pairs.push((d, pi, ni));
                }
            }
            if pairs.len() >= MAX_PREVIOUS * 20 {
                break;
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut prev_used = vec![false; prev.len()];
    let mut new_used = vec![false; out.len()];
    for (_, pi, ni) in pairs {
        if prev_used.get(pi).copied().unwrap_or(true) || new_used.get(ni).copied().unwrap_or(true) {
            continue;
        }
        if let (Some(pu), Some(nu), Some(pc), Some(nc)) = (prev_used.get_mut(pi), new_used.get_mut(ni), prev.get(pi), out.get_mut(ni)) {
            *pu = true;
            *nu = true;
            if let Some(obj) = nc.as_object_mut() {
                for f in TRIAGE_FIELDS {
                    if let Some(v) = pc.get(f).filter(|v| !v.is_null()) {
                        obj.insert(f.to_string(), v.clone());
                    }
                }
            }
        }
    }
    prev.iter().zip(&prev_used).filter(|(_, used)| !**used).map(|(c, _)| (*c).clone()).collect()
}

/// The convex hull of points (a ceiling's outline from its mesh), counterclockwise.
pub(crate) fn hull(pts: &[Vec2]) -> Vec<Vec2> {
    let mut p: Vec<Vec2> = pts.iter().copied().filter(|q| q.is_finite()).collect();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| a.dist(*b) < 1e-9);
    if p.len() < 3 {
        return p;
    }
    let mut h: Vec<Vec2> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for q in it {
            while h.len() >= start + 2 {
                let (a, b) = (h[h.len() - 2], h[h.len() - 1]);
                if (b - a).cross(*q - a) <= 0.0 {
                    h.pop();
                } else {
                    break;
                }
            }
            h.push(*q);
        }
        h.pop();
    }
    h
}

/// The shortest distance between two plan segments.
fn seg_seg(a: Vec2, b: Vec2, c: Vec2, e: Vec2) -> f64 {
    let (r, s) = (b - a, e - c);
    let den = r.cross(s);
    if den.abs() > 1e-12 {
        let t = (c - a).cross(s) / den;
        let u = (c - a).cross(r) / den;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            return 0.0;
        }
    }
    seg_dist(a, c, e).min(seg_dist(b, c, e)).min(seg_dist(c, a, b)).min(seg_dist(e, a, b))
}

fn closest_mid(a: Vec2, b: Vec2, c: Vec2, e: Vec2) -> Vec2 {
    let (r, s) = (b - a, e - c);
    let den = r.cross(s);
    if den.abs() > 1e-12 {
        let t = ((c - a).cross(s) / den).clamp(0.0, 1.0);
        return a + r * t;
    }
    (a + b + c + e) * 0.25
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    #[test]
    fn a_plans_title_names_the_system_of_its_untagged_piping() {
        assert_eq!(plan_system("PLUMBING LEVEL 2 - SANITARY"), Some("SAN"));
        assert_eq!(plan_system("Waste and Vent Plan"), Some("SAN"));
        assert_eq!(plan_system("STORM DRAINAGE PLAN"), Some("ST"));
        assert_eq!(plan_system("SANITARY AND STORM PLAN"), None, "two systems");
        assert_eq!(plan_system("ROOF STORM PLAN"), Some("ST"));
        assert_eq!(plan_system("VENT PLAN"), Some("V"));
        // Water (cold, hot, return) needs its tags; a title of nothing names nothing.
        assert_eq!(plan_system("PLUMBING LEVEL 1 - WATER"), None);
        assert_eq!(plan_system("FLOOR PLAN"), None);
    }

    #[test]
    fn a_prints_grey_background_is_screened_and_its_black_and_colours_are_not() {
        use cadaddy_doc::color::{Color, Rgb};
        assert!(screened(&Color::True(Rgb(171, 171, 171))));
        assert!(screened(&Color::Index(253)));
        assert!(!screened(&Color::Index(7)));
        assert!(!screened(&Color::True(Rgb(0, 0, 0))));
        assert!(!screened(&Color::True(Rgb(0, 0, 255))));
        assert!(!screened(&Color::ByLayer));
    }

    #[test]
    fn a_callout_box_is_an_outline_and_a_pipe_is_not() {
        let p = |v: &[(f64, f64)]| v.iter().map(|(x, y)| Vec2::new(*x, *y)).collect::<Vec<_>>();
        // Inches. A callout's box round two baths (15' x 9'), then its leader down to the bubble.
        let boxed = p(&[(0.0, 0.0), (180.0, 0.0), (180.0, 108.0), (0.0, 108.0), (0.0, 3.0), (90.0, -2.0), (90.0, -60.0)]);
        assert!(is_outline(&boxed, 12.0));
        // A main with branches off it (an L and a T), traced out and back along a branch.
        let main = p(&[(0.0, 0.0), (300.0, 0.0), (300.0, -48.0), (300.0, 0.0), (420.0, 0.0), (420.0, 60.0)]);
        assert!(!is_outline(&main, 12.0));
        // A pipe drawn as its two edges (2" apart) out and back: thin, no area: not an outline.
        let edges = p(&[(0.0, 0.0), (240.0, 0.0), (240.0, 2.0), (0.0, 2.0), (0.0, 0.5)]);
        assert!(!is_outline(&edges, 12.0));
        // A fitting drawn round (a 1' square): too small to be an outline.
        let fitting = p(&[(0.0, 0.0), (12.0, 0.0), (12.0, 12.0), (0.0, 12.0), (0.0, 0.0)]);
        assert!(!is_outline(&fitting, 12.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6761: an 8 in sewer whose plans print `IE -5.00` at both ends is built with its bore's
    /// inside bottom at the invert: each built segment carries `invert` -5.00 (the printed value)
    /// and its centreline sits half its bore above it (-4.67 ft), never at the invert. A sloped
    /// one carries its downstream invert too. A pressure pipe has none. Before: no invert on the
    /// pieces, so nothing said which height of the pipe the printed invert was.
    #[test]
    fn a_sewers_printed_invert_is_its_bores_bottom_and_its_centreline_half_a_bore_above() {
        let mut sp = BuildingSpec {
            units_per_foot: 12.0,
            levels: serde_json::from_value(json!([{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.0, "ceiling_ft": 9.0}])).unwrap(),
            ..Default::default()
        };
        sp.mep.systems = serde_json::from_value(json!([
            {"name": "P-UG-SAN", "layer": "P-UG-SAN", "kind": "pipe", "size_in": [4, 0], "bottom_ft": -2.0},
            {"name": "CW", "layer": "P-CW", "kind": "pipe", "size_in": [1, 0], "bottom_ft": 9.0}
        ]))
        .unwrap();
        let run = |system: &str, y: f64, bottoms: &[f64], slope: f64| -> MepRun {
            serde_json::from_value(json!({"system": system, "level": "Level 1", "points": [[0, y], [240, y], [480, y]], "size_in": [8, 0],
                "bottoms_ft": bottoms, "height_source": "drawn: invert \"IE -5.00\" (C-1)", "slope_in_per_ft": slope}))
            .unwrap()
        };
        sp.mep.runs =
            vec![run("P-UG-SAN", 0.0, &[-5.0, -5.0], 0.0), run("P-UG-SAN", 600.0, &[-5.0, -5.25], 0.125), run("CW", 1200.0, &[9.0, 9.0], 0.0)];
        let mut d = Drawing::default();
        build(&mut d, &sp);
        let segs: Vec<(Vec<RawTag>, f64, f64)> = d
            .model
            .iter()
            .filter(|e| e.common.xdata.iter().any(|t| t.value == "part:segment"))
            .filter_map(|e| match &e.kind {
                EntityKind::Mesh(m) => super::super::mepatoms::build::z_range(m).map(|(z0, z1)| (e.common.xdata.to_vec(), z0, z1)),
                _ => None,
            })
            .collect();
        assert_eq!(segs.len(), 3, "one segment object per run");
        let num = |x: &[RawTag], k: &str| cadaddy_doc::props::read(x).get(k).and_then(|p| p.value.as_f64());
        // Ordered by height: the sloped sewer's lowest piece first.
        let mut segs = segs;
        segs.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (sloped, flat, water) = (&segs[0], &segs[1], &segs[2]);
        assert_eq!(num(&flat.0, "invert"), Some(-5.0), "the printed invert");
        assert_eq!(num(&flat.0, "invert_end"), None, "a flat run: one invert");
        let centre_ft = (flat.1 + flat.2) / 2.0 / 12.0;
        assert!((centre_ft - (-5.0 + 4.0 / 12.0)).abs() < 1e-6, "centreline = invert + half the 8 in bore: {centre_ft}");
        assert!((flat.1 / 12.0 - -5.0).abs() < 1e-6, "the bore's bottom at the invert: {}", flat.1 / 12.0);
        assert_eq!(num(&sloped.0, "invert"), Some(-5.0));
        // Each bottom is its segment's upstream invert and the segment falls along its slope
        // (Q6760), so the downstream invert is where the last segment ends, as built: -5.25 less
        // 20 ft at 1/8 in/ft (Q6800 merge of Q6761 with Q6760).
        let end = -5.25 - 0.125 / 12.0 * 20.0;
        assert!(num(&sloped.0, "invert_end").is_some_and(|v| (v - end).abs() < 1e-3), "{:?} vs {end}", num(&sloped.0, "invert_end"));
        assert!((sloped.1 / 12.0 - end).abs() < 1e-6, "the body ends at it: {}", sloped.1 / 12.0);
        assert_eq!(num(&water.0, "invert"), None, "a pressure pipe has no invert");
        let src = cadaddy_doc::props::read(&flat.0).get("invert").map(|p| p.source.clone());
        assert!(src.is_some_and(|s| !matches!(s.kind, cadaddy_doc::props::SourceKind::Default)), "where the printed invert came from");
    }

    /// Q6410: a round pipe or duct segment draws its two rims and its sides, not the fan of
    /// triangles its flat end caps are made of.
    #[test]
    fn a_round_segment_draws_its_rims_not_its_cap_fans() {
        let mut m = super::super::wallgen::empty_mesh();
        add_round_segment(&mut m, Vec2::new(10.0, 5.0), Vec2::new(70.0, 25.0), 3.0, 100.0, 106.0);
        let n = ROUND_SIDES as usize;
        // Before: every triangle's edges, each cap's n - 3 diagonals with them.
        let mut before = m.clone();
        before.faces.iter_mut().for_each(|f| f.hidden = 0);
        assert_eq!(before.edges().len(), 3 * n + 2 * (n - 3));
        // Now: the two rims and a line along the side at each corner.
        assert_eq!(m.edges().len(), 3 * n, "{:?}", m.edges());
        let mut again = m.clone();
        again.hide_flat_seams();
        assert_eq!(again.edges(), m.edges(), "no seam left inside a flat cap");
        // A round elbow and a round-to-round reducer cap their ends the same way.
        let mut m = super::super::wallgen::empty_mesh();
        add_elbow(&mut m, Vec2::new(0.0, 0.0), 6.0, 100.0, 106.0, Vec2::X, Vec2::Y, true);
        let mut l = super::super::wallgen::empty_mesh();
        add_loft(&mut l, Vec2::new(0.0, 0.0), Vec2::new(12.0, 0.0), ([8.0, 0.0], 100.0), ([6.0, 0.0], 101.0), 12.0);
        for (what, m) in [("elbow", m), ("reducer", l)] {
            assert!(!m.faces.is_empty(), "{what}");
            let mut before = m.clone();
            before.faces.iter_mut().for_each(|f| f.hidden = 0);
            assert_eq!(before.edges().len() - m.edges().len(), 2 * (n - 3), "{what}: each cap's n - 3 diagonals hidden");
            let mut again = m.clone();
            again.hide_flat_seams();
            assert_eq!(again.edges(), m.edges(), "{what}: no seam left inside a flat cap");
        }
    }

    #[test]
    fn a_label_lettered_on_a_pipe_names_that_pipe_not_the_one_beside_it() {
        use cadaddy_doc::{HAlign, Text, VAlign};
        let v = Vec2::new;
        let text = |at: Vec2, value: &str, rotation: f64, halign: HAlign, valign: VAlign| {
            let left = halign == HAlign::Left && valign == VAlign::Baseline;
            Entity::new(
                Handle(0x40),
                EntityKind::Text(Text {
                    insert: Vec3::new(at.x, at.y, 0.0),
                    align_pt: if left { None } else { Some(Vec3::new(at.x, at.y, 0.0)) },
                    height: 9.0,
                    value: value.into(),
                    rotation,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign,
                    valign,
                }),
            )
        };
        // Two mains 12 units apart (y 0 and 12); a label set on the upper one, its baseline 4.5
        // under it: nearer the lower main by its corner, on the upper by its lettering.
        let lower: Vec<Vec2> = vec![v(0.0, 0.0), v(400.0, 0.0)];
        let upper: Vec<Vec2> = vec![v(0.0, 12.0), v(400.0, 12.0)];
        let paths: Vec<&[Vec2]> = vec![lower.as_slice(), upper.as_slice()];
        let tag = text(v(100.0, 7.5), "2\" CW", 0.0, HAlign::Left, VAlign::Baseline);
        let line = label_line(Some(&tag), v(100.0, 7.5), 9.0, 5);
        assert!((line[0].y - 12.0).abs() < 1e-9 && (line[1].y - 12.0).abs() < 1e-9, "{line:?}");
        assert!(line[1].x > line[0].x + 20.0, "{line:?}");
        assert_eq!(label_host(line, 9.0, &paths), Some(1));
        // Centred, turned to a vertical pipe: along x = 50, centred on its point.
        let tag = text(v(50.0, 100.0), "2\" CW", std::f64::consts::FRAC_PI_2, HAlign::Center, VAlign::Middle);
        let line = label_line(Some(&tag), v(50.0, 100.0), 9.0, 5);
        assert!(line.iter().all(|p| (p.x - 50.0).abs() < 1e-9), "{line:?}");
        assert!((line[0].y + line[1].y - 200.0).abs() < 1e-9, "{line:?}");
        let riser: Vec<Vec2> = vec![v(50.0, 20.0), v(50.0, 300.0)];
        assert_eq!(label_host(line, 9.0, &[riser.as_slice(), upper.as_slice()]), Some(0));
        // Above the upper main (its middle 16.5 over it): on no line of its own.
        let tag = text(v(100.0, 24.0), "2\" CW", 0.0, HAlign::Left, VAlign::Baseline);
        let line = label_line(Some(&tag), v(100.0, 24.0), 9.0, 5);
        assert_eq!(label_host(line, 9.0, &paths), None);
        // Across a line (a riser through a horizontal label) is not along it; no entity: a point.
        assert_eq!(label_host([v(40.0, 100.0), v(80.0, 100.0)], 9.0, &[riser.as_slice()]), None);
        assert_eq!(label_line(None, v(3.0, 4.0), 9.0, 5), [v(3.0, 4.0), v(3.0, 4.0)]);
        // A label of one point (a leader's arrow) is on the line it touches.
        assert_eq!(label_host([v(200.0, 11.0), v(200.0, 11.0)], 9.0, &paths), Some(1));
        assert_eq!(label_host([v(200.0, 6.0), v(200.0, 6.0)], 9.0, &paths), None);
        // Hostile heights.
        assert_eq!(label_host(line, f64::NAN, &paths), None);
        assert_eq!(label_line(Some(&tag), v(100.0, 24.0), f64::INFINITY, 5), [v(100.0, 24.0), v(100.0, 24.0)]);
    }

    #[test]
    fn two_mains_side_by_side_each_take_the_label_lettered_on_it() {
        use cadaddy_doc::{HAlign, Line, Text, VAlign};
        use cadaddy_walk3d::Level;
        let mut n = 0x100u64;
        let mut ents: Vec<Arc<Entity>> = Vec::new();
        let mut line = |a: (f64, f64), b: (f64, f64), ents: &mut Vec<Arc<Entity>>| {
            n += 1;
            ents.push(Arc::new(Entity::new(Handle(n), EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }))));
        };
        // Inches. Two 2" pipes drawn as their edges, their middles 12 apart (y 0 and 12), each
        // broken where its labels are set; the upper one's branch drops across the lower into a
        // room below, the lower drawn broken under it (the branch's end nearer than its own next
        // length).
        let w = 2.375;
        for (y, gaps) in [(0.0, vec![(300.0, 330.0), (792.0, 806.0), (900.0, 930.0)]), (12.0, vec![(600.0, 630.0), (1300.0, 1330.0)])] {
            let mut x = 0.0;
            for (g0, g1) in gaps.iter().copied().chain([(1600.0, 1600.0)]) {
                for e in [y - w / 2.0, y + w / 2.0] {
                    line((x, e), (g0, e), &mut ents);
                }
                // Each length's ends closed across.
                for c in [x, g0] {
                    line((c, y - w / 2.0), (c, y + w / 2.0), &mut ents);
                }
                x = g1;
            }
        }
        for e in [800.0 - w / 2.0, 800.0 + w / 2.0] {
            line((e, 12.0 - w / 2.0), (e, -240.0), &mut ents);
        }
        line((800.0 - w / 2.0, -240.0), (800.0 + w / 2.0, -240.0), &mut ents);
        n += 1;
        let text = |h: u64, at: (f64, f64), value: &str, height: f64| {
            Arc::new(Entity::new(
                Handle(h),
                EntityKind::Text(Text {
                    insert: Vec3::new(at.0, at.1, 0.0),
                    align_pt: None,
                    height,
                    value: value.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: HAlign::Left,
                    valign: VAlign::Baseline,
                }),
            ))
        };
        // Each label in a break of its own pipe, its baseline 4" under the pipe's middle: by its
        // corner the upper pipe's labels are as near the lower pipe as the upper.
        for (k, (at, v)) in
            [((301.0, -4.0), "2\" HW"), ((901.0, -4.0), "2\" HW"), ((601.0, 8.0), "2\" CW"), ((1301.0, 8.0), "2\" CW")].into_iter().enumerate()
        {
            ents.push(text(n + k as u64, at, v, 8.0));
        }
        // A copy of a label the import made huge, over both pipes: no line's own label.
        ents.push(text(n + 10, (1000.0, -40.0), "2\" HW", 80.0));
        let refs: Vec<&Arc<Entity>> = ents.iter().collect();
        let notes = texts(&refs);
        let sp = BuildingSpec {
            units_per_foot: 12.0,
            levels: vec![Level {
                name: "L1".into(),
                elevation_ft: 0.0,
                height_ft: 10.0,
                ceiling_ft: 8.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            }],
            ..BuildingSpec::default()
        };
        let (_, runs, _) = read_pipes_from_tags(&refs, &notes, &sp, 12.0, None, PlanTitle::default());
        // Every length of each main, and the branch, is its own pipe's system.
        let along = |y: f64| -> Vec<&str> {
            runs.iter()
                .filter(|r| r.points.windows(2).any(|w| (w[0][1] - y).abs() < 1.0 && (w[1][1] - y).abs() < 1.0 && (w[0][0] - w[1][0]).abs() > 24.0))
                .map(|r| r.system.as_str())
                .collect()
        };
        let (lower, upper) = (along(0.0), along(12.0));
        assert!(!lower.is_empty() && lower.iter().all(|s| *s == "HW"), "lower {lower:?} in {runs:?}");
        assert!(!upper.is_empty() && upper.iter().all(|s| *s == "CW"), "upper {upper:?} in {runs:?}");
        let branch: Vec<&str> = runs.iter().filter(|r| r.points.iter().any(|p| p[1] < -100.0)).map(|r| r.system.as_str()).collect();
        assert_eq!(branch, ["CW"], "{runs:?}");
    }

    #[test]
    fn a_tags_leader_is_not_a_pipe() {
        use cadaddy_doc::{HAlign, Line, LwPolyline, Text, VAlign};
        use cadaddy_geom::PolyVertex;
        use cadaddy_walk3d::Level;
        let mut ents: Vec<Arc<Entity>> = Vec::new();
        let mut n = 0x200u64;
        let mut add = |kind: EntityKind, ents: &mut Vec<Arc<Entity>>| {
            n += 1;
            ents.push(Arc::new(Entity::new(Handle(n), kind)));
        };
        let poly = |pts: &[(f64, f64)], closed: bool| {
            EntityKind::LwPolyline(LwPolyline {
                vertices: pts.iter().map(|(x, y)| PolyVertex { p: Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
                closed,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let text = |at: (f64, f64), value: &str| {
            EntityKind::Text(Text {
                insert: Vec3::new(at.0, at.1, 0.0),
                align_pt: None,
                height: 6.0,
                value: value.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            })
        };
        // Inches, a plan at 1" = 1'. A cold water line along y 0 (20'); a note 5' over it whose
        // leader (a shoulder, then a slant) ends in an arrowhead on the line.
        add(EntityKind::Line(Line { a: Vec3::new(0.0, 0.0, 0.0), b: Vec3::new(240.0, 0.0, 0.0) }), &mut ents);
        add(text((100.0, 60.0), "1/2\" CW TO LAVATORY"), &mut ents);
        add(poly(&[(97.0, 62.0), (90.0, 62.0), (60.0, 0.0)], false), &mut ents);
        add(poly(&[(60.0, 0.0), (65.7, 6.1), (61.2, 8.3)], true), &mut ents);
        // A second line lettered along itself, ending at a small square (a valve box): a pipe.
        add(text((300.0, 102.0), "1\" HW"), &mut ents);
        add(poly(&[(296.0, 100.0), (380.0, 100.0), (380.0, 60.0)], false), &mut ents);
        add(poly(&[(377.0, 57.0), (383.0, 57.0), (383.0, 63.0), (377.0, 63.0)], true), &mut ents);
        // A tub's three edges by a cold water tag, 4' off the line: an outline, not a 2-1/2" main;
        // the same box with the line run on from it is a pipe (an offset round a column).
        add(text((140.0, 70.0), "2 1/2\" CW"), &mut ents);
        add(poly(&[(130.0, 50.0), (170.0, 50.0), (172.0, 52.0), (172.0, 78.0), (130.0, 78.0)], false), &mut ents);
        add(text((500.0, 30.0), "2\" CW"), &mut ents);
        add(poly(&[(450.0, 0.0), (480.0, 0.0), (480.0, 24.0), (520.0, 24.0), (520.0, 0.0), (560.0, 0.0)], false), &mut ents);
        let refs: Vec<&Arc<Entity>> = ents.iter().collect();
        let notes = texts(&refs);
        let sp = BuildingSpec {
            units_per_foot: 12.0,
            levels: vec![Level {
                name: "L1".into(),
                elevation_ft: 0.0,
                height_ft: 10.0,
                ceiling_ft: 8.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            }],
            ..BuildingSpec::default()
        };
        let (_, runs, _) = read_pipes_from_tags(&refs, &notes, &sp, 12.0, None, PlanTitle::default());
        assert!(!runs.iter().any(|r| r.points.iter().any(|p| (p[1] - 78.0).abs() < 1e-6)), "{runs:?}");
        assert!(runs.iter().any(|r| r.points.iter().any(|p| (p[0] - 480.0).abs() < 1e-6 && (p[1] - 24.0).abs() < 1e-6)), "{runs:?}");
        assert!(open_box(&[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]], 12.0));
        assert!(!open_box(&[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [80.0, 30.0]], 12.0), "a jog turns back");
        assert!(!open_box(&[[0.0, 0.0], [400.0, 0.0], [400.0, 300.0], [0.0, 300.0]], 12.0), "too big for a shape");
        assert!(!open_box(&[[54.0, 112.0], [0.0, 112.0], [0.0, 0.0], [60.0, 0.0]], 12.0), "a drain round a 9' space");
        assert!(!open_box(&[[0.0, 0.0], [f64::NAN, 0.0], [40.0, 30.0], [0.0, 30.0]], 12.0));
        // No run on the leader's slant; the line it points at is the note's cold water.
        let slant = runs.iter().filter(|r| r.points.windows(2).any(|w| (w[1][0] - w[0][0]).abs() > 1.0 && (w[1][1] - w[0][1]).abs() > 1.0)).count();
        assert_eq!(slant, 0, "{runs:?}");
        let main: Vec<&str> = runs.iter().filter(|r| r.points.iter().all(|p| p[1].abs() < 1e-6)).map(|r| r.system.as_str()).collect();
        assert_eq!(main, ["CW"], "{runs:?}");
        let hw =
            runs.iter().filter(|r| r.system == "HW" && r.points.iter().any(|p| (p[0] - 380.0).abs() < 1e-6 && (p[1] - 60.0).abs() < 1e-6)).count();
        assert_eq!(hw, 1, "{runs:?}");
    }

    #[test]
    fn segments_apart_crossing_and_end_to_end() {
        let v = Vec2::new;
        assert_eq!(seg_seg_dist(v(0.0, 0.0), v(10.0, 0.0), v(5.0, -5.0), v(5.0, 5.0)), 0.0);
        assert!((seg_seg_dist(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 3.0), v(10.0, 3.0)) - 3.0).abs() < 1e-12);
        assert!((seg_seg_dist(v(0.0, 0.0), v(10.0, 0.0), v(13.0, 4.0), v(20.0, 4.0)) - 5.0).abs() < 1e-12);
        // A label is measured along its lettering from a line beside it, from its middle from a
        // line across it (off its end).
        let label = [v(0.0, 0.0), v(30.0, 0.0)];
        assert!((label_dist(label, v(-10.0, 4.0), v(50.0, 4.0)) - 4.0).abs() < 1e-12);
        assert!((label_dist(label, v(40.0, -20.0), v(40.0, 20.0)) - 25.0).abs() < 1e-12);
        assert!((label_dist([v(3.0, 0.0), v(3.0, 0.0)], v(0.0, 4.0), v(9.0, 4.0)) - 4.0).abs() < 1e-12);
    }

    #[test]
    fn a_pipe_tag_can_name_two_systems_or_write_its_size_against_its_system() {
        assert_eq!(parse_pipe_tag("1/2\" HW & CW TO"), Some((Some(0.5), "HW", Some("CW"))));
        assert_eq!(parse_pipe_tag("3/4\" CW AND HW"), Some((Some(0.75), "CW", Some("HW"))));
        assert_eq!(parse_pipe_tag("1\" HW/CW"), Some((Some(1.0), "HW", Some("CW"))));
        assert_eq!(parse_pipe_tag("1/2\"CW TO WATER"), Some((Some(0.5), "CW", None)));
        assert_eq!(parse_pipe_tag("1 1/2\" HW"), Some((Some(1.5), "HW", None)));
        assert_eq!(parse_pipe_tag("HW & CW UP"), Some((None, "HW", Some("CW"))));
        // One system named twice is one; a size and no system is no tag.
        assert_eq!(parse_pipe_tag("2\" CW & CW"), Some((Some(2.0), "CW", None)));
        assert_eq!(parse_pipe_tag("12\" O.C."), None);
        assert_eq!(parse_pipe_tag("1/2\"X TO"), None);
        // A single letter alone is still no tag.
        assert_eq!(parse_pipe_tag("V"), None);
        assert_eq!(parse_pipe_tag("W/D"), None);
    }

    #[test]
    fn a_size_label_may_write_its_system_out() {
        // Q6716: `8" SANITARY MAIN` sizes the main it labels; the name alone (a title) is no tag.
        assert_eq!(parse_pipe_tag("8\" SANITARY MAIN."), Some((Some(8.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("4\" STORM"), Some((Some(4.0), "ST", None)));
        assert_eq!(parse_pipe_tag("3\" WASTE"), Some((Some(3.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("PLUMBING 1ST FLOOR - SANITARY"), None);
        assert_eq!(parse_pipe_tag("6\" CONCRETE"), None);
        // The inch mark as a print may letter it.
        assert_eq!(parse_pipe_tag("6\u{201D} S"), Some((Some(6.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("6'' S"), Some((Some(6.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("6' S"), None);
    }

    #[test]
    fn runs_with_no_height_of_their_own_sit_in_their_levels_plenum() {
        let run = |level: &str, size: [f64; 2], source: &str| -> MepRun {
            serde_json::from_value(json!({"system": "SA", "level": level, "points": [[0, 0], [100, 0]], "size_in": size,
                "bottoms_ft": [10.0], "height_source": source}))
            .unwrap()
        };
        let mut sp = BuildingSpec {
            levels: serde_json::from_value(json!([
                {"name": "Level 1", "elevation_ft": 0.0, "height_ft": 10.5, "ceiling_ft": 8.5},
                {"name": "Level 2", "elevation_ft": 10.5, "height_ft": 9.1, "ceiling_ft": 8.0},
                {"name": "Roof", "elevation_ft": 19.6, "height_ft": 4.0, "ceiling_ft": 3.0}
            ]))
            .unwrap(),
            ..Default::default()
        };
        sp.mep.runs = vec![
            // A 12×10 duct at the default 10': under level 2's slab (10.5 − 0.5 − 10").
            run("Level 1", [12.0, 10.0], "default"),
            // On level 2 the plenum (8.25'–8.6') is too shallow for it: just above the ceiling.
            run("Level 2", [12.0, 10.0], "estimated route"),
            // A 2" pipe fits: its top under the slab.
            run("Level 2", [2.0, 0.0], "default"),
            // A height the drawings give, and the roof's, stay...
            run("Level 2", [12.0, 10.0], "tag"),
            run("Roof", [12.0, 10.0], "default"),
            // ...but not one up in the floor above (level 2 is 9.1' floor to floor).
            run("Level 2", [2.0, 0.0], "tag"),
        ];
        sp.mep.runs[3].bottoms_ft = vec![8.4];
        // A diffuser at the default 8.5' over level 2's 8' ceiling comes down into it; one in level
        // 1's 8.5' ceiling and a sidewall grille below level 2's stay.
        let terminal = |level: &str, bottom: f64| -> cadaddy_walk3d::MepTerminal {
            serde_json::from_value(
                json!({"system": "SA", "level": level, "at": [0, 0], "size_in": [12, 12], "bottom_ft": bottom, "terminal_kind": "supply_diffuser"}),
            )
            .unwrap()
        };
        sp.mep.terminals = vec![terminal("Level 2", 8.5), terminal("Level 1", 8.5), terminal("Level 2", 7.0)];
        assert_eq!(seat_in_plenum(&mut sp), 5);
        let bottoms: Vec<f64> = sp.mep.runs.iter().map(|r| (r.bottoms_ft[0] * 1000.0).round() / 1000.0).collect();
        assert_eq!(bottoms, vec![9.167, 8.25, 8.433, 8.4, 10.0, 8.433]);
        assert_eq!(sp.mep.runs[5].height_source, "tag (capped under the floor above)");
        assert_eq!(sp.mep.terminals.iter().map(|t| t.bottom_ft).collect::<Vec<_>>(), vec![8.0, 8.5, 7.0]);
    }

    #[test]
    fn a_run_sits_over_the_highest_ceiling_area_it_passes_under_and_a_diffuser_is_in_its_areas_ceiling() {
        // One level, 8' ceilings, 12' floor to floor; the RCP sets a lobby (x 0–100) at 9'-6" and
        // back of house (x 200–300) at 7'-6". Units are inches.
        let mut sp: BuildingSpec = serde_json::from_value(json!({
            "units_per_foot": 12.0,
            "levels": [{"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 8.0}],
            "rcp": {"ceilings": [
                {"level": "Level 1", "outline": [[0, 0], [100, 0], [100, 100], [0, 100]], "height_ft": 9.5},
                {"level": "Level 1", "outline": [[200, 0], [300, 0], [300, 100], [200, 100]], "height_ft": 7.5}
            ]}
        }))
        .unwrap();
        let run = |points: serde_json::Value| -> MepRun {
            serde_json::from_value(json!({"system": "SA", "level": "Level 1", "points": points, "size_in": [2, 0],
                "bottoms_ft": [5.0], "height_source": "default"}))
            .unwrap()
        };
        // From the corridor into the lobby: over the lobby's 9'-6"; in back of house only: over
        // its 7'-6"; through neither: over the level's 8'.
        sp.mep.runs = vec![run(json!([[150, 50], [50, 50]])), run(json!([[220, 50], [280, 50]])), run(json!([[150, 10], [150, 90]]))];
        let terminal = |x: f64, bottom: f64, kind: &str| -> cadaddy_walk3d::MepTerminal {
            serde_json::from_value(
                json!({"system": "SA", "level": "Level 1", "at": [x, 50], "size_in": [12, 12], "bottom_ft": bottom, "terminal_kind": kind}),
            )
            .unwrap()
        };
        // A diffuser at the level's 8' goes up into the lobby's ceiling, a grille down into back
        // of house's; a VAV box over the lobby's ceiling stays.
        sp.mep.terminals = vec![terminal(50.0, 8.0, "supply_diffuser"), terminal(250.0, 8.0, "return_grille"), terminal(60.0, 9.0, "vav_box")];
        assert_eq!(seat_in_plenum(&mut sp), 5);
        assert_eq!(sp.mep.runs.iter().map(|r| r.bottoms_ft[0]).collect::<Vec<_>>(), vec![9.75, 7.75, 8.25]);
        assert_eq!(sp.mep.terminals.iter().map(|t| t.bottom_ft).collect::<Vec<_>>(), vec![9.5, 7.5, 9.0]);
    }

    #[test]
    fn tags() {
        assert_eq!(size_tag("24x12 BOT @ 10'-0\""), Some([24.0, 12.0]));
        assert_eq!(size_tag("10\"Ø"), Some([10.0, 0.0]));
        assert_eq!(size_tag("12\" DIA"), Some([12.0, 0.0]));
        assert_eq!(size_tag("2\" CW"), Some([2.0, 0.0]));
        assert_eq!(size_tag("3/4\" C"), Some([0.75, 0.0]));
        assert_eq!(size_tag("1 1/2\" C"), Some([1.5, 0.0]));
        assert_eq!(size_tag("BOT @ 10'-0\""), None);
        assert_eq!(height_tag("BOT @ 10'-0\"", 1.0), Some(10.0));
        assert_eq!(height_tag("CL @ 10'-6\"", 1.0), Some(10.0));
        assert_eq!(height_tag("TOP @ 11'-0\"", 1.0), Some(10.0));
        assert_eq!(height_tag("24x12", 1.0), None);
        assert!(draft_system("M-DUCT-SUPP").is_some_and(|s| s.kind == MepKind::Duct));
        assert!(draft_system("P-DOMW-CW").is_some_and(|s| s.kind == MepKind::Pipe));
        assert!(draft_system("E-COND").is_some_and(|s| s.kind == MepKind::Conduit));
        assert!(draft_system("E-CABL-TRAY").is_some_and(|s| s.kind == MepKind::Tray && s.size_in == [12.0, 4.0]));
        assert!(draft_system("A-WALL").is_none());
    }

    #[test]
    fn a_layer_names_its_pipe_service_by_the_layer_standard() {
        // Q6744: discipline, an optional status letter, the service (its last part first).
        let name = |l: &str| draft_system(l).map(|s| s.name);
        assert_eq!(name("P-DOMW-CW").as_deref(), Some("CW"));
        assert_eq!(name("p-n-cw").as_deref(), Some("CW"));
        assert_eq!(name("P-N-VENT").as_deref(), Some("V"));
        assert_eq!(name("P-HWR").as_deref(), Some("HWR"));
        assert_eq!(name("P-E-SANR").as_deref(), Some("SAN"));
        assert_eq!(name("p_n_fv").as_deref(), Some("FV"));
        // A service the job's own legend names: its parts, never the layer string.
        assert_eq!(name("P-N-DOMW-XYZ").as_deref(), Some("DOMW-XYZ"));
        assert_eq!(name("P-PIPE").as_deref(), Some("PIPE"));
        // A status letter alone is the service (`P-N` is no status with nothing after it).
        assert_eq!(name("P-V").as_deref(), Some("V"));
        // Annotation layers carry no run, of any trade.
        for l in ["P-TEXT", "p-a-text", "P-ANNO-NOTE", "P-N-DIMS", "E-ANNO-COND", "M-DUCT-TEXT"] {
            assert!(draft_system(l).is_none(), "{l}");
        }
        // Ducts and conduits keep their layer names.
        assert_eq!(name("M-DUCT-SUPP").as_deref(), Some("M-DUCT-SUPP"));
        // The service's own default height: sanitary below the floor.
        assert!(draft_system("P-N-SAN").is_some_and(|s| s.bottom_ft < 1.0 && s.size_in[0] >= 3.0));
    }

    #[test]
    fn a_label_in_a_break_joins_the_line_and_one_beside_it_does_not() {
        let line = |a: (f64, f64), b: (f64, f64)| (vec![Vec2::new(a.0, a.1), Vec2::new(b.0, b.1)], vec![Handle(1)]);
        let pen = |_: &Handle| Some(String::new());
        let chains = vec![line((0.0, 0.0), (100.0, 0.0)), line((114.0, 0.0), (200.0, 0.0))];
        // `CW` 6 high lettered in the 14-unit break, on the line.
        let inside = [([Vec2::new(102.0, 0.0), Vec2::new(110.4, 0.0)], 6.0)];
        assert_eq!(join_dashes(chains.clone(), &pen, 12.0, &inside, false).0.len(), 1);
        // The same label well off the line (a tag beside it), or none: two lines.
        let beside = [([Vec2::new(102.0, 12.0), Vec2::new(110.4, 12.0)], 6.0)];
        assert_eq!(join_dashes(chains.clone(), &pen, 12.0, &beside, false).0.len(), 2);
        assert_eq!(join_dashes(chains.clone(), &pen, 12.0, &[], false).0.len(), 2);
        // A break far wider than its label is no label's break.
        let far = vec![line((0.0, 0.0), (100.0, 0.0)), line((140.0, 0.0), (200.0, 0.0))];
        assert_eq!(join_dashes(far, &pen, 12.0, &inside, false).0.len(), 2);
        // One service's long pieces in line across a short gap are one line.
        assert_eq!(join_dashes(vec![line((0.0, 0.0), (60.0, 0.0)), line((66.0, 0.0), (130.0, 0.0))], &pen, 12.0, &[], true).0.len(), 1);
        assert_eq!(straight_on(vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(14.0, 0.0), Vec2::new(14.0, 9.0)]).len(), 3);
    }

    /// Q6948: a solid main broken where rings are drawn on it (3' pieces, 5" gaps) is one solid
    /// line when its pen draws dashed lines whose dash and gap are wider than its gaps (a vent's
    /// 4.5" dashes, 2.25" apart); not in a pen with no dashed line, not across a wider gap, and
    /// never by a dot in line.
    #[test]
    fn a_mains_pieces_join_across_gaps_no_wider_than_its_pens_dash() {
        let line = |a: (f64, f64), b: (f64, f64), h: u64| (vec![Vec2::new(a.0, a.1), Vec2::new(b.0, b.1)], vec![Handle(h)]);
        let pen = |h: &Handle| Some(if h.0 >= 100 { "other" } else { "pen" }.to_string());
        let main = |gap: f64, h0: u64| -> Vec<(Vec<Vec2>, Vec<Handle>)> {
            (0..4).map(|k| line((k as f64 * (36.0 + gap), 0.0), (k as f64 * (36.0 + gap) + 36.0, 0.0), h0 + k)).collect()
        };
        let vent: Vec<(Vec<Vec2>, Vec<Handle>)> = (0..30).map(|k| line((k as f64 * 6.75, 12.0), (k as f64 * 6.75 + 4.5, 12.0), 50)).collect();
        let solid = |out: &(Vec<(Vec<Vec2>, Vec<Handle>)>, Vec<linetypes::Pattern>)| {
            out.0.iter().zip(&out.1).filter(|((pts, _), p)| !p.patterned() && pts.first().is_some_and(|p| p.y.abs() < 1e-9)).count()
        };
        let joined = join_dashes([main(5.0, 1), vent.clone()].concat(), &pen, 12.0, &[], false);
        assert_eq!(solid(&joined), 1, "one solid main");
        assert_eq!(joined.1.iter().filter(|p| p.kind == linetypes::Kind::Dashed).count(), 1, "the vent is still its one dashed line");
        // The main in a pen that draws nothing dashed: its pieces as drawn.
        assert_eq!(solid(&join_dashes([main(5.0, 101), vent.clone()].concat(), &pen, 12.0, &[], false)), 4);
        // A gap wider than the pen's dash and gap: a break of the main as drawn.
        assert_eq!(solid(&join_dashes([main(9.0, 1), vent.clone()].concat(), &pen, 12.0, &[], false)), 4);
        // Dots in line (a valve's or a fitting's marks) join no line of each other: no run either.
        let dots = vec![line((0.0, 0.0), (1.0, 0.0), 1), line((4.0, 0.0), (5.0, 0.0), 2), line((8.0, 0.0), (9.0, 0.0), 3)];
        assert_eq!(solid(&join_dashes([dots, vent].concat(), &pen, 12.0, &[], false)), 3);
    }

    #[test]
    fn a_one_letter_sanitary_code_reads_after_a_size_only() {
        // A legend's soil/sanitary letter, the way a sanitary plan tags its lines.
        assert_eq!(parse_pipe_tag("6\" S"), Some((Some(6.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("3\" S."), Some((Some(3.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("1 1/2\" S"), Some((Some(1.5), "SAN", None)));
        assert_eq!(parse_pipe_tag("4\" SAN"), Some((Some(4.0), "SAN", None)));
        // Alone, a letter S is a grid line, a section mark or a compass point: not a pipe.
        assert_eq!(parse_pipe_tag("S"), None);
        assert_eq!(parse_pipe_tag("SECTION S"), None);
        // A size before another word is no pipe either.
        assert_eq!(parse_pipe_tag("6\" SLEEVE"), None);
        assert_eq!(parse_pipe_tag("24\" INVERT"), None);
    }

    #[test]
    fn an_invert_note_is_a_depth_below_the_floor_never_a_datum_elevation() {
        assert_eq!(invert_tag("24\" INVERT"), Some(2.0));
        assert_eq!(invert_tag("48\" INVERT"), Some(4.0));
        assert_eq!(invert_tag("INV. 2'-6\""), Some(2.5));
        assert_eq!(invert_tag("IE -3'-0\""), Some(3.0));
        assert_eq!(invert_tag("INV EL -1'-6\""), Some(1.5));
        // A site datum's elevation, a positive elevation, a legend's row, other words: none.
        assert_eq!(invert_tag("IE 645.20"), None);
        assert_eq!(invert_tag("INV 98'-6\""), None);
        assert_eq!(invert_tag("INV EL 4'-0\""), None);
        assert_eq!(invert_tag("IE INVERT ELEVATION"), None);
        assert_eq!(invert_tag("6\" S"), None);
        assert_eq!(invert_tag("INVESTIGATE 24\""), None);
        assert_eq!(invert_tag("SUPPLIES IE -2'-0\""), Some(2.0));
        // An invert note is no height tag, no pipe tag.
        assert_eq!(height_tag("24\" INVERT", 0.5), None);
    }
}

/// Q6706: piping read off printed plumbing plans (PDF imports): a legend's codes and a size's
/// diameter sign, sizes printed alone, a trade's dark pen over the screened architecture, dashed
/// lines, pens typed by their tags, drawn-double pieces beside single-line piping, tag ovals.
#[cfg(test)]
mod printed_plan_tests {
    use super::*;
    use cadaddy_doc::color::{Color, Rgb};
    use cadaddy_doc::{HAlign, Line, LwPolyline, Text, VAlign};
    use cadaddy_geom::PolyVertex;

    const GREY: Color = Color::True(Rgb(163, 163, 163));
    const BLACK: Color = Color::Index(7);

    /// A printed plan in inches (1 unit = 1" of building).
    struct Plan {
        ents: Vec<Arc<Entity>>,
        n: u64,
    }

    impl Plan {
        fn new() -> Self {
            Plan { ents: Vec::new(), n: 0x400 }
        }
        fn put(&mut self, kind: EntityKind, layer: &str, color: Color) -> &mut Self {
            self.n += 1;
            let mut e = Entity::new(Handle(self.n), kind);
            e.common.layer = layer.into();
            e.common.color = color;
            self.ents.push(Arc::new(e));
            self
        }
        fn line(&mut self, a: (f64, f64), b: (f64, f64), layer: &str, color: Color) -> &mut Self {
            self.put(EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }), layer, color)
        }
        /// A dashed line along x at `y`, from `x0` to `x1`: dashes `dash` long, `gap` apart, each
        /// its own line (as a print's import leaves them).
        fn dashed(&mut self, y: f64, x0: f64, x1: f64, dash: f64, gap: f64, layer: &str) -> &mut Self {
            let mut x = x0;
            while x < x1 {
                let e = (x + dash).min(x1);
                self.line((x, y), (e, y), layer, BLACK);
                x = e + gap;
            }
            self
        }
        /// A line along x at `y` from `x0` drawn in pieces of the lengths `seq` (repeated until
        /// `x1`), `gap` apart: a print's dash-dot line, or a solid one broken where others cross.
        fn pieces(&mut self, y: f64, x0: f64, x1: f64, seq: &[f64], gap: f64) -> &mut Self {
            let mut x = x0;
            let mut k = 0usize;
            while x < x1 && !seq.is_empty() {
                let e = (x + seq[k % seq.len()]).min(x1);
                self.line((x, y), (e, y), "PDF-GEOMETRY", BLACK);
                x = e + gap;
                k += 1;
            }
            self
        }
        /// [`Plan::pieces`] up along y at `x`, from `y0` to `y1`.
        fn vpieces(&mut self, x: f64, y0: f64, y1: f64, seq: &[f64], gap: f64) -> &mut Self {
            let mut y = y0;
            let mut k = 0usize;
            while y < y1 && !seq.is_empty() {
                let e = (y + seq[k % seq.len()]).min(y1);
                self.line((x, y), (x, e), "PDF-GEOMETRY", BLACK);
                y = e + gap;
                k += 1;
            }
            self
        }
        /// The last objects' (`n`) pen weight (hundredths of a millimetre).
        fn weighted(&mut self, n: usize, w: u16) -> &mut Self {
            let len = self.ents.len();
            for e in self.ents.iter_mut().skip(len.saturating_sub(n)) {
                Arc::make_mut(e).common.lineweight = cadaddy_doc::Lineweight::Mm100(w);
            }
            self
        }
        fn open(&mut self, pts: &[(f64, f64)], layer: &str) -> &mut Self {
            let vertices = pts.iter().map(|(x, y)| PolyVertex { p: Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
            self.put(EntityKind::LwPolyline(LwPolyline { vertices, closed: false, const_width: 0.0, elevation: 0.0, plinegen: false }), layer, BLACK)
        }
        /// A revision cloud round the box `lo`..`hi`: scallops `chord` long bulging out, each a
        /// polyline of short pieces of its own (as a print's import leaves a cloud's curves).
        fn cloud(&mut self, lo: (f64, f64), hi: (f64, f64), chord: f64) -> &mut Self {
            let corners = [lo, (hi.0, lo.1), hi, (lo.0, hi.1), lo];
            for w in corners.windows(2) {
                let (a, b) = (w[0], w[1]);
                let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
                let n = (len / chord).round().max(1.0) as usize;
                let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                // (Out of the box: right of a walk round it anticlockwise.)
                let (ox, oy) = (uy, -ux);
                let step = len / n as f64;
                for k in 0..n {
                    let pts: Vec<(f64, f64)> = (0..=8)
                        .map(|j| {
                            let t = j as f64 / 8.0;
                            let along = (k as f64 + t) * step;
                            let out = 0.45 * step * (std::f64::consts::PI * t).sin();
                            (a.0 + ux * along + ox * out, a.1 + uy * along + oy * out)
                        })
                        .collect();
                    self.open(&pts, "PDF-GEOMETRY");
                }
            }
            self
        }
        /// A tag's pill centred on `c`, `w` by `h`, drawn as one path with its leader from its
        /// right end to `tip` (an arrowhead there).
        fn pill_with_leader(&mut self, c: (f64, f64), w: f64, h: f64, tip: (f64, f64)) -> &mut Self {
            let r = h / 2.0;
            let mut pts = vec![(c.0 - w / 2.0 + r, c.1 + r), (c.0 + w / 2.0 - r, c.1 + r)];
            for j in 1..=8 {
                let a = std::f64::consts::FRAC_PI_2 - std::f64::consts::PI * j as f64 / 8.0;
                pts.push((c.0 + w / 2.0 - r + r * a.cos(), c.1 + r * a.sin()));
            }
            pts.push((c.0 - w / 2.0 + r, c.1 - r));
            for j in 1..=8 {
                let a = -std::f64::consts::FRAC_PI_2 - std::f64::consts::PI * j as f64 / 8.0;
                pts.push((c.0 - w / 2.0 + r + r * a.cos(), c.1 + r * a.sin()));
            }
            // On round the right end again, and out to the tip.
            pts.push((c.0 + w / 2.0 - r, c.1 + r));
            for j in 1..=4 {
                let a = std::f64::consts::FRAC_PI_2 - std::f64::consts::PI * j as f64 / 8.0;
                pts.push((c.0 + w / 2.0 - r + r * a.cos(), c.1 + r * a.sin()));
            }
            pts.push(tip);
            self.open(&pts, "PDF-GEOMETRY").arrowhead(tip, (c.0 + w / 2.0, c.1))
        }
        /// A filled arrowhead with its point on `tip`, pointing away from `from`.
        fn arrowhead(&mut self, tip: (f64, f64), from: (f64, f64)) -> &mut Self {
            let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
            let l = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / l, dy / l);
            let back = (tip.0 - 3.0 * ux, tip.1 - 3.0 * uy);
            self.closed(&[tip, (back.0 - uy, back.1 + ux), (back.0 + uy, back.1 - ux)], "PDF-GEOMETRY")
        }
        fn closed(&mut self, pts: &[(f64, f64)], layer: &str) -> &mut Self {
            let vertices = pts.iter().map(|(x, y)| PolyVertex { p: Vec2::new(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
            self.put(EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }), layer, BLACK)
        }
        fn text(&mut self, at: (f64, f64), value: &str) -> &mut Self {
            let t = Text {
                insert: Vec3::new(at.0, at.1, 0.0),
                align_pt: None,
                height: 6.0,
                value: value.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::Left,
                valign: VAlign::Baseline,
            };
            self.put(EntityKind::Text(t), "TEXT", BLACK)
        }
        /// Lettering `h` high at `at` (its insertion point) on `layer`.
        fn lettering(&mut self, at: (f64, f64), value: &str, h: f64, layer: &str) -> &mut Self {
            self.text(at, value);
            if let Some(e) = self.ents.last_mut() {
                let e = Arc::make_mut(e);
                e.common.layer = layer.into();
                if let EntityKind::Text(t) = &mut e.kind {
                    t.height = h;
                }
            }
            self
        }
        /// The architecture printed grey under the trade's pen: ten 30' walls.
        fn screened_background(&mut self) -> &mut Self {
            for k in 0..10 {
                let y = -600.0 - 40.0 * k as f64;
                self.line((0.0, y), (360.0, y), "A-WALL", GREY);
            }
            self
        }
        fn read(&self, title: PlanTitle) -> Vec<MepRun> {
            self.read_checked(title).0
        }
        /// Its runs and what the read left out (its marks, its untyped lines).
        fn read_checked(&self, title: PlanTitle) -> (Vec<MepRun>, Marks) {
            let refs: Vec<&Arc<Entity>> = self.ents.iter().collect();
            let notes = texts(&refs);
            let sp = BuildingSpec {
                units_per_foot: 12.0,
                levels: vec![cadaddy_walk3d::Level {
                    name: "L1".into(),
                    elevation_ft: 0.0,
                    height_ft: 10.0,
                    ceiling_ft: 8.0,
                    region: None,
                    base: None,
                    attr: None,
                    sheet: None,
                }],
                ..BuildingSpec::default()
            };
            let (_, runs, marks, _) = read_pipes_checked(&refs, &notes, &sp, 12.0, None, title);
            (runs, marks)
        }
        fn spec() -> BuildingSpec {
            BuildingSpec {
                units_per_foot: 12.0,
                levels: vec![cadaddy_walk3d::Level {
                    name: "L1".into(),
                    elevation_ft: 0.0,
                    height_ft: 10.0,
                    ceiling_ft: 8.0,
                    region: None,
                    base: None,
                    attr: None,
                    sheet: None,
                }],
                ..BuildingSpec::default()
            }
        }
        /// [`Plan::read`], with what the read left out ([`read_pipes_checked`]'s marks).
        fn read_marked(&self, title: PlanTitle) -> (Vec<MepRun>, Marks) {
            let refs: Vec<&Arc<Entity>> = self.ents.iter().collect();
            let notes = texts(&refs);
            let (_, runs, marks, _) = read_pipes_checked(&refs, &notes, &Self::spec(), 12.0, None, title);
            (runs, marks)
        }
        /// The plan as a drawing whose layers name its services ([`read_with_marks`]).
        fn read_by_layers(&self) -> (Vec<MepSystem>, Vec<MepRun>, Marks) {
            let mut d = Drawing::default();
            for e in &self.ents {
                let _ = d.add(&cadaddy_doc::Space::Model, e.common.clone(), e.kind.clone());
            }
            let mut s = Session::empty();
            s.open_drawing(d, "P-1", None);
            read_with_marks(&s, &Self::spec(), None, PlanTitle::default()).map(|(sy, r, m, _)| (sy, r, m)).unwrap_or_default()
        }
    }

    /// Feet of `system` among `runs`, and their sizes.
    fn feet(runs: &[MepRun], system: &str) -> (f64, Vec<f64>) {
        let mine: Vec<&MepRun> = runs.iter().filter(|r| r.system == system).collect();
        let ft = mine
            .iter()
            .map(|r| r.points.windows(2).map(|w| ((w[0][0] - w[1][0]).powi(2) + (w[0][1] - w[1][1]).powi(2)).sqrt()).sum::<f64>())
            .sum::<f64>()
            / 12.0;
        let mut sizes: Vec<f64> = mine.iter().map(|r| r.size_in[0]).collect();
        sizes.sort_by(f64::total_cmp);
        sizes.dedup();
        (ft, sizes)
    }

    #[test]
    fn a_legends_codes_and_a_sizes_diameter_sign_are_read() {
        assert_eq!(parse_pipe_tag("1 1/4\"\u{f8} DCW"), Some((Some(1.25), "CW", None)));
        assert_eq!(parse_pipe_tag("4\"\u{f8}GW"), Some((Some(4.0), "SAN", None)));
        assert_eq!(parse_pipe_tag("3\"\u{f8} V"), Some((Some(3.0), "V", None)));
        assert_eq!(parse_pipe_tag("1/2\"\u{f8} SHW"), Some((Some(0.5), "HW", None)));
        assert_eq!(parse_pipe_tag("4\"\u{f8} SRW"), Some((Some(4.0), "ST", None)));
        assert_eq!(parse_pipe_tag("3/4\"\u{f8}CD"), Some((Some(0.75), "CD", None)));
        assert_eq!(parse_pipe_tag("1-1/2\" DCW"), Some((Some(1.5), "CW", None)), "a hyphen between the whole inch and its fraction");
        assert_eq!(parse_pipe_tag("2\" CIRCUIT VENT"), Some((Some(2.0), "V", None)), "the system written out a word on");
        assert_eq!(parse_pipe_tag("DCW"), Some((None, "CW", None)));
        assert_eq!(parse_pipe_tag("0.75\" NATURAL GAS DOWN FROM"), Some((Some(0.75), "G", None)));
        assert_eq!(parse_pipe_tag("TO 7\" WC. REF GAS LOAD TABLE ON"), None, "a note's figure, not a size label");
        // Codes that are words (or too short) name a system only after a size.
        assert_eq!(parse_pipe_tag("GW"), None);
        assert_eq!(parse_pipe_tag("IF REQUIRED"), None);
    }

    #[test]
    fn a_size_printed_alone_is_read_and_a_dimension_is_not() {
        assert_eq!(parse_size_label("4\""), Some(4.0));
        assert_eq!(parse_size_label("1 1/2\""), Some(1.5));
        assert_eq!(parse_size_label("1-1/2\""), Some(1.5));
        assert_eq!(parse_size_label("0.75\""), Some(0.75));
        assert_eq!(parse_size_label("2\" BELOW GRADE"), Some(2.0));
        assert_eq!(parse_size_label("3/4\u{2033}"), Some(0.75));
        for not in
            ["4'-6\"", "41\"W x 20\"D x 72\"H", "24\" CLEAR", "18\" AFF", "6\" X 6\"", "30\"", "PROVIDE 2\" SLEEVE THROUGH THE FOOTING", "4\"W"]
        {
            assert_eq!(parse_size_label(not), None, "{not}");
        }
    }

    /// The trade's pen over its screened architecture is read whatever layer the import put it
    /// on (a heavy line on the walls'); with no screened background the walls' layer stays out.
    #[test]
    fn a_trade_plans_dark_pipe_on_the_walls_layer_is_read_over_a_screened_plan() {
        let mut p = Plan::new();
        p.screened_background().line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK).text((100.0, 2.0), "4\"\u{f8}SW");
        let (ft, sizes) = feet(&p.read(PlanTitle::default()), "SAN");
        assert!((ft - 40.0).abs() < 0.5, "{ft}");
        assert_eq!(sizes, [4.0]);
        // Over a screened background, walls drawn dark by their two faces stay walls: a gas tag
        // by one names no wall.
        let mut w = Plan::new();
        w.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK)
            .line((0.0, 6.0), (480.0, 6.0), "A-WALL", BLACK)
            .line((0.0, 120.0), (480.0, 120.0), "A-WALL", BLACK)
            .line((0.0, 126.0), (480.0, 126.0), "A-WALL", BLACK)
            .text((100.0, 8.0), "1\" G");
        assert!(w.read(PlanTitle::default()).is_empty(), "{:?}", w.read(PlanTitle::default()));
        // A plan all in one pen: a wall by a tag is no pipe.
        let mut q = Plan::new();
        q.line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK).text((100.0, 2.0), "4\"\u{f8}SW");
        assert!(q.read(PlanTitle::default()).is_empty());
    }

    /// A plan draws its walls once (Q6946): where its screen draws them by their two faces, the
    /// trade's pen on the walls' layer is its piping, though its lines run side by side a wall's
    /// thickness apart (cold, hot and hot water return 10" apart).
    #[test]
    fn a_screen_that_draws_the_walls_leaves_the_dark_walls_layer_to_the_trade() {
        let water = |p: &mut Plan| {
            for (y, tag) in [(0.0, "1/2\" CW"), (10.0, "1/2\" HW"), (20.0, "1/2\" HWR")] {
                p.line((0.0, y), (480.0, y), "A-WALL", BLACK).text((100.0, y + 2.0), tag);
            }
        };
        // The screen: two walls by their two faces, 6" apart.
        let mut p = Plan::new();
        for y in [-200.0, -206.0, -400.0, -406.0] {
            p.line((0.0, y), (960.0, y), "A-WALL", GREY);
        }
        water(&mut p);
        // (All three read as water; one pen's lines are told apart by their line types.)
        let runs = p.read(PlanTitle::default());
        let ft: f64 = ["CW", "HW", "HWR"].iter().map(|s| feet(&runs, s).0).sum();
        assert!((ft - 120.0).abs() < 0.5, "{ft}: {runs:?}");
        assert!(runs.iter().all(|r| r.size_in[0] == 0.5), "{runs:?}");
        // A screen with no walls in it (a plan's walls drawn dark over grey fills): the dark lines
        // side by side are still walls.
        let mut w = Plan::new();
        w.screened_background();
        water(&mut w);
        assert!(w.read(PlanTitle::default()).is_empty(), "{:?}", w.read(PlanTitle::default()));
    }

    /// Whether a plan is a trade's pen over screened architecture is weighed on its drawing only:
    /// what the import found is no drawing (the title block's frame, hatching, masks) never tips
    /// the share either way.
    #[test]
    fn a_title_block_or_hatching_never_decides_whether_a_plan_is_screened() {
        // A screened plan in a heavy dark title-block frame is still read off its trade's pen.
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK)
            .text((100.0, 2.0), "4\"\u{f8}SW")
            .closed(&[(-1000.0, -2000.0), (3000.0, -2000.0), (3000.0, 1000.0), (-1000.0, 1000.0)], "TITLEBLOCK");
        let (ft, sizes) = feet(&p.read(PlanTitle::default()), "SAN");
        assert!((ft - 40.0).abs() < 0.5, "{ft}");
        assert_eq!(sizes, [4.0]);
        // A plan all in one pen, its fills hatched grey: still one pen, a wall by a tag no pipe.
        let mut q = Plan::new();
        q.line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK).text((100.0, 2.0), "4\"\u{f8}SW");
        for k in 0..20 {
            let y = 200.0 + 12.0 * f64::from(k);
            q.line((0.0, y), (480.0, y), "HATCH", GREY);
        }
        assert!(q.read(PlanTitle::default()).is_empty(), "{:?}", q.read(PlanTitle::default()));
    }

    /// A gas appliance's vent and combustion-air intake as a mechanical plan labels them (Q6813):
    /// read as runs of their own (the vent as a vent, which the mechanical plan's reading files
    /// as the appliance's flue; the intake as combustion air), never dropped or filed as water.
    #[test]
    fn an_appliances_vent_and_combustion_air_intake_are_read() {
        assert_eq!(parse_pipe_tag("3\" PVC VENT"), Some((Some(3.0), "V", None)));
        assert_eq!(parse_pipe_tag("3\" PVC C.A. INTAKE"), Some((Some(3.0), "CA", None)));
        assert_eq!(parse_pipe_tag("3\" COMBUSTION AIR"), Some((Some(3.0), "CA", None)));
        assert_eq!(parse_pipe_tag("4\" FLUE"), Some((Some(4.0), "FLUE", None)));
        assert_eq!(parse_pipe_tag("3/4\" C.A."), Some((Some(0.75), "CA", None)));
        // A bare `CA` (a legend's compressed air) names no combustion air.
        assert_eq!(parse_pipe_tag("1\" CA"), None);
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (240.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((60.0, 2.0), "3\" PVC VENT")
            .line((0.0, 48.0), (240.0, 48.0), "PDF-GEOMETRY", BLACK)
            .text((60.0, 50.0), "3\" PVC C.A. INTAKE");
        let runs = p.read(PlanTitle::default());
        let (vent, vent_sizes) = feet(&runs, "V");
        let (air, air_sizes) = feet(&runs, "CA");
        assert!((vent - 20.0).abs() < 0.5 && vent_sizes == [3.0], "{runs:?}");
        assert!((air - 20.0).abs() < 0.5 && air_sizes == [3.0], "{runs:?}");
        assert!(runs.iter().all(|r| !matches!(r.system.as_str(), "CW" | "HW")), "{runs:?}");
        // On a mechanical plan the vent is the appliance's flue.
        let (systems, kept) = super::super::appvent::mechanical_plan_runs(&[], runs);
        assert_eq!(feet(&kept, "FLUE").1, [3.0]);
        assert_eq!(feet(&kept, "CA").1, [3.0]);
        assert!(systems.iter().any(|s| s.name == "FLUE") && systems.iter().any(|s| s.name == "CA"));
    }

    /// A dashed vent tagged once is one run as long as its dashes are drawn, not dashes too
    /// short to be pipe.
    #[test]
    fn a_dashed_vent_is_read_as_long_as_it_is_drawn() {
        let mut p = Plan::new();
        p.screened_background().dashed(60.0, 0.0, 480.0, 9.0, 6.0, "PDF-GEOMETRY").text((100.0, 62.0), "2\" V");
        let (ft, sizes) = feet(&p.read(PlanTitle::default()), "V");
        assert!(ft > 38.0, "the whole dashed line: {ft}");
        assert_eq!(sizes, [2.0]);
    }

    /// A waste and vent plan that prints only sizes: its solid line is the waste, its dashed
    /// line the vent, each of the size lettered on it.
    #[test]
    fn a_waste_and_vent_plans_sizes_name_their_lines_by_the_lines_pen() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((200.0, 2.0), "4\"")
            .dashed(48.0, 0.0, 480.0, 9.0, 6.0, "PDF-GEOMETRY")
            .text((200.0, 50.0), "2\"");
        let runs = p.read(PlanTitle { system: Some("SAN"), dashed_vent: true, ..PlanTitle::default() });
        let (san, san_sizes) = feet(&runs, "SAN");
        let (vent, vent_sizes) = feet(&runs, "V");
        assert!((san - 40.0).abs() < 0.5 && san_sizes == [4.0], "{runs:?}");
        assert!(vent > 38.0 && vent_sizes == [2.0], "{runs:?}");
        // A plan whose title gives no system: a size alone names nothing.
        assert!(p.read(PlanTitle::default()).is_empty());
    }

    /// A riser diagram drawn double (to scale, capped at its ends: 60' of it) beside a
    /// single-line plan: the plan's tags are on its single lines, so it is read single-line, not
    /// as a plan that draws its pipes double (whose single lines are no pipes).
    #[test]
    fn a_piece_drawn_double_beside_single_line_piping_leaves_the_plan_single_line() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\" SAN")
            .line((0.0, 240.0), (720.0, 240.0), "PDF-GEOMETRY", BLACK)
            .line((0.0, 244.5), (720.0, 244.5), "PDF-GEOMETRY", BLACK)
            .line((0.0, 240.0), (0.0, 244.5), "PDF-GEOMETRY", BLACK)
            .line((720.0, 240.0), (720.0, 244.5), "PDF-GEOMETRY", BLACK);
        let (ft, _) = feet(&p.read(PlanTitle::default()), "SAN");
        assert!((ft - 40.0).abs() < 0.5, "{ft}");
    }

    /// Q6756: a single-line gas pipe with its label, and a piece drawn double (a riser diagram's
    /// pipe drawn to scale, 60' of it) whose own label (`3" VENT TO …`, a size with its system
    /// written out: a tag since Q6716) is lettered on it. One label each way is no plan that draws
    /// its pipes double: read single-line, the gas pipe is kept (the tie made it a double-line
    /// plan, and every single line on it was dropped).
    #[test]
    fn one_label_on_a_double_piece_leaves_a_single_line_plan_single_line() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "1\" GAS")
            .line((0.0, 240.0), (720.0, 240.0), "PDF-GEOMETRY", BLACK)
            .line((0.0, 244.5), (720.0, 244.5), "PDF-GEOMETRY", BLACK)
            .line((0.0, 240.0), (0.0, 244.5), "PDF-GEOMETRY", BLACK)
            .line((720.0, 240.0), (720.0, 244.5), "PDF-GEOMETRY", BLACK)
            .text((100.0, 246.0), "3\" VENT TO ROOF ABOVE");
        let runs = p.read(PlanTitle::default());
        let (gas, sizes) = feet(&runs, "G");
        assert!((gas - 40.0).abs() < 0.5 && sizes == [1.0], "the gas pipe: {runs:?}");
        // (Read single-line, the double piece's edges are lines its label names.)
        let (vent, _) = feet(&runs, "V");
        assert!(vent > 0.0 && vent <= 121.0, "the vent's piece: {runs:?}");
    }

    /// Q6756: the plan draws its pipes double when more of its labels lie on its double lines
    /// than on its single ones, or no label lies on either; a tie is a single-line plan.
    #[test]
    fn a_plan_is_double_line_by_more_of_its_labels() {
        let run = |y: f64, h: u64| (vec![Vec2::new(0.0, y), Vec2::new(480.0, y)], vec![Handle(h)]);
        let twin = vec![run(240.0, 1)];
        let single = vec![run(0.0, 2)];
        let (on_twin, on_single) = (Vec2::new(100.0, 241.0), Vec2::new(100.0, 1.0));
        assert!(twin_by_labels(&twin, &single, &[on_twin], 24.0, 12.0));
        assert!(!twin_by_labels(&twin, &single, &[on_single], 24.0, 12.0));
        assert!(!twin_by_labels(&twin, &single, &[on_twin, on_single], 24.0, 12.0), "a tie");
        assert!(twin_by_labels(&twin, &single, &[on_twin, on_twin, on_single], 24.0, 12.0));
        assert!(twin_by_labels(&twin, &single, &[], 24.0, 12.0), "no labels: the drawing's own way");
    }

    /// A fixture tag's oval (closed, small) by a pipe's tag is no pipe.
    #[test]
    fn a_tags_oval_is_no_pipe() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\" SAN")
            .closed(&[(96.0, 12.0), (126.0, 12.0), (130.0, 16.0), (126.0, 20.0), (96.0, 20.0), (92.0, 16.0)], "PDF-GEOMETRY");
        let runs = p.read(PlanTitle::default());
        assert_eq!(runs.len(), 1, "{runs:?}");
        let (ft, _) = feet(&runs, "SAN");
        assert!((ft - 40.0).abs() < 0.5, "{ft}");
    }

    /// A waste main in its own pen (two tags lettered on it), broken at a cleanout, a vent in
    /// another pen a foot beside it (its tags lettered on it), and a third vent tag between the
    /// two lines, on neither but nearer the main's second piece: that piece is the waste's (its
    /// pen's), not the vent's.
    #[test]
    fn a_lines_pen_names_its_system_over_a_tag_beside_it() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (228.0, 0.0), "A-WALL", BLACK)
            .line((240.0, 0.0), (480.0, 0.0), "A-WALL", BLACK)
            .text((40.0, 1.0), "4\" SAN")
            .text((150.0, 1.0), "4\" SAN")
            .dashed(12.0, 0.0, 480.0, 9.0, 6.0, "PDF-GEOMETRY")
            .text((120.0, 13.0), "2\" V")
            .text((300.0, 13.0), "2\" V")
            .text((330.0, 2.0), "2\" V");
        let runs = p.read(PlanTitle::default());
        let (san, _) = feet(&runs, "SAN");
        assert!(san > 38.0, "both pieces of the main: {runs:?}");
        let (vent, _) = feet(&runs, "V");
        assert!(vent > 38.0 && vent < 42.0, "the vent only: {runs:?}");
    }

    /// Q6948: a waste main (solid, broken where rings are drawn on it) with its vent 8" above it
    /// (dashed, its tags lettered on it), and the main's tags lettered above both with leaders
    /// drawn to the back of open arrowheads whose points touch the main. Each tag names the line
    /// its arrowhead points at (the leader stops nearer the vent), and the main is one run of
    /// its tags' system, not pieces taking the vent's tags beside them.
    #[test]
    fn a_tag_names_the_line_its_arrowhead_points_at_and_a_broken_main_is_one_run() {
        let mut p = Plan::new();
        p.screened_background();
        for k in 0..8 {
            let x = 41.0 * f64::from(k);
            p.line((x, 0.0), (x + 36.0, 0.0), "PDF-GEOMETRY", BLACK);
        }
        p.dashed(8.0, 0.0, 330.0, 4.5, 2.25, "PDF-GEOMETRY").text((60.0, 9.0), "2\" V").text((200.0, 9.0), "2\" V");
        for x in [100.0, 240.0] {
            // Shoulder and leader from beside the label down to the arrowhead's back; the head
            // drawn open (a closed outline), 6" long, its point on the main.
            let (back, from): ((f64, f64), (f64, f64)) = ((x + 20.0, 6.0), (x + 28.0, 42.0));
            let (dx, dy) = (back.0 - from.0, back.1 - from.1);
            let l = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / l, dy / l);
            let point = (back.0 + 5.9 * ux, back.1 + 5.9 * uy);
            p.text((x, 40.0), "4\" SAN")
                .open(&[(x + 40.0, 42.0), from, back], "PDF-GEOMETRY")
                .closed(&[point, (back.0 - uy, back.1 + ux), (back.0 + uy, back.1 - ux)], "PDF-GEOMETRY");
        }
        let runs = p.read(PlanTitle::default());
        let on_main = |r: &MepRun| r.points.iter().all(|q| q[1].abs() < 1.0);
        let main: Vec<&MepRun> = runs.iter().filter(|r| on_main(r)).collect();
        assert!(main.iter().all(|r| r.system == "SAN"), "the main is the waste's: {runs:?}");
        assert_eq!(main.len(), 1, "one run across its rings: {runs:?}");
        let (san, sizes) = feet(&runs, "SAN");
        assert!(san > 26.0 && san < 28.0 && sizes == [4.0], "{san} {sizes:?} {runs:?}");
        let (vent, _) = feet(&runs, "V");
        assert!(vent > 26.0 && vent < 29.0, "the vent only: {runs:?}");
    }

    /// A schedule printed on a sanitary plan's sheet: its ruled rows and columns are no pipe,
    /// though its cells print sizes (and a tag), and the plan's own pipe still is.
    #[test]
    fn a_ruled_tables_sizes_name_no_pipe() {
        let mut p = Plan::new();
        p.screened_background().line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK).text((100.0, 2.0), "4\"");
        for k in 0..6 {
            let y = 600.0 + 12.0 * k as f64;
            p.line((1000.0, y), (1240.0, y), "PDF-GEOMETRY", BLACK);
        }
        for x in [1000.0, 1080.0, 1160.0, 1240.0] {
            p.line((x, 600.0), (x, 660.0), "PDF-GEOMETRY", BLACK);
        }
        p.text((1090.0, 602.0), "4\"").text((1090.0, 614.0), "3\"").text((1170.0, 626.0), "4\" SAN");
        let runs = p.read(PlanTitle { system: Some("SAN"), dashed_vent: false, ..PlanTitle::default() });
        let (ft, _) = feet(&runs, "SAN");
        assert!((ft - 40.0).abs() < 0.5, "the plan's pipe only: {runs:?}");
        assert!(table_rules(&[(vec![Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0)], vec![])], 12.0) == [false]);
    }

    /// A plan whose tags are off its dark pen is read off all its linework: a screened wall's two
    /// faces by a tag are no pipe; a grey pipe by its tag still is.
    #[test]
    fn read_off_all_its_linework_a_plans_walls_are_no_pipe() {
        let mut p = Plan::new();
        p.line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", GREY)
            .line((0.0, 6.0), (480.0, 6.0), "PDF-GEOMETRY", GREY)
            .text((100.0, 8.0), "1\" G")
            .line((0.0, 240.0), (480.0, 240.0), "PDF-GEOMETRY", GREY)
            .text((100.0, 242.0), "2\" CW");
        let runs = p.read(PlanTitle::default());
        assert!(feet(&runs, "G").0 < 0.5, "{runs:?}");
        assert!((feet(&runs, "CW").0 - 40.0).abs() < 0.5, "{runs:?}");
    }

    /// Four mains run side by side from one end to the other (one extent, a foot apart) are no
    /// table: no frame closes them.
    #[test]
    fn parallel_mains_of_one_extent_are_no_table() {
        let mains: Vec<(Vec<Vec2>, Vec<Handle>)> =
            (0..4).map(|k| (vec![Vec2::new(0.0, 12.0 * k as f64), Vec2::new(480.0, 12.0 * k as f64)], vec![])).collect();
        assert!(table_rules(&mains, 12.0).iter().all(|t| !t));
        let mut framed = mains.clone();
        framed.push((vec![Vec2::new(0.0, -12.0), Vec2::new(0.0, 48.0)], vec![]));
        framed.push((vec![Vec2::new(480.0, -12.0), Vec2::new(480.0, 48.0)], vec![]));
        assert!(table_rules(&framed, 12.0).iter().all(|t| *t));
    }

    /// Q6968: an OCR reading kept for review only (strokes the import read as no word, here two
    /// feet tall over a tangle of tubing) is no label a line is broken round: two 6" pieces of
    /// a tube two feet apart stay apart, never one run drawn straight across the gap. The same
    /// lettering on the plan's text layer still joins them (the label rule, Q6744).
    #[test]
    fn an_ocr_reading_for_review_is_no_label_a_line_is_broken_round() {
        let review = cadaddy_io::pdf_read::OCR_REVIEW_LAYER;
        let plan = |layer: &str| {
            let mut p = Plan::new();
            p.line((24.0, 0.0), (30.0, 0.0), "PDF-GEOMETRY", BLACK)
                .line((54.0, 0.0), (60.0, 0.0), "PDF-GEOMETRY", BLACK)
                .text((22.0, 3.0), "1/2\" CW")
                // `11` 24 high, its middle in the gap, along the line.
                .lettering((25.2, -12.0), "11", 24.0, layer);
            p
        };
        let across = |runs: &[MepRun]| runs.iter().any(|r| r.points.windows(2).any(|w| w[0][0].min(w[1][0]) <= 30.5 && w[0][0].max(w[1][0]) >= 53.5));
        let read = plan(review).read(PlanTitle::default());
        assert!(!across(&read), "a review-only reading joined the pieces: {read:?}");
        let drawn_ft = 12.0 / 12.0;
        let read_ft: f64 = read.iter().flat_map(|r| r.points.windows(2)).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) / 12.0).sum();
        assert!(read_ft <= drawn_ft + 0.1, "read {read_ft} ft of {drawn_ft} ft drawn");
        // On the text layer: a label lettered in the break, and the line joined across it.
        assert!(across(&plan("TEXT").read(PlanTitle::default())), "the label rule no longer joins a line across its label");
        // Nor is a review-only reading a pipe's tag: a 10' line beside `2" CW` read for review
        // only is no pipe; lettered on the text layer, it is.
        let tagged = |layer: &str| {
            let mut p = Plan::new();
            p.line((0.0, 0.0), (120.0, 0.0), "PDF-GEOMETRY", BLACK).lettering((40.0, 3.0), "2\" CW", 6.0, layer);
            p.read(PlanTitle::default())
        };
        assert!(tagged(review).is_empty(), "{:?}", tagged(review));
        assert!(tagged("TEXT").iter().any(|r| r.system == "CW"), "{:?}", tagged("TEXT"));
    }

    /// A code too short to be a tag alone names the line it is lettered in a break of (`—V—`),
    /// and nothing standing apart from a line.
    #[test]
    fn a_code_lettered_in_a_break_of_its_line_names_it() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (228.0, 0.0), "PDF-GEOMETRY", BLACK)
            .line((240.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((231.9, -3.0), "V")
            .line((0.0, 240.0), (480.0, 240.0), "PDF-GEOMETRY", BLACK)
            .text((235.0, 300.0), "V");
        let runs = p.read(PlanTitle::default());
        let (ft, _) = feet(&runs, "V");
        assert!((ft - 39.0).abs() < 1.5, "the broken line only: {runs:?}");
    }

    /// Q6891 (a one-pen plan): every pipe one pen, its service only in its line type. A
    /// dash-dot line is not the dashed vent's line type: tagged on three of its lines, its sizes
    /// printed alone are its service's, though the vent's tags are most of the pen's patterned
    /// lines'. A solid main broken in pieces where other lines cross it, beside the vent, is the
    /// solid line type's (the waste's), not the vent tags' beside it.
    #[test]
    fn one_pens_lines_are_typed_by_their_own_line_type() {
        let mut p = Plan::new();
        p.screened_background()
            // A solid branch tagged as the waste (twice: one tag is no pen's say, Q6948); the main
            // beside the vent, sized only.
            .line((0.0, 0.0), (240.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((60.0, 2.0), "4\" SAN")
            .text((180.0, 2.0), "4\" SAN")
            .pieces(120.0, 0.0, 360.0, &[30.0, 46.0, 35.0, 27.0, 41.0], 5.0)
            .text((150.0, 122.0), "4\"")
            .dashed(132.0, 0.0, 360.0, 9.0, 6.0, "PDF-GEOMETRY");
        for x in [30.0, 120.0, 210.0, 300.0] {
            p.text((x, 134.0), "2\" V");
        }
        // The cold water dash-dot, tagged on three lines; another of its lines sized only.
        for y in [240.0, 270.0, 330.0] {
            p.pieces(y, 0.0, 360.0, &[13.5, 2.2], 2.2).text((60.0, y + 2.0), "2\" DCW");
        }
        p.pieces(300.0, 0.0, 360.0, &[13.5, 2.2], 2.2).text((100.0, 302.0), "3/4\"");
        let runs = p.read(PlanTitle::default());
        let (san, san_sizes) = feet(&runs, "SAN");
        let (vent, _) = feet(&runs, "V");
        let (cw, cw_sizes) = feet(&runs, "CW");
        assert!(san > 45.0 && san_sizes.contains(&4.0), "the branch and the main beside the vent: {san} {runs:#?}");
        assert!((vent - 30.0).abs() < 1.5, "the vent alone: {vent} {runs:#?}");
        assert!(cw > 118.0, "all four dash-dot lines: {cw} {runs:#?}");
        assert_eq!(cw_sizes, [0.75, 2.0]);
    }

    /// A piping legend's line-type table on the plan's sheet.
    fn water_legend(p: &mut Plan, x: f64, y: f64) {
        p.text((x, y + 60.0), "PLUMBING SYMBOLS LEGEND");
        let rows: [(&str, &[f64]); 4] = [
            ("COLD WATER (CW)", &[]),
            ("HOT WATER (HW)", &[13.5, 2.2]),
            ("HOT WATER RETURN (HWR)", &[13.5, 2.2, 2.2]),
            ("PLUMBING VENT (V)", &[6.0]),
        ];
        for (k, (name, seq)) in rows.iter().enumerate() {
            let ry = y - 14.0 * k as f64;
            if seq.is_empty() {
                p.line((x - 130.0, ry + 3.0), (x - 10.0, ry + 3.0), "PDF-GEOMETRY", BLACK);
            } else {
                p.pieces(ry + 3.0, x - 130.0, x - 10.0, seq, if seq.len() == 1 { 6.0 } else { 2.2 });
            }
            p.text((x, ry), name);
        }
    }

    /// Q6891 (a water plan of sizes only): its lines carry only sizes, and its services are its legend's
    /// line types: solid the cold, dash-dot the hot, dash-dot-dot the return. Read from the
    /// legend on its sheet, or the set's legend sheet; never a line type the legend lacks.
    #[test]
    fn sizes_only_water_lines_take_their_legends_line_types() {
        let plan = |p: &mut Plan| {
            p.screened_background()
                .line((0.0, 0.0), (360.0, 0.0), "PDF-GEOMETRY", BLACK)
                .text((60.0, 2.0), "1\"")
                .text((260.0, 2.0), "1\"")
                .pieces(60.0, 0.0, 360.0, &[13.5, 2.2], 2.2)
                .text((60.0, 62.0), "3/4\"")
                .text((260.0, 62.0), "3/4\"")
                .pieces(120.0, 0.0, 360.0, &[13.5, 2.2, 2.2], 2.2)
                .text((60.0, 122.0), "1/2\"")
                .text((260.0, 122.0), "1/2\"");
        };
        let water = linetypes::title_family(&["PLUMBING WATER PLAN".to_string()]);
        let title = PlanTitle { family: water, ..PlanTitle::default() };
        let mut bare = Plan::new();
        plan(&mut bare);
        assert!(bare.read(title.clone()).is_empty(), "no legend: nothing typed");
        let check = |runs: &[MepRun]| {
            for (sys, want) in [("CW", 1.0), ("HW", 0.75), ("HWR", 0.5)] {
                let (ft, sizes) = feet(runs, sys);
                assert!(ft > 28.0 && sizes == [want], "{sys}: {ft} {sizes:?} {runs:#?}");
                assert!(runs.iter().filter(|r| r.system == sys).all(|r| r.basis.starts_with(LEGEND_BASIS)), "{runs:#?}");
            }
        };
        let mut own = Plan::new();
        plan(&mut own);
        water_legend(&mut own, 800.0, 400.0);
        check(&own.read(title.clone()));
        // The legend on another sheet of the set.
        let mut sheet = Plan::new();
        water_legend(&mut sheet, 800.0, 400.0);
        let refs: Vec<&Arc<Entity>> = sheet.ents.iter().collect();
        let legend = linetypes::read_legend(&refs, &texts(&refs));
        assert_eq!(
            legend.iter().map(|l| (l.code, l.pattern.kind)).collect::<Vec<_>>(),
            [("CW", linetypes::Kind::Solid), ("HW", linetypes::Kind::DashDot), ("HWR", linetypes::Kind::DashDotDot), ("V", linetypes::Kind::Dashed)]
        );
        check(&bare.read(PlanTitle { line_types: legend.clone(), ..title.clone() }));
        // A legend listing no dash-dot-dot line types none.
        let short: Vec<linetypes::LegendLine> = legend.iter().filter(|l| l.code != "HWR").cloned().collect();
        let runs = bare.read(PlanTitle { line_types: short, ..title });
        assert_eq!(feet(&runs, "HWR").0, 0.0);
        assert!(!runs.iter().any(|r| r.points.iter().any(|q| (q[1] - 120.0).abs() < 1.0)), "{runs:#?}");
    }

    /// A piping legend drawn as a print draws it: a long dash and dots a third of its gaps long
    /// (one for the cold water, two the hot, three its return), the vent short dashes.
    fn dotted_legend(p: &mut Plan, x: f64, y: f64) {
        p.text((x, y + 60.0), "PLUMBING SYMBOLS LEGEND");
        let rows: [(&str, &[f64]); 4] = [
            ("COLD WATER (CW)", &[36.0, 1.0]),
            ("HOT WATER (HW)", &[36.0, 1.0, 1.0]),
            ("HOT WATER RETURN (HWR)", &[36.0, 1.0, 1.0, 1.0]),
            ("PLUMBING VENT (V)", &[6.0]),
        ];
        for (k, (name, seq)) in rows.iter().enumerate() {
            let ry = y - 14.0 * k as f64;
            p.pieces(ry + 3.0, x - 170.0, x - 10.0, seq, 3.0);
            p.text((x, ry), name);
        }
    }

    /// Q6971 (a water plan whose dots are shorter than the gaps between them): a dash-dot-dot
    /// line's dots join across their gaps, as wide as the gaps to its long dashes, so the hot
    /// water and its return are read by their own line types, never taken for the dashed vent
    /// (a dot, a long dash and a dot is no dashed line).
    #[test]
    fn a_dash_dot_dot_lines_dots_join_across_gaps_wider_than_they_are_long() {
        let mut p = Plan::new();
        p.screened_background();
        for (y, seq) in [(0.0, &[36.0, 1.0][..]), (60.0, &[36.0, 1.0, 1.0][..]), (120.0, &[36.0, 1.0, 1.0, 1.0][..])] {
            p.pieces(y, 0.0, 480.0, seq, 3.0).text((80.0, y + 2.0), "3/4\"").text((330.0, y + 2.0), "3/4\"");
        }
        p.dashed(180.0, 0.0, 480.0, 6.0, 3.0, "PDF-GEOMETRY").text((80.0, 182.0), "2\"").text((330.0, 182.0), "2\"");
        dotted_legend(&mut p, 900.0, 400.0);
        let runs = p.read(PlanTitle::default());
        for sys in ["CW", "HW", "HWR", "V"] {
            let (ft, _) = feet(&runs, sys);
            assert!(ft > 36.0 && ft < 41.0, "{sys}: {ft} {runs:#?}");
        }
        assert!(runs.iter().filter(|r| r.system == "V").all(|r| r.points.iter().all(|q| (q[1] - 180.0).abs() < 1.0)), "{runs:#?}");
    }

    /// Q6971: a size printed alone takes the service of the line it lies on; a line of no line
    /// type of its own (a solid piece of a water line between its valves) beside it is left
    /// untyped and reported, never read as that service.
    #[test]
    fn a_line_of_no_line_type_takes_no_service_from_its_neighbours_size() {
        let mut p = Plan::new();
        p.screened_background();
        // The vent, sized only, and a solid piece of another line just over it (no longer than
        // the plan's dash-dot dashes).
        p.dashed(180.0, 0.0, 480.0, 6.0, 3.0, "PDF-GEOMETRY").text((80.0, 182.0), "2\"").text((330.0, 182.0), "2\"");
        p.line((60.0, 196.0), (96.0, 196.0), "PDF-GEOMETRY", BLACK);
        // The plan's hot water, sized: a dash-dot kind its legend types.
        p.pieces(0.0, 0.0, 480.0, &[36.0, 1.0, 1.0], 3.0).text((80.0, 2.0), "3/4\"").text((330.0, 2.0), "3/4\"");
        // A line drawn solid, long, by the vent's other size: read as before (that size's).
        p.line((0.0, 160.0), (300.0, 160.0), "PDF-GEOMETRY", BLACK);
        dotted_legend(&mut p, 900.0, 400.0);
        let (runs, marks) = p.read_checked(PlanTitle::default());
        assert!(runs.iter().any(|r| r.points.iter().any(|q| (q[1] - 160.0).abs() < 1.0)), "{runs:#?}");
        let vent: f64 = runs
            .iter()
            .filter(|r| r.system == "V" && r.points.iter().all(|q| (q[1] - 180.0).abs() < 1.0))
            .map(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).sum::<f64>())
            .sum::<f64>()
            / 12.0;
        assert!(vent > 36.0 && vent < 41.0, "the vent: {vent} {runs:#?}");
        assert!(!runs.iter().any(|r| r.points.iter().any(|q| (q[1] - 196.0).abs() < 1.0)), "{runs:#?}");
        assert!((marks.untyped_ft - 3.0).abs() < 0.1, "{marks:?}");
    }

    /// Q6971: a dash-dot kind is its legend's row, not the service its pen's other patterned
    /// lines' tags give the pen (the waste's long dashes): a 1/2" hot water return beside a
    /// tagged waste is no waste (nor condensate, its size corrected).
    #[test]
    fn a_dash_dot_kind_is_its_legends_row_not_its_pens_vote() {
        let mut p = Plan::new();
        p.screened_background();
        p.dashed(-120.0, 0.0, 480.0, 18.0, 6.0, "PDF-GEOMETRY").text((80.0, -118.0), "4\" SAN").text((330.0, -118.0), "4\" SAN");
        p.pieces(0.0, 0.0, 480.0, &[36.0, 1.0, 1.0, 1.0], 3.0).text((80.0, 2.0), "1/2\"").text((330.0, 2.0), "1/2\"");
        dotted_legend(&mut p, 900.0, 400.0);
        let runs = p.read(PlanTitle::default());
        let (hwr, sizes) = feet(&runs, "HWR");
        assert!(hwr > 36.0 && sizes == [0.5], "{hwr} {runs:#?}");
        let (san, san_sizes) = feet(&runs, "SAN");
        assert!(san > 28.0 && san_sizes == [4.0], "{san} {runs:#?}");
        assert_eq!(feet(&runs, "CD").0, 0.0, "{runs:#?}");
    }

    /// Q6971: a line its legend types by its own line type is that service, though the size
    /// printed nearest it is the vent's beside it (lettered between the two, nearer the vent): a
    /// piece of the hot water cut off at a valve is no vent.
    #[test]
    fn a_line_typed_by_its_line_type_keeps_it_by_its_neighbours_size() {
        let mut p = Plan::new();
        p.screened_background();
        // The hot water in two pieces (a valve between them), the right one sized on itself.
        p.pieces(0.0, 0.0, 200.0, &[36.0, 1.0, 1.0], 3.0);
        p.pieces(0.0, 260.0, 480.0, &[36.0, 1.0, 1.0], 3.0).text((300.0, 2.0), "3/4\"").text((420.0, 2.0), "3/4\"");
        // The vent just over it, sized on itself, and a size between the two by the left piece.
        p.dashed(16.0, 0.0, 480.0, 6.0, 3.0, "PDF-GEOMETRY").text((300.0, 18.0), "2\"").text((420.0, 18.0), "2\"").text((80.0, 8.0), "2\"");
        dotted_legend(&mut p, 900.0, 400.0);
        let runs = p.read(PlanTitle::default());
        assert!(!runs.iter().any(|r| r.system == "V" && r.points.iter().any(|q| q[1].abs() < 1.0)), "{runs:#?}");
        let (hw, _) = feet(&runs, "HW");
        assert!(hw > 30.0, "both hot water pieces: {hw} {runs:#?}");
    }

    /// Q6981: a line its legend types by its own line type takes no size from the size
    /// lettered on the vent beside it: a hot water return's piece cut off at a valve, with no
    /// size of its own within reach, is not the vent's 3".
    #[test]
    fn a_line_typed_by_its_line_type_takes_no_size_from_its_neighbours_tag() {
        let mut p = Plan::new();
        p.screened_background();
        // The return in two pieces (a valve between them), the right one sized on itself.
        p.pieces(0.0, 0.0, 200.0, &[36.0, 1.0, 1.0, 1.0], 3.0);
        p.pieces(0.0, 300.0, 580.0, &[36.0, 1.0, 1.0, 1.0], 3.0).text((420.0, 2.0), "1/2\"").text((520.0, 2.0), "1/2\"");
        // The vent just under it, its 3" lettered on it by the left piece and again further on.
        p.dashed(-11.0, 0.0, 580.0, 6.0, 3.0, "PDF-GEOMETRY").text((80.0, -9.0), "3\"").text((420.0, -9.0), "3\"");
        dotted_legend(&mut p, 900.0, 400.0);
        let runs = p.read(PlanTitle::default());
        let left: Vec<&MepRun> = runs.iter().filter(|r| r.system == "HWR" && r.points.iter().all(|q| q[0] <= 201.0)).collect();
        assert!(!left.is_empty(), "the left piece is the return: {runs:#?}");
        assert!(left.iter().all(|r| r.size_in[0] < 3.0 && r.size_source != "tag"), "not the vent's size: {left:#?}");
        let (vent, sizes) = feet(&runs, "V");
        assert!(vent > 40.0 && sizes == [3.0], "the vent keeps its own: {vent} {runs:#?}");
    }

    /// Q6971: on a plan whose pen draws several services by line type, a tagged run is followed
    /// on only along its own line type: the vent's run never carries on up the hot water that
    /// leaves its end.
    #[test]
    fn a_run_is_followed_only_along_its_own_line_type() {
        let mut p = Plan::new();
        p.screened_background();
        p.dashed(180.0, 0.0, 240.0, 6.0, 3.0, "PDF-GEOMETRY").text((80.0, 182.0), "2\" V");
        p.vpieces(240.0, 182.0, 422.0, &[36.0, 1.0, 1.0], 3.0);
        // The plan's hot water elsewhere, sized: its line type is the legend's.
        p.pieces(0.0, 0.0, 480.0, &[36.0, 1.0, 1.0], 3.0).text((80.0, 2.0), "3/4\"").text((330.0, 2.0), "3/4\"");
        dotted_legend(&mut p, 900.0, 400.0);
        let runs = p.read(PlanTitle::default());
        let (vent, _) = feet(&runs, "V");
        assert!(vent > 15.0 && vent < 21.0, "the vent alone: {vent} {runs:#?}");
        assert!(!runs.iter().any(|r| r.system == "V" && r.points.iter().any(|q| q[1] > 190.0)), "{runs:#?}");
    }

    /// Q6891 (an underground plan): a sanitary plan's 3/4" line can't be sanitary (no
    /// drainage below a floor is under 2"): it is built as water, the design value kept beside it.
    #[test]
    fn a_line_too_small_for_drainage_is_water() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (360.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\"")
            .line((0.0, 120.0), (360.0, 120.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 122.0), "3/4\"");
        let titles = ["UNDERGROUND PLUMBING PLAN - SANITARY".to_string()];
        let title = PlanTitle { system: Some("SAN"), below_floor: linetypes::below_floor_title(&titles), ..PlanTitle::default() };
        let runs = p.read(title);
        let (san, san_sizes) = feet(&runs, "SAN");
        let (cw, cw_sizes) = feet(&runs, "CW");
        assert!((san - 30.0).abs() < 0.5 && san_sizes == [4.0], "{runs:#?}");
        assert!((cw - 30.0).abs() < 0.5 && cw_sizes == [0.75], "{runs:#?}");
        let r = runs.iter().find(|r| r.system == "CW").expect("water");
        let c = r.corrections.first().expect("the correction");
        assert_eq!((c.key.as_str(), c.design.as_str(), c.corrected.as_str()), ("system", "SAN", "CW"));
        assert!(c.reason.contains("3/4\"") && c.reason.contains("2\"") && !c.rule.is_empty(), "{c:?}");
    }

    /// Q6891 (a waste and vent plan): its heavy long-dash line is the waste below the slab,
    /// its thin short-dash line the vent.
    #[test]
    fn a_waste_and_vent_plans_heavy_long_dash_is_its_waste() {
        let mut p = Plan::new();
        p.screened_background()
            .dashed(0.0, 0.0, 360.0, 18.0, 6.0, "PDF-GEOMETRY")
            .weighted(15, 60)
            .text((100.0, 2.0), "4\"")
            .dashed(120.0, 0.0, 360.0, 6.0, 6.0, "PDF-GEOMETRY")
            .weighted(30, 25)
            .text((100.0, 122.0), "2\"");
        let runs = p.read(PlanTitle { system: Some("SAN"), dashed_vent: true, ..PlanTitle::default() });
        let (san, san_sizes) = feet(&runs, "SAN");
        let (vent, vent_sizes) = feet(&runs, "V");
        assert!(san > 28.0 && san_sizes == [4.0], "{runs:#?}");
        assert!(vent > 28.0 && vent_sizes == [2.0], "{runs:#?}");
    }

    /// R07's condensate (Q6872): a 3/4" line in the pen the plan's storm tags give, broken by the
    /// `D` letters the set's legend gives condensate (`—— D —— CONDENSATE LINE (D)`), is
    /// condensate; with no legend its letters name nothing, and a 3/4" line is still no storm
    /// drain (the next test).
    #[test]
    fn a_line_lettered_with_a_legends_code_is_that_service() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\" ST")
            .text((300.0, 2.0), "4\" ST")
            .line((0.0, 120.0), (228.0, 120.0), "PDF-GEOMETRY", BLACK)
            .line((240.0, 120.0), (480.0, 120.0), "PDF-GEOMETRY", BLACK)
            .text((231.9, 117.0), "D")
            .text((100.0, 122.0), "3/4\" D");
        let legend = super::super::linelegend::LineLegend {
            codes: vec![super::super::linelegend::LegendCode { code: "D".into(), system: "CD", words: "CONDENSATE LINE (D)".into() }],
        };
        let runs = p.read(PlanTitle { legend, ..PlanTitle::default() });
        let (cd, cd_sizes) = feet(&runs, "CD");
        let (st, st_sizes) = feet(&runs, "ST");
        assert!((cd - 40.0).abs() < 1.5 && cd_sizes == [0.75], "the lettered line is condensate, {cd} ft: {runs:?}");
        assert!((st - 40.0).abs() < 0.5 && st_sizes == [4.0], "the storm main stays storm, {st} ft: {runs:?}");
        assert!(runs.iter().all(|r| r.corrections.is_empty()), "read as condensate, nothing to correct: {runs:?}");
    }

    /// A line in a drainage pen tagged smaller than any drain (3/4" under the storm's tags) is
    /// no storm drain: it is condensate, the storm reading kept beside it as the correction.
    #[test]
    fn a_drainage_line_smaller_than_any_drain_is_condensate() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\" ST")
            .text((300.0, 2.0), "4\" ST")
            .line((0.0, 120.0), (480.0, 120.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 122.0), "3/4\"");
        let runs = p.read(PlanTitle::default());
        let (cd, cd_sizes) = feet(&runs, "CD");
        let (st, st_sizes) = feet(&runs, "ST");
        assert!((cd - 40.0).abs() < 0.5 && cd_sizes == [0.75], "{cd} ft of condensate: {runs:?}");
        assert!((st - 40.0).abs() < 0.5 && st_sizes == [4.0], "no 3/4\" storm: {runs:?}");
        let fixed = runs.iter().find(|r| r.system == "CD").map(|r| r.corrections.clone()).unwrap_or_default();
        assert_eq!(fixed.len(), 1, "{runs:?}");
        assert!(
            fixed.iter().all(|c| c.key == "system" && c.design == "ST 3/4\"" && c.corrected == "CD 3/4\"" && c.rule.contains("IPC")),
            "{fixed:?}"
        );
    }

    /// Q6963: a line typed vent but tagged smaller than any vent (1/2" under a vent's tag) is no
    /// vent. It is the service of the nearest tag that size allows (the 1/2" cold water lettered
    /// on the line beside it), the vent reading kept beside it as the correction; with no tag of
    /// such a service, and no line type to say, it is left untyped and its length reported, never
    /// guessed. A 2" vent stays vent.
    #[test]
    fn a_vent_smaller_than_any_vent_is_no_vent() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (360.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "2\" V")
            .line((0.0, 120.0), (360.0, 120.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 122.0), "1/2\" V")
            .line((0.0, 138.0), (360.0, 138.0), "PDF-GEOMETRY", Color::Index(5))
            .text((200.0, 140.0), "1/2\" CW");
        let (runs, marks) = p.read_marked(PlanTitle::default());
        let (vent, vent_sizes) = feet(&runs, "V");
        let (cw, cw_sizes) = feet(&runs, "CW");
        assert!((vent - 30.0).abs() < 0.5 && vent_sizes == [2.0], "only the 2\" vent is vent, {vent} ft: {runs:#?}");
        assert!((cw - 60.0).abs() < 0.5 && cw_sizes == [0.5], "the 1/2\" line is the cold water beside it, {cw} ft: {runs:#?}");
        let fixed: Vec<&cadaddy_walk3d::RunCorrection> = runs.iter().flat_map(|r| &r.corrections).collect();
        assert_eq!(fixed.len(), 1, "{runs:#?}");
        let c = fixed[0];
        assert_eq!((c.key.as_str(), c.design.as_str(), c.corrected.as_str()), ("system", "V 1/2\"", "CW 1/2\""));
        assert!(c.reason.contains("1-1/4\"") && c.reason.contains("1/2\" CW") && c.rule.contains("IPC"), "{c:?}");
        assert_eq!(marks.untyped_ft, 0.0);

        // No tag of a service a 1/2" line can be: not built, reported.
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (360.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "2\" V")
            .line((0.0, 120.0), (240.0, 120.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 122.0), "1/2\" V");
        let (runs, marks) = p.read_marked(PlanTitle::default());
        assert!(runs.iter().all(|r| r.size_in[0] >= 1.25), "no line under the least vent is built: {runs:#?}");
        let (vent, vent_sizes) = feet(&runs, "V");
        assert!((vent - 30.0).abs() < 0.5 && vent_sizes == [2.0], "{runs:#?}");
        assert!((marks.untyped_ft - 20.0).abs() < 0.1, "the untyped line reported: {marks:?}");
    }

    /// Q6963: the same rule on a drawing whose layers name its services: a line on the vent layer
    /// sized 1/2" by the tag beside it is the cold water that tag names; one with only a size by
    /// it is left untyped and reported; a 2" vent stays vent.
    #[test]
    fn a_vent_layers_line_smaller_than_any_vent_is_no_vent() {
        let mut p = Plan::new();
        p.line((0.0, 0.0), (360.0, 0.0), "P-N-VENT", BLACK)
            .text((100.0, 6.0), "1/2\" CW")
            .line((0.0, 240.0), (240.0, 240.0), "P-N-VENT", BLACK)
            .text((100.0, 246.0), "1/2\"")
            .line((0.0, 480.0), (360.0, 480.0), "P-N-VENT", BLACK)
            .text((100.0, 486.0), "2\" V");
        let (systems, runs, marks) = p.read_by_layers();
        let (vent, vent_sizes) = feet(&runs, "V");
        let (cw, cw_sizes) = feet(&runs, "CW");
        assert!((vent - 30.0).abs() < 0.5 && vent_sizes == [2.0], "{runs:#?}");
        assert!((cw - 30.0).abs() < 0.5 && cw_sizes == [0.5], "{runs:#?}");
        assert!(systems.iter().any(|s| s.name == "CW" && s.kind == MepKind::Pipe), "its service is a system of the plan: {systems:?}");
        let c = runs.iter().find(|r| r.system == "CW").and_then(|r| r.corrections.first()).expect("the correction");
        assert_eq!((c.design.as_str(), c.corrected.as_str()), ("V 1/2\"", "CW 1/2\""));
        assert!((marks.untyped_ft - 20.0).abs() < 0.1, "the untyped line reported: {marks:?}");
    }

    /// An air handler's cassette drawn in the condensate's pen round its `AHU-1` mark, open where
    /// the condensate meets it (R07, Q6872): the outline is the unit's, not 12 ft of pipe.
    #[test]
    fn an_equipment_outline_round_its_mark_is_no_pipe() {
        let mut p = Plan::new();
        p.screened_background()
            .line((237.0, -200.0), (237.0, -18.0), "PDF-GEOMETRY", BLACK)
            .open(&[(240.0, -18.0), (246.0, -18.0), (246.0, 18.0), (210.0, 18.0), (210.0, -18.0), (234.0, -18.0)], "PDF-GEOMETRY")
            .text((241.0, -40.0), "3/4\" CD")
            .text((214.0, -3.0), "AHU-1");
        let runs = p.read(PlanTitle::default());
        let (cd, _) = feet(&runs, "CD");
        assert!((cd - 182.0 / 12.0).abs() < 0.5, "the condensate only, {cd} ft: {runs:?}");
        assert!(runs.iter().all(|r| r.points.iter().all(|q| q[1] <= -17.0)), "no pipe round the unit: {runs:?}");
    }

    /// A size with a code the legend decides after it is a tag of the legend's service; with no
    /// legend, or a code it doesn't decide, it is not.
    #[test]
    fn a_size_and_a_legends_code_is_a_tag() {
        let legend = super::super::linelegend::LineLegend {
            codes: vec![super::super::linelegend::LegendCode { code: "D".into(), system: "CD", words: String::new() }],
        };
        assert_eq!(legend_tag("3/4\" D", &legend), Some((0.75, "CD")));
        assert_eq!(legend_tag("3/4\"D", &legend), Some((0.75, "CD")));
        assert_eq!(legend_tag("1 1/4\" D", &legend), Some((1.25, "CD")));
        assert_eq!(legend_tag("3/4\" D", &super::super::linelegend::LineLegend::default()), None);
        assert_eq!(legend_tag("3/4\" CW", &legend), None);
        assert_eq!(legend_tag("D", &legend), None, "a code alone only in a break of its line");
        assert_eq!(legend_tag("1\" CW & D", &legend), None, "two systems: the trade's reading");
        assert_eq!(legend_tag("2\" BELOW GRADE D", &legend), None);
    }

    /// A revision cloud drawn round part of a gas plan, a gas tag lettered beside its scallops:
    /// the cloud is no pipe (Q6890: R03's kitchen cloud read as 115 ft of gas zigzag).
    #[test]
    fn a_revision_cloud_is_no_pipe() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((40.0, 2.0), "1\" G")
            .cloud((150.0, 24.0), (330.0, 120.0), 24.0)
            .text((154.0, 60.0), "1\" G");
        let runs = p.read(PlanTitle::default());
        let (ft, _) = feet(&runs, "G");
        assert!((ft - 40.0).abs() < 0.5, "the main only, {ft} ft: {runs:?}");
    }

    /// A fixture's tag in its pill and a keynote's number in its hexagon, each drawn as one path
    /// with its leader to the fixture, beside a tagged water pipe: no pill, hexagon or leader is
    /// pipe (Q6890: R03's tag pills read as 96 ft of water).
    #[test]
    fn a_tags_pill_or_hexagon_and_its_leader_are_no_pipe() {
        let mut p = Plan::new();
        p.screened_background()
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "3/4\" CW")
            .pill_with_leader((120.0, 30.0), 40.0, 12.0, (200.0, 60.0))
            .text((110.0, 27.0), "WS-1")
            .text((240.0, 26.0), "4")
            .open(
                &[(244.0, 39.0), (237.0, 33.0), (237.0, 23.0), (244.0, 17.0), (251.0, 23.0), (251.0, 33.0), (244.0, 39.0), (290.0, 60.0)],
                "PDF-GEOMETRY",
            )
            .arrowhead((290.0, 60.0), (244.0, 39.0))
            .text((256.0, 2.0), "3/4\" CW");
        let runs = p.read(PlanTitle::default());
        let (ft, _) = feet(&runs, "CW");
        assert!((ft - 40.0).abs() < 0.5, "the pipe only, {ft} ft: {runs:?}");
    }

    /// Q6947: a roof drain's tag (its mark over its size in a box, a slash across it) beside a gas
    /// line: the size is the drain's, never the gas's; the box drawn as lines, or the tag a symbol
    /// (a block) the import made, its mark an attribute.
    #[test]
    fn a_size_boxed_with_a_mark_is_the_tags_not_a_pipes() {
        #[derive(Clone, Copy, PartialEq)]
        enum Tag {
            Alone,
            Box,
            Symbol,
        }
        let plan = |tag: Tag| {
            let mut p = Plan::new();
            p.screened_background()
                .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
                .text((40.0, 2.0), "1\" G")
                .text((300.0, 2.0), "1\" G")
                .line((0.0, 200.0), (480.0, 200.0), "PDF-GEOMETRY", BLACK)
                .text((114.0, 207.0), "4\"");
            match tag {
                Tag::Alone => {}
                Tag::Box => {
                    p.closed(&[(102.0, 204.0), (128.0, 204.0), (128.0, 234.0), (102.0, 234.0)], "PDF-GEOMETRY")
                        .line((102.0, 204.0), (128.0, 234.0), "PDF-GEOMETRY", BLACK)
                        .text((106.0, 220.0), "C");
                }
                Tag::Symbol => {
                    let mark = cadaddy_doc::Attrib {
                        tag: "MARK".into(),
                        text: Text {
                            insert: Vec3::new(106.0, 220.0, 0.0),
                            align_pt: None,
                            height: 6.0,
                            value: "C".into(),
                            rotation: 0.0,
                            width_factor: 1.0,
                            oblique: 0.0,
                            style: "Standard".into(),
                            halign: HAlign::Left,
                            valign: VAlign::Baseline,
                        },
                        invisible: false,
                        constant: false,
                        prompt: String::new(),
                        props: cadaddy_doc::AttribProps::default(),
                        multiline: None,
                        modes: cadaddy_doc::AttribModes::default(),
                    };
                    let ins = cadaddy_doc::Insert {
                        block: "PDF-SYM-1".into(),
                        insert: Vec3::new(115.0, 210.0, 0.0),
                        scale: Vec3::new(1.0, 1.0, 1.0),
                        rotation: 0.0,
                        attribs: vec![mark],
                        cols: 1,
                        rows: 1,
                        col_spacing: 0.0,
                        row_spacing: 0.0,
                        clip: None,
                    };
                    p.put(EntityKind::Insert(ins), "PDF-GEOMETRY", BLACK);
                }
            }
            p.read(PlanTitle::default())
        };
        // The same size lettered alone on the line sizes it (the reading the rule leaves alone).
        let (_, sizes) = feet(&plan(Tag::Alone), "G");
        assert!(sizes.contains(&4.0), "{sizes:?}");
        for tag in [Tag::Box, Tag::Symbol] {
            let runs = plan(tag);
            let (ft, sizes) = feet(&runs, "G");
            assert!(!sizes.contains(&4.0), "the drain's size sized no gas: {sizes:?} {runs:?}");
            assert!(ft >= 40.0 - 0.5, "the tagged gas is still read, {ft} ft: {runs:?}");
            assert!(sizes.contains(&1.0), "{sizes:?}");
        }
    }

    /// A pipe's label away from its pipe with a leader slanting to a dot on it: the leader is no
    /// pipe, and the label names the pipe the dot is on.
    #[test]
    fn a_labels_leader_to_a_dot_is_no_pipe_and_names_the_pipe() {
        let mut p = Plan::new();
        let dot: Vec<(f64, f64)> = (0..=12)
            .map(|j| (380.0 + 1.5 * (j as f64 * std::f64::consts::FRAC_PI_6).cos(), 1.5 * (j as f64 * std::f64::consts::FRAC_PI_6).sin()))
            .collect();
        p.screened_background()
            .line((240.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((260.0, 44.0), "1\"\u{f8} SHW")
            .line((291.0, 46.0), (379.0, 1.5), "PDF-GEOMETRY", BLACK)
            .open(&dot, "PDF-GEOMETRY");
        let runs = p.read(PlanTitle::default());
        let (ft, sizes) = feet(&runs, "HW");
        assert!((ft - 20.0).abs() < 0.5, "the pipe only, {ft} ft: {runs:?}");
        assert_eq!(sizes, [1.0]);
        assert!(runs.iter().all(|r| r.points.iter().all(|q| q[1].abs() < 1.0)), "no slanting leader: {runs:?}");
    }

    /// A pipe's bend drawn round, as a short curved piece of its own between its legs, stays
    /// pipe.
    #[test]
    fn a_pipes_bend_drawn_round_stays_pipe() {
        let mut p = Plan::new();
        let bend: Vec<(f64, f64)> = (0..=4)
            .map(|j| (200.0 + 12.0 * (j as f64 * std::f64::consts::FRAC_PI_8).sin(), 12.0 - 12.0 * (j as f64 * std::f64::consts::FRAC_PI_8).cos()))
            .collect();
        p.screened_background()
            .line((0.0, 0.0), (200.0, 0.0), "PDF-GEOMETRY", BLACK)
            .open(&bend, "PDF-GEOMETRY")
            .line((212.0, 12.0), (212.0, 200.0), "PDF-GEOMETRY", BLACK)
            .text((60.0, 2.0), "2\" SAN");
        let runs = p.read(PlanTitle::default());
        let (ft, _) = feet(&runs, "SAN");
        assert!(ft > 32.0, "both legs and the bend, {ft} ft: {runs:?}");
    }

    /// A hatched band (a roof walkway's fill: dark lines at 45°, 6" apart, cut off by the band's
    /// edges) beside a gas main and its tags is no pipe, single or drawn double.
    #[test]
    fn a_hatched_band_is_no_pipe() {
        let mut p = Plan::new();
        p.screened_background().line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK).text((40.0, 2.0), "1\" G").text((300.0, 2.0), "1\" G");
        for k in 0..12 {
            let x = 120.0 + 8.5 * k as f64;
            p.line((x, 12.0), (x + 30.0, 42.0), "PDF-GEOMETRY", BLACK);
        }
        p.text((150.0, 46.0), "3/4\" G");
        let runs = p.read(PlanTitle::default());
        let (ft, _) = feet(&runs, "G");
        assert!((ft - 40.0).abs() < 0.5, "the main only, {ft} ft: {runs:?}");
    }

    /// A 60% screen: the architecture printed in a mid grey under a black trade pen.
    const SCREEN_60: Color = Color::True(Rgb(102, 102, 102));

    /// Walls drawn by their two faces (6" apart) in `color`: `n` of them, 30' long, a few feet
    /// apart below the plan's piping.
    fn walls(p: &mut Plan, n: usize, color: Color) {
        for k in 0..n {
            let y = -300.0 - 60.0 * k as f64;
            p.line((0.0, y), (360.0, y), "PDF-GEOMETRY", color).line((0.0, y + 6.0), (360.0, y + 6.0), "PDF-GEOMETRY", color);
        }
    }

    /// Q6889: a plan over its architecture screened in a mid grey (60%, grey 102) is read off its
    /// black pen: a wall's two grey faces by a tag are no pipe drawn double, however near the tag.
    #[test]
    fn a_plan_screened_in_a_mid_grey_is_read_off_its_black_pen_not_its_walls() {
        let mut p = Plan::new();
        walls(&mut p, 10, SCREEN_60);
        p.line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK).text((100.0, 2.0), "4\" SAN");
        // A tag lettered between a grey wall's faces (a print's tags lie all over its background).
        p.line((0.0, 240.0), (480.0, 240.0), "PDF-GEOMETRY", SCREEN_60)
            .line((0.0, 246.0), (480.0, 246.0), "PDF-GEOMETRY", SCREEN_60)
            .text((100.0, 241.0), "2\" CW");
        let runs = p.read(PlanTitle::default());
        assert!((feet(&runs, "SAN").0 - 40.0).abs() < 0.5, "{runs:?}");
        assert!(feet(&runs, "CW").0 < 0.5, "no pipe on the grey wall: {runs:?}");
        // A plan with no darker pen is drawn in its grey: its grey is its pen.
        let mut q = Plan::new();
        q.line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", SCREEN_60).text((100.0, 2.0), "4\" SAN");
        assert!(plan_screens(&q.ents.iter().collect::<Vec<_>>(), &Default::default()).is_empty());
        assert!((feet(&q.read(PlanTitle::default()), "SAN").0 - 40.0).abs() < 0.5);
    }

    /// Q6889: a schedule ruled in the trade's heavy pen (on the walls' layer, as the import puts a
    /// heavy line) is no wall drawn dark by its two faces: the plan is still its trade's pen over
    /// its screened architecture, its heavy pipe read, the schedule's rules not.
    #[test]
    fn a_schedule_in_the_heavy_pen_never_makes_the_plan_walls_drawn_dark() {
        let mut p = Plan::new();
        p.screened_background();
        walls(&mut p, 6, GREY);
        p.line((0.0, 0.0), (480.0, 0.0), "A-WALL", BLACK).text((100.0, 2.0), "4\" SAN");
        // The schedule: eight rows 26' long, 10" apart, closed at both ends.
        let (x0, y0) = (1200.0, -400.0);
        for k in 0..8 {
            let y = y0 + 10.0 * k as f64;
            p.line((x0, y), (x0 + 312.0, y), "A-WALL", BLACK);
        }
        p.line((x0, y0), (x0, y0 + 70.0), "A-WALL", BLACK).line((x0 + 312.0, y0), (x0 + 312.0, y0 + 70.0), "A-WALL", BLACK);
        p.text((x0 + 200.0, y0 + 2.0), "4\"");
        let runs = p.read(PlanTitle::default());
        assert!((feet(&runs, "SAN").0 - 40.0).abs() < 0.5, "{runs:?}");
        assert!(runs.iter().all(|r| r.points.iter().all(|q| q[0] < 1000.0)), "no run in the schedule: {runs:?}");
    }

    /// Q6889: the frame round a sheet (or its view) is no pipe, whatever tag lies by it.
    #[test]
    fn the_frame_round_the_plan_is_no_pipe() {
        let mut p = Plan::new();
        p.screened_background()
            .closed(&[(-60.0, -1100.0), (900.0, -1100.0), (900.0, 300.0), (-60.0, 300.0)], "PDF-GEOMETRY")
            .line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK)
            .text((100.0, 2.0), "4\" ST")
            .text((600.0, 292.0), "4\" ST");
        let runs = p.read(PlanTitle::default());
        assert!((feet(&runs, "ST").0 - 40.0).abs() < 0.5, "the pipe only, not the frame: {runs:?}");
    }

    /// Q6889: a plan over its screened background whose tags sit by the grey (the walls and
    /// hatching of a view whose own piping is a stub or two) fails its self-check: what was read
    /// lies off its dark pen, and nothing is built from it.
    #[test]
    fn pipe_read_off_the_screened_background_is_never_built() {
        let mut p = Plan::new();
        p.screened_background();
        // Single grey lines (a hatch, a wall's one face) with the tags beside them ...
        for k in 0..4 {
            let y = 100.0 + 80.0 * k as f64;
            p.line((0.0, y), (480.0, y), "PDF-GEOMETRY", GREY).text((100.0 + 30.0 * k as f64, y + 2.0), "2\" V");
        }
        // ... and the plan's own dark pen: a riser's stub and a keynote's bubble far from them.
        p.line((2000.0, 0.0), (2030.0, 0.0), "PDF-GEOMETRY", BLACK)
            .closed(&[(2100.0, 0.0), (2112.0, 0.0), (2112.0, 12.0), (2100.0, 12.0)], "PDF-GEOMETRY");
        let refs: Vec<&Arc<Entity>> = p.ents.iter().collect();
        let notes = texts(&refs);
        let sp = BuildingSpec {
            units_per_foot: 12.0,
            levels: vec![cadaddy_walk3d::Level {
                name: "L1".into(),
                elevation_ft: 0.0,
                height_ft: 10.0,
                ceiling_ft: 8.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            }],
            ..BuildingSpec::default()
        };
        let (_, runs, _, check) = read_pipes_checked(&refs, &notes, &sp, 12.0, None, PlanTitle::default());
        assert!(runs.is_empty(), "{runs:?}");
        let check = check.unwrap_or_default();
        assert!(!check.kept && check.read_ft > 100.0 && check.on_pen_ft < 1.0, "{check:?}");
        assert!(check.line("P-1").contains("pipe read off the background"), "{}", check.line("P-1"));
        // Its dark pen read: kept, and the line says so.
        let mut q = Plan::new();
        q.screened_background().line((0.0, 0.0), (480.0, 0.0), "PDF-GEOMETRY", BLACK).text((100.0, 2.0), "4\" SAN");
        let refs: Vec<&Arc<Entity>> = q.ents.iter().collect();
        let (_, runs, _, check) = read_pipes_checked(&refs, &texts(&refs), &sp, 12.0, None, PlanTitle::default());
        let check = check.unwrap_or_default();
        assert!(!runs.is_empty() && check.kept && (check.on_pen_ft - check.read_ft).abs() < 0.5, "{check:?}");
    }

    /// Q6889: the self-check's numbers: the share of the pipe on the pen within its reach, and the
    /// pipe no longer than about the pen.
    #[test]
    fn the_self_check_weighs_the_pipe_on_its_pen_and_against_its_length() {
        let run = |pts: &[[f64; 2]]| -> MepRun {
            serde_json::from_value(serde_json::json!({"system": "SAN", "level": "L1", "points": pts, "size_in": [4.0, 0.0], "bottoms_ft": [0.0]}))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let pen = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(480.0, 0.0)]];
        // On it, 3" off: all on the pen.
        let on = PenCheck::of(&[run(&[[0.0, 3.0], [480.0, 3.0]])], &pen, 12.0);
        assert!(on.kept && (on.on_pen_ft - 40.0).abs() < 0.5 && (on.pen_ft - 40.0).abs() < 1e-6, "{on:?}");
        // A foot off: none of it.
        let off = PenCheck::of(&[run(&[[0.0, 12.0], [480.0, 12.0]])], &pen, 12.0);
        assert!(!off.kept && off.on_pen_ft < 0.5, "{off:?}");
        // Twice the pen's length drawn over it: more than the pen draws.
        let twice = PenCheck::of(&[run(&[[0.0, 0.0], [480.0, 0.0]]), run(&[[0.0, 2.0], [480.0, 2.0]])], &pen, 12.0);
        assert!(!twice.kept && (twice.read_ft - 80.0).abs() < 0.5, "{twice:?}");
    }
}
