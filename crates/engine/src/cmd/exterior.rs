//! The outside of the building, read from its drawings into the building spec's `exterior`, and
//! built by `model.build`:
//!
//! - `elev.read`: an exterior elevation (a region of the sheet): its level lines and their labels
//!   (`LEVEL 2  EL. 112'-0"`, `T.O. ROOF`, `T.O. PARAPET`), giving the levels' elevations, the
//!   roof and the parapet height; window outlines, giving the sill and head heights; storefront
//!   and curtain-wall bands (glass from the floor, or rectangles divided by mullions); material
//!   hatches with their keynotes (`BRICK`, `METAL PANEL`). The facade is the one the title names
//!   (`NORTH ELEVATION`) unless given.
//! - `roof.read`: a roof plan (a region): roof areas (outermost closed outlines), each slope from
//!   its arrow (pointing downhill) and pitch note (`1/4" / FT`, `4:12`, `2%`), parapets (a
//!   `PARAPET` note, or an inner outline a parapet's thickness inside), crickets (outlines with a
//!   `CRICKET` note) and rooftop equipment (outlines named RTU, AHU, EF, MAU, CU…). With no
//!   closed outline (a PDF's roof edge comes as loose lines) it reads the plan's lines instead,
//!   as the build does.
//!
//! `model.build` reads the roof of a roof level the spec has no roof for off that level's plan
//! (the face of the wall pen's lines its drains, slopes and parapet notes lie in, a parapet ring
//! round it, curbs and units by the notes beside them, drains at their `RD` notes), else puts a
//! flat roof over the walls of the storey under it.
//!
//! `apply: true` writes what was read into the spec. The build puts roofs on their level (sloped
//! slabs over their outlines, parapets round them, crickets as hips rising to their apex,
//! equipment as boxes on the roof), and the facades' glass bands as panels on the building's
//! outside faces, with the material bands named on the walls of that side.

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, MeshKind, RawTag, Space};
use cadaddy_geom::{Bounds2, Polyline, Vec2, Vec3};
use cadaddy_mepfix::key;
use cadaddy_walk3d::levels::DatumKind;
use cadaddy_walk3d::{
    Band, BandKind, BuildingSpec, Cricket, Equipment, Exterior, Facade, LevelParapet, Role, Roof, RoofDrain, RoofFraming, RoofSlope, Side,
    ValueStatus,
};
use serde_json::{Value, json};
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{feet_inches, texts};
use super::*;
use crate::{Result, Session};

/// Objects looked at in a region, at most (hostile drawings).
const MAX_OBJECTS: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("elev.read", "Read Elevation", run_elev).params(
            "{region: [x0,y0,x1,y1] (the elevation on the sheet), facade?: north|south|east|west (else from its title), apply?: bool (into the spec: level elevations and heights, window sill and head, the facade's bands, the roof level's parapet height)} → {facade, levels: [{label, name, y, elevation_ft, matched?}], roof_ft?, parapet_ft?, parapet?: {level, height_ft, applied, roofs (given it), kept (roofs keeping their roof-plan note)}, parapets: [{height_ft, start_ft?, end_ft?}] (every top of parapet the elevation marks, lowest first, over the stretch of the facade where the silhouette's top stands at it, feet from the roof level's left end (its tall edges that reach the roof line, not a lower wing's); none = the whole facade; applied, they replace only this facade's), parapets_unplaced: [height_ft] (tops the silhouette meets nowhere while another's does), windows: {count, sill_ft, head_ft}, bands: [...], assumed: [{item, value, assumed, why}], conflicts: [...], applied}",
        ),
        CommandSpec::new("roof.read", "Read Roof Plan", run_roof).params(
            "{region: [x0,y0,x1,y1] (the roof plan on the sheet), level?: the roof level's name (default: one named ROOF), apply?: bool} → {roofs: [{name, outline, slope?: {down, rise_per_ft, direction_status?}, parapet_ft?, parapet_status?, parapet_from?}], crickets (outlines a note names, and areas hatched as the legend's cricket or tapered insulation sample), equipment, drains, scuppers: [{at, out, width_in, width_status, height_in, overflow?, conductor?, note}] (where a note or keynote naming a scupper points at the roof's edge, as wide as the opening's drawn jambs), hatches: [{outline, size_status, note}] (the box a roof hatch note points at), items: [text], assumed: [{item, value, assumed, why}] (each default put in), conflicts: [...] (roof-plan parapet notes the elevation disagrees with), applied}",
        ),
    ]
}

/// The objects of a region of model space (their centres inside it), the plan alone.
fn in_region<'a>(d: &'a Drawing, p: &Value, cmd: &str) -> Result<(Bounds2, Vec<&'a Arc<Entity>>)> {
    let r: Vec<f64> = p.get("region").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    let [x0, y0, x1, y1] = r[..] else { return Err(bad(cmd, "`region` must be [x0, y0, x1, y1]")) };
    if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) || (x1 - x0).abs() < 1e-9 || (y1 - y0).abs() < 1e-9 {
        return Err(bad(cmd, "`region` must be a rectangle with an area"));
    }
    let b = Bounds2::new(Vec2::new(x0.min(x1), y0.min(y1)), Vec2::new(x0.max(x1), y0.max(y1)));
    Ok((b, objects_in(d, &b)))
}

/// The plan's objects whose centres lie in `b`.
fn objects_in<'a>(d: &'a Drawing, b: &Bounds2) -> Vec<&'a Arc<Entity>> {
    plan_objects(d)
        .into_iter()
        .filter(|e| {
            let eb = cadaddy_doc::entity_bounds(d, e, 0);
            !eb.is_empty() && b.contains(eb.center())
        })
        .take(MAX_OBJECTS)
        .collect()
}

/// Whether an outline is the sheet's border (or its title block's frame): it spans most of the
/// region both ways.
fn sheet_border(q: &[Vec2], region: &Bounds2) -> bool {
    let b = Bounds2::from_points(q.iter().copied());
    !b.is_empty() && b.width() >= 0.85 * region.width() && b.height() >= 0.85 * region.height()
}

fn units(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// The straight segments of the objects (line, polyline pieces).
pub(crate) fn segments(ents: &[&Arc<Entity>]) -> Vec<(Vec2, Vec2, Handle)> {
    let mut out = Vec::new();
    for e in ents {
        for sg in super::perceive::geometry::segments(&[*e]) {
            out.push((sg.a, sg.b, e.handle));
        }
    }
    out
}

/// Closed outlines: closed polylines (and polylines whose ends meet).
pub(crate) fn outlines(ents: &[&Arc<Entity>]) -> Vec<(Vec<Vec2>, Handle)> {
    ents.iter()
        .filter_map(|e| match &e.kind {
            EntityKind::LwPolyline(p) if p.vertices.len() >= 3 => {
                let closes = p.closed || p.vertices.first().zip(p.vertices.last()).is_some_and(|(a, b)| a.p.dist(b.p) < 1e-9);
                if !closes {
                    return None;
                }
                let mut q = Polyline { vertices: p.vertices.clone(), closed: true }.tessellate(1e-3);
                if q.len() > 1 && q.first().zip(q.last()).is_some_and(|(a, b)| a.dist(*b) < 1e-9) {
                    q.pop();
                }
                (q.len() >= 3).then_some((q, e.handle))
            }
            _ => None,
        })
        .collect()
}

// ---------------- notes ----------------

/// A number at the start of `t` or after a space: `1/4`, `1 1/2`, `0.25`, `4`.
fn first_number(t: &str) -> Option<f64> {
    let words: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == '"' || c == '\'').filter(|w| !w.is_empty()).collect();
    for (i, w) in words.iter().enumerate() {
        let frac = |w: &str| w.split_once('/').and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b != 0.0)?));
        if let Some(f) = frac(w) {
            return Some(f);
        }
        if let Ok(n) = w.parse::<f64>() {
            // `1 1/2`
            return Some(n + words.get(i + 1).and_then(|x| frac(x)).filter(|f| *f < 1.0).unwrap_or(0.0));
        }
    }
    None
}

/// A roof pitch as rise per foot: `4:12`, `1/4" / FT`, `1/4":12"`, `1/4 IN/FT`, `2%`.
pub(crate) fn pitch(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase().replace(' ', "");
    if let Some((a, _)) = up.split_once(":12")
        && !a.ends_with('"')
    {
        let n: String = a.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
        return n.parse::<f64>().ok().map(|n| n / 12.0).filter(|v| (0.0..=3.0).contains(v));
    }
    // `2 / 12 SLOPE`, `4/12 PITCH`: rise over a 12 run, named a slope or pitch (a bare `n/12`
    // is no inch fraction a drawing prints, but say so to be sure).
    if (up.contains("SLOPE") || up.contains("PITCH"))
        && let Some(i) = up.find("/12")
        && !up.get(i + 3..).and_then(|r| r.chars().next()).is_some_and(|c| c.is_ascii_digit())
    {
        let n: String =
            up.get(..i).unwrap_or("").chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
        if let Some(v) = n.parse::<f64>().ok().map(|n| n / 12.0).filter(|v| *v > 0.0 && *v <= 3.0) {
            return Some(v);
        }
    }
    if let Some(i) = up.find('%') {
        let n: String = up[..i].chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
        return n.parse::<f64>().ok().map(|n| n / 100.0).filter(|v| (0.0..=3.0).contains(v));
    }
    let per_foot = up.contains("/FT")
        || up.contains("PERFT")
        || up.contains("PERFOOT")
        || up.contains("/1'-0")
        || up.contains("\":12\"")
        || up.contains("IN/FT");
    if per_foot {
        return first_number(&t.to_ascii_uppercase()).map(|i| i / 12.0).filter(|v| (0.0..=3.0).contains(v));
    }
    None
}

/// A facade side named in a title.
pub(crate) fn side_in(t: &str) -> Option<Side> {
    let up = t.to_ascii_uppercase();
    if !up.contains("ELEVATION") {
        return None;
    }
    [("NORTH", Side::North), ("SOUTH", Side::South), ("EAST", Side::East), ("WEST", Side::West)]
        .into_iter()
        .find(|(w, _)| up.contains(w))
        .map(|(_, s)| s)
}

fn parse_side(t: &str) -> Option<Side> {
    match t.to_ascii_lowercase().as_str() {
        "north" | "n" => Some(Side::North),
        "south" | "s" => Some(Side::South),
        "east" | "e" => Some(Side::East),
        "west" | "w" => Some(Side::West),
        _ => None,
    }
}

/// A level label's name: its words without the elevation (`LEVEL 2 EL. 112'-0"` → `LEVEL 2`).
fn label_name(t: &str) -> String {
    t.split_whitespace()
        .filter(|w| {
            let up = w.to_ascii_uppercase();
            !(w.contains('\'') || w.contains('"') || matches!(up.as_str(), "EL" | "EL." | "ELEV" | "ELEV." | "@" | "=" | "+/-" | "±"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a label names a spec level: the same letters and digits, or the same number with
/// the same first letter (`LEVEL 2` = `Level 2` = `L2`).
fn names_level(label: &str, level: &str) -> bool {
    let norm = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    let (a, b) = (norm(label), norm(level));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    a == b || (!digits(&a).is_empty() && digits(&a) == digits(&b) && a.chars().next() == b.chars().next())
}

/// Where a roof's parapet height came from, as stored.
const FROM_ROOF_PLAN: &str = "roof plan";
const FROM_ELEVATION: &str = "elevation";
const FROM_DEFAULT: &str = "default";

/// The parapet height a roof plan gives with no height note and no elevation, feet.
const DEFAULT_PARAPET_FT: f64 = 3.0;
const DEFAULT_CRICKET_FT: f64 = 0.5;
const DEFAULT_EQUIPMENT_FT: f64 = 4.0;

/// One value put in because the drawings don't give it.
fn assumed(item: &str, value: &str, v: Value, why: &str) -> Value {
    json!({ "item": item, "value": value, "assumed": v, "why": why })
}

/// The level an elevation's parapet belongs to: the one named ROOF, else the highest.
fn roof_level(sp: &BuildingSpec) -> Option<String> {
    sp.levels
        .iter()
        .find(|l| l.name.to_ascii_uppercase().contains("ROOF"))
        .or_else(|| sp.levels.iter().max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft)))
        .map(|l| l.name.clone())
}

/// Gives a roof an elevation's parapet height unless the roof has its own documented one (a
/// roof-plan note, or a value put in by hand). The documented one stays; a disagreement comes
/// back as a conflict. Whether the roof took the elevation's value.
fn settle_parapet(r: &mut Roof, elevation_ft: f64, conflicts: &mut Vec<Value>) -> bool {
    let documented = r.parapet_ft.is_some() && !ValueStatus::is_default(&r.parapet_status) && r.parapet_from.as_deref() != Some(FROM_ELEVATION);
    if documented {
        if let Some(own) = r.parapet_ft.filter(|own| (own - elevation_ft).abs() > 1e-6) {
            conflicts.push(json!({
                "roof": r.name,
                key::LEVEL: r.level,
                "roof_plan_ft": own,
                "elevation_ft": elevation_ft,
                "kept_ft": own,
                "message": format!("{}: the roof plan gives a {} parapet, the elevation {}; the roof plan's is kept", r.name, cadaddy_walk3d::feet(own), cadaddy_walk3d::feet(elevation_ft)),
            }));
        }
        return false;
    }
    r.parapet_ft = Some(elevation_ft);
    r.parapet_status = Some(ValueStatus::Read);
    r.parapet_from = Some(FROM_ELEVATION.into());
    true
}

/// Most tops of parapet one elevation keeps (hostile drawings).
const MAX_PARAPET_TOPS: usize = 64;

/// The tops of parapet an elevation marks: for each PARAPET level line (its y and its height
/// over the roof line, feet), the stretches of the facade (from `ends.0` to `ends.1`, the roof
/// level's ends) where the silhouette's top lies on it: horizontal pieces of the drawing at
/// its height other than the level lines (`datum`). A line the silhouette meets nowhere while
/// another one's does is no top of this facade (another facade's, marked for reference): it is
/// left out, by its height. With no line met anywhere, each marks the whole facade. A stretch
/// over nearly the whole facade is the whole facade (no stretch). Lowest first.
fn parapet_tops(lines: &[(f64, f64)], segs: &[(Vec2, Vec2, Handle)], datum: &[Handle], ends: (f64, f64), upf: f64) -> (Vec<LevelParapet>, Vec<f64>) {
    let (left, right) = ends;
    let length = (right - left).max(0.0);
    let tol = upf / 48.0;
    let round = |v: f64| (v * 96.0).round() / 96.0;
    let mut met: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    for (y, h) in lines.iter().take(MAX_PARAPET_TOPS) {
        let mut runs: Vec<(f64, f64)> = segs
            .iter()
            .filter(|(a, b, hd)| !datum.contains(hd) && (a.y - b.y).abs() <= tol && (a.y - y).abs() <= tol && a.dist(*b) >= 0.5 * upf)
            .map(|(a, b, _)| (a.x.min(b.x).max(left) - left, a.x.max(b.x).min(right) - left))
            .filter(|(a, b)| b > a)
            .take(10_000)
            .collect();
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (a, b) in runs {
            match merged.last_mut() {
                Some(last) if a <= last.1 + upf / 2.0 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        met.push((*h, merged));
    }
    let any_met = met.iter().any(|(_, r)| !r.is_empty());
    let (mut tops, mut unplaced) = (Vec::new(), Vec::new());
    for (h, runs) in met {
        let covered: f64 = runs.iter().map(|(a, b)| b - a).sum();
        if runs.is_empty() && any_met {
            unplaced.push(round(h));
            continue;
        }
        let whole = runs.is_empty() || length <= 0.0 || covered >= 0.98 * length;
        let same = |t: &LevelParapet| (t.height_ft - h).abs() < 1e-6;
        if whole {
            if !tops.iter().any(|t: &LevelParapet| same(t) && t.start_ft.is_none()) {
                tops.push(LevelParapet { height_ft: round(h), ..LevelParapet::default() });
            }
            continue;
        }
        for (a, b) in runs {
            tops.push(LevelParapet { height_ft: round(h), start_ft: Some(round(a / upf)), end_ft: Some(round(b / upf)), ..LevelParapet::default() });
        }
    }
    tops.sort_by(|a, b| a.height_ft.total_cmp(&b.height_ft).then(a.start_ft.unwrap_or(0.0).total_cmp(&b.start_ft.unwrap_or(0.0))));
    tops.truncate(MAX_PARAPET_TOPS);
    (tops, unplaced)
}

// ---------------- elev.read ----------------

struct LevelLine {
    y: f64,
    label: String,
    elevation: Option<f64>,
}

fn run_elev(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "elev.read")?;
    let upf = units(&sp);
    let d = s.doc()?;
    let (region, ents) = in_region(d, p, "elev.read")?;
    let notes = texts(&ents);
    let side = match str_param(p, "facade") {
        Some(f) => Some(parse_side(f).ok_or_else(|| bad("elev.read", "`facade` must be north, south, east or west"))?),
        None => notes.iter().find_map(|(_, t, _, _)| side_in(t)),
    };
    let segs = segments(&ents);
    // Level lines: long horizontal LINEs (outlines are polylines), one per height.
    let mut lines: Vec<(f64, f64, f64)> = Vec::new();
    let plain: Vec<(Vec2, Vec2)> =
        ents.iter().filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some((l.a.xy(), l.b.xy())) } else { None }).collect();
    for (a, b) in &plain {
        let len = a.dist(*b);
        if (a.y - b.y).abs() <= 1e-6 * len.max(1.0) && len >= 0.5 * region.width() {
            let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
            match lines.iter_mut().find(|l| (l.0 - a.y).abs() < 1e-6 * len.max(1.0)) {
                Some(l) => {
                    l.1 = l.1.min(x0);
                    l.2 = l.2.max(x1);
                }
                None => lines.push((a.y, x0, x1)),
            }
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Their labels: the texts beside an end, on or just above or below the line.
    let mut levels: Vec<LevelLine> = Vec::new();
    for (y, x0, x1) in &lines {
        let mut near: Vec<&(Handle, String, Vec2, f64)> = notes
            .iter()
            .filter(|(_, _, at, h)| (at.y - y).abs() <= 2.5 * h.max(1e-9) && (at.x <= x0 + 0.05 * (x1 - x0) || at.x >= x1 - 0.05 * (x1 - x0)))
            .collect();
        near.sort_by(|a, b| b.2.y.total_cmp(&a.2.y));
        let label = near.iter().map(|n| n.1.as_str()).collect::<Vec<_>>().join(" ");
        let elevation = near.iter().find_map(|n| feet_inches(&n.1.to_ascii_uppercase())).map(|i| i / 12.0);
        levels.push(LevelLine { y: *y, label, elevation });
    }
    let has = |l: &LevelLine, w: &str| l.label.to_ascii_uppercase().contains(w);
    let floors: Vec<&LevelLine> = levels.iter().filter(|l| !has(l, "GRADE") && !has(l, "PARAPET") && !has(l, "ROOF")).collect();
    let Some(ground) = floors.first().copied() else {
        return Err(bad("elev.read", "no level lines found in the region (long horizontal lines with labels)"));
    };
    // Heights above the ground floor: from the labels' elevations when they have them.
    let rel = |l: &LevelLine| match (l.elevation, ground.elevation) {
        (Some(e), Some(g)) => e - g,
        _ => (l.y - ground.y) / upf,
    };
    let ground_level = sp.levels.iter().find(|l| names_level(&label_name(&ground.label), &l.name));
    let base_ft = ground_level.map_or(0.0, |l| l.elevation_ft);
    let mut assumptions = Vec::new();
    if ground_level.is_none() {
        assumptions.push(assumed(
            &label_name(&ground.label),
            "elevation_ft",
            json!(0.0),
            "the ground line's label names no level of the spec, so heights are taken from 0'-0\"",
        ));
    }
    let roof = levels.iter().find(|l| has(l, "ROOF")).map(rel);
    let parapet_lines: Vec<(f64, f64)> =
        levels.iter().filter(|l| has(l, "PARAPET")).filter_map(|l| roof.map(|r| (l.y, rel(l) - r))).filter(|(_, h)| *h > 0.0).collect();
    let mut out_levels = Vec::new();
    for l in &levels {
        let name = label_name(&l.label);
        let matched = sp.levels.iter().find(|x| names_level(&name, &x.name)).map(|x| x.name.clone());
        out_levels.push(json!({ "label": l.label, "name": name, "y": l.y, "elevation_ft": base_ft + rel(l), "matched": matched }));
    }
    // Windows and glass bands: rectangles above the ground line.
    let (mut sills, mut heads) = (Vec::new(), Vec::new());
    let mut bands: Vec<Band> = Vec::new();
    let level_ys: Vec<f64> = floors.iter().map(|l| l.y).collect();
    let rects: Vec<(Bounds2, Handle)> = outlines(&ents)
        .into_iter()
        .filter(|(q, _)| q.len() == 4)
        .map(|(q, h)| (Bounds2::from_points(q.iter().copied()), h))
        .filter(|(b, _)| b.min.y >= ground.y - 1e-6 && b.height() >= upf && b.width() <= 60.0 * upf)
        .collect();
    // The building's ends in the elevation: its tall vertical edges (else the level lines).
    let tall: Vec<f64> = segs.iter().filter(|(a, b, _)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() >= 4.0 * upf).map(|(a, _, _)| a.x).collect();
    let left = tall.iter().copied().fold(f64::INFINITY, f64::min);
    let left = if left.is_finite() { left } else { lines.first().map_or(region.min.x, |l| l.1) };
    let right = tall.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let right = if right > left { right } else { lines.first().map_or(region.max.x, |l| l.2) };
    // The roof level's ends: its tall edges that reach the roof line. A lower wing, podium or
    // canopy the elevation also shows stops below it; the build measures a parapet's stretches
    // along the roof level's own roofs, so they are measured from the same ends here.
    let roof_y = levels.iter().find(|l| has(l, "ROOF")).map(|l| l.y);
    let up: Vec<f64> = segs
        .iter()
        .filter(|(a, b, _)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() >= 4.0 * upf)
        .filter(|(a, b, _)| roof_y.is_some_and(|ry| a.y.max(b.y) >= ry - upf / 48.0))
        .map(|(a, _, _)| a.x)
        .collect();
    let roof_ends = match (up.iter().copied().reduce(f64::min), up.iter().copied().reduce(f64::max)) {
        (Some(a), Some(b)) if b > a => (a, b),
        _ => (left, right),
    };
    // The tops of parapet: each one where the silhouette's top lies on its line (a parapet that
    // steps along the facade), lowest first.
    let datum_lines: Vec<Handle> = ents
        .iter()
        .filter(|e| match &e.kind {
            EntityKind::Line(l) => {
                let len = l.a.xy().dist(l.b.xy());
                (l.a.y - l.b.y).abs() <= 1e-6 * len.max(1.0) && len >= 0.5 * region.width()
            }
            _ => false,
        })
        .map(|e| e.handle)
        .collect();
    let (tops, unplaced) = parapet_tops(&parapet_lines, &segs, &datum_lines, roof_ends, upf);
    let parapet = tops.iter().map(|t| t.height_ft).reduce(f64::min);
    let hatched: Vec<Bounds2> = ents.iter().filter(|e| matches!(e.kind, EntityKind::Hatch(_))).map(|e| cadaddy_doc::entity_bounds(d, e, 0)).collect();
    for (b, _) in &rects {
        // A building silhouette (holding other outlines) or a hatch's boundary is not an opening.
        if rects.iter().any(|(o, _)| o != b && b.contains_box(o)) || hatched.iter().any(|h| h.min.dist(b.min) < 1e-6 && h.max.dist(b.max) < 1e-6) {
            continue;
        }
        let storey = level_ys.iter().copied().filter(|y| *y <= b.min.y + 1e-6).fold(f64::NEG_INFINITY, f64::max);
        if !storey.is_finite() {
            continue;
        }
        let mullions = segs
            .iter()
            .filter(|(a, c, _)| (a.x - c.x).abs() < 1e-6 && a.x > b.min.x + 1e-6 && a.x < b.max.x - 1e-6 && (a.y - c.y).abs() >= 0.8 * b.height())
            .count();
        let sill = (b.min.y - storey) / upf;
        let head = (b.max.y - storey) / upf;
        if sill < 0.5 || mullions >= 2 {
            bands.push(Band {
                kind: BandKind::Glass,
                from_ft: (b.min.y - ground.y) / upf,
                to_ft: (b.max.y - ground.y) / upf,
                start_ft: Some((b.min.x - left) / upf),
                end_ft: Some((b.max.x - left) / upf),
                material: None,
                assembly: None,
            });
        } else {
            sills.push(sill);
            heads.push(head);
        }
    }
    // Material bands: hatches, named by the note inside them (else their pattern).
    for e in &ents {
        let EntityKind::Hatch(h) = &e.kind else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let note = notes.iter().find(|(_, t, at, _)| b.contains(*at) && t.chars().any(char::is_alphabetic)).map(|(_, t, _, _)| t.clone());
        let material = note.or_else(|| (!h.pattern.is_empty()).then(|| h.pattern.clone()));
        bands.push(Band {
            kind: BandKind::Material,
            from_ft: ((b.min.y - ground.y) / upf).max(0.0),
            to_ft: (b.max.y - ground.y) / upf,
            start_ft: Some((b.min.x - left) / upf),
            end_ft: Some((b.max.x - left) / upf),
            material,
            assembly: None,
        });
    }
    let round = |v: f64| (v * 96.0).round() / 96.0;
    for b in &mut bands {
        b.from_ft = round(b.from_ft);
        b.to_ft = round(b.to_ft);
        b.start_ft = b.start_ft.map(round);
        b.end_ft = b.end_ft.map(round);
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().map(round)
    };
    let (sill, head) = (median(sills.clone()), median(heads));
    let apply = bool_or(p, "apply", false);
    if apply {
        // Levels: elevations from the lines, floor to floor to the next one (or the roof).
        let mut tops: Vec<(String, f64)> = Vec::new();
        for l in &floors {
            if let Some(x) = sp.levels.iter().find(|x| names_level(&label_name(&l.label), &x.name)) {
                tops.push((x.name.clone(), base_ft + rel(l)));
            }
        }
        let roof_abs = roof.map(|r| base_ft + r);
        // The roof level: one named ROOF takes the roof line's elevation.
        if let (Some(r), Some(x)) = (roof_abs, sp.levels.iter_mut().find(|x| x.name.to_ascii_uppercase().contains("ROOF"))) {
            x.elevation_ft = round(r);
        }
        for (i, (name, e)) in tops.iter().enumerate() {
            let next = tops.get(i + 1).map(|t| t.1).or(roof_abs);
            if let Some(x) = sp.levels.iter_mut().find(|x| &x.name == name) {
                x.elevation_ft = round(*e);
                if let Some(n) = next.filter(|n| *n > *e) {
                    x.height_ft = round(n - e);
                }
            }
        }
        if let (Some(si), Some(he)) = (sill, head) {
            sp.openings.window_sill_ft = si;
            sp.openings.window_head_ft = he;
        }
        if let Some(side) = side {
            sp.exterior.facades.retain(|f| f.side != side);
            sp.exterior.facades.push(Facade { side, bands: bands.clone() });
        }
    }
    // The parapet: kept by the roof level, so a roof plan read later finds it too, and given to
    // the level's roofs now unless they have a documented height of their own.
    let mut conflicts = Vec::new();
    let parapet_out = match (parapet.map(round), roof_level(&sp)) {
        (None, _) => Value::Null,
        (Some(pp), None) => json!({ "height_ft": pp, "applied": false, "why": "the spec has no levels to put it on" }),
        (Some(_), Some(level)) => {
            // This facade's tops replace what an earlier reading of it gave; the other facades'
            // stay (a parapet that steps keeps every top). The roofs take the level's lowest: what
            // an edge nothing marks stands at.
            let mut after = sp.exterior.parapets.clone();
            after.retain(|x| !(x.level.eq_ignore_ascii_case(&level) && x.facade == side));
            after.extend(tops.iter().map(|t| LevelParapet { level: level.clone(), facade: side, ..t.clone() }));
            let low = Exterior { parapets: after.clone(), ..Exterior::default() }.level_parapet(&level).map(round).unwrap_or_default();
            let (mut given, mut kept) = (Vec::new(), Vec::new());
            let mut roofs = sp.exterior.roofs.clone();
            for r in roofs.iter_mut().filter(|r| r.level.eq_ignore_ascii_case(&level)) {
                if settle_parapet(r, low, &mut conflicts) { given.push(r.name.clone()) } else { kept.push(r.name.clone()) }
            }
            let pp = parapet.map(round).unwrap_or(low);
            if apply {
                sp.exterior.roofs = roofs;
                sp.exterior.parapets = after;
            }
            json!({ key::LEVEL: level, "height_ft": pp, "applied": apply, "roofs": given, "kept": kept })
        }
    };
    if apply {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(json!({
        "facade": side.map(|s| s.name()),
        "levels": out_levels,
        "roof_ft": roof.map(|r| round(base_ft + r)),
        "parapet_ft": parapet.map(round),
        "parapet": parapet_out,
        "parapets": tops.iter().map(|t| json!({"height_ft": round(t.height_ft), "start_ft": t.start_ft, "end_ft": t.end_ft})).collect::<Vec<_>>(),
        "parapets_unplaced": unplaced,
        "windows": { "count": sills.len(), "sill_ft": sill, "head_ft": head },
        "bands": serde_json::to_value(&bands).unwrap_or(Value::Null),
        "assumed": assumptions,
        "conflicts": conflicts,
        "applied": apply,
    }))
}

// ---------------- roof.read ----------------

fn run_roof(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "roof.read")?;
    let upf = units(&sp);
    let level = match str_param(p, key::LEVEL) {
        Some(n) => sp.level(n).map(|l| l.name.clone()).ok_or_else(|| bad("roof.read", format!("there is no level named {n}")))?,
        None => sp
            .levels
            .iter()
            .find(|l| l.name.to_ascii_uppercase().contains("ROOF"))
            .map(|l| l.name.clone())
            .ok_or_else(|| bad("roof.read", "give `level` (the roof level); none is named ROOF"))?,
    };
    let d = s.doc()?;
    let (region, ents) = in_region(d, p, "roof.read")?;
    let notes = texts(&ents);
    let segs = segments(&ents);
    let all = outlines(&ents);
    let area = |q: &[Vec2]| cadaddy_geom::shoelace(q).abs();
    let inside = |inner: &[Vec2], outer: &[Vec2]| inner.iter().all(|p| cadaddy_geom::point_in_polygon(outer, *p));
    let up = |t: &str| t.to_ascii_uppercase();
    let word = has_word;
    let named = |q: &[Vec2], ws: &[&str]| {
        notes.iter().find(|(_, t, at, _)| cadaddy_geom::point_in_polygon(q, *at) && word(t, ws)).map(|(_, t, _, _)| t.clone())
    };
    let equipment_words = cadaddy_mepfix::wordrules::words("roof.equipment_words");
    // Rooftop equipment and crickets: each note names the smallest outline holding it.
    let mut equipment = Vec::new();
    let mut crickets = Vec::new();
    let mut taken: Vec<usize> = Vec::new();
    let mut assumptions = Vec::new();
    for (_, t, at, _) in &notes {
        let cricket = word(t, &["CRICKET"]);
        if !cricket && !word(t, equipment_words) {
            continue;
        }
        let Some(i) = (0..all.len())
            .filter(|i| all.get(*i).is_some_and(|(q, _)| cadaddy_geom::point_in_polygon(q, *at)))
            .min_by(|a, b| area(&all[*a].0).total_cmp(&area(&all[*b].0)))
        else {
            continue;
        };
        let Some((q, _)) = all.get(i) else { continue };
        if taken.contains(&i) || area(q) >= 2_000.0 * upf * upf {
            continue;
        }
        let outline: Vec<[f64; 2]> = q.iter().map(|p| [p.x, p.y]).collect();
        let height = feet_inches(&up(t)).map(|i| i / 12.0);
        let status = Some(if height.is_some() { ValueStatus::Read } else { ValueStatus::Default });
        if cricket {
            let h = height.unwrap_or(DEFAULT_CRICKET_FT);
            let item = format!("Cricket {}", crickets.len() + 1);
            if height.is_none() {
                assumptions.push(assumed(&item, "height_ft", json!(h), "its note gives no height; 6\" assumed"));
            }
            crickets.push(Cricket { level: level.clone(), outline, height_ft: h, height_status: status });
        } else {
            let h = height.unwrap_or(DEFAULT_EQUIPMENT_FT);
            let name = t.split_whitespace().next().unwrap_or("EQUIP").to_string();
            if height.is_none() {
                assumptions.push(assumed(&name, "height_ft", json!(h), "its note gives no height (H=); 4'-0\" assumed"));
            }
            equipment.push(Equipment { name, level: level.clone(), outline, height_ft: h, height_status: status });
        }
        taken.push(i);
    }
    // Roof areas: the outermost remaining outlines of 100 sq ft or more.
    let candidates: Vec<usize> = (0..all.len())
        .filter(|i| !taken.contains(i) && all.get(*i).is_some_and(|(q, _)| area(q) >= 100.0 * upf * upf && !sheet_border(q, &region)))
        .collect();
    let mut roofs = Vec::new();
    let mut conflicts = Vec::new();
    let elevation_parapet = sp.exterior.level_parapet(&level);
    for &i in &candidates {
        let Some((q, _)) = all.get(i) else { continue };
        let outer = candidates.iter().any(|&j| j != i && all.get(j).is_some_and(|(o, _)| area(o) > area(q) && inside(q, o)));
        if outer {
            continue;
        }
        // A parapet: a note, or an inner outline a parapet's thickness (4"–24") inside.
        let inner = candidates.iter().filter_map(|&j| all.get(j)).find(|(o, _)| {
            area(o) < area(q) && inside(o, q) && {
                let gap = o
                    .iter()
                    .map(|p| q.iter().zip(q.iter().cycle().skip(1)).map(|(a, b)| seg_dist(*p, *a, *b)).fold(f64::INFINITY, f64::min))
                    .fold(f64::INFINITY, f64::min);
                gap >= 4.0 / 12.0 * upf && gap <= 2.0 * upf
            }
        });
        let parapet_note = named(q, &["PARAPET"]);
        let noted = parapet_note.as_deref().and_then(|t| feet_inches(&up(t))).map(|i| i / 12.0);
        let name = format!("Roof {}", roofs.len() + 1);
        // A height noted on the roof plan; else the elevation's; else a default when the plan
        // draws one (a note without a height, or the inner line).
        let (parapet, parapet_status, parapet_from) = match (noted, parapet_note.is_some() || inner.is_some()) {
            (Some(h), _) => (Some(h), Some(ValueStatus::Read), Some(FROM_ROOF_PLAN.to_string())),
            (None, drawn) if drawn || elevation_parapet.is_some() => match elevation_parapet {
                Some(h) => (Some(h), Some(ValueStatus::Read), Some(FROM_ELEVATION.to_string())),
                None => {
                    assumptions.push(assumed(
                        &name,
                        "parapet_ft",
                        json!(DEFAULT_PARAPET_FT),
                        "the roof plan draws a parapet with no height note and no elevation gives one; 3'-0\" assumed",
                    ));
                    (Some(DEFAULT_PARAPET_FT), Some(ValueStatus::Default), Some(FROM_DEFAULT.to_string()))
                }
            },
            _ => (None, None, None),
        };
        // Its slope: the pitch note inside, and the arrow nearest it (downhill to its head).
        let note = notes.iter().find(|(_, t, at, _)| cadaddy_geom::point_in_polygon(q, *at) && pitch(t).is_some());
        let slope = note.and_then(|(_, t, at, _)| {
            let rise = pitch(t)?;
            let arrow = segs
                .iter()
                .filter(|(a, b, _)| a.dist(*b) >= 3.0 * upf && cadaddy_geom::point_in_polygon(q, (*a + *b) * 0.5))
                .filter(|(a, b, _)| {
                    !q.iter().zip(q.iter().cycle().skip(1)).any(|(e0, e1)| seg_dist(*a, *e0, *e1) < 1e-6 && seg_dist(*b, *e0, *e1) < 1e-6)
                })
                .min_by(|x, y| seg_dist(*at, x.0, x.1).total_cmp(&seg_dist(*at, y.0, y.1)))?;
            let (a, b) = (arrow.0, arrow.1);
            // The head: the end other short strokes meet.
            let strokes = |p: Vec2| segs.iter().filter(|(c, e, _)| c.dist(*e) < a.dist(b) * 0.3 && (c.dist(p) < 1e-6 || e.dist(p) < 1e-6)).count();
            let (sa, sb) = (strokes(a), strokes(b));
            let (tail, head) = if sa > sb { (b, a) } else { (a, b) };
            let dir = head - tail;
            let len = dir.len().max(1e-12);
            let down = [dir.x / len, dir.y / len];
            // No head to tell the ends apart: downhill to the end drawn last.
            let direction_status = Some(if sa == sb {
                assumptions.push(assumed(
                    &name,
                    "slope.down",
                    json!(down),
                    "the slope arrow's head can't be told from its tail; downhill taken to the end drawn last",
                ));
                ValueStatus::Default
            } else {
                ValueStatus::Read
            });
            Some(RoofSlope { down, rise_per_ft: rise, direction_status })
        });
        let mut roof = Roof {
            name,
            level: level.clone(),
            outline: q.iter().map(|p| [p.x, p.y]).collect(),
            slope,
            parapet_ft: parapet,
            parapet_status,
            parapet_from,
            assembly: None,
        };
        if let Some(h) = elevation_parapet {
            settle_parapet(&mut roof, h, &mut conflicts);
        }
        roofs.push(roof);
    }
    let mut drains = Vec::new();
    if roofs.is_empty() {
        // No closed outline: the roof plan's lines (a PDF's edges come as loose lines).
        let read = read_plan(d, &sp, &region, &level)
            .ok_or_else(|| bad("roof.read", "no roof outline found in the region (a closed outline of 100 sq ft or more)"))?;
        roofs = read.roofs;
        crickets.extend(read.crickets);
        equipment.extend(read.equipment);
        drains = read.drains;
    }
    // Its scuppers, hatches and hatched crickets (Q6731).
    let edges: Vec<Vec<Vec2>> = roofs.iter().map(|r| r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect()).collect();
    let items = roof_items(d, &sp, &level, &region, &edges, &crickets);
    crickets.extend(items.crickets);
    let (scuppers, hatches) = (items.scuppers, items.hatches);
    let apply = bool_or(p, "apply", false);
    let result = json!({
        key::LEVEL: level,
        "roofs": serde_json::to_value(&roofs).unwrap_or(Value::Null),
        "crickets": serde_json::to_value(&crickets).unwrap_or(Value::Null),
        "equipment": serde_json::to_value(&equipment).unwrap_or(Value::Null),
        "drains": serde_json::to_value(&drains).unwrap_or(Value::Null),
        "scuppers": serde_json::to_value(&scuppers).unwrap_or(Value::Null),
        "hatches": serde_json::to_value(&hatches).unwrap_or(Value::Null),
        "items": items.notes,
        "assumed": assumptions,
        "conflicts": conflicts,
        "applied": apply,
    });
    if apply {
        sp.exterior.roofs.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.crickets.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.equipment.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.drains.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.scuppers.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.hatches.retain(|r| !r.level.eq_ignore_ascii_case(&level));
        sp.exterior.scuppers.extend(scuppers);
        sp.exterior.hatches.extend(hatches);
        sp.exterior.roofs.extend(roofs);
        sp.exterior.crickets.extend(crickets);
        sp.exterior.equipment.extend(equipment);
        sp.exterior.drains.extend(drains);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(result)
}

/// Whether `t` has one of the words `ws` (or one with a number after it: `RTU2`).
fn has_word(t: &str, ws: &[&str]) -> bool {
    let u = t.to_ascii_uppercase();
    u.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| ws.iter().any(|x| w == *x || (w.starts_with(x) && w.get(x.len()..).is_some_and(|r| r.chars().all(|c| c.is_ascii_digit())))))
}

/// Roof faces searched for at most (each is a boundary search over the plan's lines).
const MAX_SEARCHES: usize = 40;

/// Pieces on a roof plan, at most.
const MAX_ROOF_ITEMS: usize = 2_000;

/// What a roof plan's lines say: its roofs, crickets, curbs and units, and drains.
struct PlanRoof {
    roofs: Vec<Roof>,
    crickets: Vec<Cricket>,
    equipment: Vec<Equipment>,
    drains: Vec<RoofDrain>,
}

/// The roof read off a roof plan's lines in `region` (a PDF's roof edge, parapet and curbs come
/// as loose lines, not closed outlines): the face most of its notes lie in (drains, slopes, the
/// parapet, curbs), never the sheet's border; a parapet when a ring a parapet's thickness
/// (4"–24") wraps that face, or a note says so; the curbs inside it, named by the notes beside
/// them; drains at their `RD` notes. Arrows pointing different ways (tapered insulation to
/// drains in the field) leave the roof flat. None when no face of 100 sq ft or more holds them.
fn read_plan(d: &Drawing, sp: &BuildingSpec, region: &Bounds2, level: &str) -> Option<PlanRoof> {
    use cadaddy_geom::region::boundary_at;
    let upf = units(sp);
    let ents = objects_in(d, region);
    let notes = texts(&ents);
    let segs = segments(&ents);
    // The edge and curbs are drawn with the wall pen: the wall layers' lines when the spec names
    // any (not the grid, dimensions or lettering), else every line.
    let walled: Vec<Vec<Vec2>> = segs
        .iter()
        .filter(|(_, _, h)| d.entity(*h).is_some_and(|e| sp.role(&e.common.layer).is_some_and(|r| r.role == Role::Wall)))
        .map(|(a, b, _)| vec![*a, *b])
        .collect();
    let pen: Vec<Vec<Vec2>> = if walled.is_empty() { segs.iter().map(|(a, b, _)| vec![*a, *b]).collect() } else { walled };
    if pen.is_empty() {
        return None;
    }
    let tol = upf / 48.0;
    let area = |q: &[Vec2]| cadaddy_geom::shoelace(q).abs();
    let inside = |q: &[Vec2], p: Vec2| cadaddy_geom::point_in_polygon(q, p);
    let seeds: Vec<Vec2> = notes
        .iter()
        .filter(|(_, t, _, _)| {
            pitch(t).is_some()
                || has_word(t, cadaddy_mepfix::wordrules::words("roof.drain_words"))
                || has_word(t, cadaddy_mepfix::wordrules::words("roof.equipment_words"))
                || has_word(t, cadaddy_mepfix::wordrules::words("roof.curb_words"))
        })
        .map(|(_, _, at, _)| *at)
        .take(MAX_ROOF_ITEMS)
        .collect();
    // Each face found, and how many notes lie in it (on it, not on a curb inside it).
    let mut faces: Vec<(cadaddy_geom::region::Boundary, usize)> = Vec::new();
    let in_face = |b: &cadaddy_geom::region::Boundary, p: Vec2| inside(&b.outer, p) && !b.islands.iter().any(|i| inside(&i.outline, p));
    let mut searches = 0;
    for at in &seeds {
        if let Some(f) = faces.iter_mut().find(|(b, _)| in_face(b, *at)) {
            f.1 += 1;
            continue;
        }
        if searches >= MAX_SEARCHES {
            continue;
        }
        searches += 1;
        let Some(b) = boundary_at(&pen, *at, tol) else { continue };
        let a = area(&b.outer);
        let bb = Bounds2::from_points(b.outer.iter().copied());
        // Not the border, nor a strip of the title block.
        if a >= 100.0 * upf * upf
            && a <= 0.7 * region.width() * region.height()
            && bb.width().min(bb.height()) >= 8.0 * upf
            && !sheet_border(&b.outer, region)
        {
            faces.push((b, 1));
        }
    }
    // The roof: the face most notes are on (the larger of equals).
    let best = faces.iter().max_by(|a, b| a.1.cmp(&b.1).then(area(&a.0.outer).total_cmp(&area(&b.0.outer))))?;
    let face = &best.0;
    let mut outline = face.outer.clone();
    // A parapet: a ring a parapet's thickness wide round the face (its outer edge is the roof's).
    let ring = outline.iter().zip(outline.iter().cycle().skip(1)).max_by(|a, b| a.0.dist(*a.1).total_cmp(&b.0.dist(*b.1))).and_then(|(a, b)| {
        let len = a.dist(*b);
        // Counter-clockwise: outside is on the right.
        let out = Vec2::new(b.y - a.y, a.x - b.x) * (1.0 / len.max(1e-12));
        let probe = (*a + *b) * 0.5 + out * (upf / 12.0);
        let o = boundary_at(&pen, probe, tol)?.outer;
        let gap = outline
            .iter()
            .map(|p| o.iter().zip(o.iter().cycle().skip(1)).map(|(e0, e1)| seg_dist(*p, *e0, *e1)).fold(f64::INFINITY, f64::min))
            .fold(f64::INFINITY, f64::min);
        (area(&o) > area(&outline)
            && outline.iter().all(|p| inside(&o, *p))
            && gap >= 4.0 / 12.0 * upf
            && gap <= 2.0 * upf
            && !sheet_border(&o, region))
        .then_some(o)
    });
    // Its height: the roof plan's note, else the elevation's, else a default for one drawn.
    let parapet_note = notes.iter().find(|(_, t, at, _)| has_word(t, &["PARAPET"]) && inside(&face.outer, *at));
    let noted = parapet_note.and_then(|(_, t, _, _)| feet_inches(&t.to_ascii_uppercase())).map(|i| i / 12.0);
    let elevation_parapet = sp.exterior.level_parapet(level);
    let (parapet, parapet_status, parapet_from) = match (noted, elevation_parapet) {
        (Some(h), _) => (Some(h), Some(ValueStatus::Read), Some(FROM_ROOF_PLAN)),
        (None, Some(h)) => (Some(h), Some(ValueStatus::Read), Some(FROM_ELEVATION)),
        (None, None) if parapet_note.is_some() || ring.is_some() => (Some(DEFAULT_PARAPET_FT), Some(ValueStatus::Default), Some(FROM_DEFAULT)),
        _ => (None, None, None),
    };
    if let Some(o) = ring {
        outline = o;
    }
    // One slope when its arrows agree; arrows every way are tapered insulation to drains.
    let pitched: Vec<&(Handle, String, Vec2, f64)> = notes.iter().filter(|(_, t, at, _)| pitch(t).is_some() && inside(&outline, *at)).collect();
    let slopes: Vec<RoofSlope> = pitched.iter().filter_map(|n| note_slope(&outline, std::slice::from_ref(*n), &segs, upf)).collect();
    let slope = slopes
        .first()
        .copied()
        .filter(|s0| slopes.iter().all(|s| s.down[0] * s0.down[0] + s.down[1] * s0.down[1] > 0.9 && (s.rise_per_ft - s0.rise_per_ft).abs() < 1e-9));
    // The curbs on it: each note names the nearest one within 4 feet.
    let near = 4.0 * upf;
    let box_dist = |q: &[Vec2], p: Vec2| {
        let b = Bounds2::from_points(q.iter().copied());
        let dx = (b.min.x - p.x).max(p.x - b.max.x).max(0.0);
        let dy = (b.min.y - p.y).max(p.y - b.max.y).max(0.0);
        (dx * dx + dy * dy).sqrt()
    };
    // The curbs: closed groups of the roof's lines inside it, and closed outlines on any layer
    // too big for lettering (an importer can take a plain box for a letter).
    let mut curbs: Vec<Vec<Vec2>> = face
        .islands
        .iter()
        .map(|i| i.outline.clone())
        .filter(|q| area(q) >= upf * upf && area(q) < 2_000.0 * upf * upf)
        .take(MAX_ROOF_ITEMS)
        .collect();
    for (q, _) in outlines(&ents).into_iter().take(MAX_ROOF_ITEMS) {
        let b = Bounds2::from_points(q.iter().copied());
        let a = area(&q);
        let same = |c: &Vec<Vec2>| inside(c, b.center()) && (area(c) - a).abs() <= 0.2 * a;
        if b.width().min(b.height()) >= 1.5 * upf && a < 2_000.0 * upf * upf && in_face(face, b.center()) && !curbs.iter().any(same) {
            curbs.push(q);
        }
    }
    let mut named: Vec<Vec<&str>> = vec![Vec::new(); curbs.len()];
    for (_, t, at, _) in notes.iter().filter(|(_, _, at, _)| inside(&outline, *at)) {
        let best = (0..curbs.len())
            .filter_map(|i| curbs.get(i).map(|c| (i, box_dist(c, *at))))
            .filter(|(_, dist)| *dist <= near)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(words) = best.and_then(|(i, _)| named.get_mut(i)) {
            words.push(t.as_str());
        }
    }
    let (mut crickets, mut equipment) = (Vec::new(), Vec::new());
    for (c, words) in curbs.iter().zip(&named) {
        let ring: Vec<[f64; 2]> = c.iter().map(|p| [p.x, p.y]).collect();
        if let Some(t) = words.iter().find(|t| has_word(t, &["CRICKET"])) {
            let read = feet_inches(&t.to_ascii_uppercase()).map(|i| i / 12.0);
            let height_status = Some(if read.is_some() { ValueStatus::Read } else { ValueStatus::Default });
            crickets.push(Cricket { level: level.into(), outline: ring, height_ft: read.unwrap_or(DEFAULT_CRICKET_FT), height_status });
            continue;
        }
        let unit = words.iter().find(|t| has_word(t, cadaddy_mepfix::wordrules::words("roof.equipment_words")));
        let Some(name_note) = unit.or_else(|| words.iter().find(|t| has_word(t, cadaddy_mepfix::wordrules::words("roof.curb_words")))) else {
            continue;
        };
        let name: String = if unit.is_some() {
            name_note.split_whitespace().next().unwrap_or("EQUIP").chars().take(40).collect()
        } else {
            name_note.trim().chars().take(40).collect()
        };
        // Its height: one a note gives above the roof, else a unit's 4', else its curb's.
        let above = words.iter().filter(|t| t.to_ascii_uppercase().contains("ABOVE")).find_map(|t| feet_inches(&t.to_ascii_uppercase()));
        let curb = words.iter().filter(|t| has_word(t, &["CURB"])).find_map(|t| feet_inches(&t.to_ascii_uppercase()));
        let read = above.or(if unit.is_some() { None } else { curb }).map(|i| i / 12.0);
        let height_status = Some(if read.is_some() { ValueStatus::Read } else { ValueStatus::Default });
        let height_ft = read.unwrap_or(if unit.is_some() { DEFAULT_EQUIPMENT_FT } else { 1.0 }).clamp(0.1, 60.0);
        if !equipment.iter().any(|e: &Equipment| e.outline == ring) {
            equipment.push(Equipment { name, level: level.into(), outline: ring, height_ft, height_status });
        }
    }
    // Drains at their notes on the roof (the legend's are off it), at the circle beside one.
    let centres: Vec<Vec2> = ents
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Circle(c) => Some(c.center.xy()),
            EntityKind::Insert(i) => Some(i.insert.xy()),
            _ => None,
        })
        .collect();
    let mut drains: Vec<RoofDrain> = Vec::new();
    for (_, _, at, _) in notes.iter().filter(|(_, t, at, _)| has_word(t, &["RD", "DRAIN"]) && in_face(face, *at)).take(MAX_ROOF_ITEMS) {
        let c = centres.iter().copied().filter(|c| c.dist(*at) <= 3.0 * upf).min_by(|a, b| a.dist(*at).total_cmp(&b.dist(*at))).unwrap_or(*at);
        if !drains.iter().any(|x| Vec2::new(x.at[0], x.at[1]).dist(c) < 2.0 * upf) {
            drains.push(RoofDrain { level: level.into(), at: [c.x, c.y] });
        }
    }
    let roof = Roof {
        name: "Roof 1".into(),
        level: level.into(),
        outline: outline.iter().map(|p| [p.x, p.y]).collect(),
        slope,
        parapet_ft: parapet,
        parapet_status,
        parapet_from: parapet_from.map(str::to_string),
        assembly: None,
    };
    Some(PlanRoof { roofs: vec![roof], crickets, equipment, drains })
}

/// A roof's slope: the pitch note inside its outline, and the arrow nearest it (downhill to
/// its head).
fn note_slope(q: &[Vec2], notes: &[(Handle, String, Vec2, f64)], segs: &[(Vec2, Vec2, Handle)], upf: f64) -> Option<RoofSlope> {
    let (_, t, at, _) = notes.iter().find(|(_, t, at, _)| cadaddy_geom::point_in_polygon(q, *at) && pitch(t).is_some())?;
    let rise = pitch(t)?;
    let arrow = segs
        .iter()
        .filter(|(a, b, _)| a.dist(*b) >= 3.0 * upf && cadaddy_geom::point_in_polygon(q, (*a + *b) * 0.5))
        .filter(|(a, b, _)| !q.iter().zip(q.iter().cycle().skip(1)).any(|(e0, e1)| seg_dist(*a, *e0, *e1) < 1e-6 && seg_dist(*b, *e0, *e1) < 1e-6))
        .min_by(|x, y| seg_dist(*at, x.0, x.1).total_cmp(&seg_dist(*at, y.0, y.1)))?;
    let (a, b) = (arrow.0, arrow.1);
    // The head: the end other short strokes meet.
    let strokes = |p: Vec2| segs.iter().filter(|(c, e, _)| c.dist(*e) < a.dist(b) * 0.3 && (c.dist(p) < 1e-6 || e.dist(p) < 1e-6)).count();
    let (sa, sb) = (strokes(a), strokes(b));
    let (tail, head) = if sa > sb { (b, a) } else { (a, b) };
    let dir = head - tail;
    let len = dir.len().max(1e-12);
    // No head to tell the ends apart: downhill to the end drawn last.
    let direction_status = Some(if sa == sb { ValueStatus::Default } else { ValueStatus::Read });
    Some(RoofSlope { down: [dir.x / len, dir.y / len], rise_per_ft: rise, direction_status })
}
use crate::cmd::helpers::seg_dist;

// ---------------- roof framing ----------------

/// The trade practice rule roof framing is built by.
pub(crate) const FRAMING_RULE: &str = "S-ROOF-FRAMING";
/// Most notes looked at for a roof level's framing, and most members built per roof (hostile
/// drawings).
const MAX_FRAMING_NOTES: usize = 20_000;
const MAX_MEMBERS: usize = 5_000;

/// The framing rule's numbers and words ([`FRAMING_RULE`] in `tradepractice.json`).
#[derive(Clone, Debug)]
pub(crate) struct FramingRule {
    /// Member (`truss`, `joist`) by the words naming it.
    pub words: Vec<(String, Vec<String>)>,
    pub spacing_in: f64,
    pub depth_in: f64,
    pub chord_in: f64,
    pub deck_in: f64,
    /// Words naming a roof's deck in a note (`SHEATHING`, `DECK`), words of a note about
    /// another deck (a floor's, a wall's sheathing), and words after which a note's numbers are
    /// its fastening (`NAIL`), not the deck's thickness.
    pub deck_words: Vec<String>,
    pub deck_not_words: Vec<String>,
    pub deck_stop_words: Vec<String>,
    /// The thinnest and thickest deck a note can give, inches.
    pub deck_min_in: f64,
    pub deck_max_in: f64,
    pub min_span_ft: f64,
    pub basis: String,
}

pub(crate) fn framing_rule() -> FramingRule {
    let v = super::provenance::rule_data(FRAMING_RULE);
    let num = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0).unwrap_or(d);
    let words = v
        .get("member_words")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .map(|(m, w)| {
                    (m.clone(), w.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).collect()).unwrap_or_default())
                })
                .collect()
        })
        .unwrap_or_default();
    let list = |k: &str| -> Vec<String> {
        v.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(64).collect())
            .unwrap_or_default()
    };
    FramingRule {
        words,
        deck_words: list("deck_words"),
        deck_not_words: list("deck_not_words"),
        deck_stop_words: list("deck_stop_words"),
        deck_min_in: num("deck_min_in", 0.25),
        deck_max_in: num("deck_max_in", 3.5),
        spacing_in: num("spacing_in", 24.0),
        depth_in: num("depth_in", 24.0),
        chord_in: num("chord_in", 3.5),
        deck_in: num("deck_in", 1.5),
        min_span_ft: num("min_span_ft", 2.0),
        basis: super::provenance::rule(FRAMING_RULE).basis_for(""),
    }
}

/// What one note says of a roof's framing: the member it names, and the spacing (`@ 24" OC`) or
/// depth (`24" DEEP`) it gives, inches.
fn framing_note(rule: &FramingRule, t: &str) -> Option<(String, Option<f64>, Option<f64>)> {
    let up = t.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let member = rule.words.iter().find(|(_, ws)| ws.iter().any(|w| words.contains(&w.as_str())))?.0.clone();
    let oc = words.windows(2).any(|w| w == ["O", "C"]) || words.contains(&"OC");
    let spacing = up.split_once('@').filter(|_| oc).and_then(|(_, rest)| feet_inches(rest)).filter(|v| (6.0..=96.0).contains(v));
    let depth = words.contains(&"DEEP").then(|| feet_inches(&up)).flatten().filter(|v| (6.0..=120.0).contains(v) && spacing.is_none());
    Some((member, spacing, depth))
}

/// What one note says of a roof's deck: its thickness, inches, where the note names the roof's
/// sheathing or deck (the rule's `deck_words`) with a thickness (`ROOF SHEATHING: NOMINAL 5/8"`,
/// `1 1/2" TYPE B METAL ROOF DECK`), the thickness printed nearest the word naming it; and
/// whether the note says ROOF. None for another deck's note (a floor's or a wall's sheathing), a
/// spacing (`@ 6" OC`), a fastening (the numbers after `NAIL`), or a number no deck is.
fn deck_note(rule: &FramingRule, t: &str) -> Option<(f64, bool)> {
    let up = t.to_ascii_uppercase().replace(['”', '″'], "\"");
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(400).collect();
    let has = |list: &[String]| list.iter().any(|w| words.contains(&w.as_str()));
    if !has(&rule.deck_words) || has(&rule.deck_not_words) {
        return None;
    }
    let toks: Vec<&str> = up.split_whitespace().take(200).collect();
    let alnum = |w: &str| w.split(|c: char| !c.is_ascii_alphanumeric()).filter(|x| !x.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let names_deck = |w: &str| alnum(w).iter().any(|x| rule.deck_words.contains(x));
    let stops = |w: &str| alnum(w).iter().any(|x| rule.deck_stop_words.iter().any(|s| x.starts_with(s.as_str())));
    let end = toks.iter().position(|w| stops(w)).unwrap_or(toks.len());
    let decks: Vec<usize> = (0..end).filter(|i| toks.get(*i).is_some_and(|w| names_deck(w))).collect();
    let mut best: Option<(usize, f64)> = None;
    for j in 0..end {
        let Some(tok) = toks.get(j).map(|w| w.trim_start_matches('(').trim_end_matches([',', ';', ')', ':'])) else { continue };
        // A spacing's number is no thickness, nor feet-and-inches.
        if tok.contains('\'') || j.checked_sub(1).and_then(|k| toks.get(k)).is_some_and(|w| *w == "@") {
            continue;
        }
        if toks.get(j + 1).is_some_and(|w| matches!(w.trim_end_matches([',', ';', '.']), "OC" | "O.C")) {
            continue;
        }
        let Some(n) = tok.strip_suffix('"') else { continue };
        let v = match n.split_once('-') {
            Some((whole, frac)) => inch_number(Some(whole), frac),
            None => inch_number(j.checked_sub(1).and_then(|k| toks.get(k)).copied(), n),
        };
        let Some(v) = v.filter(|v| (rule.deck_min_in..=rule.deck_max_in).contains(v)) else { continue };
        let dist = decks.iter().map(|i| i.abs_diff(j)).min().unwrap_or(usize::MAX);
        if best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, v));
        }
    }
    best.map(|(_, v)| (v, words.contains(&"ROOF")))
}

/// A roof level's framing as the notes in `regions` (its roof plans, `(sheet, area)` each) say:
/// the member a note names with its spacing (else the member most notes name), the depth a note
/// gives, the rule's usual values for what none gives. None when no note names a truss or joist.
pub(crate) fn read_framing(d: &Drawing, regions: &[(String, Bounds2)], level: &str) -> Option<RoofFraming> {
    let rule = framing_rule();
    let mut spaced: Option<(String, f64, String)> = None;
    let mut deep: Option<(f64, String)> = None;
    let mut named: Vec<(String, usize, String)> = Vec::new();
    // The deck a note gives: one saying ROOF before one that doesn't, else the first.
    let mut deck: Option<(f64, bool, String)> = None;
    let mut looked = 0usize;
    for (sheet, b) in regions.iter().take(64) {
        let ents = objects_in(d, b);
        for (_, t, _, _) in texts(&ents) {
            looked += 1;
            if looked > MAX_FRAMING_NOTES {
                break;
            }
            if let Some((v, roof)) = deck_note(&rule, &t)
                && deck.as_ref().is_none_or(|(_, r, _)| roof && !*r)
            {
                deck = Some((v, roof, format!("{sheet}: {}", t.chars().take(120).collect::<String>())));
            }
            let Some((member, spacing, depth)) = framing_note(&rule, &t) else { continue };
            let src = format!("{sheet}: {}", t.chars().take(120).collect::<String>());
            if let (Some(s), None) = (spacing, &spaced) {
                spaced = Some((member.clone(), s, src.clone()));
            }
            if let (Some(v), None) = (depth, &deep) {
                deep = Some((v, src.clone()));
            }
            match named.iter_mut().find(|n| n.0 == member) {
                Some(n) => n.1 += 1,
                None => named.push((member, 1, src)),
            }
        }
    }
    let (member, first) = match &spaced {
        Some((m, _, src)) => (m.clone(), src.clone()),
        None => named.iter().max_by_key(|n| n.1).map(|n| (n.0.clone(), n.2.clone()))?,
    };
    let mut source = first;
    if let Some((_, src)) = deep.as_ref().filter(|(_, s)| *s != source) {
        source = format!("{source}; {src}");
    }
    let read = |v: Option<f64>, d: f64| match v {
        Some(v) => (v, Some(ValueStatus::Read)),
        None => (d, Some(ValueStatus::Default)),
    };
    let (spacing_in, spacing_status) = read(spaced.map(|s| s.1), rule.spacing_in);
    let (depth_in, depth_status) = read(deep.map(|d| d.0), rule.depth_in);
    if let Some((_, _, src)) = deck.as_ref().filter(|(_, _, s)| !source.contains(s.as_str())) {
        source = format!("{source}; {src}");
    }
    let (deck_in, deck_status) = read(deck.map(|d| d.0), rule.deck_in);
    Some(RoofFraming {
        level: level.to_string(),
        member,
        spacing_in,
        depth_in,
        spacing_status,
        depth_status,
        bearing_ft: None,
        deck_in: Some(deck_in),
        deck_status,
        source,
        layout: None,
        area_members: Vec::new(),
    })
}

/// A number of inches as printed before its inch mark (`16`, `7/8` after `11`: 11 7/8).
fn inch_number(prev: Option<&str>, n: &str) -> Option<f64> {
    let frac = |p: &str| -> Option<f64> {
        let (a, b) = p.split_once('/')?;
        let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
        (b > 0.0).then(|| a / b)
    };
    let v = match frac(n) {
        Some(f) => f + prev.and_then(|p| p.parse::<f64>().ok()).filter(|w| w.fract() == 0.0 && *w >= 0.0).unwrap_or(0.0),
        None => n.parse::<f64>().ok()?,
    };
    v.is_finite().then_some(v)
}

/// What one note says of a floor's framing: the member it names, the depth printed just before it
/// (`16" I-JOISTS`, `11 7/8" DEEP WOOD JOISTS`) and the spacing (`@ 24" OC`), inches, and whether
/// it is the floor's typical framing (`TYP.`, `U.N.O.`). None when it names no member, or neither
/// a depth nor a spacing (a note about the joists, not how the floor is framed).
fn floor_framing_note(rule: &FramingRule, t: &str) -> Option<(String, Option<f64>, Option<f64>, bool)> {
    let up = t.to_ascii_uppercase().replace(['”', '″'], "\"");
    let (member, spacing, _) = framing_note(rule, &up)?;
    let toks: Vec<&str> = up.split_whitespace().take(200).collect();
    let alnum = |w: &str| -> Vec<String> { w.split(|c: char| !c.is_ascii_alphanumeric()).filter(|x| !x.is_empty()).map(str::to_string).collect() };
    let names_member = |w: &str| {
        let ws = alnum(w);
        w == "DEEP" || rule.words.iter().any(|(_, list)| list.iter().any(|m| ws.contains(m)))
    };
    let mut depth = None;
    for (i, w) in toks.iter().enumerate() {
        if !names_member(w) {
            continue;
        }
        for j in (i.saturating_sub(3)..i).rev() {
            let Some(tok) = toks.get(j).map(|t| t.trim_end_matches([',', ';', ')'])) else { continue };
            // A spacing's number is no depth.
            if tok == "@" || matches!(tok.trim_end_matches('.'), "OC" | "O.C") {
                break;
            }
            let Some(n) = tok.strip_suffix('"') else { continue };
            depth = inch_number(j.checked_sub(1).and_then(|k| toks.get(k)).copied(), n);
            break;
        }
        if depth.is_some() {
            break;
        }
    }
    let depth = depth.filter(|v| (6.0..=48.0).contains(v));
    let words = alnum(&up);
    let typical = cadaddy_mepfix::wordrules::words("framing.typical_note_words")
        .iter()
        .any(|t| if t.contains('.') { up.contains(t) } else { words.iter().any(|w| w == t) });
    (depth.is_some() || spacing.is_some()).then_some((member, depth, spacing, typical))
}

/// A member a framing plan's note labels over an area with its sawn size and spacing (`2X8 @ 16"
/// O.C.`, `(2) 2X10 @ 24" OC`, Q6742), its source `sheet: note`. None for a note naming no sawn
/// size with a depth, no on-centre spacing, or a piece that frames no floor area (blocking, studs,
/// fastening: `framing.area_member_not_words`).
pub(crate) fn area_member(t: &str, sheet: &str) -> Option<cadaddy_walk3d::AreaMember> {
    let up = t.to_ascii_uppercase().replace(['”', '″'], "\"");
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(200).collect();
    let oc = words.windows(2).any(|w| w == ["O", "C"]) || words.contains(&"OC");
    if !oc || cadaddy_mepfix::wordrules::words("framing.area_member_not_words").iter().any(|w| words.contains(w)) {
        return None;
    }
    let spacing = up.split_once('@').and_then(|(_, rest)| feet_inches(rest)).filter(|v| (4.0..=48.0).contains(v))?;
    let (size, width_in, depth, plies) = super::tradeatoms::sawn(&up)?;
    let depth_in = depth?;
    Some(cadaddy_walk3d::AreaMember {
        size,
        width_in,
        depth_in,
        spacing_in: spacing,
        plies,
        source: format!("{sheet}: {}", t.chars().take(120).collect::<String>()),
    })
}

/// A line of a note this many of its heights under the line above it, at most, is the same note
/// ([`stacked_notes`], Q6822).
const STACKED_LINE_HEIGHTS: f64 = 4.0;
/// Lines of either kind [`stacked_notes`] pairs, at most (hostile drawings).
const MAX_STACKED_LINES: usize = 2_000;

/// The notes a plan prints over two lines, a member over its spacing (`2X8 JOISTS` over
/// `@16" OC.`, Q6822), each as one text with where its lower line is: each line that starts with
/// its spacing (`@`, which never starts a note of its own) and names no member, after the nearest
/// line above it that names a sawn member and no spacing, as tall as it (within a quarter), no
/// more than [`STACKED_LINE_HEIGHTS`] of its height over it and overlapping it across (within a
/// height). An upper line joins one lower line at most.
fn stacked_notes(d: &Drawing, ents: &[&Arc<Entity>]) -> Vec<(String, Vec2)> {
    let lines: Vec<(String, Bounds2, f64, Vec2)> = ents
        .iter()
        .filter_map(|e| {
            let (t, h, at) = match &e.kind {
                EntityKind::Text(t) => (t.value.trim().to_string(), t.height, t.justify_point()),
                _ => return None,
            };
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (h.is_finite() && h > 0.0 && !b.is_empty() && !t.is_empty()).then_some((t.to_ascii_uppercase(), b, h, at))
        })
        .take(MAX_FRAMING_NOTES)
        .collect();
    let names_member = |t: &str| super::tradeatoms::sawn(t).is_some_and(|s| s.2.is_some());
    let lower: Vec<usize> =
        (0..lines.len()).filter(|i| lines.get(*i).is_some_and(|l| l.0.starts_with('@') && !names_member(&l.0))).take(MAX_STACKED_LINES).collect();
    let upper: Vec<usize> =
        (0..lines.len()).filter(|i| lines.get(*i).is_some_and(|l| !l.0.contains('@') && names_member(&l.0))).take(MAX_STACKED_LINES).collect();
    let mut used = vec![false; lines.len()];
    let mut out = Vec::new();
    for i in lower {
        let Some((t, b, h, at)) = lines.get(i) else { continue };
        let best = upper
            .iter()
            .filter(|j| !used.get(**j).copied().unwrap_or(true))
            .filter_map(|j| lines.get(*j).map(|u| (*j, u)))
            .filter(|(_, (_, ub, uh, _))| {
                let dy = ub.center().y - b.center().y;
                (uh - h).abs() <= 0.25 * h.max(*uh)
                    && dy > 0.5 * h
                    && dy <= STACKED_LINE_HEIGHTS * h
                    && ub.min.x <= b.max.x + h
                    && ub.max.x >= b.min.x - h
            })
            .min_by(|a, b2| (a.1.1.center().y - b.center().y).total_cmp(&(b2.1.1.center().y - b.center().y)));
        if let Some((j, (ut, ..))) = best {
            if let Some(u) = used.get_mut(j) {
                *u = true;
            }
            out.push((format!("{ut} {t}"), *at));
        }
    }
    out
}

/// A floor's framing as the notes in `regions` (its framing plans, `(sheet, area)` each) say: the
/// floor's typical framing note (`TYP.`, `U.N.O.`) before the others, one giving the depth and
/// spacing before one giving either; what that note leaves out from another note of the same
/// member; the trade rules' usual values for what none gives. None when no note names a truss or
/// joist with its depth or spacing. The members its notes label over areas, a note printed over
/// two lines among them ([`stacked_notes`]), never from inside `other_views` (another view of
/// its sheets, an enlarged plan of a stair: its notes label that part, Q6822).
pub(crate) fn read_floor_framing(d: &Drawing, regions: &[(String, Bounds2)], other_views: &[Bounds2], level: &str) -> Option<RoofFraming> {
    let rule = framing_rule();
    let mut notes: Vec<(String, Option<f64>, Option<f64>, bool, String)> = Vec::new();
    // The other members its notes label over areas (Q6742), with how often each is printed.
    let mut areas: Vec<(cadaddy_walk3d::AreaMember, usize, usize)> = Vec::new();
    let mut add_area = |m: cadaddy_walk3d::AreaMember| {
        let same = |x: &cadaddy_walk3d::AreaMember| x.size == m.size && x.spacing_in == m.spacing_in && x.plies == m.plies;
        let k = areas.len();
        if let Some(a) = areas.iter_mut().find(|a| same(&a.0)) {
            a.1 += 1;
        } else if k < 64 {
            areas.push((m, 1, k));
        }
    };
    let elsewhere = |p: Vec2| other_views.iter().take(256).any(|v| v.contains(p));
    let mut looked = 0usize;
    for (sheet, b) in regions.iter().take(64) {
        let ents = objects_in(d, b);
        for (_, t, at, _) in texts(&ents) {
            looked += 1;
            if looked > MAX_FRAMING_NOTES || notes.len() >= 1000 {
                break;
            }
            if let Some((member, depth, spacing, typical)) = floor_framing_note(&rule, &t) {
                notes.push((member, depth, spacing, typical, format!("{sheet}: {}", t.chars().take(120).collect::<String>())));
            }
            if let Some(m) = area_member(&t, sheet).filter(|_| !elsewhere(at)) {
                add_area(m);
            }
        }
        for (t, at) in stacked_notes(d, &ents) {
            if let Some(m) = area_member(&t, sheet).filter(|_| !elsewhere(at)) {
                add_area(m);
            }
        }
    }
    let score = |n: &(String, Option<f64>, Option<f64>, bool, String)| u8::from(n.3) * 4 + u8::from(n.1.is_some()) * 2 + u8::from(n.2.is_some());
    let best = notes.iter().enumerate().max_by_key(|(i, n)| (score(n), std::cmp::Reverse(*i))).map(|(_, n)| n.clone())?;
    let same: Vec<&(String, Option<f64>, Option<f64>, bool, String)> = notes.iter().filter(|n| n.0 == best.0).collect();
    let depth = best.1.map(|v| (v, best.4.clone())).or_else(|| same.iter().find_map(|n| n.1.map(|v| (v, n.4.clone()))));
    let spacing = best.2.map(|v| (v, best.4.clone())).or_else(|| same.iter().find_map(|n| n.2.map(|v| (v, n.4.clone()))));
    let mut source = best.4.clone();
    for (_, src) in [&depth, &spacing].into_iter().flatten() {
        if !source.contains(src.as_str()) {
            source = format!("{source}; {src}");
        }
    }
    let usual = super::tradeatoms::Rules::default();
    let read = |v: Option<f64>, d: f64| match v {
        Some(v) => (v, Some(ValueStatus::Read)),
        None => (d, Some(ValueStatus::Default)),
    };
    let (spacing_in, spacing_status) = read(spacing.map(|s| s.0), usual.num("framing.joist_spacing_in", 16.0));
    let (depth_in, depth_status) = read(depth.map(|d| d.0), usual.num("framing.joist_depth_in", 11.875));
    // The floor's typical note is its framing, not an area's.
    areas.retain(|a| a.0.source != best.4);
    areas.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    let area_members: Vec<cadaddy_walk3d::AreaMember> = areas.into_iter().take(16).map(|a| a.0).collect();
    Some(RoofFraming {
        level: level.to_string(),
        member: best.0,
        spacing_in,
        depth_in,
        spacing_status,
        depth_status,
        bearing_ft: None,
        deck_in: None,
        deck_status: None,
        source,
        layout: None,
        area_members,
    })
}

/// A framed roof's deck on its members, inches: as its framing gives it (the notes, a project
/// rule), else the framing rule's usual deck.
pub(crate) fn deck_in(f: &RoofFraming) -> f64 {
    f.deck_in.filter(|v| v.is_finite() && *v > 0.0 && *v <= 24.0).unwrap_or_else(|| framing_rule().deck_in)
}

/// The roof deck the set's general notes give (`ROOF SHEATHING: NOMINAL 5/8" THICK…`), `(sheet,
/// note)` each: the first note naming the roof's deck (general notes give every deck's, the
/// floors' and walls' too), its thickness and source.
pub(crate) fn general_notes_deck<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<(f64, String)> {
    let rule = framing_rule();
    notes.into_iter().take(MAX_FRAMING_NOTES).find_map(|(sheet, t)| {
        deck_note(&rule, t).filter(|(_, roof)| *roof).map(|(v, _)| (v, format!("{sheet}: {}", t.chars().take(120).collect::<String>())))
    })
}

/// A framed roof whose own plans gave no deck takes the one the general notes give.
pub(crate) fn deck_from_general_notes(f: &mut RoofFraming, deck: Option<&(f64, String)>) {
    if f.deck_status == Some(ValueStatus::Read) {
        return;
    }
    if let Some((v, src)) = deck.filter(|(v, _)| v.is_finite() && *v > 0.0) {
        f.deck_in = Some(*v);
        f.deck_status = Some(ValueStatus::Read);
        f.source = if f.source.is_empty() { src.clone() } else { format!("{}; {src}", f.source) };
    }
}

/// A project rule's roof deck over what the roof plans' notes give, else the trades' documents'
/// (a specification or submittal read into the spec), else the notes' or the rule's usual deck
/// marked as a default: the project rule and documents as the trade pieces take their roof
/// sheathing (`framing.roof_sheathing_in`), so the deck and its sheathing panels agree. `sp`
/// without this roof's framing (a fact from it is no document of its own).
pub(crate) fn settle_deck(d: &Drawing, sp: &BuildingSpec, f: &mut RoofFraming) {
    const PATH: &str = "framing.roof_sheathing_in";
    let mut others = sp.clone();
    others.exterior.framing.retain(|x| !x.level.eq_ignore_ascii_case(&f.level));
    let rules = super::tradeatoms::Rules::of(d, &others);
    let from = rules.origin(PATH);
    let noted = f.deck_status == Some(ValueStatus::Read);
    let take = match from {
        Some("project") => true,
        Some(_) => !noted,
        None => false,
    };
    let v = rules.num(PATH, 0.0);
    if take && v.is_finite() && v > 0.0 && v <= 24.0 {
        f.deck_in = Some(v);
        f.deck_status = Some(ValueStatus::Read);
        let why = rules.source_text(PATH);
        f.source = if f.source.is_empty() { why } else { format!("{}; deck: {why}", f.source) };
    }
}

/// How far a framed roof's surface stands over where it bears: its members' depth and the deck,
/// feet; 0 for none.
pub(crate) fn assembly_ft(f: Option<&RoofFraming>) -> f64 {
    f.map_or(0.0, |f| {
        let v = (f.depth_in + deck_in(f)) / 12.0;
        if v.is_finite() && v > 0.0 { v } else { 0.0 }
    })
}

/// Where a framed roof's members bear, feet: as read, else its level's elevation (the roof's
/// surface) less the members and deck.
pub(crate) fn bearing_ft(f: &RoofFraming, level_ft: f64) -> f64 {
    f.bearing_ft.filter(|b| b.is_finite() && *b <= level_ft).unwrap_or(level_ft - assembly_ft(Some(f)))
}

/// The members of a framed roof over `poly` (drawing units): one across the outline's short way
/// every `spacing`, clipped to the outline (pieces shorter than `min_span` left out). Each its two
/// ends on the plan.
fn members(poly: &[Vec2], spacing: f64, min_span: f64) -> Vec<(Vec2, Vec2)> {
    let bb = Bounds2::from_points(poly.iter().copied());
    if bb.is_empty() || !(spacing.is_finite() && spacing > 0.0) {
        return Vec::new();
    }
    // Across the short way: members run along y when the outline is longer in x.
    let along_y = bb.width() >= bb.height();
    let (lo, hi) = if along_y { (bb.min.x, bb.max.x) } else { (bb.min.y, bb.max.y) };
    let mut out = Vec::new();
    let mut k = 1usize;
    loop {
        let c = lo + spacing * k as f64;
        if c >= hi - 1e-9 || out.len() >= MAX_MEMBERS || k > MAX_MEMBERS * 4 {
            break;
        }
        k += 1;
        // Where the line crosses the outline, in order along it: the pieces inside it.
        let mut cuts: Vec<f64> = Vec::new();
        for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
            let (ac, bc, ao, bo) = if along_y { (a.x, b.x, a.y, b.y) } else { (a.y, b.y, a.x, b.x) };
            if (ac <= c && bc > c) || (bc <= c && ac > c) {
                cuts.push(ao + (c - ac) / (bc - ac) * (bo - ao));
            }
        }
        cuts.sort_by(f64::total_cmp);
        for w in cuts.chunks(2) {
            let [s, e] = w else { continue };
            if e - s < min_span {
                continue;
            }
            let (p, q) = if along_y { (Vec2::new(c, *s), Vec2::new(c, *e)) } else { (Vec2::new(*s, c), Vec2::new(*e, c)) };
            out.push((p, q));
        }
    }
    out
}

// ---------------- building ----------------

/// The roof surface's height above its level at a plan point, drawing units: 0 at its lowest
/// corner, rising against the slope.
fn surface(r: &Roof) -> impl Fn(Vec2) -> f64 + '_ {
    let low = r.slope.map_or(0.0, |s| r.outline.iter().map(|p| p[0] * s.down[0] + p[1] * s.down[1]).fold(f64::NEG_INFINITY, f64::max));
    move |p: Vec2| match r.slope {
        Some(s) => {
            let along = p.x * s.down[0] + p.y * s.down[1];
            let n = (s.down[0] * s.down[0] + s.down[1] * s.down[1]).sqrt().max(1e-12);
            (low - along) / n * s.rise_per_ft
        }
        None => 0.0,
    }
}

/// How much deeper, measured plumb, a sheet on a roof's slope is than its thickness normal to
/// the slope: 1 for a flat roof.
fn plumb_factor(r: &Roof) -> f64 {
    r.slope.map_or(1.0, |s| if s.rise_per_ft.is_finite() { (1.0 + s.rise_per_ft * s.rise_per_ft).sqrt() } else { 1.0 })
}

/// A slab over `poly` whose top follows `top` and whose underside runs `t` (plumb) under it
/// everywhere: a sloped roof's deck is a sheet of one thickness laid on its framing, its
/// underside parallel to its top, never a wedge with a flat underside ([`DECK_RULE`]).
fn slab(poly: &[Vec2], top: &dyn Fn(Vec2) -> f64, t: f64) -> Option<Mesh> {
    let tris = super::bspec::ear_clip(poly);
    if tris.is_empty() {
        return None;
    }
    let ccw = cadaddy_geom::shoelace(poly) > 0.0;
    let ring: Vec<Vec2> = if ccw { poly.to_vec() } else { poly.iter().rev().copied().collect() };
    let tris = super::bspec::ear_clip(&ring);
    let n = u32::try_from(ring.len()).ok()?;
    let mut vertices: Vec<Vec3> = ring.iter().map(|q| Vec3::new(q.x, q.y, top(*q) - t)).collect();
    vertices.extend(ring.iter().map(|q| Vec3::new(q.x, q.y, top(*q))));
    let id = |i: usize| u32::try_from(i).unwrap_or(0);
    let mut faces = Vec::new();
    for tr in &tris {
        faces.push(MeshFace { v: vec![id(tr[0]), id(tr[2]), id(tr[1])], hidden: 0 });
        faces.push(MeshFace { v: vec![id(tr[0]) + n, id(tr[1]) + n, id(tr[2]) + n], hidden: 0 });
    }
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(MeshFace { v: vec![i, j, j + n, i + n], hidden: 0 });
    }
    Some(super::bspec::seamless(Mesh { vertices, faces, kind: MeshKind::Polyface }))
}

/// The exterior into model space (sheet units): roofs, parapets, crickets, equipment, facade
/// glass and materials. The counts.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    let upf = units(sp);
    // The windows built (their footprints, sills and heads): an outside wall carried up over the
    // walls' tops leaves the openings of those that rise into it (Q6929: a clerestory read off an
    // elevation, its head at the deck).
    let windows = windows_built(d);
    let PlanRoofs { ext, notes, corrections, made } = with_plan_roofs(d, sp);
    for (layer, color) in [("3D-Roofs", 33), ("3D-Parapets", 8), ("3D-Equipment", 252)] {
        if d.layer(layer).is_none() {
            d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(color), ..cadaddy_doc::Layer::default() });
        }
    }
    let tag = |part: &str, level: &str, name: &str| {
        let t = |code: i32, v: String| RawTag { code, value: v };
        vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, part.into()),
            t(1000, level.chars().take(255).collect()),
            t(1000, Handle(0).hex()),
            t(1000, name.chars().take(240).collect()),
        ]
    };
    // What the takeoff measures, on the element: `area:` sq ft, `lf:` feet.
    let measured = |mut x: Vec<RawTag>, key: &str, v: f64| {
        if v.is_finite() && v > 0.0 {
            x.push(RawTag { code: 1000, value: format!("{key}:{}", (v * 100.0).round() / 100.0) });
        }
        x
    };
    let perimeter = |poly: &[Vec2]| poly.iter().zip(poly.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum::<f64>() / upf;
    let (mut roofs, mut parapets, mut crickets, mut equipment, mut glass, mut drains) = (0, 0, 0, 0, 0, 0);
    let add = |d: &mut Drawing, layer: &str, xdata: Vec<RawTag>, m: Mesh| {
        !m.faces.is_empty()
            && d.add(&Space::Model, Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok()
    };
    let rule = framing_rule();
    let mut framed = 0usize;
    let mut tops_report: Vec<Value> = Vec::new();
    let mut layouts: Vec<Value> = Vec::new();
    let mut notes = notes;
    for r in ext.roofs.iter().take(10_000) {
        let Some(level) = sp.level(&r.level) else { continue };
        let z0 = level.elevation_ft * upf;
        let poly: Vec<Vec2> = r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let rise = surface(r);
        // A framed roof: its members bear on the walls under it, the deck on them; the level's
        // elevation is the deck's top (the roof's surface).
        let framing = sp.exterior.level_framing(&level.name);
        let depth = framing.map_or(0.0, |f| f.depth_in / 12.0 * upf);
        // The deck's (or an unframed roof's slab's) thickness plumb: its thickness normal to the
        // slope, deeper by the slope's secant.
        let plumb = plumb_factor(r);
        let deck_t = framing.map_or(rule.deck_in, deck_in);
        let deck = if framing.is_some() { deck_t / 12.0 * upf * plumb } else { 0.0 };
        let thick = if framing.is_some() { deck } else { upf * plumb };
        let bear = framing.map_or(z0, |f| bearing_ft(f, level.elevation_ft) * upf);
        let top = |p: Vec2| z0 + rise(p);
        let plan_area = cadaddy_geom::shoelace(&poly).abs() / (upf * upf);
        let mut x = measured(tag("roof", &level.name, &r.name), "area", plan_area);
        // A roof no roof plan gave (Q6772): derived from the storeys' plates, never passed off
        // as drawn.
        if let Some((_, _, basis)) = made.iter().find(|(l, n, _)| l.eq_ignore_ascii_case(&r.level) && *n == r.name) {
            x.extend(super::provenance::tags(cadaddy_walk3d::Made::Derived, basis));
        }
        if let Some(m) = slab(&poly, &top, thick)
            && !m.faces.is_empty()
            && let Ok(h) = d.add(&Space::Model, Common { layer: "3D-Roofs".into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m))
        {
            roofs += 1;
            for (_, c) in corrections.iter().filter(|(n, _)| *n == r.name) {
                super::provenance::correct_element(d, h, c);
            }
        }
        if let Some(f) = framing {
            // As deep as the members are, up to the deck's underside wherever the roof rises: their
            // top chords follow the slope along them as well as across them. Where they bear, the
            // level (the surface) is the members and the deck over the bearing, the deck taken
            // plumb; on a slope the deck is that thickness normal to it, a hair deeper plumb, and
            // the members stop under it rather than cut into it.
            let plumb_excess = (deck - deck_t / 12.0 * upf).max(0.0);
            let under_deck = |p: Vec2| (z0 - deck + rise(p) - bear).max(depth - plumb_excess) - depth;
            let members = roof_members(d, sp, &ext, r, &poly, f, &rule, upf, &mut layouts, &mut notes);
            let parapet = r.parapet_ft.or_else(|| sp.exterior.level_parapet(&r.level)).is_some_and(|h| h > 0.0);
            framed += frame_roof(
                d,
                &FrameJob { level: &level.name, roof: &r.name, z0: bear, depth, upf, rise: &under_deck, outline: &poly, parapet },
                f,
                &rule,
                &members,
            );
        }
        let parapet = r.parapet_ft.or_else(|| sp.exterior.level_parapet(&r.level));
        // Round the outline, 8" thick inside it: a parapet up to its height over the high point;
        // a framed roof's outside walls carried up round its framing to the deck when it has none
        // (nothing between the walls and the deck is open).
        // A framed roof's parapet stands its height over the deck where the roof bears (the
        // sections mark its top as an elevation), and never under the deck's high point.
        let deck_high = poly.iter().map(|p| top(*p)).fold(f64::NEG_INFINITY, f64::max);
        let high_at = |h: f64| match framing {
            Some(_) => (z0 + h * upf).max(deck_high),
            None => deck_high + h * upf,
        };
        let high = high_at(parapet.unwrap_or(0.0));
        // An unframed sloped roof whose underside rises over the walls under it: they carry up
        // to it as a framed roof's do, so nothing under its high side is open.
        let open_under = framing.is_none() && parapet.is_none() && deck_high - thick > z0 + 1e-9;
        // A parapet's top is level (its elevation); a roof wall stops at the deck, up its slope.
        let wall_top = |p: Vec2| if parapet.is_some() { high } else { top(p) };
        // Each edge's own top (a parapet that steps along its facades), one element per top.
        let pieces = if parapet.is_some() { parapet_pieces(r, &poly, sp, roof_frame(&ext, &r.level), upf) } else { Vec::new() };
        if !pieces.is_empty() {
            let t = 8.0 / 12.0 * upf;
            let ccw = cadaddy_geom::shoelace(&poly) > 0.0;
            let mut groups: Vec<(f64, bool, Vec<&ParapetPiece>)> = Vec::new();
            for pc in &pieces {
                match groups.iter_mut().find(|g| (g.0 - pc.height_ft).abs() < 1e-6) {
                    Some(g) => {
                        g.1 &= pc.read;
                        g.2.push(pc);
                    }
                    None => groups.push((pc.height_ft, pc.read, vec![pc])),
                }
            }
            for (h, read, group) in &groups {
                let z1 = high_at(*h);
                let mut m = super::wallgen::empty_mesh();
                let mut lf = 0.0;
                for pc in group {
                    let len = pc.a.dist(pc.b);
                    if len <= 1e-9 {
                        continue;
                    }
                    let u = (pc.b - pc.a) * (1.0 / len);
                    let inward = if ccw { Vec2::new(-u.y, u.x) } else { Vec2::new(u.y, -u.x) };
                    add_band_under(&mut m, pc.a + inward * (t / 2.0), pc.b + inward * (t / 2.0), t, bear, &|_| z1, &windows);
                    lf += len / upf;
                }
                let mut x = measured(tag("parapet", &level.name, &r.name), "lf", lf);
                x.push(RawTag { code: 1000, value: format!("top_ft:{}", (z1 / upf * 1000.0).round() / 1000.0) });
                let basis: Vec<&str> = group.iter().map(|pc| pc.basis.as_str()).fold(Vec::new(), |mut v, b| {
                    if !v.contains(&b) {
                        v.push(b);
                    }
                    v
                });
                let made = if *read { cadaddy_walk3d::Made::Derived } else { cadaddy_walk3d::Made::Inferred };
                x.extend(super::provenance::tags(made, &basis.join("; ")));
                if add(d, "3D-Parapets", x, m) {
                    parapets += 1;
                }
            }
            for pc in pieces.iter().take(MAX_PARAPET_REPORT.saturating_sub(tops_report.len())) {
                let r2 = |v: f64| (v * 100.0).round() / 100.0;
                tops_report.push(json!({
                    "roof": r.name,
                    key::LEVEL: level.name,
                    "facade": pc.facade.map(|f| f.name().to_ascii_lowercase()),
                    "from_ft": r2(pc.from_ft),
                    "to_ft": r2(pc.to_ft),
                    "lf": r2(pc.a.dist(pc.b) / upf),
                    "height_ft": r2(pc.height_ft),
                    "top_ft": r2(high_at(pc.height_ft) / upf),
                    "status": if pc.read { "read" } else { "default" },
                    "basis": pc.basis,
                }));
            }
        } else if parapet.is_some() || framing.is_some() || open_under {
            let t = 8.0 / 12.0 * upf;
            let ccw = cadaddy_geom::shoelace(&poly) > 0.0;
            let mut m = super::wallgen::empty_mesh();
            for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
                let len = a.dist(*b);
                if len <= 1e-9 {
                    continue;
                }
                let u = (*b - *a) * (1.0 / len);
                let inward = if ccw { Vec2::new(-u.y, u.x) } else { Vec2::new(u.y, -u.x) };
                let (pa, pb) = (*a + inward * (t / 2.0), *b + inward * (t / 2.0));
                add_band_under(&mut m, pa, pb, t, bear, &wall_top, &windows);
            }
            let part = if parapet.is_some() { "parapet" } else { ROOF_WALL };
            let mut x = measured(tag(part, &level.name, &r.name), "lf", perimeter(&poly));
            if parapet.is_none()
                && let Some(f) = framing
            {
                x.extend(super::provenance::tags(
                    cadaddy_walk3d::Made::Inferred,
                    &rule_basis(&rule, f, "the outside walls up round the framing to the deck"),
                ));
            }
            if open_under {
                x.extend(super::provenance::tags(
                    cadaddy_walk3d::Made::Inferred,
                    &super::provenance::rule(DECK_RULE).basis_for("the outside walls up to the sloped roof"),
                ));
            }
            if add(d, "3D-Parapets", x, m) {
                parapets += 1;
            }
        }
    }
    // No explicit roof in the spec: if there is a ROOF datum, build a flat roof over the top
    // storey's floor plate (its shell, as its floor slab has it: a stepped building's roof steps
    // with it, and a stray wall outside doesn't stretch it), else the bounding rectangle of its
    // walls.
    if roofs == 0
        && let Some(roof_datum) = sp.datums.iter().find(|dt| dt.kind == DatumKind::Roof)
        && let Some((top_level, bb)) = top_walls(d, sp, f64::INFINITY)
    {
        let z0 = roof_datum.elevation_ft * upf;
        if !bb.is_empty() {
            let plate = floor_plate(d, &top_level.name);
            let mut poly = if plate.len() >= 3 {
                plate
            } else {
                vec![Vec2::new(bb.min.x, bb.min.y), Vec2::new(bb.max.x, bb.min.y), Vec2::new(bb.max.x, bb.max.y), Vec2::new(bb.min.x, bb.max.y)]
            };
            // Counter-clockwise, as the parapets below take it.
            if cadaddy_geom::shoelace(&poly) < 0.0 {
                poly.reverse();
            }
            let top_fn = |_: Vec2| z0;
            let area = cadaddy_geom::shoelace(&poly).abs() / (upf * upf);
            if let Some(m) = slab(&poly, &top_fn, upf)
                && add(d, "3D-Roofs", measured(tag("roof", &roof_datum.name, "auto"), "area", area), m)
            {
                roofs += 1;
            }
            // A PARAPET datum above the roof: add parapets round the outline.
            if let Some(parapet_datum) = sp.datums.iter().find(|dt| dt.kind == DatumKind::Parapet) {
                let parapet_z = parapet_datum.elevation_ft * upf;
                if parapet_z > z0 {
                    let t = 8.0 / 12.0 * upf;
                    let mut m = super::wallgen::empty_mesh();
                    for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
                        let len = a.dist(*b);
                        if len <= 1e-9 {
                            continue;
                        }
                        let u = (*b - *a) * (1.0 / len);
                        // Inward for CCW (our rectangle is CCW).
                        let inward = Vec2::new(-u.y, u.x);
                        let (pa, pb) = (*a + inward * (t / 2.0), *b + inward * (t / 2.0));
                        super::wallgen::add_box(&mut m, pa, pb, t, z0, parapet_z);
                    }
                    if add(d, "3D-Parapets", measured(tag("parapet", &roof_datum.name, "auto"), "lf", perimeter(&poly)), m) {
                        parapets += 1;
                    }
                }
            }
        }
    }
    // The roof surface under a point of a level (for what stands on it).
    let roof_at = |level: &str, p: Vec2| {
        ext.roofs.iter().filter(|r| r.level.eq_ignore_ascii_case(level)).find_map(|r| {
            let poly: Vec<Vec2> = r.outline.iter().map(|q| Vec2::new(q[0], q[1])).collect();
            cadaddy_geom::point_in_polygon(&poly, p).then(|| surface(r)(p))
        })
    };
    for c in ext.crickets.iter().take(10_000) {
        let Some(level) = sp.level(&c.level) else { continue };
        let poly: Vec<Vec2> = c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let n = poly.len().max(1) as f64;
        let apex = poly.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / n);
        let z0 = level.elevation_ft * upf;
        let base = |p: Vec2| z0 + roof_at(&level.name, p).unwrap_or(0.0);
        let mut vertices: Vec<Vec3> = poly.iter().map(|p| Vec3::new(p.x, p.y, base(*p))).collect();
        vertices.push(Vec3::new(apex.x, apex.y, base(apex) + c.height_ft * upf));
        let k = u32::try_from(poly.len()).unwrap_or(0);
        let faces = (0..k).map(|i| MeshFace { v: vec![i, (i + 1) % k, k], hidden: 0 }).collect();
        // Its area of tapered insulation (Q6731), what the roofing takeoff measures.
        let area = cadaddy_geom::shoelace(&poly).abs() / (upf * upf);
        if k >= 3 && add(d, "3D-Roofs", measured(tag("cricket", &level.name, ""), "area", area), Mesh { vertices, faces, kind: MeshKind::Polyface }) {
            crickets += 1;
        }
    }
    for e in ext.equipment.iter().take(10_000) {
        let Some(level) = sp.level(&e.level) else { continue };
        let poly: Vec<Vec2> = e.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let n = poly.len().max(1) as f64;
        let c = poly.iter().fold(Vec2::new(0.0, 0.0), |a, p| a + *p) * (1.0 / n);
        let z = level.elevation_ft * upf + roof_at(&level.name, c).unwrap_or(0.0);
        if let Some(m) = super::bspec::prism(&poly, z, z + e.height_ft * upf)
            && add(d, "3D-Equipment", tag("equipment", &level.name, &e.name), m)
        {
            equipment += 1;
        }
    }
    // Roof drains: a 1'-6" bowl standing 4" proud of the roof.
    for r in ext.drains.iter().take(10_000) {
        let Some(level) = sp.level(&r.level) else { continue };
        let c = Vec2::new(r.at[0], r.at[1]);
        let z = level.elevation_ft * upf + roof_at(&level.name, c).unwrap_or(0.0);
        let ring: Vec<Vec2> = (0..8).map(|i| c + Vec2::new(0.75 * upf, 0.0).rotate(f64::from(i) * std::f64::consts::FRAC_PI_4)).collect();
        if let Some(m) = super::bspec::prism(&ring, z, z + upf / 3.0)
            && add(d, "3D-Roofs", tag("roof-drain", &level.name, "RD"), m)
        {
            drains += 1;
        }
    }
    let drainage = roof_drainage(d, sp, &ext, &roof_at);
    // Facades: glass panels on the building's outside face, materials named on its walls.
    if !sp.exterior.facades.is_empty() {
        let ground = sp.levels.iter().min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft)).map(|l| (l.name.clone(), l.elevation_ft));
        let walls: Vec<(Handle, Bounds2)> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall"))
            .filter(|e| ground.as_ref().is_some_and(|(g, _)| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(g))))
            .map(|e| (e.handle, cadaddy_doc::entity_bounds(d, e, 0)))
            .collect();
        let bb = walls.iter().fold(Bounds2::EMPTY, |a, (_, b)| a.union(b));
        if let (Some((gname, gz)), false) = (ground, bb.is_empty()) {
            let z0 = gz * upf;
            let t = 2.0 / 12.0 * upf;
            for f in &sp.exterior.facades {
                // The face, from its left end as seen from outside, and outward.
                let (start, dir, out) = match f.side {
                    Side::South => (Vec2::new(bb.min.x, bb.min.y), Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0)),
                    Side::North => (Vec2::new(bb.max.x, bb.max.y), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0)),
                    Side::East => (Vec2::new(bb.max.x, bb.min.y), Vec2::new(0.0, 1.0), Vec2::new(1.0, 0.0)),
                    Side::West => (Vec2::new(bb.min.x, bb.max.y), Vec2::new(0.0, -1.0), Vec2::new(-1.0, 0.0)),
                };
                let length = if matches!(f.side, Side::South | Side::North) { bb.width() } else { bb.height() } / upf;
                let mut m = super::wallgen::empty_mesh();
                for b in f.bands.iter().filter(|b| b.kind == BandKind::Glass) {
                    let (s0, s1) = (b.start_ft.unwrap_or(0.0).max(0.0), b.end_ft.unwrap_or(length).min(length));
                    if s1 > s0 {
                        let a = start + dir * (s0 * upf) + out * (t / 2.0);
                        let c = start + dir * (s1 * upf) + out * (t / 2.0);
                        super::wallgen::add_box(&mut m, a, c, t, z0 + b.from_ft * upf, z0 + b.to_ft * upf);
                    }
                }
                if add(d, "3D-Windows", tag("facade-glass", &gname, f.side.name()), m) {
                    glass += 1;
                }
                // The material covering most of the facade's height names its walls.
                let material = f
                    .bands
                    .iter()
                    .filter(|b| b.kind == BandKind::Material && b.material.is_some())
                    .max_by(|a, b| (a.to_ft - a.from_ft).total_cmp(&(b.to_ft - b.from_ft)))
                    .and_then(|b| b.material.clone());
                if let Some(mat) = material {
                    let face = |w: &Bounds2| match f.side {
                        Side::South => (w.min.y - bb.min.y).abs() < 1e-6,
                        Side::North => (w.max.y - bb.max.y).abs() < 1e-6,
                        Side::East => (w.max.x - bb.max.x).abs() < 1e-6,
                        Side::West => (w.min.x - bb.min.x).abs() < 1e-6,
                    };
                    for (h, _) in walls.iter().filter(|(_, w)| face(w)) {
                        let v = format!("facade:{}:{}", f.side.name(), mat.chars().take(200).collect::<String>());
                        let _ = d.modify_entity(*h, |e| e.common.xdata.push(RawTag { code: 1000, value: v }));
                    }
                }
            }
        }
    }
    let mut out = json!({ "roofs": roofs, "parapets": parapets, "parapetTops": tops_report, "roofFraming": framed, "crickets": crickets, "equipment": equipment, "roofDrains": drains, "facadeGlass": glass, "roofNotes": notes });
    if let (Some(o), Value::Object(m)) = (out.as_object_mut(), drainage) {
        o.extend(m);
    }
    if !layouts.is_empty() {
        out["trussLayout"] = json!(layouts);
    }
    out
}

/// The roof plans' scuppers through their parapets, a conductor head and a downspout to grade
/// under each primary one, the roof hatches on their curbs and a fixed ladder under each (Q6731,
/// [`super::roofitems`]): their counts.
fn roof_drainage(d: &mut Drawing, sp: &BuildingSpec, ext: &Exterior, roof_at: &dyn Fn(&str, Vec2) -> Option<f64>) -> Value {
    use super::roofitems::{ACCESS_RULE, DRAINAGE_RULE};
    use cadaddy_walk3d::Made;
    let upf = units(sp);
    let inch = upf / 12.0;
    let rule = super::roofitems::drainage();
    let acc = super::roofitems::access();
    let tag = |part: &str, level: &str, name: &str, ty: &str| {
        let t = |code: i32, v: String| RawTag { code, value: v };
        vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, part.into()),
            t(1000, level.chars().take(255).collect()),
            t(1000, Handle(0).hex()),
            t(1000, name.chars().take(240).collect()),
            t(1000, format!("type:{}", ty.chars().take(200).collect::<String>())),
        ]
    };
    let with = |mut x: Vec<RawTag>, made: Made, basis: &str| {
        x.extend(super::provenance::tags(made, basis));
        x
    };
    let add = |d: &mut Drawing, x: Vec<RawTag>, m: Mesh| {
        !m.faces.is_empty()
            && d.add(&Space::Model, Common { layer: "3D-Roofs".into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok()
    };
    let grade = sp.levels.iter().map(|l| l.elevation_ft).fold(f64::INFINITY, f64::min);
    let grade_z = if grade.is_finite() { grade * upf } else { 0.0 };
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    let (mut scuppers, mut overflows, mut heads, mut downspouts, mut hatches, mut ladders) = (0, 0, 0, 0, 0, 0);
    // The parapet the build stands round a roof's edge (8" inside it).
    let parapet_t = 8.0 * inch;
    for s in ext.scuppers.iter().take(10_000) {
        let Some(level) = sp.level(&s.level) else { continue };
        let out = Vec2::new(s.out[0], s.out[1]);
        let at = Vec2::new(s.at[0], s.at[1]);
        if !(out.len() > 1e-9 && at.is_finite() && s.width_in > 0.0 && s.height_in > 0.0) {
            continue;
        }
        let out = out * (1.0 / out.len());
        let u = out.perp();
        let w = s.width_in.min(120.0) * inch;
        let z0 = level.elevation_ft * upf;
        let surface = z0 + roof_at(&level.name, at - out * (parapet_t + inch)).unwrap_or(0.0);
        // Code: an overflow's inlet stands over the roof's low point; a primary's is at it.
        let bottom = if s.overflow { surface + rule.overflow_above_in * inch } else { surface };
        let mut m = super::wallgen::empty_mesh();
        super::wallgen::add_box(&mut m, at - out * parapet_t, at + out * (2.0 * inch), w, bottom, bottom + s.height_in.min(60.0) * inch);
        let size = format!("{} x {} in", s.width_in, s.height_in);
        let (name, made, basis) = if s.overflow {
            ("Overflow scupper", Made::Derived, format!("{}: the roof plan's {}; {}", DRAINAGE_RULE, s.note, rule.overflow_basis))
        } else {
            ("Scupper", Made::Drawn, String::new())
        };
        let mut x = with(tag("scupper", &level.name, name, &format!("{name} {size}")), made, &basis);
        x.push(RawTag { code: 1000, value: format!("bottom_ft:{}", r2(bottom / upf)) });
        if add(d, x, m) {
            if s.overflow {
                overflows += 1;
            } else {
                scuppers += 1;
            }
        }
        if s.overflow {
            continue;
        }
        // Under a primary: a conductor head on the outside face, a downspout from it to grade.
        let [hw, hd, hh] = rule.conductor_head_in;
        let hw = hw.max(s.width_in).min(120.0) * inch;
        let (hd, hh) = (hd * inch, hh * inch);
        let c = at + out * (hd / 2.0 + 0.5 * inch);
        let head_bottom = bottom - hh;
        let (made, why) = if s.conductor {
            (Made::Derived, format!("{}: the roof plan's {} names it with its scupper", DRAINAGE_RULE, s.note))
        } else {
            (Made::Inferred, format!("{}: {}", DRAINAGE_RULE, rule.conductor_basis))
        };
        let mut m = super::wallgen::empty_mesh();
        super::wallgen::add_box(&mut m, c - u * (hw / 2.0), c + u * (hw / 2.0), hd, head_bottom, bottom);
        let ty = format!("Conductor head {} x {} x {} in", r2(hw / inch), r2(hd / inch), r2(hh / inch));
        if add(d, with(tag("conductor_head", &level.name, "Conductor head", &ty), made, &why), m) {
            heads += 1;
        }
        let [dw, dd] = rule.downspout_in;
        let (dw, dd) = (dw * inch, dd * inch);
        let c = at + out * (rule.downspout_off_wall_in * inch + dd / 2.0);
        if head_bottom > grade_z {
            let mut m = super::wallgen::empty_mesh();
            super::wallgen::add_box(&mut m, c - u * (dw / 2.0), c + u * (dw / 2.0), dd, grade_z, head_bottom);
            let why = if s.conductor { why.clone() } else { format!("{}: {}", DRAINAGE_RULE, rule.downspout_basis) };
            let mut x = with(tag("downspout", &level.name, "Downspout", &format!("Downspout {} x {} in", r2(dw / inch), r2(dd / inch))), made, &why);
            x.push(RawTag { code: 1000, value: format!("lf:{}", r2((head_bottom - grade_z) / upf)) });
            if add(d, x, m) {
                downspouts += 1;
            }
        }
    }
    for h in ext.hatches.iter().take(10_000) {
        let Some(level) = sp.level(&h.level) else { continue };
        let poly: Vec<Vec2> = h.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        if poly.len() < 3 {
            continue;
        }
        let b = Bounds2::from_points(poly.iter().copied());
        let c = b.center();
        let z = level.elevation_ft * upf + roof_at(&level.name, c).unwrap_or(0.0);
        let read = h.size_status == Some(ValueStatus::Read);
        let (made, why) = if read { (Made::Drawn, String::new()) } else { (Made::Derived, format!("{ACCESS_RULE}: {} ({})", acc.basis, h.note)) };
        let ty = format!("Roof hatch {} x {} in, {} in curb", r2(b.width() / inch), r2(b.height() / inch), acc.curb_in);
        if let Some(m) = super::bspec::prism(&poly, z, z + acc.curb_in * inch)
            && add(d, with(tag("roof_hatch", &level.name, "Roof hatch", &ty), made, &why), m)
        {
            hatches += 1;
        }
        // The ladder under it, up from the storey below the roof.
        let below = sp.levels.iter().filter(|l| l.elevation_ft < level.elevation_ft - 1e-6).map(|l| l.elevation_ft).fold(f64::NEG_INFINITY, f64::max);
        if below.is_finite() && z > below * upf {
            let [lw, ld] = acc.ladder_in;
            let along = if b.width() >= b.height() { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
            let mut m = super::wallgen::empty_mesh();
            super::wallgen::add_box(&mut m, c - along * (lw * inch / 2.0), c + along * (lw * inch / 2.0), ld * inch, below * upf, z);
            let mut x = with(
                tag("ladder", &level.name, "Roof access ladder", &format!("Fixed ladder {lw} in")),
                Made::Inferred,
                &format!("{ACCESS_RULE}: {}", acc.ladder_basis),
            );
            x.push(RawTag { code: 1000, value: format!("lf:{}", r2((z - below * upf) / upf)) });
            if add(d, x, m) {
                ladders += 1;
            }
        }
    }
    json!({"scuppers": scuppers, "overflowScuppers": overflows, "conductorHeads": heads, "downspouts": downspouts, "roofHatches": hatches, "roofLadders": ladders})
}

/// Most pieces of parapet the build reports.
const MAX_PARAPET_REPORT: usize = 2000;
/// Most pieces one roof's parapet is cut into (hostile drawings).
const MAX_PARAPET_PIECES: usize = 4096;

/// A stretch of a roof's outline edge with its own top of parapet.
struct ParapetPiece {
    a: Vec2,
    b: Vec2,
    /// The facade the edge faces, and where along it (feet from its left end as seen).
    facade: Option<Side>,
    from_ft: f64,
    to_ft: f64,
    /// Over the roof, feet.
    height_ft: f64,
    /// Read off the drawings (else a default).
    read: bool,
    basis: String,
}

/// The extent the facades of a roof level are measured along: all its roofs' outlines (the
/// building as the elevations show it).
fn roof_frame(ext: &Exterior, level: &str) -> Bounds2 {
    ext.roofs
        .iter()
        .filter(|r| r.level.eq_ignore_ascii_case(level))
        .flat_map(|r| r.outline.iter().map(|p| Vec2::new(p[0], p[1])))
        .fold(Bounds2::EMPTY, |b, p| b.union(&Bounds2::from_points([p])))
}

/// The facade an edge with outward normal `n` faces (plan north up), and how far along that
/// facade a point is from its left end as seen from outside, feet.
fn facade_of(n: Vec2) -> Side {
    let pick = [(Side::South, -n.y), (Side::North, n.y), (Side::East, n.x), (Side::West, -n.x)];
    pick.iter().copied().fold((Side::South, f64::NEG_INFINITY), |a, b| if b.1 > a.1 { b } else { a }).0
}

fn along(side: Side, frame: &Bounds2, p: Vec2, upf: f64) -> f64 {
    let d = match side {
        Side::South => p.x - frame.min.x,
        Side::North => frame.max.x - p.x,
        Side::East => p.y - frame.min.y,
        Side::West => frame.max.y - p.y,
    };
    d / upf
}

/// A roof's parapet, edge by edge: the top each edge's facade marks (the narrowest stretch an
/// elevation marks over it, else its facade's whole-facade top, the lowest when it gives several
/// with no stretch); an edge nothing marks takes its neighbour's along the outline, marked as a
/// default, and with no edge marked the roof's own height stands all round. A roof whose height
/// is documented on its own (a roof-plan note, a value put in by hand) keeps it all round, as the
/// readers report the elevations' disagreement.
fn parapet_pieces(r: &Roof, poly: &[Vec2], sp: &BuildingSpec, frame: Bounds2, upf: f64) -> Vec<ParapetPiece> {
    let Some(own) = r.parapet_ft.or_else(|| sp.exterior.level_parapet(&r.level)) else { return Vec::new() };
    let own_read = r.parapet_ft.is_none() || !ValueStatus::is_default(&r.parapet_status);
    let own_basis = match r.parapet_from.as_deref() {
        Some(FROM_ROOF_PLAN) => "the roof plan's parapet note",
        Some(FROM_DEFAULT) => "no drawing gives the parapet's height: 3'-0\" assumed",
        _ => "the elevations' top of parapet",
    };
    let documented = r.parapet_ft.is_some() && own_read && r.parapet_from.as_deref() != Some(FROM_ELEVATION);
    // Several tops marked with no facade: where each stands is not known; the lowest stands all
    // round, as a default naming the others.
    let mut general: Vec<f64> = sp.exterior.level_parapets(&r.level).filter(|p| p.facade.is_none()).map(|p| p.height_ft).collect();
    general.sort_by(f64::total_cmp);
    general.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
    let several = general.len() > 1 && !documented;
    let own_read = own_read && !several;
    let others = general.iter().filter(|h| (**h - own).abs() > 1e-6).map(|h| cadaddy_walk3d::feet(*h)).collect::<Vec<_>>().join(", ");
    let own_basis = if several {
        format!("the drawings mark several tops of parapet but not on which facade: {} taken all round, also {others}", cadaddy_walk3d::feet(own))
    } else {
        own_basis.to_string()
    };
    let marks: Vec<&LevelParapet> =
        if documented { Vec::new() } else { sp.exterior.level_parapets(&r.level).filter(|p| p.facade.is_some()).collect() };
    let ccw = cadaddy_geom::shoelace(poly) > 0.0;
    let mut pieces: Vec<(ParapetPiece, bool)> = Vec::new();
    for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let len = a.dist(*b);
        if len <= 1e-9 || pieces.len() >= MAX_PARAPET_PIECES {
            continue;
        }
        let u = (*b - *a) * (1.0 / len);
        let outward = if ccw { Vec2::new(u.y, -u.x) } else { Vec2::new(-u.y, u.x) };
        let side = facade_of(outward);
        let (sa, sb) = (along(side, &frame, *a, upf), along(side, &frame, *b, upf));
        let on: Vec<&&LevelParapet> = marks.iter().filter(|m| m.facade == Some(side)).collect();
        // Cut the edge where a marked stretch starts or ends.
        let (lo, hi) = (sa.min(sb), sa.max(sb));
        let mut cuts: Vec<f64> = on.iter().flat_map(|m| [m.start_ft, m.end_ft]).flatten().filter(|c| *c > lo + 1e-6 && *c < hi - 1e-6).collect();
        cuts.push(lo);
        cuts.push(hi);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
        if sa > sb {
            cuts.reverse();
        }
        for w in cuts.windows(2) {
            let (Some(&c0), Some(&c1)) = (w.first(), w.get(1)) else { continue };
            let at = |c: f64| if (sb - sa).abs() > 1e-12 { *a + (*b - *a) * ((c - sa) / (sb - sa)) } else { *a };
            let mid = (c0 + c1) / 2.0;
            let stretch = on
                .iter()
                .filter_map(|m| {
                    m.start_ft.zip(m.end_ft).filter(|(s0, s1)| *s0 <= mid + 1e-6 && mid <= *s1 + 1e-6).map(|(s0, s1)| (s1 - s0, m.height_ft))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
            let whole: Vec<f64> = on.iter().filter(|m| m.start_ft.is_none() || m.end_ft.is_none()).map(|m| m.height_ft).collect();
            let fname = side.name().to_ascii_lowercase();
            let (height, read, basis, marked) = match (stretch, whole.iter().copied().reduce(f64::min)) {
                (Some((_, h)), _) => (h, true, format!("the {fname} elevation's top of parapet over this stretch"), true),
                (None, Some(h)) if whole.iter().all(|w| (w - h).abs() < 1e-6) => (h, true, format!("the {fname} elevation's top of parapet"), true),
                (None, Some(h)) => (
                    h,
                    false,
                    format!("the {fname} elevation marks several tops of parapet but not where: the lowest taken, also {}", {
                        let mut o: Vec<String> = whole.iter().filter(|w| (*w - h).abs() > 1e-6).map(|w| cadaddy_walk3d::feet(*w)).collect();
                        o.dedup();
                        o.join(", ")
                    }),
                    true,
                ),
                (None, None) => (own, own_read, own_basis.clone(), false),
            };
            let piece =
                ParapetPiece { a: at(c0), b: at(c1), facade: Some(side), from_ft: c0.min(c1), to_ft: c0.max(c1), height_ft: height, read, basis };
            pieces.push((piece, marked));
        }
    }
    // An edge no elevation marks, on a roof some edges of which one does: its neighbour's top
    // along the outline (the one before it, else after), marked as a default.
    if pieces.iter().any(|(_, m)| *m) && pieces.iter().any(|(_, m)| !*m) {
        let n = pieces.len();
        let marked: Vec<Option<f64>> = pieces.iter().map(|(p, m)| m.then_some(p.height_ft)).collect();
        for i in 0..n {
            if marked.get(i).copied().flatten().is_some() {
                continue;
            }
            let before = (1..n).find_map(|k| marked.get((i + n - k) % n).copied().flatten());
            let after = (1..n).find_map(|k| marked.get((i + k) % n).copied().flatten());
            if let (Some(h), Some((p, _))) = (before.or(after), pieces.get_mut(i)) {
                p.height_ft = h;
                p.read = false;
                p.basis = format!(
                    "no elevation marks this {} edge's top of parapet: its neighbour's {} taken",
                    p.facade.map_or("", |f| f.name()).to_ascii_lowercase(),
                    cadaddy_walk3d::feet(h)
                );
            }
        }
    }
    pieces.into_iter().map(|(p, _)| p).collect()
}

/// The build part of a framed roof's outside walls carried up round its framing (no parapet).
pub(crate) const ROOF_WALL: &str = "roof-wall";

/// The trade-practice rule a sloped roof's deck follows (`tradepractice.json`).
pub(crate) const DECK_RULE: &str = "A-ROOF-SLOPED-DECK";

/// A box `t` wide along `a`–`b` from `z0` up to `top` at each of its corners: its top follows a
/// sloped deck along it and across it (a truss's top chord, a roof wall under the deck). Nothing
/// when it has no height anywhere.
/// Windows looked at for the outside walls carried up, at most.
const MAX_BAND_WINDOWS: usize = 4_000;

/// The windows built in `d` ([`super::wallgen::made_as`] `window`): each body's footprint, its
/// lowest and its highest point.
fn windows_built(d: &Drawing) -> Vec<(Bounds2, f64, f64)> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= MAX_BAND_WINDOWS {
            break;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        if super::wallgen::made_as(e).as_deref() != Some("window") || m.vertices.is_empty() {
            continue;
        }
        let fp = Bounds2::from_points(m.vertices.iter().map(|v| v.xy()));
        let (lo, hi) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.z), hi.max(v.z)));
        if !fp.is_empty() && lo.is_finite() && hi.is_finite() {
            out.push((fp, lo, hi));
        }
    }
    out
}

/// [`add_box_under`] on `a`–`b`, leaving the openings of the windows (`windows`: footprint, sill,
/// head) that rise over `z0` through it: over each one's stretch of it, only under its sill and
/// over its head.
fn add_band_under(m: &mut Mesh, a: Vec2, b: Vec2, t: f64, z0: f64, top: &dyn Fn(Vec2) -> f64, windows: &[(Bounds2, f64, f64)]) {
    let len = a.dist(b);
    if !(len > 1e-9 && t > 1e-9) {
        return;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp();
    let tol = 1e-6 * len.max(1.0);
    // Each window's stretch of the line (its footprint within the band's thickness of it, and
    // its own), with its sill and head.
    let mut cuts: Vec<(f64, f64, f64, f64)> = windows
        .iter()
        .filter(|(_, _, head)| *head > z0 + tol)
        .filter_map(|(fp, sill, head)| {
            let corners = [fp.min, Vec2::new(fp.max.x, fp.min.y), fp.max, Vec2::new(fp.min.x, fp.max.y)];
            let (s0, s1) = corners.iter().map(|c| (*c - a).dot(u)).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
            let (o0, o1) = corners.iter().map(|c| (*c - a).dot(n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
            let (s0, s1) = (s0.max(0.0), s1.min(len));
            (s1 - s0 > tol && o0 <= t && o1 >= -t).then_some((s0, s1, *sill, *head))
        })
        .collect();
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    let at = |s: f64| a + u * s;
    let mut pos = 0.0;
    for (s0, s1, sill, head) in cuts {
        let s0 = s0.max(pos);
        if s1 <= s0 + tol {
            continue;
        }
        if s0 > pos + tol {
            add_box_under(m, at(pos), at(s0), t, z0, top);
        }
        if sill > z0 + tol {
            add_box_under(m, at(s0), at(s1), t, z0, &|p| top(p).min(sill));
        }
        add_box_under(m, at(s0), at(s1), t, head.max(z0), top);
        pos = s1;
    }
    if len > pos + tol {
        add_box_under(m, at(pos), b, t, z0, top);
    }
}

fn add_box_under(m: &mut Mesh, a: Vec2, b: Vec2, t: f64, z0: f64, top: &dyn Fn(Vec2) -> f64) {
    let len = a.dist(b);
    if !(len > 1e-9 && t > 1e-9 && z0.is_finite()) {
        return;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp() * (t / 2.0);
    let corners = [a - n, b - n, b + n, a + n];
    let tops = corners.map(|p| {
        let z = top(p);
        if z.is_finite() { z.max(z0) } else { z0 }
    });
    if tops.iter().all(|z| *z <= z0 + 1e-9) {
        return;
    }
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.extend(corners.iter().map(|p| Vec3::new(p.x, p.y, z0)));
    m.vertices.extend(corners.iter().zip(tops).map(|(p, z)| Vec3::new(p.x, p.y, z)));
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}
/// The tag key of where a roof framing member drawn on a truss layout is drawn (its document,
/// page, label and design).
pub(crate) const DRAWN_ON: &str = "drawn_on";
/// The build part of a roof framing member.
pub(crate) const ROOF_MEMBER: &str = "roof-framing";

/// A roof being framed: its level and name, outline, bearing height and the members' depth
/// (drawing units), and its rise over the plan.
struct FrameJob<'a> {
    level: &'a str,
    roof: &'a str,
    z0: f64,
    depth: f64,
    upf: f64,
    rise: &'a dyn Fn(Vec2) -> f64,
    /// The roof's outline and whether a parapet stands round it: a mono truss with no slope
    /// under it to follow stands its high end against the parapet (a kicker), else at its inner
    /// end (a lean-to on a taller wall) (Q6917).
    outline: &'a [Vec2],
    parapet: bool,
}

/// The basis a framed roof's piece carries: what the notes gave (their sheet and words) and what
/// the rule put in.
fn rule_basis(rule: &FramingRule, f: &RoofFraming, what: &str) -> String {
    let given = |s: &Option<ValueStatus>| !ValueStatus::is_default(s);
    let mut read = Vec::new();
    if given(&f.spacing_status) {
        read.push(format!("{}\" o.c.", f.spacing_in));
    }
    if given(&f.depth_status) {
        read.push(format!("{}\" deep", f.depth_in));
    }
    if f.deck_status == Some(ValueStatus::Read) {
        read.push(format!("{}\" deck", deck_in(f)));
    }
    let from = if f.source.is_empty() { String::new() } else { format!("; read: {} ({})", read.join(", "), f.source) };
    format!("{FRAMING_RULE}: {what}{from}; {}", rule.basis.trim_start_matches(&format!("{FRAMING_RULE}: ")))
}

/// A member a framed roof is framed with: its ends (plan units), the truss the layout draws for it
/// (none: the spacing rule's), and what it bears on.
struct Member {
    a: Vec2,
    b: Vec2,
    truss: Option<super::trusslayout::LaidTruss>,
    bears: Option<String>,
}

/// The members a framed roof is framed with (Q6690). Where the roof level's framing has a truss
/// layout: the trusses it draws, laid onto the roof by its grid bubbles (the roof plan's grid
/// lines, else the storey's under it moved onto the roof plan; else by the trusses' extent
/// against the roofs' outline), and the layout checked (per label the trusses placed against the
/// design quantity, each end on a bearing) into `report`. Else (or when the layout lays nothing
/// here) the spacing rule's members across the roof's short way, each cut into its spans between
/// the bearing lines of the walls under the roof, never one piece across the roof's box.
#[allow(clippy::too_many_arguments)]
fn roof_members(
    d: &Drawing,
    sp: &BuildingSpec,
    ext: &Exterior,
    r: &Roof,
    poly: &[Vec2],
    f: &RoofFraming,
    rule: &FramingRule,
    upf: f64,
    report: &mut Vec<Value>,
    notes: &mut Vec<String>,
) -> Vec<Member> {
    let elevation = sp.level(&r.level).map_or(0.0, |l| l.elevation_ft);
    // The storey under the roof, and the move that puts its plan under the roof's (as the stack
    // centres a roof over the walls under it).
    let under = top_walls(d, sp, elevation).map(|(l, w)| {
        let rb = Bounds2::from_points(poly.iter().copied());
        let shift = if rb.is_empty() || w.is_empty() { Vec2::ZERO } else { rb.center() - w.center() };
        (l.name.clone(), shift)
    });
    if let Some(layout) = &f.layout {
        // The level's roofs together: the layout draws the whole roof.
        let all: Vec<Vec2> = ext
            .roofs
            .iter()
            .filter(|x| x.level.eq_ignore_ascii_case(&r.level))
            .flat_map(|x| x.outline.iter().map(|p| Vec2::new(p[0], p[1])))
            .collect();
        let hull = Bounds2::from_points(all.iter().copied());
        let outline: Vec<Vec2> = if hull.is_empty() {
            poly.to_vec()
        } else {
            vec![hull.min, Vec2::new(hull.max.x, hull.min.y), hull.max, Vec2::new(hull.min.x, hull.max.y)]
        };
        let mut grids = super::grids::level_grid_lines(d, sp, &r.level);
        let mut grids_from = r.level.clone();
        if grids.len() < 3
            && let Some((storey, shift)) = &under
        {
            grids = super::grids::level_grid_lines(d, sp, storey).into_iter().map(|(l, a, b)| (l, a + *shift, b + *shift)).collect();
            grids_from = storey.clone();
        }
        let laid = super::trusslayout::lay(layout, &grids, &outline, upf);
        let several = ext.roofs.iter().filter(|x| x.level.eq_ignore_ascii_case(&r.level)).count() > 1;
        let mine: Vec<super::trusslayout::LaidTruss> =
            laid.trusses.iter().filter(|t| !several || cadaddy_geom::point_in_polygon(poly, (t.a + t.b) * 0.5)).cloned().collect();
        if !mine.is_empty() {
            // The bearing lines under the trusses: the walls across their main direction.
            let dir = mine.iter().fold(Vec2::ZERO, |s, t| {
                let v = t.b - t.a;
                if v.x.abs() >= v.y.abs() { s + Vec2::new(v.x.abs(), 0.0) } else { s + Vec2::new(0.0, v.y.abs()) }
            });
            let bearings =
                under.as_ref().map(|(storey, shift)| super::tradeatoms::roof_spans(d, sp, storey, *shift, poly, dir, &[], upf).1).unwrap_or_default();
            let mut check = super::trusslayout::check(
                layout,
                &super::trusslayout::Laid { trusses: mine.clone(), pages: laid.pages.clone() },
                poly,
                &bearings,
                upf,
            );
            check["roof"] = json!(r.name);
            check[key::LEVEL] = json!(r.level);
            check["grids_from"] = json!(if grids.is_empty() { String::new() } else { grids_from });
            notes.push(format!(
                "{}: {} trusses as the truss layout {} draws them ({} designs; quantities off: {}; truss ends on no bearing: {}).",
                r.level,
                mine.len(),
                layout.doc.chars().take(80).collect::<String>(),
                layout.designs.len(),
                check["qty_off"].as_array().map_or(0, Vec::len),
                check["ends_off_bearing"]
            ));
            report.push(check);
            return mine.into_iter().map(|t| Member { a: t.a, b: t.b, bears: None, truss: Some(t) }).collect();
        }
        notes.push(format!(
            "{}: the truss layout {} lays no truss on roof {} ({}); its members are laid by the spacing rule.",
            r.level,
            layout.doc.chars().take(80).collect::<String>(),
            r.name,
            laid.pages.iter().filter_map(|p| p["laid"].as_str()).collect::<Vec<_>>().join("; ")
        ));
    }
    let spacing = f.spacing_in / 12.0 * upf;
    let lines = members(poly, spacing, rule.min_span_ft * upf);
    let Some((storey, shift)) = &under else { return lines.into_iter().map(|(a, b)| Member { a, b, truss: None, bears: None }).collect() };
    let dir = lines.first().map_or(Vec2::new(0.0, 1.0), |(a, b)| *b - *a);
    let (spans, _) = super::tradeatoms::roof_spans(d, sp, storey, *shift, poly, dir, &lines, upf);
    spans.into_iter().filter(|(a, b, _)| a.dist(*b) >= rule.min_span_ft * upf).map(|(a, b, bears)| Member { a, b, truss: None, bears }).collect()
}

/// A laid truss's profile when its type is a sloped one (mono, common, ... by the rule's
/// profiles; a flat, girder or untyped truss is its envelope: none), and how its values were
/// taken. Its overall height is its design's, else the deck's underside over it where the roof
/// slopes along it, else the framing's depth; its heel its design's, else from its pitch, else
/// the rule's; a mono's high end the end the deck rises to, else against the parapet (a kicker),
/// else its inner end; its chords and webs its design's lumber, else the rule's.
fn profile_of(
    tr: &super::trusslayout::LaidTruss,
    a: Vec2,
    b: Vec2,
    j: &FrameJob,
    r: &super::trussbody::TrussRule,
) -> Option<(super::trussbody::Profile, String)> {
    use super::trussbody::Shape;
    let shape = r.shape_of(&tr.kind);
    if shape == Shape::Parallel {
        return None;
    }
    let inch = j.upf / 12.0;
    let span = a.dist(b);
    let deck = |q: Vec2| j.depth + (j.rise)(q);
    let (da, db) = (deck(a), deck(b));
    let sloped = (da - db).abs() > inch;
    let mut how = Vec::new();
    let top = match tr.height_in {
        Some(h) => {
            how.push(format!("overall height {}\" (design)", super::tradeatoms::num_text(h)));
            h * inch
        }
        None if sloped => {
            how.push("overall height up to the deck's underside (no design height)".to_string());
            match shape {
                Shape::Mono => da.max(db),
                _ => deck((a + b) * 0.5).max(da.max(db)),
            }
        }
        None => {
            how.push(format!("overall height the framing's depth {}\" (no design height)", super::tradeatoms::num_text(j.depth / inch)));
            j.depth
        }
    };
    let high_at_b = match shape {
        Shape::Mono if sloped => {
            how.push("high end where the deck rises".to_string());
            db > da
        }
        Shape::Mono => {
            // The end nearer the roof's edge.
            let edge = |q: Vec2| {
                j.outline
                    .iter()
                    .zip(j.outline.iter().cycle().skip(1))
                    .map(|(p0, p1)| {
                        let v = *p1 - *p0;
                        let l2 = v.x * v.x + v.y * v.y;
                        let t = if l2 > 1e-18 { (((q.x - p0.x) * v.x + (q.y - p0.y) * v.y) / l2).clamp(0.0, 1.0) } else { 0.0 };
                        q.dist(*p0 + v * t)
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            let b_outer = edge(b) < edge(a);
            if j.parapet {
                how.push("high end against the parapet (a kicker: no slope under it to follow)".to_string());
                b_outer
            } else {
                how.push("high end at its inner end (a lean-to: no slope under it, no parapet)".to_string());
                !b_outer
            }
        }
        _ => true,
    };
    let rise_run_heel = match (tr.heel_in, tr.pitch_in12) {
        (Some(h), _) => {
            how.push(format!("heel {}\" (design)", super::tradeatoms::num_text(h)));
            Some(h * inch)
        }
        (None, Some(p)) => super::trussbody::heel_from_pitch(shape, top, p, span)
            .inspect(|_| how.push(format!("heel from its pitch {}/12 (design)", super::tradeatoms::num_text(p)))),
        _ => None,
    };
    let heel = rise_run_heel.unwrap_or_else(|| {
        how.push(format!("heel {}\" ({})", super::tradeatoms::num_text(r.heel_in), super::trussbody::RULE));
        r.heel_in * inch
    });
    let depth_of = |nominal: &str, d: f64| super::elementadd::lumber_size(&nominal.to_ascii_lowercase()).map_or(d, |s| s[1]) * inch;
    let [tc, bc, web] = &tr.lumber;
    let p = super::trussbody::Profile {
        shape,
        top,
        heel: heel.min(top),
        high_at_b,
        width: r.ply_in * inch * f64::from(tr.ply.max(1)),
        top_chord: depth_of(tc, r.chord_in),
        bottom_chord: depth_of(bc, r.chord_in),
        web: depth_of(web, r.web_in),
        panel: r.panel_ft * j.upf,
    };
    Some((p, format!("{}: {}", shape.name(), how.join("; "))))
}

/// A framed roof's members, each an element bearing at the level's elevation: how many were built.
/// A truss the layout draws is as drawn (its label, type and plies; its design's height when
/// given); the spacing rule's are derived or inferred as the notes gave their values.
fn frame_roof(d: &mut Drawing, j: &FrameJob, f: &RoofFraming, rule: &FramingRule, members: &[Member]) -> usize {
    if d.layer("3D-Framing").is_none() {
        d.layers.push(cadaddy_doc::Layer { name: "3D-Framing".into(), color: cadaddy_doc::color::Color::Index(42), ..cadaddy_doc::Layer::default() });
    }
    let chord = rule.chord_in / 12.0 * j.upf;
    let truss_rule = super::trussbody::rule();
    // Every value a note gave: derived from it; else the rule's usual: inferred.
    let all_read = !ValueStatus::is_default(&f.spacing_status) && !ValueStatus::is_default(&f.depth_status);
    let made = if all_read { cadaddy_walk3d::Made::Derived } else { cadaddy_walk3d::Made::Inferred };
    let basis = rule_basis(rule, f, &format!("{} across the roof's short way", f.member));
    let mut n = 0usize;
    for (i, m) in members.iter().take(MAX_MEMBERS * 4).enumerate() {
        let (a, b) = (m.a, m.b);
        let mut mesh = super::wallgen::empty_mesh();
        let t = |code: i32, v: String| RawTag { code, value: v };
        let mut x = vec![
            t(1001, super::wallgen::APP.into()),
            t(1000, ROOF_MEMBER.into()),
            t(1000, j.level.chars().take(255).collect()),
            t(1000, Handle(0).hex()),
        ];
        match &m.truss {
            Some(tr) => {
                // As deep as its design says (else the framing's), as wide as its plies.
                let depth = tr.height_in.map_or(j.depth, |h| h / 12.0 * j.upf);
                let extra = depth - j.depth;
                let shaped = profile_of(tr, a, b, j, &truss_rule);
                match &shaped {
                    // A mono, common or other sloped type (Q6917): its chords and webs along its
                    // profile, under the deck it carries; never the box of its envelope.
                    Some((p, _)) => {
                        let deck = |q: Vec2| j.z0 + j.depth + (j.rise)(q);
                        super::trussbody::add(&mut mesh, a, b, j.z0, p, Some(&deck));
                    }
                    None => add_box_under(&mut mesh, a, b, chord * f64::from(tr.ply), j.z0, &|p: Vec2| j.z0 + j.depth + extra + (j.rise)(p)),
                }
                let label: String = tr.label.chars().take(24).collect();
                x.push(t(1000, format!("{} {} {}", j.roof, label, i + 1).chars().take(240).collect()));
                x.push(t(1000, "kind:truss".into()));
                x.push(t(1000, format!("mark:{label}")));
                if !tr.kind.is_empty() {
                    x.push(t(1000, format!("truss_type:{}", tr.kind)));
                }
                x.push(t(1000, format!("ply:{}", tr.ply)));
                x.push(t(1000, format!("lf:{}", (a.dist(b) / j.upf * 100.0).round() / 100.0)));
                x.push(t(1000, format!("depth_in:{}", (depth / j.upf * 12.0 * 100.0).round() / 100.0)));
                // What its design says it needs at its bearings (Q6754): the stud pack under it.
                if let Some(v) = tr.bearing_in {
                    x.push(t(1000, format!("bearing_in:{}", (v * 100.0).round() / 100.0)));
                }
                if let Some(v) = tr.reaction_lb {
                    x.push(t(1000, format!("reaction_lb:{}", v.round())));
                }
                if let Some((p, how)) = &shaped {
                    x.push(t(1000, format!("profile:{}", p.shape.name())));
                    x.push(t(1000, format!("heel_in:{}", (p.heel / j.upf * 12.0 * 100.0).round() / 100.0)));
                    x.push(t(1000, format!("profile_basis:{}", how.chars().take(400).collect::<String>())));
                }
                // Drawn (on the truss layout): where, kept beside the mark.
                x.extend(super::provenance::tags(cadaddy_walk3d::Made::Drawn, ""));
                x.push(t(1000, format!("{DRAWN_ON}:{}", tr.basis.chars().take(400).collect::<String>())));
            }
            None => {
                add_box_under(&mut mesh, a, b, chord, j.z0, &|p: Vec2| j.z0 + j.depth + (j.rise)(p));
                x.push(t(1000, format!("{} {} {}", j.roof, f.member, i + 1).chars().take(240).collect()));
                x.push(t(1000, format!("kind:{}", f.member)));
                x.push(t(1000, format!("lf:{}", (a.dist(b) / j.upf * 100.0).round() / 100.0)));
                x.push(t(1000, format!("depth_in:{}", f.depth_in)));
                x.push(t(1000, format!("spacing_in:{}", f.spacing_in)));
                let basis = match &m.bears {
                    Some(on) => rule_basis(
                        rule,
                        f,
                        &format!(
                            "{} across the roof's short way, spanning between its bearings ({})",
                            f.member,
                            on.chars().take(120).collect::<String>()
                        ),
                    ),
                    None => basis.clone(),
                };
                x.extend(super::provenance::tags(made, &basis));
            }
        }
        if !mesh.faces.is_empty()
            && d.add(&Space::Model, Common { layer: "3D-Framing".into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(mesh)).is_ok()
        {
            n += 1;
        }
    }
    n
}

/// The spec's exterior with the roofs of roof levels it has none for: read off the level's
/// roof plan ([`read_plan`]), else one over each piece of the storey under it's floor plate
/// ([`plate_roofs`]: each building on the plan, pitched as its sheet notes), moved onto the roof
/// plan's sheet (so stacking puts it over them); then a low roof over every part of a storey no
/// storey above and no roof covers ([`low_roofs`], Q6772). What was done, as notes.
fn with_plan_roofs(d: &Drawing, sp: &BuildingSpec) -> PlanRoofs {
    let upf = units(sp);
    let mut ext = sp.exterior.clone();
    let mut notes = Vec::new();
    let mut corrections = Vec::new();
    let mut made: Vec<MadeRoof> = Vec::new();
    let over = over_rule();
    let rect = |r: [f64; 4]| Bounds2::new(Vec2::new(r[0].min(r[2]), r[1].min(r[3])), Vec2::new(r[0].max(r[2]), r[1].max(r[3])));
    for level in sp.levels.iter().filter(|l| l.sheet.is_none() && super::wallgen::roof_level(&sp.levels, &l.name)).take(100) {
        if ext.roofs.iter().any(|r| r.level.eq_ignore_ascii_case(&level.name)) {
            continue;
        }
        // A roof level whose region is a storey's plan (it borrowed it, having no plan of its
        // own) has no roof plan to read: that plan's rooms and fixtures are no roof's.
        let borrowed = level.region.is_some()
            && sp
                .levels
                .iter()
                .any(|l| !l.name.eq_ignore_ascii_case(&level.name) && !super::wallgen::roof_level(&sp.levels, &l.name) && l.region == level.region);
        if let Some(read) = level.region.filter(|_| !borrowed).and_then(|r| read_plan(d, sp, &rect(r), &level.name)) {
            let sq_ft: f64 = read
                .roofs
                .iter()
                .map(|r| cadaddy_geom::shoelace(&r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>()).abs())
                .sum::<f64>()
                / (upf * upf);
            notes.push(format!(
                "{}: roof read from its plan: {} sq ft{}, {} drain(s), {} curb(s) and unit(s).",
                level.name,
                sq_ft.round(),
                read.roofs.iter().find_map(|r| r.parapet_ft).map_or(String::new(), |p| format!(", parapet {}", cadaddy_walk3d::feet(p))),
                read.drains.len(),
                read.equipment.len()
            ));
            ext.roofs.extend(read.roofs);
            ext.crickets.extend(read.crickets);
            ext.equipment.extend(read.equipment);
            ext.drains.extend(read.drains);
            continue;
        }
        let Some((under, bb)) = top_walls(d, sp, level.elevation_ft) else {
            notes.push(format!("{}: no roof outline on its plan and no walls under it, so no roof is built.", level.name));
            continue;
        };
        // Where the roof plan draws the building: its outline laid on the walls' (Q6940), else as
        // far from the roof plan's corner as the walls are from their plan's.
        let corner = match (level.region, under.region) {
            (Some(a), Some(b)) => rect(a).min - rect(b).min,
            _ => Vec2::ZERO,
        };
        let shift = match super::roofstack::roof_on_storey(d, sp, &level.name, &under.name, Some(-corner)) {
            Some(f) => {
                notes.push(roof_fit_note(&level.name, &under.name, &f, "its plan's corner"));
                -f.off
            }
            None => corner,
        };
        let (lo, hi) = (bb.min + shift, bb.max + shift);
        // Over each piece of the storey's floor plate as its slab has it (each building on the
        // plan; a stepped building's roof steps with it: B7-007), else the walls' bounding
        // rectangle; pitched as the sheet's notes give (a roof plan sharing the floor plan's
        // sheet), else flat.
        let pitch = level.region.and_then(|r| sheet_pitch(d, sp, &rect(r)));
        let mut pieces = plate_roofs(d, &under.name, &level.name, pitch.as_ref().map(|p| p.0), &over, 1);
        let from_plate = !pieces.is_empty();
        if pieces.is_empty() {
            pieces.push(Roof {
                name: "Roof 1".into(),
                level: level.name.clone(),
                outline: vec![
                    [lo.x - shift.x, lo.y - shift.y],
                    [hi.x - shift.x, lo.y - shift.y],
                    [hi.x - shift.x, hi.y - shift.y],
                    [lo.x - shift.x, hi.y - shift.y],
                ],
                slope: None,
                parapet_ft: None,
                parapet_status: None,
                parapet_from: None,
                assembly: None,
            });
        }
        let pitched = pieces.iter().any(|r| r.slope.is_some());
        let what = format!(
            "no roof plan read for {}: over {}'s {}{}",
            level.name,
            under.name,
            if from_plate { "floor plate" } else { "walls" },
            match (&pitch, pitched) {
                (Some((p, t)), true) => format!(", a gable at the {:.2}:12 the sheet notes ({t}), overhanging {} ft", p * 12.0, over.overhang_ft),
                (Some((p, t)), false) => format!(", flat (the sheet's {:.2}:12, {t}, is a flat roof's fall)", p * 12.0),
                (None, _) => ", flat (no pitch noted)".to_string(),
            }
        );
        let basis = super::provenance::rule(OVER_RULE).basis_for(&what);
        let count = pieces.len();
        for mut r in pieces {
            r.outline = r.outline.iter().map(|p| [p[0] + shift.x, p[1] + shift.y]).collect();
            r.parapet_ft = sp.exterior.level_parapet(&level.name);
            r.parapet_status = r.parapet_ft.map(|_| ValueStatus::Read);
            r.parapet_from = r.parapet_ft.map(|_| FROM_ELEVATION.to_string());
            made.push((level.name.clone(), r.name.clone(), basis.clone()));
            ext.roofs.push(r);
        }
        notes.push(format!("{}: {what}; {count} roof(s), to review ({OVER_RULE}).", level.name));
    }
    // Every roof level's roofs, read or given, cover the storey under them.
    for level in sp.levels.iter().filter(|l| l.sheet.is_none() && super::wallgen::roof_level(&sp.levels, &l.name)).take(100) {
        let (mut mine, rest): (Vec<Roof>, Vec<Roof>) =
            std::mem::take(&mut ext.roofs).into_iter().partition(|r| r.level.eq_ignore_ascii_case(&level.name));
        if let Some((note, c)) = cover_storey(d, sp, &level.name, &mut mine) {
            notes.push(note);
            corrections.push(c);
        }
        ext.roofs = rest;
        ext.roofs.extend(mine);
    }
    // Every part of a storey no storey above and no roof covers: a low roof (Q6772).
    let (low, low_notes, low_made) = low_roofs(d, sp, &ext.roofs, &over);
    ext.roofs.extend(low);
    notes.extend(low_notes);
    made.extend(low_made);
    // Each roof plan's scuppers, hatches and hatched crickets (Q6731), unless the spec gives them:
    // on the roofs as built (the parapet a scupper goes through stands round them).
    for level in sp.levels.iter().filter(|l| l.sheet.is_none() && super::wallgen::roof_level(&sp.levels, &l.name)).take(100) {
        let Some(region) = level.region.map(rect) else { continue };
        let mine = |l: &str| l.eq_ignore_ascii_case(&level.name);
        if ext.scuppers.iter().any(|x| mine(&x.level)) || ext.hatches.iter().any(|x| mine(&x.level)) {
            continue;
        }
        let roofs: Vec<Vec<Vec2>> =
            ext.roofs.iter().filter(|r| mine(&r.level)).map(|r| r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect()).collect();
        let known: Vec<Cricket> = ext.crickets.iter().filter(|c| mine(&c.level)).cloned().collect();
        let items = roof_items(d, sp, &level.name, &region, &roofs, &known);
        notes.extend(items.notes.into_iter().take(20));
        ext.scuppers.extend(items.scuppers);
        ext.hatches.extend(items.hatches);
        ext.crickets.extend(items.crickets);
    }
    PlanRoofs { ext, notes, corrections, made }
}

/// [`with_plan_roofs`]'s result: the exterior with its roofs, what was done (notes), the
/// corrections for built roofs (by roof name), and the roofs made by [`OVER_RULE`].
struct PlanRoofs {
    ext: Exterior,
    notes: Vec<String>,
    corrections: Vec<(String, super::provenance::Correction)>,
    made: Vec<MadeRoof>,
}

/// A roof plan's drainage and access items ([`super::roofitems`]) for a level's roofs: read off
/// its plan region, its keynote list and legend off the whole sheet the plan is on.
fn roof_items(d: &Drawing, sp: &BuildingSpec, level: &str, region: &Bounds2, roofs: &[Vec<Vec2>], known: &[Cricket]) -> super::roofitems::Items {
    let plan = objects_in(d, region);
    let c = region.center();
    let sheet_rect = sp
        .sheets
        .iter()
        .filter_map(|s| s.rect)
        .map(|r| Bounds2::new(Vec2::new(r[0].min(r[2]), r[1].min(r[3])), Vec2::new(r[0].max(r[2]), r[1].max(r[3]))))
        .filter(|b| b.contains(c) && b.width() * b.height() >= region.width() * region.height())
        .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())));
    let sheet = match sheet_rect {
        Some(b) => objects_in(d, &b),
        None => plan.clone(),
    };
    super::roofitems::read(d, &super::roofitems::Plan { level, upf: units(sp), plan: &plan, sheet: &sheet, roofs, known })
}

/// The trade practice rule a roof short of its walls is corrected by.
pub(crate) const COVER_RULE: &str = "A-ROOF-COVERS-STOREY";
/// Most a roof plan's roofs may fall short of the storey under them, along its length or across
/// it, before the roof is built over the storey's whole floor plate, feet.
const ROOF_SHORT_FT: f64 = 3.0;

/// A roof plan's roofs that fall short of the storey under them (a roof area read off the plan,
/// not the roof's edge: the walls under it would stand open to the sky): the field roofs the whole
/// storey, so they become one roof over its floor plate (its slope and parapet the largest read
/// roof's), centred where the read roofs are. The note and the correction for the built roof
/// (`roof name`, the plan's extent kept as the design value), or none when they cover it.
fn cover_storey(d: &Drawing, sp: &BuildingSpec, level: &str, roofs: &mut Vec<Roof>) -> Option<(String, (String, super::provenance::Correction))> {
    let upf = units(sp);
    let elevation = sp.level(level)?.elevation_ft;
    let (under, _) = top_walls(d, sp, elevation)?;
    let plate = floor_plate(d, &under.name);
    let pb = Bounds2::from_points(plate.iter().copied());
    let rb = Bounds2::from_points(roofs.iter().flat_map(|r| r.outline.iter().map(|p| Vec2::new(p[0], p[1]))));
    if plate.len() < 3 || pb.is_empty() || rb.is_empty() {
        return None;
    }
    let short = (pb.width() - rb.width()).max(pb.height() - rb.height());
    if short <= ROOF_SHORT_FT * upf {
        return None;
    }
    let area = |r: &Roof| cadaddy_geom::shoelace(&r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>()).abs();
    let main = roofs.iter().max_by(|a, b| area(a).total_cmp(&area(b)))?.clone();
    // The plate where the roof plan draws the building: its outline laid on the walls' (Q6940: a
    // roof area read off part of the plan has its middle off the building's), else on the middle
    // of the roofs read.
    let middle = rb.center() - pb.center();
    let fit = super::roofstack::roof_on_storey(d, sp, level, &under.name, Some(-middle));
    let shift = fit.map_or(middle, |f| -f.off);
    let size = |b: &Bounds2| format!("{} x {}", cadaddy_walk3d::feet(b.width() / upf), cadaddy_walk3d::feet(b.height() / upf));
    let rule = super::provenance::rule(COVER_RULE);
    let reason = format!(
        "the roof plan's roof outline ({}, {} roof area(s)) falls {} short of {}'s floor plate ({}) under it; the roof is built over the whole storey",
        size(&rb),
        roofs.len(),
        cadaddy_walk3d::feet(short / upf),
        under.name,
        size(&pb)
    );
    let c = super::provenance::Correction {
        key: "outline".into(),
        design: size(&rb),
        corrected: size(&pb),
        reason: reason.clone(),
        rule: rule.id.clone(),
    };
    *roofs = vec![Roof { outline: plate.iter().map(|p| [p.x + shift.x, p.y + shift.y]).collect(), ..main.clone() }];
    let placed = fit.map_or(String::new(), |f| format!(" {}", roof_fit_note(level, &under.name, &f, "the middle of the roofs read")));
    Some((format!("{level}: {reason} ({}).{placed}", rule.id), (main.name, c)))
}

/// What a roof plan laid on its storey's walls by its outline says (Q6940): where the roof the
/// build makes over the storey goes on the roof plan, against the placement it replaced.
fn roof_fit_note(level: &str, storey: &str, f: &super::roofstack::RoofFit, instead: &str) -> String {
    format!(
        "{level}: the roof over {storey} stands where its roof plan draws the building: {storey}'s walls laid on the roof plan's lines ({:.0}% of their outline on them, {:.0} points over any placement 10 ft away; by {instead}, {:.0}%).",
        f.on * 100.0,
        f.margin * 100.0,
        f.was * 100.0
    )
}

/// The trade practice rule every storey is roofed by where no roof plan gives its roof (Q6772).
pub(crate) const OVER_RULE: &str = "A-ROOF-OVER-EVERY-STOREY";

/// [`OVER_RULE`]'s numbers (its rules data's, else these defaults).
struct OverRule {
    /// How far a pitched roof's eaves and rakes run past the walls, feet.
    overhang_ft: f64,
    /// The least pitch (rise per foot) built as a gable; a lower one is a flat roof's fall.
    min_gable_rise: f64,
    /// The smallest piece of a floor plate roofed, sq ft.
    min_sq_ft: f64,
    /// The narrowest strip of a storey left uncovered that is roofed, feet.
    min_width_ft: f64,
    /// A storey's height when the spec gives none, feet.
    storey_ft: f64,
}

fn over_rule() -> OverRule {
    let v = super::provenance::rule_data(OVER_RULE);
    let num = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(d);
    OverRule {
        overhang_ft: num("overhang_ft", 1.0).min(10.0),
        min_gable_rise: num("min_gable_rise_per_ft", 0.125).max(1e-3),
        min_sq_ft: num("min_sq_ft", 100.0),
        min_width_ft: num("min_width_ft", 6.0).min(100.0),
        storey_ft: num("storey_ft", 10.0).clamp(1.0, 100.0),
    }
}

/// Roofs made where no roof plan gives one, at most.
const MAX_MADE_ROOFS: usize = 32;

/// A roof made by [`OVER_RULE`]: its level, its name and its basis.
type MadeRoof = (String, String, String);

/// A storey's roofs where no roof plan gives them: one over each piece of its floor plate (each
/// building on the plan) of the rule's least area or more, biggest first, on `level` and named
/// from `first` on. A pitch the documents give (rise per foot, at least the rule's gable pitch)
/// makes each a gable along the piece's long way (two roofs falling each way from the ridge, the
/// usual choice; a hip or a shed is the alternative), its eaves and rakes overhanging the plate
/// by the rule's overhang; a lower pitch or none leaves it flat to the plate's edge. Sheet
/// coordinates of the storey's plan; empty when it has no floor built.
fn plate_roofs(d: &Drawing, storey: &str, level: &str, pitch: Option<f64>, rule: &OverRule, first: usize) -> Vec<Roof> {
    let upf = drawing_units(d);
    let gable = pitch.filter(|p| p.is_finite() && *p >= rule.min_gable_rise);
    // The storey's plate cells as [`floor_plate`] has them, in a grid wide enough round them for
    // the overhang.
    let Some((g0, on0)) = plate_grid(d, storey) else { return Vec::new() };
    let reach = if gable.is_some() { rule.overhang_ft * upf } else { 0.0 };
    let pad = (reach / g0.cell).ceil().max(0.0) as usize + usize::from(reach > 0.0);
    let (nx, ny) = (g0.nx + 2 * pad, g0.ny + 2 * pad);
    if nx.saturating_mul(ny) > 2 * MAX_PLATE_CELLS {
        return Vec::new();
    }
    let g = Grid { nx, ny, origin: g0.origin - Vec2::new(pad as f64 * g0.cell, pad as f64 * g0.cell), cell: g0.cell };
    let mut on = g.empty();
    for j in 0..g0.ny {
        for i in 0..g0.nx {
            if on0.get(j * g0.nx + i).copied().unwrap_or(false)
                && let Some(c) = on.get_mut((j + pad) * nx + i + pad)
            {
                *c = true;
            }
        }
    }
    let grow = (reach / g.cell).round().max(0.0) as usize;
    let cell_sf = (g.cell / upf) * (g.cell / upf);
    let mut out = Vec::new();
    let mut n = first;
    for piece in pieces(&on, g.nx, g.ny, MAX_MADE_ROOFS) {
        if (piece.len() as f64) * cell_sf < rule.min_sq_ft {
            continue;
        }
        let mut mask = g.empty();
        for k in &piece {
            if let Some(c) = mask.get_mut(*k) {
                *c = true;
            }
        }
        if grow > 0 {
            mask = morph(&mask, g.nx, g.ny, grow, true);
        }
        let flat = |outline: Vec<Vec2>, name: String, slope: Option<RoofSlope>| Roof {
            name,
            level: level.to_string(),
            outline: outline.iter().map(|p| [p.x, p.y]).collect(),
            slope,
            parapet_ft: None,
            parapet_status: None,
            parapet_from: None,
            assembly: None,
        };
        match gable {
            Some(rise) => {
                // The ridge along the long way, at the middle of the short way: the outline cut
                // there (not on a cell), so both sides rise as far to one ridge.
                let ring = g.ring(&mask);
                let b = Bounds2::from_points(ring.iter().copied());
                if ring.len() < 3 || b.is_empty() {
                    continue;
                }
                let along_x = b.width() >= b.height();
                let mid = if along_x { b.center().y } else { b.center().x };
                for (half, down) in [(0usize, if along_x { [0.0, -1.0] } else { [-1.0, 0.0] }), (1, if along_x { [0.0, 1.0] } else { [1.0, 0.0] })] {
                    let side = clip_half(&ring, !along_x, mid, half == 0);
                    if side.len() >= 3 && cadaddy_geom::shoelace(&side).abs() > 1e-9 {
                        let slope = RoofSlope { down, rise_per_ft: rise, direction_status: Some(ValueStatus::Default) };
                        out.push(flat(side, format!("Roof {n}{}", if half == 0 { "A" } else { "B" }), Some(slope)));
                    }
                }
            }
            None => {
                let ring = g.ring(&mask);
                if ring.len() >= 3 {
                    out.push(flat(ring, format!("Roof {n}"), None));
                }
            }
        }
        n += 1;
    }
    out
}

/// The part of `poly` on one side of an axis line: `x = m` when `on_x`, else `y = m`; the low side
/// (`low`: under `m`) or the high one (Sutherland–Hodgman; a cut through a notch leaves an edge
/// along the line, which the slab's ear clipping takes as a sliver of no area).
fn clip_half(poly: &[Vec2], on_x: bool, m: f64, low: bool) -> Vec<Vec2> {
    let v = |p: &Vec2| if on_x { p.x } else { p.y };
    let keep = |p: &Vec2| if low { v(p) <= m } else { v(p) >= m };
    let cut = |a: &Vec2, b: &Vec2| {
        let (va, vb) = (v(a), v(b));
        let t = if (vb - va).abs() > 1e-12 { ((m - va) / (vb - va)).clamp(0.0, 1.0) } else { 0.0 };
        *a + (*b - *a) * t
    };
    let mut out = Vec::new();
    for (k, b) in poly.iter().enumerate() {
        let a = if k == 0 { poly.last() } else { poly.get(k - 1) };
        let Some(a) = a else { continue };
        match (keep(a), keep(b)) {
            (true, true) => out.push(*b),
            (true, false) => out.push(cut(a, b)),
            (false, true) => {
                out.push(cut(a, b));
                out.push(*b);
            }
            (false, false) => {}
        }
    }
    out.dedup_by(|a, b| a.dist(*b) < 1e-9);
    out
}

/// The roof pitch the sheet holding `region` notes (rise per foot; a roof plan sharing the floor
/// plan's sheet, its `2 / 12 SLOPE`), the most often noted one, and its note. A ramp's slope is
/// no roof's.
fn sheet_pitch(d: &Drawing, sp: &BuildingSpec, region: &Bounds2) -> Option<(f64, String)> {
    let c = region.center();
    let sheet = sp
        .sheets
        .iter()
        .filter_map(|s| s.rect)
        .map(|r| Bounds2::new(Vec2::new(r[0].min(r[2]), r[1].min(r[3])), Vec2::new(r[0].max(r[2]), r[1].max(r[3]))))
        .filter(|b| b.contains(c) && b.width() * b.height() >= region.width() * region.height())
        .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .unwrap_or(*region);
    let ents = objects_in(d, &sheet);
    let mut seen: Vec<(f64, usize, String)> = Vec::new();
    for (_, t, _, _) in texts(&ents).iter().take(MAX_ROOF_ITEMS * 10) {
        if has_word(t, &["RAMP"]) {
            continue;
        }
        let Some(p) = pitch(t) else { continue };
        match seen.iter_mut().find(|s| (s.0 - p).abs() < 1e-6) {
            Some(s) => s.1 += 1,
            None => seen.push((p, 1, t.chars().take(80).collect())),
        }
    }
    seen.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0))).map(|(p, _, t)| (p, t))
}

/// Low roofs (Q6772): each part of a storey's floor plate that no storey above it and no roof
/// covers (the part of a floor past a mezzanine or an upper storey, a one-storey wing), at the
/// floor of the storey just above it (its floor is that part's roof's height), flat. Pieces under
/// the rule's least area or narrower than its least width are left (slab slivers two storeys'
/// registration leaves, not roofs). Each roof is in the plan of the level it is on (stacking
/// moves it with that level); the notes; the roofs made with their basis.
fn low_roofs(d: &Drawing, sp: &BuildingSpec, roofs: &[Roof], rule: &OverRule) -> (Vec<Roof>, Vec<String>, Vec<MadeRoof>) {
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    let upf = units(sp);
    let mut storeys: Vec<&cadaddy_walk3d::Level> =
        sp.levels.iter().filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(&sp.levels, &l.name)).take(100).collect();
    storeys.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    if storeys.len() < 2 {
        return out;
    }
    // Every storey's slabs and every roof where stacking puts them (the lowest storey's plan).
    let offsets = super::bspec::stack_offsets(d, sp);
    let off = |n: &str| offsets.iter().find(|(m, _)| m.eq_ignore_ascii_case(n)).map_or(Vec2::ZERO, |(_, o)| *o);
    let faces: Vec<Vec<Vec<Vec2>>> = storeys
        .iter()
        .map(|l| {
            let o = off(&l.name);
            slab_faces(d, &l.name).into_iter().map(|f| f.into_iter().map(|p| p + o).collect()).collect()
        })
        .collect();
    let poly = |r: &Roof| r.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<Vec2>>();
    let mut covers: Vec<Vec<Vec2>> = Vec::new();
    for r in roofs.iter().take(10_000) {
        let shift = if super::wallgen::roof_level(&sp.levels, &r.level) {
            // A roof level is centred over the walls of the storey under it, as stacking does.
            let Some(level) = sp.level(&r.level) else { continue };
            let Some((under, walls)) = top_walls(d, sp, level.elevation_ft) else { continue };
            let rb = Bounds2::from_points(roofs.iter().filter(|x| x.level.eq_ignore_ascii_case(&r.level)).flat_map(poly));
            if rb.is_empty() {
                continue;
            }
            walls.center() + off(&under.name) - rb.center()
        } else {
            off(&r.level)
        };
        covers.push(poly(r).into_iter().map(|p| p + shift).collect());
    }
    let all = Bounds2::from_points(faces.iter().flatten().flatten().copied().chain(covers.iter().flatten().copied()));
    let open_r = ((rule.min_width_ft / 2.0) / PLATE_CELL_FT).floor().max(0.0) as usize;
    let Some(g) = Grid::over(all, upf, open_r + PLATE_CLOSE_CELLS + 2) else { return out };
    let plates: Vec<Vec<bool>> = faces
        .iter()
        .map(|f| {
            let mut on = g.empty();
            g.fill(&mut on, f, Vec2::ZERO);
            plate_cells(&on, g.nx, g.ny)
        })
        .collect();
    let mut covered = g.empty();
    g.fill(&mut covered, &covers, Vec2::ZERO);
    let cell_sf = (g.cell / upf) * (g.cell / upf);
    // The opening's reach in this grid's cells (a coarser grid for a huge plan).
    let open_r = ((rule.min_width_ft / 2.0) * upf / g.cell).floor().max(0.0) as usize;
    let mut n = 1usize;
    for (k, storey) in storeys.iter().enumerate() {
        let (Some(plate), Some(above)) = (plates.get(k), storeys.get(k + 1)) else { continue };
        // A storey above with no floor built says nothing of what it covers: none is judged.
        if plates.iter().skip(k + 1).any(|p| !p.iter().any(|c| *c)) {
            continue;
        }
        let open: Vec<bool> = (0..plate.len())
            .map(|c| {
                plate.get(c).copied().unwrap_or(false)
                    && !covered.get(c).copied().unwrap_or(false)
                    && !plates.iter().skip(k + 1).any(|p| p.get(c).copied().unwrap_or(false))
            })
            .collect();
        let open = open_cells(&open, g.nx, g.ny, open_r);
        for piece in pieces(&open, g.nx, g.ny, MAX_MADE_ROOFS) {
            let sq_ft = piece.len() as f64 * cell_sf;
            if sq_ft < rule.min_sq_ft || out.0.len() >= MAX_MADE_ROOFS {
                continue;
            }
            let mut mask = g.empty();
            for c in &piece {
                if let Some(m) = mask.get_mut(*c) {
                    *m = true;
                }
                if let Some(m) = covered.get_mut(*c) {
                    *m = true;
                }
            }
            let ring = g.ring(&mask);
            if ring.len() < 3 {
                continue;
            }
            let back = off(&above.name);
            let name = format!("Low Roof {n}");
            n += 1;
            let what = format!(
                "{}'s floor past {} and every storey above it: {} sq ft with no storey or roof over it, roofed at {}'s floor",
                storey.name,
                above.name,
                sq_ft.round(),
                above.name
            );
            out.1.push(format!("{}: {name} over {what} ({OVER_RULE}).", above.name));
            out.2.push((above.name.clone(), name.clone(), super::provenance::rule(OVER_RULE).basis_for(&what)));
            out.0.push(Roof {
                name,
                level: above.name.clone(),
                outline: ring.iter().map(|p| [p.x - back.x, p.y - back.y]).collect(),
                slope: None,
                parapet_ft: None,
                parapet_status: None,
                parapet_from: None,
                assembly: None,
            });
        }
    }
    out
}

/// The roof elevation a levels stage's result read (feet, and where it came from): its lowest
/// roof level (`R`, `ROOF`) with an elevation.
pub(crate) fn roof_reading(levels: &Value) -> Option<(f64, String)> {
    levels
        .get("levels")
        .and_then(Value::as_array)?
        .iter()
        .take(cadaddy_walk3d::levels::MAX_NOTES)
        .filter_map(|l| {
            let name = l.get("name").and_then(Value::as_str)?.trim();
            let roof = name.eq_ignore_ascii_case("R") || cadaddy_walk3d::levels::canonical_level(name).is_some_and(|(_, k)| k == DatumKind::Roof);
            let e = l.get("elevation_ft").and_then(Value::as_f64).filter(|e| e.is_finite() && e.abs() <= 1e5)?;
            let source = l.get("source").and_then(Value::as_str).unwrap_or("the levels read");
            roof.then(|| (e, format!("level {name} ({source})")))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// A building of storeys with no roof level (a one-storey set whose roof plan shares the floor
/// plan's sheet, so no plan is the roof's): its roof level (Q6772), so it is roofed. At the roof
/// elevation the levels read (`read`) or a roof datum above the top storey, else the top storey's
/// height over it, marked a guess to confirm. It borrows the top storey's region (no plan of its
/// own). The note, or none when the spec has a roof level or no storey.
pub(crate) fn ensure_roof_level(sp: &mut BuildingSpec, read: Option<(f64, String)>) -> Option<String> {
    let is_roof = |n: &str| cadaddy_walk3d::levels::canonical_level(n).is_some_and(|(_, k)| k == DatumKind::Roof);
    if sp.levels.iter().any(|l| is_roof(&l.name)) {
        return None;
    }
    let top = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite())
        .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))?
        .clone();
    let rule = over_rule();
    let height = if top.height_ft.is_finite() && top.height_ft > 0.0 { top.height_ft } else { rule.storey_ft };
    let above = |e: f64| e.is_finite() && e > top.elevation_ft + 1.0 && e <= top.elevation_ft + 200.0;
    let datum = sp
        .datums
        .iter()
        .filter(|d| d.kind == DatumKind::Roof && above(d.elevation_ft))
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        .map(|d| (d.elevation_ft, format!("the {} datum", d.name)));
    let (elevation, from, guessed) = match read.filter(|r| above(r.0)).or(datum) {
        Some((e, from)) => (e, from, false),
        None => (top.elevation_ft + height, format!("{}'s height over it", top.name), true),
    };
    let name = "Roof".to_string();
    sp.levels.push(cadaddy_walk3d::Level {
        name: name.clone(),
        elevation_ft: elevation,
        height_ft: height,
        ceiling_ft: top.ceiling_ft,
        region: top.region,
        base: None,
        attr: None,
        sheet: None,
    });
    sp.levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    let why = format!(
        "no plan is the roof's (its roof plan shares another plan's sheet, or none is drawn): the roof level is made at {from} ({OVER_RULE})"
    );
    sp.guess.insert(format!("levels/{name}"), format!("{why}; confirm the roof from the sections and elevations"));
    Some(format!("{name}: {} roof level made, {}{why}", cadaddy_walk3d::feet(elevation), if guessed { "a guess; " } else { "" }))
}

/// The highest storey under `below_ft` with walls built (not a roof), and their plan extents.
fn top_walls<'a>(d: &Drawing, sp: &'a BuildingSpec, below_ft: f64) -> Option<(&'a cadaddy_walk3d::Level, Bounds2)> {
    let mut storeys: Vec<&cadaddy_walk3d::Level> =
        sp.levels.iter().filter(|l| l.elevation_ft < below_ft && !super::wallgen::roof_level(&sp.levels, &l.name)).collect();
    storeys.sort_by(|a, b| b.elevation_ft.total_cmp(&a.elevation_ft));
    storeys.into_iter().find_map(|l| Some(built_bounds(d, &l.name, &["wall"])).filter(|b| !b.is_empty()).map(|b| (l, b)))
}

/// Most floor slab faces looked at for a level's plate (hostile drawings).
const MAX_PLATE_RECTS: usize = 20_000;

/// The plan outline of `level`'s floor plate as its slab was built: the cells of a half-foot grid
/// its top faces cover, joined into their outline (an L building's is its L). Empty when the
/// level has no floor built.
fn floor_plate(d: &Drawing, level: &str) -> Vec<Vec2> {
    let Some((g, on)) = plate_grid(d, level) else { return Vec::new() };
    g.ring(&on)
}

/// Every top face of `level`'s floor slabs as built (sheet coordinates): triangles of a slab
/// ear-clipped, rectangles of one built from cells (a slab's faces are no rectangles in general,
/// and leaving them out left a strip of the top floor without a roof).
fn slab_faces(d: &Drawing, level: &str) -> Vec<Vec<Vec2>> {
    let mut faces: Vec<Vec<Vec2>> = Vec::new();
    for e in d.model.iter() {
        if super::wallgen::made_as(e).as_deref() != Some("floor") || !super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(level)) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let top = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        for f in &m.faces {
            let vs: Vec<Vec2> =
                f.v.iter().filter_map(|i| m.vertices.get(usize::try_from(*i).ok()?)).filter(|v| (v.z - top).abs() <= 1e-6).map(|v| v.xy()).collect();
            if vs.len() >= 3 && vs.len() == f.v.len() && cadaddy_geom::shoelace(&vs).abs() > 1e-9 {
                faces.push(vs);
            }
        }
        if faces.len() >= MAX_PLATE_RECTS {
            break;
        }
    }
    faces
}

/// The drawing's units per foot: its building spec's, else 12 (inches).
fn drawing_units(d: &Drawing) -> f64 {
    d.building_spec
        .as_ref()
        .and_then(|j| cadaddy_walk3d::BuildingSpec::from_json(j).ok())
        .map(|sp| sp.units_per_foot)
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(12.0)
}

/// A grid of square cells over a plan: `nx` × `ny` cells (rows of x) of side `cell` from
/// `origin` (sheet coordinates).
struct Grid {
    nx: usize,
    ny: usize,
    origin: Vec2,
    cell: f64,
}

impl Grid {
    /// A grid over `b` with `pad` empty cells round it, of [`PLATE_CELL_FT`] cells (coarser for
    /// a huge plan). None for an empty or unbounded plan.
    fn over(b: Bounds2, upf: f64, pad: usize) -> Option<Grid> {
        if b.is_empty() || !(b.min.x.is_finite() && b.min.y.is_finite() && b.max.x.is_finite() && b.max.y.is_finite()) {
            return None;
        }
        let pad = pad.min(64);
        let mut cell = PLATE_CELL_FT * upf;
        let count = |cell: f64| ((b.width() / cell).ceil().max(1.0) + 2.0 * pad as f64) * ((b.height() / cell).ceil().max(1.0) + 2.0 * pad as f64);
        for _ in 0..64 {
            if count(cell) <= MAX_PLATE_CELLS as f64 {
                break;
            }
            cell *= 2.0;
        }
        if !(cell.is_finite() && cell > 0.0) || count(cell) > MAX_PLATE_CELLS as f64 {
            return None;
        }
        let nx = (b.width() / cell).ceil().max(1.0) as usize + 2 * pad;
        let ny = (b.height() / cell).ceil().max(1.0) as usize + 2 * pad;
        Some(Grid { nx, ny, origin: b.min - Vec2::new(pad as f64 * cell, pad as f64 * cell), cell })
    }

    fn empty(&self) -> Vec<bool> {
        vec![false; self.nx * self.ny]
    }

    /// The cells whose centres lie in one of `faces` (moved by `shift`) set in `on`.
    fn fill(&self, on: &mut [bool], faces: &[Vec<Vec2>], shift: Vec2) {
        let (nx, ny, cell, o) = (self.nx, self.ny, self.cell, self.origin);
        for f in faces {
            let f: Vec<Vec2> = f.iter().map(|p| *p + shift).collect();
            let b = Bounds2::from_points(f.iter().copied());
            if b.is_empty() {
                continue;
            }
            let (i0, i1) = (((b.min.x - o.x) / cell).floor().max(0.0) as usize, (((b.max.x - o.x) / cell).ceil().max(0.0) as usize).min(nx));
            let (j0, j1) = (((b.min.y - o.y) / cell).floor().max(0.0) as usize, (((b.max.y - o.y) / cell).ceil().max(0.0) as usize).min(ny));
            for j in j0..j1 {
                for i in i0..i1 {
                    let c = Vec2::new(o.x + (i as f64 + 0.5) * cell, o.y + (j as f64 + 0.5) * cell);
                    if let Some(k) = on.get_mut(j * nx + i)
                        && !*k
                        && cadaddy_geom::point_in_polygon(&f, c)
                    {
                        *k = true;
                    }
                }
            }
        }
    }

    /// The outline of `on`'s biggest piece ([`outer_ring`]), sheet coordinates.
    fn ring(&self, on: &[bool]) -> Vec<Vec2> {
        outer_ring(on, self.nx, self.ny)
            .into_iter()
            .map(|(i, j)| Vec2::new(self.origin.x + i as f64 * self.cell, self.origin.y + j as f64 * self.cell))
            .collect()
    }
}

/// `level`'s floor plate cells: its slabs' top faces on a grid, closed into plates.
fn plate_grid(d: &Drawing, level: &str) -> Option<(Grid, Vec<bool>)> {
    let faces = slab_faces(d, level);
    let all = Bounds2::from_points(faces.iter().flatten().copied());
    if faces.is_empty() || all.is_empty() {
        return None;
    }
    let g = Grid::over(all, drawing_units(d), 0)?;
    let mut on = g.empty();
    g.fill(&mut on, &faces, Vec2::ZERO);
    let on = plate_cells(&on, g.nx, g.ny);
    Some((g, on))
}

/// Slab cells closed into plates: pieces with a wall's thickness between them one plate, pieces
/// meeting at a corner joined along a side.
fn plate_cells(on: &[bool], nx: usize, ny: usize) -> Vec<bool> {
    // Cells touching only at a corner, a one-cell slot: one plate (closed by a cell).
    let mut on = close_cells(on, nx, ny, PLATE_CLOSE_CELLS);
    // Cells meeting only at a corner: one more cell joins them along a side.
    for j in 0..ny.saturating_sub(1) {
        for i in 0..nx.saturating_sub(1) {
            let at = |on: &[bool], a: usize, b: usize| on.get(b * nx + a).copied().unwrap_or(false);
            let (a, b, c, e) = (at(&on, i, j), at(&on, i + 1, j), at(&on, i, j + 1), at(&on, i + 1, j + 1));
            if (a && e && !b && !c) || (b && c && !a && !e) {
                if let Some(k) = on.get_mut(j * nx + i + 1) {
                    *k = true;
                }
                if let Some(k) = on.get_mut(j * nx + i) {
                    *k = true;
                }
            }
        }
    }
    on
}

/// `on` (an `nx` × `ny` grid, rows of x) closed by `r` cells: grown `r` cells every way, then
/// shrunk back as much (a slab's pieces with a wall's thickness left between them are one plate;
/// cells past the grid's edge count as in for the shrinking, so the plate's own border stays).
fn close_cells(on: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    morph(&morph(on, nx, ny, r, true), nx, ny, r, false)
}

/// `on` opened by `r` cells: shrunk `r` cells every way, then grown back as much (a strip
/// narrower than 2`r` + 1 cells goes, a piece wider keeps its shape).
fn open_cells(on: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    morph(&morph(on, nx, ny, r, false), nx, ny, r, true)
}

/// `on` grown (`grow`) or shrunk by `r` cells every way (a square of side 2`r` + 1); cells past
/// the grid's edge count as in for the shrinking.
fn morph(on: &[bool], nx: usize, ny: usize, r: usize, grow: bool) -> Vec<bool> {
    // One pass along rows then columns: any (grow) or all (shrink) within `r` of the cell.
    let pass = |g: &[bool], grow: bool| -> Vec<bool> {
        let along = |g: &[bool], rows: bool| -> Vec<bool> {
            let (n, m) = if rows { (nx, ny) } else { (ny, nx) };
            let idx = |a: usize, b: usize| if rows { b * nx + a } else { a * nx + b };
            let mut out = vec![false; nx * ny];
            for b in 0..m {
                for a in 0..n {
                    let lo = a.saturating_sub(r);
                    let hi = (a + r).min(n.saturating_sub(1));
                    let mut hit = !grow;
                    for c in lo..=hi {
                        let v = g.get(idx(c, b)).copied().unwrap_or(false);
                        if grow && v {
                            hit = true;
                            break;
                        }
                        if !grow && !v {
                            hit = false;
                            break;
                        }
                    }
                    if let Some(o) = out.get_mut(idx(a, b)) {
                        *o = hit;
                    }
                }
            }
            out
        };
        along(&along(g, true), false)
    };
    pass(on, grow)
}

/// The 4-connected pieces of `on`, each its cells' indices, biggest first (at most `max`
/// pieces, the rest left out).
fn pieces(on: &[bool], nx: usize, ny: usize, max: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; on.len()];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for start in 0..on.len().min(nx * ny) {
        if !on.get(start).copied().unwrap_or(false) || seen.get(start).copied().unwrap_or(true) {
            continue;
        }
        let mut piece = Vec::new();
        let mut stack = vec![start];
        if let Some(s) = seen.get_mut(start) {
            *s = true;
        }
        while let Some(k) = stack.pop() {
            piece.push(k);
            let (i, j) = (k % nx, k / nx);
            let mut next = |n: usize| {
                if on.get(n).copied().unwrap_or(false)
                    && let Some(s) = seen.get_mut(n)
                    && !*s
                {
                    *s = true;
                    stack.push(n);
                }
            };
            if i > 0 {
                next(k - 1);
            }
            if i + 1 < nx {
                next(k + 1);
            }
            if j > 0 {
                next(k - nx);
            }
            if j + 1 < ny {
                next(k + nx);
            }
        }
        out.push(piece);
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.len()));
    out.truncate(max);
    out
}

/// The outer boundary of the grid's biggest piece, as grid corners counter-clockwise: each in
/// cell's sides with an out neighbour as edges with the cell on their left, walked turning left
/// first (two pieces meeting at a corner stay two rings), the ring of the largest area, its
/// straight runs' middle corners left out.
fn outer_ring(on: &[bool], nx: usize, ny: usize) -> Vec<(usize, usize)> {
    let is = |i: isize, j: isize| {
        i >= 0 && j >= 0 && (i as usize) < nx && (j as usize) < ny && on.get(j as usize * nx + i as usize).copied().unwrap_or(false)
    };
    let mut from: std::collections::HashMap<(usize, usize), Vec<(usize, usize)>> = std::collections::HashMap::new();
    for j in 0..ny {
        for i in 0..nx {
            if !is(i as isize, j as isize) {
                continue;
            }
            let (x, y) = (i as isize, j as isize);
            let mut edge = |a: (usize, usize), b: (usize, usize)| from.entry(a).or_default().push(b);
            if !is(x, y - 1) {
                edge((i, j), (i + 1, j));
            }
            if !is(x + 1, y) {
                edge((i + 1, j), (i + 1, j + 1));
            }
            if !is(x, y + 1) {
                edge((i + 1, j + 1), (i, j + 1));
            }
            if !is(x - 1, y) {
                edge((i, j + 1), (i, j));
            }
        }
    }
    let dir = |a: (usize, usize), b: (usize, usize)| (b.0 as i64 - a.0 as i64, b.1 as i64 - a.1 as i64);
    let mut starts: Vec<(usize, usize)> = from.keys().copied().collect();
    starts.sort_unstable();
    let mut best: (f64, Vec<(usize, usize)>) = (0.0, Vec::new());
    for s0 in starts {
        while let Some(first) = from.get_mut(&s0).and_then(Vec::pop) {
            let mut ring = vec![s0];
            let (mut prev, mut cur) = (s0, first);
            let mut steps = 0usize;
            while cur != s0 && steps <= 4 * nx * ny + 4 {
                steps += 1;
                ring.push(cur);
                let d = dir(prev, cur);
                let Some(outs) = from.get_mut(&cur).filter(|o| !o.is_empty()) else { break };
                // Left of the way in first, then straight on, then right.
                let rank = |n: &(usize, usize)| {
                    let e = dir(cur, *n);
                    match d.0 * e.1 - d.1 * e.0 {
                        c if c > 0 => 0,
                        0 => 1,
                        _ => 2,
                    }
                };
                let Some(k) = (0..outs.len()).min_by_key(|&k| outs.get(k).map_or(3, rank)) else { break };
                let next = outs.swap_remove(k);
                (prev, cur) = (cur, next);
            }
            let area =
                ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.0 as f64 * b.1 as f64 - b.0 as f64 * a.1 as f64).sum::<f64>() / 2.0;
            if cur == s0 && area > best.0 {
                best = (area, ring);
            }
        }
    }
    // The corners only (no point in the middle of a straight run).
    let r = best.1;
    let n = r.len();
    (0..n)
        .filter(|&k| {
            let (a, b, c) = (r[(k + n - 1) % n], r[k], r[(k + 1) % n]);
            let (d1, d2) = (dir(a, b), dir(b, c));
            d1.0 * d2.1 - d1.1 * d2.0 != 0
        })
        .map(|k| r[k])
        .collect()
}

/// A floor plate's grid, feet.
const PLATE_CELL_FT: f64 = 0.5;
/// The gap between a slab's pieces a floor plate closes, cells each way (1.5'; a 3' gap: a
/// wall's thickness left between two pieces of a slab).
const PLATE_CLOSE_CELLS: usize = 3;
/// Cells a floor plate's grid holds at most (a bigger plate takes coarser cells).
const MAX_PLATE_CELLS: usize = 2_000_000;

/// The plan extents of the objects built on `level` as one of `parts` (sheet coordinates).
pub(crate) fn built_bounds(d: &Drawing, level: &str, parts: &[&str]) -> Bounds2 {
    let mut bb = Bounds2::EMPTY;
    for e in d.model.iter() {
        let Some(part) = super::wallgen::made_as(e) else { continue };
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(&part)) || !super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(level)) {
            continue;
        }
        bb = bb.union(&cadaddy_doc::entity_bounds(d, e, 0));
    }
    bb
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6929: the outside wall carried up over the walls' tops (from z 100 to the deck at 130)
    /// leaves the opening of a window rising into it (x 20–60, sill 90, head 125): full height
    /// either side, only over the head across it; a window under its foot changes nothing.
    #[test]
    fn a_band_up_to_the_deck_leaves_a_clerestory_open() {
        let boxes = |windows: &[(Bounds2, f64, f64)]| {
            let mut m = super::super::wallgen::empty_mesh();
            add_band_under(&mut m, Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), 8.0, 100.0, &|_| 130.0, windows);
            let mut out: Vec<[i64; 4]> = m
                .vertices
                .chunks(8)
                .map(|b| {
                    let (x0, x1) = b.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v.x), h.max(v.x)));
                    let (z0, z1) = b.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v.z), h.max(v.z)));
                    [x0, x1, z0, z1].map(|v| v.round() as i64)
                })
                .collect();
            out.sort();
            out
        };
        let fp = Bounds2::from_points([Vec2::new(20.0, -2.0), Vec2::new(60.0, 2.0)]);
        assert_eq!(boxes(&[(fp, 90.0, 125.0)]), vec![[0, 20, 100, 130], [20, 60, 125, 130], [60, 100, 100, 130]]);
        // A window with its sill over the band's foot keeps the band under it too.
        assert_eq!(boxes(&[(fp, 110.0, 125.0)]), vec![[0, 20, 100, 130], [20, 60, 100, 110], [20, 60, 125, 130], [60, 100, 100, 130]]);
        // A window under the band's foot, or off its line, changes nothing.
        let off = Bounds2::from_points([Vec2::new(20.0, 40.0), Vec2::new(60.0, 44.0)]);
        assert_eq!(boxes(&[(fp, 30.0, 80.0), (off, 90.0, 125.0)]), vec![[0, 100, 100, 130]]);
    }

    /// A framing note's member, spacing (`@ 24" OC`) and depth (`24" DEEP`), whatever the note's
    /// wording; a note naming no member says nothing of the framing.
    #[test]
    fn floor_framing_notes_give_the_depth_before_the_member_and_the_spacing() {
        let rule = framing_rule();
        let note = |t: &str| floor_framing_note(&rule, t);
        assert_eq!(note("FLOOR DECK ON 16\" DEEP PREFABRICATED WOOD JOISTS @ 24\" OC, U.N.O."), Some(("joist".into(), Some(16.0), Some(24.0), true)));
        assert_eq!(note("11 7/8\" I-JOISTS @ 24\" OC TYP."), Some(("joist".into(), Some(11.875), Some(24.0), true)));
        assert_eq!(note("FLOOR TRUSSES @ 19.2\" OC"), Some(("truss".into(), None, Some(19.2), false)));
        assert_eq!(note("JOISTS @ 16\" O.C., 14\" DEEP"), Some(("joist".into(), Some(14.0), Some(16.0), false)));
        // A spacing's number is no depth; a note naming the joists without either is no framing.
        assert_eq!(note("@ 24\" OC JOISTS"), Some(("joist".into(), None, Some(24.0), false)));
        assert_eq!(note("2X8 JOISTS"), None);
        assert_eq!(note("SQUASH BLOCKS UNDER POSTS FROM ABOVE AT EACH JOIST (TYP.)"), None);
        assert_eq!(note("DBL. 16\" LVL @ 24\" OC."), None);
        // Hostile text never panics.
        let _ = note(&"9\" ".repeat(10_000));
        let _ = note("\"\" JOIST 1/0\" JOIST /\" JOIST");
    }

    /// Q6742: a framing plan's note labelling sawn members over an area with their spacing is an
    /// area member (its dressed size from the lumber table, its plies); blocking, a member with no
    /// spacing and an engineered joist's note are not.
    #[test]
    fn area_notes_give_sawn_members_and_their_spacing() {
        let m = area_member("2X8 @ 16\" O.C.", "S-1").expect("a 2x8 area");
        assert_eq!((m.size.as_str(), m.width_in, m.depth_in, m.spacing_in, m.plies), ("2X8", 1.5, 7.25, 16.0, 1.0));
        assert_eq!(m.source, "S-1: 2X8 @ 16\" O.C.");
        let m = area_member("(2) 2x10 JOISTS @ 2'-0\" OC", "S-2").expect("doubled 2x10");
        assert_eq!((m.depth_in, m.spacing_in, m.plies), (9.25, 24.0, 2.0));
        assert!(area_member("2X4 BLOCKING @ 48\" O.C.", "S-1").is_none());
        assert!(area_member("2X8 LEDGER", "S-1").is_none());
        assert!(area_member("16\" I-JOISTS @ 19.2\" O.C.", "S-1").is_none());
        assert!(area_member("2X9 @ 16\" O.C.", "S-1").is_none(), "no such lumber");
        let _ = area_member(&"2X8 @ ".repeat(10_000), "S-1");
    }

    fn one_storey(height_ft: f64) -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, levels: Vec::new(), ..Default::default() };
        sp.levels.push(cadaddy_walk3d::Level {
            name: "Level 1".into(),
            elevation_ft: 0.0,
            height_ft,
            ceiling_ft: 9.0,
            region: Some([0.0, 0.0, 1200.0, 900.0]),
            base: Some([10.0, 10.0]),
            attr: None,
            sheet: None,
        });
        sp
    }

    /// Q6772: a set of storeys and no roof level gets one at the roof the levels read, else a
    /// roof datum's, else the top storey's height over it (a guess to confirm); it borrows the
    /// top storey's region and never its base. A set with a roof level is left as it is.
    #[test]
    fn a_building_with_no_roof_level_gets_one_at_the_roof_the_levels_read() {
        let mut sp = one_storey(10.0);
        let note = ensure_roof_level(&mut sp, Some((14.0, "level R (sections)".into()))).expect("a roof level made");
        assert!(note.contains("14'-0\" roof level made") && note.contains("level R (sections)"), "{note}");
        let roof = sp.level("Roof").expect("Roof");
        assert_eq!((roof.elevation_ft, roof.region, roof.base), (14.0, Some([0.0, 0.0, 1200.0, 900.0]), None));
        assert!(super::super::wallgen::roof_level(&sp.levels, "Roof"));
        assert!(sp.guess.contains_key("levels/Roof"));
        assert_eq!(ensure_roof_level(&mut sp, None), None, "one roof level is enough");
        // A reading under the top storey is no roof's: the datum's, else the storey's height.
        let mut sp = one_storey(10.0);
        sp.datums.push(cadaddy_walk3d::levels::Datum { name: "ROOF".into(), elevation_ft: 12.5, kind: DatumKind::Roof, source: String::new() });
        assert!(ensure_roof_level(&mut sp, Some((-2.0, "x".into()))).is_some_and(|n| n.contains("the ROOF datum")));
        assert_eq!(sp.level("Roof").map(|l| l.elevation_ft), Some(12.5));
        let mut sp = one_storey(f64::NAN);
        assert!(ensure_roof_level(&mut sp, None).is_some_and(|n| n.contains("a guess")));
        assert_eq!(sp.level("Roof").map(|l| l.elevation_ft), Some(10.0), "the rule's storey height");
        let mut none = BuildingSpec { levels: Vec::new(), ..Default::default() };
        assert_eq!(ensure_roof_level(&mut none, None), None, "no storey, no roof level");
    }

    #[test]
    fn the_levels_stage_gives_the_lowest_roof_with_an_elevation() {
        let r = json!({"levels": [
            {"name": "1", "elevation_ft": 0.0},
            {"name": "R", "elevation_ft": 10.0, "source": "sheet index"},
            {"name": "HIGH ROOF", "elevation_ft": 18.0},
            {"name": "ROOF", "elevation_ft": null}
        ]});
        assert_eq!(roof_reading(&r), Some((10.0, "level R (sheet index)".into())));
        assert_eq!(roof_reading(&json!({"levels": [{"name": "1", "elevation_ft": 0.0}]})), None);
        assert_eq!(roof_reading(&json!({"levels": [{"name": "R", "elevation_ft": 1e300}]})), None);
    }

    #[test]
    fn a_slope_over_twelve_is_a_pitch_but_a_bare_fraction_is_not() {
        let near = |t: &str, v: f64| pitch(t).is_some_and(|p| (p - v).abs() < 1e-9);
        assert!(near("2 / 12 SLOPE", 2.0 / 12.0));
        assert!(near("ROOF PITCH 4/12", 4.0 / 12.0));
        assert!(near("4:12", 4.0 / 12.0), "as before");
        assert_eq!(pitch("2/12"), None, "named a slope or pitch");
        assert_eq!(pitch("SLOPE 1/120"), None);
        assert_eq!(pitch("SLOPE 0/12"), None);
    }

    /// A gable's two sides: an L cut at a line through it, each side its own part of the L.
    #[test]
    fn an_outline_cut_at_a_line_gives_each_side() {
        let l = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 4.0), Vec2::new(4.0, 4.0), Vec2::new(4.0, 8.0), Vec2::new(0.0, 8.0)];
        let lo = clip_half(&l, true, 5.0, true);
        let hi = clip_half(&l, true, 5.0, false);
        let area = |q: &[Vec2]| cadaddy_geom::shoelace(q).abs();
        assert!((area(&lo) - (5.0 * 4.0 + 4.0 * 4.0)).abs() < 1e-9, "{lo:?}");
        assert!((area(&hi) - 5.0 * 4.0).abs() < 1e-9, "{hi:?}");
        assert!(hi.iter().all(|p| p.x >= 5.0 - 1e-9) && lo.iter().all(|p| p.x <= 5.0 + 1e-9));
    }

    /// The low-roof grid: a strip narrower than the opening goes, a piece wider keeps its cells.
    #[test]
    fn opening_drops_a_sliver_and_keeps_a_piece() {
        let (nx, ny) = (30usize, 20usize);
        let mut on = vec![false; nx * ny];
        for j in 2..18 {
            for i in 2..12 {
                on[j * nx + i] = true;
            }
            on[j * nx + 20] = true;
        }
        let open = open_cells(&on, nx, ny, 2);
        assert!(open[10 * nx + 5] && !open[10 * nx + 20], "the piece stays, the one-cell strip goes");
        let ps = pieces(&open, nx, ny, 8);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].len(), 160);
    }

    /// fix-roof-deck-thickness-fixed: a roof sheathing or deck note gives the deck's thickness,
    /// whatever its wording or where the number stands; another deck's note, a spacing or a
    /// fastening's numbers give none.
    #[test]
    fn deck_notes_give_the_roof_decks_thickness() {
        let rule = framing_rule();
        let note = |t: &str| deck_note(&rule, t);
        assert_eq!(note("ROOF SHEATHING: NOMINAL 5/8\" APA RATED"), Some((0.625, true)));
        assert_eq!(note("3/4\" T&G PLYWOOD ROOF SHEATHING"), Some((0.75, true)));
        assert_eq!(note("1 1/2\" TYPE B METAL ROOF DECK, 20 GA."), Some((1.5, true)));
        assert_eq!(note("1-1/2” WIDE RIB ROOF DECK"), Some((1.5, true)));
        assert_eq!(note("15/32\" APA RATED SHEATHING, EXP. 1"), Some((15.0 / 32.0, false)));
        // The number nearest the deck's word: the concrete over it is no deck.
        assert_eq!(note("3 1/2\" CONCRETE ON 1 1/2\" METAL ROOF DECK"), Some((1.5, true)));
        // A spacing, feet and inches and a fastening are no thickness.
        assert_eq!(note("5/8\" SHEATHING @ 24\" OC"), Some((0.625, false)));
        assert_eq!(note("ROOF SHEATHING NAILING: 8D @ 6\" O.C. EDGES, 12\" O.C. FIELD"), None);
        assert_eq!(note("ROOF SHEATHING: 1/2\" CDX, NAIL 1/2\" FROM EDGES"), Some((0.5, true)));
        assert_eq!(note("ROOF DECK AT 2'-0\" ABOVE BEARING"), None);
        // Another deck's sheathing, a note naming no deck, a number no deck is.
        assert_eq!(note("3/4\" T&G FLOOR SHEATHING"), None);
        assert_eq!(note("7/16\" OSB WALL SHEATHING"), None);
        assert_eq!(note("ROOF TRUSSES @ 24\" OC, 24\" DEEP"), None);
        assert_eq!(note("24\" ROOF DECK OVERHANG"), None);
        // Hostile text never panics.
        let _ = note(&"5/8\" DECK ".repeat(10_000));
        let _ = note("DECK -\" /\" 1/0\" --/\" @");
    }

    /// A general notes sheet gives every deck: the roof's is the note that says ROOF; a roof
    /// plan's own deck note stays.
    #[test]
    fn the_general_notes_give_the_roof_deck_its_own_plans_dont() {
        let notes = [
            ("S-0", "6. FLOOR DECK: 23/32\" T&G OSB, GLUED AND NAILED"),
            ("S-0", "SHEATHING @ 24\" OC."),
            ("S-0", "7. ROOF SHEATHING SHALL BE 3/4\" PLYWOOD, EXPOSURE 1"),
            ("S-0", "8. WALL SHEATHING: 7/16\" OSB"),
        ];
        let deck = general_notes_deck(notes);
        assert_eq!(deck.as_ref().map(|d| d.0), Some(0.75));
        assert!(deck.as_ref().is_some_and(|d| d.1.starts_with("S-0: 7. ROOF SHEATHING")), "{deck:?}");
        let framing = |status: ValueStatus, v: f64| RoofFraming {
            level: "Roof".into(),
            member: "truss".into(),
            spacing_in: 24.0,
            depth_in: 24.0,
            spacing_status: None,
            depth_status: None,
            bearing_ft: None,
            deck_in: Some(v),
            deck_status: Some(status),
            source: "S-4: ROOF TRUSSES".into(),
            layout: None,
            area_members: Vec::new(),
        };
        let mut f = framing(ValueStatus::Default, 1.5);
        deck_from_general_notes(&mut f, deck.as_ref());
        assert_eq!((f.deck_in, f.deck_status), (Some(0.75), Some(ValueStatus::Read)));
        assert!(f.source.contains("S-0: 7. ROOF SHEATHING"), "{}", f.source);
        assert!((assembly_ft(Some(&f)) - 24.75 / 12.0).abs() < 1e-12);
        let mut own = framing(ValueStatus::Read, 0.625);
        deck_from_general_notes(&mut own, deck.as_ref());
        assert_eq!(own.deck_in, Some(0.625));
        // None that says ROOF: none.
        assert_eq!(general_notes_deck([("S-0", "3/4\" PLYWOOD SHEATHING")]), None);
    }

    #[test]
    fn framing_notes_give_the_member_its_spacing_and_depth() {
        let rule = framing_rule();
        let note = |t: &str| framing_note(&rule, t);
        assert_eq!(note("PRE-MANUFACTURED ROOF TRUSSES @ 24\" OC. MAX."), Some(("truss".into(), Some(24.0), None)));
        assert_eq!(note("ROOF TRUSSES @ 2'-0\" O.C."), Some(("truss".into(), Some(24.0), None)));
        assert_eq!(note("MIN. 24\" DEEP TRUSS"), Some(("truss".into(), None, Some(24.0))));
        assert_eq!(note("16\" DEEP OPEN WEB JOISTS @ 32\" O.C."), Some(("joist".into(), Some(32.0), None)));
        assert_eq!(note("GIRDER TRUSS"), Some(("truss".into(), None, None)));
        // `@` with no on-centre word is no spacing.
        assert_eq!(note("TRUSS @ GRID 4"), Some(("truss".into(), None, None)));
        assert_eq!(note("5/8\" SHEATHING @ 24\" OC"), None);
    }

    /// Members cross the outline's short way every spacing, clipped to it: an L outline's
    /// members stop at its inside corner.
    #[test]
    fn members_span_the_short_way_clipped_to_the_outline() {
        // 40' × 30' in feet (1 unit = 1 ft): a member every 2' along x, each 30'.
        let rect = [Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0), Vec2::new(40.0, 30.0), Vec2::new(0.0, 30.0)];
        let m = members(&rect, 2.0, 1.0);
        assert_eq!(m.len(), 19);
        assert!(m.iter().all(|(a, b)| (a.x - b.x).abs() < 1e-9 && (a.dist(*b) - 30.0).abs() < 1e-9));
        // Taller than wide: the members run along x.
        let tall = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 20.0), Vec2::new(0.0, 20.0)];
        assert!(members(&tall, 2.0, 1.0).iter().all(|(a, b)| (a.y - b.y).abs() < 1e-9 && (a.dist(*b) - 10.0).abs() < 1e-9));
        // An L: 40' long, 30' deep for its west 20', 10' deep for the rest.
        let l =
            [Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0), Vec2::new(40.0, 10.0), Vec2::new(20.0, 10.0), Vec2::new(20.0, 30.0), Vec2::new(0.0, 30.0)];
        let spans: Vec<f64> = members(&l, 4.0, 1.0).iter().map(|(a, b)| a.dist(*b)).collect();
        assert_eq!(spans, [30.0, 30.0, 30.0, 30.0, 10.0, 10.0, 10.0, 10.0, 10.0]);
        // Hostile spacing: nothing, never a loop without end.
        assert!(members(&rect, 0.0, 1.0).is_empty() && members(&rect, f64::NAN, 1.0).is_empty());
    }

    #[test]
    fn a_floor_plate_takes_in_every_face_of_the_slab() {
        // An L-shaped slab whose top is triangles (an ear-clipped slab), on Level 4: the plate is
        // the whole L (3 squares of 10' x 10'), not the part of it that happens to be rectangles.
        let l = [(0.0, 0.0), (240.0, 0.0), (240.0, 120.0), (120.0, 120.0), (120.0, 240.0), (0.0, 240.0)].map(|(x, y)| Vec2::new(x, y));
        let tris = super::super::bspec::ear_clip(&l);
        assert!(!tris.is_empty());
        let vertices: Vec<Vec3> = l.iter().map(|p| Vec3::new(p.x, p.y, 100.0)).collect();
        let faces = tris.iter().map(|t| cadaddy_doc::MeshFace { v: t.iter().map(|&k| u32::try_from(k).unwrap_or(0)).collect(), hidden: 0 }).collect();
        let mut d = Drawing::new_imperial();
        let raw = |code: i32, v: &str| RawTag { code, value: v.into() };
        let xdata = vec![raw(1001, super::super::wallgen::APP), raw(1000, "floor"), raw(1000, "Level 4"), raw(1000, &Handle(0).hex())];
        let m = Mesh { vertices, faces, kind: MeshKind::Polyface };
        d.add(&Space::Model, Common { xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).expect("add");
        let plate = floor_plate(&d, "Level 4");
        let area = cadaddy_geom::shoelace(&plate).abs();
        assert!((area - 3.0 * 120.0 * 120.0).abs() < 1.0, "plate area {area} of {plate:?}");
        // Two squares meeting only at a corner (cells touching diagonally): one plate over both,
        // not the bigger of two rings.
        let mut d = Drawing::new_imperial();
        for (x, y, w) in [(0.0, 0.0, 240.0), (240.0, 240.0, 120.0)] {
            let sq = [(x, y), (x + w, y), (x + w, y + w), (x, y + w)].map(|(a, b)| Vec3::new(a, b, 100.0));
            let m = Mesh { vertices: sq.to_vec(), faces: vec![cadaddy_doc::MeshFace { v: vec![0, 1, 2, 3], hidden: 0 }], kind: MeshKind::Polyface };
            let xdata = vec![raw(1001, super::super::wallgen::APP), raw(1000, "floor"), raw(1000, "Level 4"), raw(1000, &Handle(0).hex())];
            d.add(&Space::Model, Common { xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).expect("add");
        }
        let area = cadaddy_geom::shoelace(&floor_plate(&d, "Level 4")).abs();
        let both = 240.0 * 240.0 + 120.0 * 120.0;
        assert!((both - 1.0..both + 200.0).contains(&area), "both squares: {area}");
    }

    #[test]
    fn notes() {
        assert!((pitch("1/4\" / FT").unwrap_or(0.0) - 0.25 / 12.0).abs() < 1e-12);
        assert!((pitch("SLOPE 1/4\":12\"").unwrap_or(0.0) - 0.25 / 12.0).abs() < 1e-12);
        assert!((pitch("4:12").unwrap_or(0.0) - 4.0 / 12.0).abs() < 1e-12);
        assert!((pitch("2%").unwrap_or(0.0) - 0.02).abs() < 1e-12);
        assert!((pitch("1 1/2 IN/FT").unwrap_or(0.0) - 1.5 / 12.0).abs() < 1e-12);
        assert_eq!(pitch("RTU-1"), None);
        assert_eq!(label_name("LEVEL 2 EL. 112'-0\""), "LEVEL 2");
        assert!(names_level("LEVEL 2", "Level 2") && names_level("LEVEL 2", "L2") && !names_level("LEVEL 2", "L3"));
        assert_eq!(side_in("NORTH ELEVATION"), Some(Side::North));
        assert_eq!(side_in("NORTH"), None);
    }
}
