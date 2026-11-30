//! Ceilings from reflected ceiling plans, into the building spec's `rcp`, built by `model.build`.
//!
//! `rcp.read {region, level, offset?, apply?}` reads one level's RCP (a region of the sheet):
//! - **ceiling areas**: each height tag (`9'-0" A.F.F.`, `CLG 8'-6"`) gives the area round it,
//!   traced on the walls alone (the wall layers' objects: the grid lines would cut it into tiles),
//!   with the room named inside it;
//! - **suspended grids**: the area's two families of evenly spaced parallel lines, giving the tile
//!   size (2×2, 2×4) and where a grid line crosses;
//! - **soffits and bulkheads**: hatched areas with a height note (else 1' below the ceiling);
//! - **light fixtures and diffusers**: blocks on the lighting layers or named like fixtures
//!   (2X4, LT, LIGHT, FIX) or diffusers (DIFF, SD, RG, GRILLE), centred in their grid tile.
//!
//! Ceiling, soffit and wall types (from the ceiling legend, soffit and head of wall details) give
//! `model.build`'s ceilings and soffits their type (`type:<name>` in their tag; a soffit hung
//! from the structure goes past the ceiling) and feed:
//! - `rcp.takeoff {level?}`: board area by type and layer, framing and track lengths;
//! - `rcp.colour {by}`: the built ceilings, soffits and walls coloured by type, by number of board
//!   layers, by how soffits hang, or by head of wall condition, with a legend.
//!
//! The RCP sits elsewhere on the sheet than the floor plan: `offset` moves it onto the plan;
//! without one the lower-left corners of the walls on both are lined up.

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, MeshKind, RawTag, Space};
use cadaddy_geom::{Bounds2, Vec2, Vec3};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, CeilingArea, CeilingGrid, CeilingItem, ItemKind, Role, Soffit, level_at};
use serde_json::{Value, json};
use std::sync::Arc;

use super::bspec::{current, plan_objects};
use super::perceive::{feet_inches, texts};
use super::*;
use crate::{Result, Session};

/// Items and lines looked at, at most (hostile drawings).
const MAX_ITEMS: usize = 20_000;
/// Two height tags this close (feet) are one ceiling height.
const ZONE_SAME_FT: f64 = 1.0 / 24.0;
/// Most height tags read off one plan (they are grouped by area pairwise).
const MAX_TAGS: usize = 2_000;
/// A zone of an area is at least this big (sq ft: more than a few tiles round a tag) and at most
/// this share of the area.
const ZONE_MIN_SF: f64 = 16.0;
const ZONE_MAX_SHARE: f64 = 0.95;
const MAX_LINES: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("rcp.read", "Read Ceiling Plan", run_read).params(
            "{region: [x0,y0,x1,y1] (the RCP on the sheet), level: name, offset?: [dx,dy] (RCP → floor plan; default: the walls' lower-left corners lined up), apply?: bool (replace the level's ceilings, soffits and items in the spec; rooms take their ceiling heights)} → {offset, ceilings: [{room?, outline, height_ft, grid?: {spacing_in, origin, angle_deg}}], soffits, items: [{kind, block, at, size_in}], applied}",
        ),
        CommandSpec::new("rcp.takeoff", "Ceiling and Soffit Takeoff", run_takeoff)
            .params(
                "{level?: name} → {rows: [{level, part (ceiling, ceiling framing, soffit bottom, soffit sides, soffit framing, top track, bottom track), assembly, material, layer (board layer from the room face, 1 first; 0 framing and track), quantity, unit (sf|lf)}], totals: {part: quantity}, csv}: board area by type and layer, framing and track lengths, from the spec's ceiling and soffit types and the wall types' heads",
            )
            .noundo(),
        CommandSpec::new("rcp.type", "Ceiling Types", run_type).params(
            "{type: ceiling type (the ceiling legend's) | clear: true, rooms?: [room name or number], unit_type?: unit type, basis?: text (rooms whose ceiling height source says it), level?: name, force?: bool (also over a type already given or the reflected ceiling plan's), relayout?: bool (default true: the ceilings' trade pieces laid out again), preview?: bool} → {type, rooms: [{name, number, level, was?}], kept: [{name?, number?, level, type, why}], ceilings (built ceilings retagged), relaid?, preview}: gives the rooms the selectors name (all of them) a ceiling type: the spec's rooms keep it (a rebuild's ceilings take it) and their built ceilings take it now",
        ),
        CommandSpec::new("rcp.colour", "Colour by Assembly", run_colour).params(
            "{by: type|layers|soffit|head|none} → {legend: [{key, color (ACI)}], coloured}: colours the built ceilings, soffits and walls — by ceiling, soffit and wall type; by number of board layers; soffits built under a ceiling or hung from the structure; walls by head of wall condition — `none` puts them back to their layers' colours",
        ),
    ]
}

fn run_takeoff(s: &mut Session, p: &Value) -> Result<Value> {
    let (sp, _) = current(s, "rcp.takeoff")?;
    let mut t = cadaddy_walk3d::takeoff(&sp);
    // No ceiling or soffit types in the spec: the ceilings and soffits the build made, by level
    // and type (board area and edge length measured on the model).
    let source = if t.rows.is_empty() {
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        t.rows = built_rows(s.doc()?, upf);
        "model"
    } else {
        "spec"
    };
    if let Some(l) = str_param(p, key::LEVEL) {
        t.rows.retain(|r| r.level.eq_ignore_ascii_case(l));
    }
    let mut totals = serde_json::Map::new();
    for r in &t.rows {
        let v = totals.get(&r.part).and_then(Value::as_f64).unwrap_or(0.0) + r.quantity;
        totals.insert(r.part.clone(), json!(v));
    }
    let rows: Vec<Value> = t
        .rows
        .iter()
        .map(|r| json!({key::LEVEL: r.level, "part": r.part, "assembly": r.assembly, "material": r.material, "layer": r.layer, "quantity": r.quantity, "unit": r.unit}))
        .collect();
    let mut out = json!({ "rows": rows, "totals": totals, "csv": t.csv(), "source": source });
    if t.rows.is_empty() {
        out["next_step"] =
            json!("nothing to take off: build the model (bim.build or model.build) or read the ceiling plans (rcp.read {apply: true})");
    }
    Ok(out)
}

/// Rows from the built ceilings and soffits: per level, part and type, the area of their
/// underside (sf) and the length of its edge (lf, the wall angle or soffit edge).
fn built_rows(d: &Drawing, upf: f64) -> Vec<cadaddy_walk3d::TakeoffRow> {
    use std::collections::BTreeMap;
    let mut by: BTreeMap<(String, String, String), (f64, f64)> = BTreeMap::new();
    for e in d.model.iter() {
        let Some(part) = super::wallgen::made_as(e).filter(|p| p == "ceiling" || p == "soffit") else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let x = &e.common.xdata;
        let Some(at) = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP)) else { continue };
        let ty = x.iter().skip(at + 4).take_while(|t| t.code != 1001).find_map(|t| t.value.strip_prefix("type:").map(str::to_string));
        let (area, edge) = underside(m);
        if !(area.is_finite() && edge.is_finite()) || area <= 0.0 {
            continue;
        }
        let level = super::bspec::made_level(e).unwrap_or_default();
        let v = by.entry((level, part, ty.unwrap_or_else(|| "untyped".into()))).or_insert((0.0, 0.0));
        v.0 += area / (upf * upf);
        v.1 += edge / upf;
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut rows = Vec::new();
    for ((level, part, ty), (sf, lf)) in by {
        let row = |part: String, quantity: f64, unit: &'static str| cadaddy_walk3d::TakeoffRow {
            level: level.clone(),
            part,
            assembly: ty.clone(),
            material: if ty == "untyped" { "board (no type in the spec)".into() } else { ty.clone() },
            layer: if unit == "sf" { 1 } else { 0 },
            quantity: round(quantity),
            unit,
        };
        rows.push(row(part.clone(), sf, "sf"));
        rows.push(row(format!("{part} edge"), lf, "lf"));
    }
    rows
}

/// The area of a mesh's underside (its faces at its lowest height, measured in plan) and the
/// length of that underside's outer edge.
fn underside(m: &Mesh) -> (f64, f64) {
    let z0 = m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    if !z0.is_finite() {
        return (0.0, 0.0);
    }
    let z1 = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    let tol = ((z1 - z0).abs() * 1e-6).max(1e-6);
    let low = |i: &u32| m.vertices.get(*i as usize).filter(|v| (v.z - z0).abs() <= tol).map(|v| v.xy());
    let mut area = 0.0;
    let mut edges: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
    for f in m.faces.iter().take(MAX_LINES) {
        let pts: Vec<Vec2> = f.v.iter().filter_map(low).collect();
        if pts.len() < 3 || pts.len() != f.v.len() {
            continue;
        }
        area += cadaddy_geom::shoelace(&pts).abs();
        for (a, b) in f.v.iter().zip(f.v.iter().cycle().skip(1)) {
            *edges.entry(((*a).min(*b), (*a).max(*b))).or_insert(0) += 1;
        }
    }
    // An edge of one face only is on the outline.
    let edge: f64 = edges
        .iter()
        .filter(|(_, n)| **n == 1)
        .filter_map(|((a, b), _)| Some(m.vertices.get(*a as usize)?.xy().dist(m.vertices.get(*b as usize)?.xy())))
        .sum();
    (area, edge)
}

/// Colours the view modes hand out, in order (ACI).
const PALETTE: [u8; 12] = [1, 3, 5, 30, 6, 4, 2, 140, 200, 40, 94, 220];

/// What a built object shows in a view mode, if it takes part.
fn colour_key(e: &Entity, sp: &BuildingSpec, by: &str) -> Option<String> {
    let part = super::wallgen::made_as(e)?;
    let x = &e.common.xdata;
    let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP))?;
    let ty = x.iter().skip(at + 4).take_while(|t| t.code != 1001).find_map(|t| t.value.strip_prefix("type:").map(str::to_string));
    let boards = |ls: &[cadaddy_walk3d::AssemblyLayer]| ls.iter().filter(|l| matches!(l.category.as_str(), "board" | "tile")).count();
    let n_layers = |n: usize| if n == 1 { "1 board layer".to_string() } else { format!("{n} board layers") };
    match (part.as_str(), by) {
        ("ceiling", "type") => Some(format!("ceiling {}", ty?)),
        ("soffit", "type") => Some(format!("soffit {}", ty?)),
        ("wall", "type") => Some(format!("wall {}", ty?)),
        ("ceiling", "layers") => sp.ceiling_types.iter().find(|c| Some(&c.name) == ty.as_ref()).map(|c| n_layers(boards(&c.layers))),
        ("soffit", "layers") => sp.soffit_types.iter().find(|c| Some(&c.name) == ty.as_ref()).map(|c| n_layers(boards(&c.bottom))),
        ("wall", "layers") => {
            let a = sp.wall_types.iter().find(|w| Some(&w.name) == ty.as_ref())?.assembly.as_ref()?;
            let side = |sd: cadaddy_walk3d::LayerSide| a.layers.iter().filter(|l| l.side == sd && l.category == "board").count();
            Some(n_layers(side(cadaddy_walk3d::LayerSide::Side1).max(side(cadaddy_walk3d::LayerSide::Side2))))
        }
        ("soffit", "soffit") => {
            let t = sp.soffit_types.iter().find(|c| Some(&c.name) == ty.as_ref());
            Some(match t.map(|t| t.hangs_from) {
                Some(cadaddy_walk3d::Hang::Ceiling) => "soffit built under the ceiling".into(),
                Some(cadaddy_walk3d::Hang::Structure) => "soffit hung from the structure".into(),
                None => "soffit of no known type".into(),
            })
        }
        ("wall", "head") => {
            let h = sp.wall_types.iter().find(|w| Some(&w.name) == ty.as_ref())?.assembly.as_ref()?.head.as_ref()?;
            Some(h.text())
        }
        _ => None,
    }
}

// ---------------- ceiling types by room ----------------

/// Most rooms one `rcp.type` names, and the longest text it takes.
const MAX_SELECT: usize = 10_000;
const MAX_TEXT: usize = 200;

/// The build tags of the ceiling type given a room (`type:<name>`, `type_source:<who>`).
pub(crate) fn room_type_tags(r: &cadaddy_walk3d::SpecRoom) -> Vec<RawTag> {
    let Some(t) = r.ceiling_type.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { return Vec::new() };
    let clip = |v: &str| v.chars().take(240).collect::<String>();
    let who = r.ceiling_type_source.as_deref().map(str::trim).filter(|w| !w.is_empty()).unwrap_or("the room's ceiling type");
    vec![RawTag { code: 1000, value: format!("type:{}", clip(t)) }, RawTag { code: 1000, value: format!("type_source:{}", clip(who)) }]
}

/// Whether a built element's room tag (`OFFICE or 101`, `101`, `OFFICE`) is the spec room's.
pub(crate) fn tag_is_room(tag: &str, r: &cadaddy_walk3d::SpecRoom) -> bool {
    let tag = tag.trim();
    if tag.is_empty() {
        return false;
    }
    let num = r.number.as_deref().map(str::trim).filter(|n| !n.is_empty());
    tag.eq_ignore_ascii_case(super::bspec::room_label(r).trim())
        || num.is_some_and(|n| tag.eq_ignore_ascii_case(n) || tag.eq_ignore_ascii_case(&format!("{} {n}", r.name.trim())))
        // A name alone names the room only when it has no number (names repeat: OFFICE, STORAGE).
        || (num.is_none() && !r.name.trim().is_empty() && tag.eq_ignore_ascii_case(r.name.trim()))
}

/// The spec room a built ceiling on `level` tagged `room` is, when one is.
pub(crate) fn spec_room_of<'a>(sp: &'a BuildingSpec, level: &str, room: &str) -> Option<&'a cadaddy_walk3d::SpecRoom> {
    sp.rooms
        .iter()
        .take(MAX_SELECT * 10)
        .find(|r| r.level.as_deref().is_none_or(|l| l.trim().eq_ignore_ascii_case(level.trim())) && tag_is_room(room, r))
}

// ---------------- a built ceiling's properties (Q6595) ----------------
//
// Every built ceiling, soffit and ceiling grid carries what the build knew of it as build tags
// after its source, and `bim.props.get` / `bim.props.find` / `bim.completeness` read them as its
// derived properties ([`props_of`]), each with where its value came from:
// - `room:<label>` (the plan's), `room_number:` / `room_name:` (its spec room's);
// - `height_ft:` above its level, `height_kind:` (a property source kind), `height_from:` (where
//   it was read: the RCP tag and sheet, the room list, the level's height when nothing gives one);
// - `type:` (and `type_source:` when a room's or `rcp.type` gave it, `type_guess:` when it is a
//   guess; a grid's `ceiling_type:` is its ceiling's), `assembly:` and `type_finish:` from the
//   type's legend row, `type_doc:` naming it;
// - `finish:` / `finish_from:` (the room finish schedule's ceiling finish);
// - `area_sf:` (its plan area).

fn tag_of(key: &str, value: &str) -> RawTag {
    RawTag { code: 1000, value: format!("{key}:{}", value.trim().chars().take(240).collect::<String>()) }
}

/// The tags naming a built ceiling's spec room (its number and name) and the room finish
/// schedule's ceiling finish for it.
pub(crate) fn room_tags(r: &cadaddy_walk3d::SpecRoom) -> Vec<RawTag> {
    let mut out = Vec::new();
    if let Some(n) = r.number.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        out.push(tag_of("room_number", n));
    }
    if !r.name.trim().is_empty() {
        out.push(tag_of("room_name", &r.name));
    }
    if let Some(f) = r.materials.ceiling.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        out.push(tag_of("finish", f));
        out.push(tag_of("finish_from", "room finish schedule"));
    }
    out
}

/// The tags of a built ceiling's height above its level (feet), the kind of source and where it
/// was read. None for a height that isn't a number.
pub(crate) fn height_tags(ft: f64, kind: cadaddy_doc::props::SourceKind, from: &str) -> Vec<RawTag> {
    if !ft.is_finite() || ft.abs() > 10_000.0 {
        return Vec::new();
    }
    let mut out = vec![tag_of("height_ft", &format!("{}", (ft * 10_000.0).round() / 10_000.0)), tag_of("height_kind", kind.as_str())];
    if !from.trim().is_empty() {
        out.push(tag_of("height_from", from));
    }
    out
}

/// What a source text says of where a height came from: a read (the print, a schedule, a note,
/// the room list) or an assumption (derived by a rule, a default).
fn height_kind_of(said: &str) -> cadaddy_doc::props::SourceKind {
    use cadaddy_doc::props::SourceKind;
    let s = said.trim().to_ascii_lowercase();
    if s.starts_with("derived") || s.starts_with("inferred") || s.contains("rule") {
        SourceKind::Rule
    } else if s.contains("default") || s.contains("typical") || s.contains("estimat") || s.contains("assum") {
        SourceKind::Default
    } else if s.contains("schedule") {
        SourceKind::Schedule
    } else if s.contains("note") {
        SourceKind::Note
    } else if s.is_empty() {
        SourceKind::Spec
    } else {
        SourceKind::Print
    }
}

/// The height tags of a room's ceiling: its own height (its source said where it was read), else
/// the level's ceiling height, a default.
pub(crate) fn room_height_tags(r: Option<&cadaddy_walk3d::SpecRoom>, level: &cadaddy_walk3d::Level) -> Vec<RawTag> {
    match r.and_then(|r| r.ceiling_ft.filter(|f| f.is_finite() && *f > 0.0).map(|f| (r, f))) {
        Some((r, f)) => {
            let said = r.ceiling_source.as_deref().unwrap_or_default();
            let from = if said.trim().is_empty() { "the room list's ceiling height" } else { said };
            height_tags(f, height_kind_of(said), from)
        }
        None => height_tags(
            level.ceiling_ft,
            cadaddy_doc::props::SourceKind::Default,
            "the level's ceiling height (no room or reflected ceiling plan height)",
        ),
    }
}

/// The tags of what a ceiling (or soffit) type is from its legend row: its assembly (the
/// description, else its layers from the room's face up) and its finish (the face layer).
pub(crate) fn type_detail_tags(sp: &BuildingSpec, ty: Option<&str>, soffit: bool) -> Vec<RawTag> {
    let Some(ty) = ty.map(str::trim).filter(|t| !t.is_empty()) else { return Vec::new() };
    let (description, layers) = if soffit {
        match sp.soffit_types.iter().find(|t| t.name.trim().eq_ignore_ascii_case(ty)) {
            Some(t) => (t.description.as_str(), t.bottom.iter().chain(&t.framing).collect::<Vec<_>>()),
            None => return Vec::new(),
        }
    } else {
        match sp.ceiling_types.iter().find(|t| t.name.trim().eq_ignore_ascii_case(ty)) {
            Some(t) => (t.description.as_str(), t.layers.iter().collect()),
            None => return Vec::new(),
        }
    };
    let joined = layers.iter().take(12).map(|l| l.material.trim()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join(" / ");
    let assembly = if description.trim().is_empty() { joined.as_str() } else { description };
    let mut out = Vec::new();
    if !assembly.trim().is_empty() {
        out.push(tag_of("assembly", assembly));
    }
    if let Some(face) = layers.first().map(|l| l.material.trim()).filter(|m| !m.is_empty()) {
        out.push(tag_of("type_finish", face));
    }
    if !out.is_empty() {
        out.push(tag_of("type_doc", &format!("{} type {ty}", if soffit { "soffit" } else { "ceiling" })));
    }
    out
}

/// Whether a build tag is one [`type_detail_tags`] or [`room_type_tags`] wrote (`rcp.type`
/// writes them again).
fn is_type_tag(value: &str) -> bool {
    let key = value.split_once(':').map_or("", |(k, _)| k);
    key == "type" || key == "type_source" || key == "type_guess" || key == "assembly" || key == "type_finish" || key == "type_doc"
}

/// The tag of an outline's plan area, square feet.
pub(crate) fn area_tag(poly: &[Vec2], upf: f64) -> Option<RawTag> {
    let n = poly.len();
    if n < 3 || !upf.is_finite() || upf <= 0.0 {
        return None;
    }
    let twice: f64 = (0..n).filter_map(|i| Some(poly.get(i)?.cross(*poly.get((i + 1) % n)?))).sum();
    let sf = (twice.abs() / 2.0) / (upf * upf);
    (sf.is_finite() && sf > 0.0).then(|| tag_of("area_sf", &format!("{}", (sf * 100.0).round() / 100.0)))
}

/// A built ceiling's, soffit's or ceiling grid's derived properties, from its build tags (see
/// above): type, height, finish, assembly, area, room and room name, each with its source.
pub(crate) fn props_of(e: &Entity) -> Vec<(&'static str, cadaddy_doc::props::Prop)> {
    use cadaddy_doc::props::{Prop, Source, SourceKind};
    let tag = |k: &str| super::bimlook::made_tag(e, k).filter(|v| !v.is_empty());
    let mut out = Vec::new();
    if let Some(t) = tag("ceiling_type").filter(|_| tag("type").is_none()) {
        // A ceiling grid: its ceiling's type.
        out.push(("type", Prop::new(t, Source::from_doc(SourceKind::Print, "the reflected ceiling plan's type of the ceiling it hangs in"))));
    }
    if let Some(t) = tag("type") {
        let src = match (tag("type_guess"), tag("type_source")) {
            (Some(g), _) => Source::from_doc(SourceKind::Rule, g),
            (None, Some(w)) if w.starts_with("rcp.type") => Source { kind: SourceKind::User, doc: Some(w.to_string()), at: None },
            (None, Some(w)) => Source::from_doc(SourceKind::Spec, w),
            (None, None) => Source::from_doc(SourceKind::Print, "the reflected ceiling plan's type"),
        };
        out.push(("type", Prop::new(t, src)));
    }
    if let Some(h) = tag("height_ft").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()) {
        let kind = tag("height_kind").and_then(SourceKind::parse).unwrap_or(SourceKind::Default);
        out.push(("height", Prop::new(h, Source::from_doc(kind, tag("height_from").unwrap_or_default())).with_unit("ft")));
    }
    let type_doc = tag("type_doc").unwrap_or_default();
    if let Some(f) = tag("finish") {
        out.push(("finish", Prop::new(f, Source::from_doc(SourceKind::Schedule, tag("finish_from").unwrap_or("room finish schedule")))));
    } else if let Some(f) = tag("type_finish") {
        out.push(("finish", Prop::new(f, Source::from_doc(SourceKind::Legend, type_doc))));
    }
    if let Some(a) = tag("assembly") {
        out.push(("assembly", Prop::new(a, Source::from_doc(SourceKind::Legend, type_doc))));
    }
    if let Some(a) = tag("area_sf").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0) {
        out.push(("area", Prop::new(a, Source::computed()).with_unit("sf")));
    }
    // The room by its number (a room-keyed filter: `where room = <number>`), else as the plan names it.
    let room = tag("room_number").or_else(|| tag(key::ROOM));
    if let Some(r) = room {
        let src = if tag("room_number").is_some() { Source::computed() } else { Source::from_doc(SourceKind::Print, "the plan's room label") };
        out.push(("room", Prop::new(r, src)));
    }
    if let Some(n) = tag("room_name") {
        out.push(("room_name", Prop::new(n, Source::computed())));
    }
    out
}

/// A list of room names or numbers.
fn text_list(cmd: &str, p: &Value, key: &str) -> Result<Vec<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .take(MAX_SELECT)
            .map(|v| match v {
                Value::String(t) => Ok(t.trim().chars().take(MAX_TEXT).collect::<String>()),
                Value::Number(n) => Ok(n.to_string()),
                _ => Err(bad(cmd, format!("`{key}` is a list of room names or numbers"))),
            })
            .filter(|t| t.as_ref().map_or(true, |t| !t.is_empty()))
            .collect(),
        Some(_) => Err(bad(cmd, format!("`{key}` is a list of room names or numbers"))),
    }
}

/// An optional text parameter, trimmed and capped; empty is none, not text is refused.
fn opt_text(cmd: &str, p: &Value, key: &str) -> Result<Option<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) => Ok(Some(t.trim().chars().take(MAX_TEXT).collect::<String>()).filter(|t| !t.is_empty())),
        Some(_) => Err(bad(cmd, format!("`{key}` must be text"))),
    }
}

/// The (level, number) of each unit instance of unit type `ty` (its id, or its name in the unit
/// types).
fn unit_rooms(sp: &BuildingSpec, ty: &str) -> Vec<(String, String)> {
    let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let mut ids: Vec<String> = vec![ty.to_string()];
    for u in sp.unit_types.as_array().into_iter().flatten().take(MAX_SELECT) {
        if t(u, "name").eq_ignore_ascii_case(ty) || t(u, "tag").eq_ignore_ascii_case(ty) {
            ids.extend([t(u, "id"), t(u, "tag")].into_iter().filter(|x| !x.is_empty()));
        }
    }
    sp.unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_SELECT * 10)
        .filter(|u| {
            let it = if t(u, "type").is_empty() { t(u, "unit_type") } else { t(u, "type") };
            ids.iter().any(|i| i.eq_ignore_ascii_case(&it))
        })
        .map(|u| (t(u, key::LEVEL), if t(u, "number").is_empty() { t(u, key::ROOM) } else { t(u, "number") }))
        .filter(|(_, n)| !n.is_empty())
        .collect()
}

fn run_type(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "rcp.type";
    let clear = super::bool_param(CMD, p, "clear")?.unwrap_or(false);
    let force = super::bool_param(CMD, p, "force")?.unwrap_or(false);
    let preview = super::bool_param(CMD, p, "preview")?.unwrap_or(false);
    let relayout = super::bool_param(CMD, p, "relayout")?.unwrap_or(true);
    let (mut sp, _) = current(s, CMD)?;
    let ty = match (opt_text(CMD, p, "type").map_err(|_| bad(CMD, "`type` is a ceiling type's name (the ceiling legend's)"))?, clear) {
        (Some(_), true) => return Err(bad(CMD, "give `type` or `clear: true`, not both")),
        (None, false) => return Err(bad(CMD, "`type` (a ceiling type of the ceiling legend) is required, or `clear: true`")),
        (None, true) => None,
        (Some(t), false) => match sp.ceiling_types.iter().find(|c| c.name.trim().eq_ignore_ascii_case(&t)) {
            Some(c) => Some(c.name.trim().to_string()),
            None => {
                let known: Vec<&str> = sp.ceiling_types.iter().take(40).map(|c| c.name.as_str()).collect();
                return Err(bad(CMD, format!("no ceiling type `{t}` in the building spec (its ceiling types: {known:?})")));
            }
        },
    };
    let rooms = text_list(CMD, p, "rooms")?;
    let unit = opt_text(CMD, p, "unit_type")?;
    let basis = opt_text(CMD, p, "basis")?;
    let level = opt_text(CMD, p, key::LEVEL)?;
    if rooms.is_empty() && unit.is_none() && basis.is_none() {
        return Err(bad(CMD, "say which rooms: `rooms` (names or numbers), `unit_type` or `basis` (with `level` to keep to one level)"));
    }
    let units = unit.as_deref().map(|u| unit_rooms(&sp, u));
    let mut said: Vec<String> = Vec::new();
    if !rooms.is_empty() {
        said.push(format!("rooms {}", rooms.iter().take(8).cloned().collect::<Vec<_>>().join(", ")));
    }
    if let Some(u) = &unit {
        said.push(format!("unit type {u}"));
    }
    if let Some(b) = &basis {
        said.push(format!("ceiling height basis \"{b}\""));
    }
    if let Some(l) = &level {
        said.push(format!("level {l}"));
    }
    let who: String = format!("rcp.type ({})", said.join("; ")).chars().take(MAX_TEXT * 2).collect();
    let eq = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let mut changed: Vec<Value> = Vec::new();
    let mut kept: Vec<Value> = Vec::new();
    let mut set: Vec<usize> = Vec::new();
    for (i, r) in sp.rooms.iter().enumerate().take(MAX_SELECT * 10) {
        let lv = r.level.as_deref().unwrap_or_default();
        if level.as_deref().is_some_and(|l| !eq(l, lv)) {
            continue;
        }
        let num = r.number.as_deref().unwrap_or_default();
        if !rooms.is_empty()
            && !rooms.iter().any(|x| {
                eq(x, &r.name)
                    || (!num.trim().is_empty() && eq(x, num))
                    || r.label.as_deref().is_some_and(|l| eq(x, l))
                    || eq(x, &super::bspec::room_label(r))
            })
        {
            continue;
        }
        if let Some(us) = &units
            && !us.iter().any(|(ul, un)| !num.trim().is_empty() && eq(un, num) && (ul.is_empty() || lv.is_empty() || eq(ul, lv)))
        {
            continue;
        }
        if let Some(b) = &basis
            && !r.ceiling_source.as_deref().is_some_and(|src| src.to_ascii_lowercase().contains(&b.to_ascii_lowercase()))
        {
            continue;
        }
        let was = r.ceiling_type.clone().filter(|w| !w.trim().is_empty());
        let row = json!({"name": r.name, "number": r.number, key::LEVEL: r.level, "was": was});
        match (&was, &ty) {
            (Some(w), Some(t)) if !force && !eq(w, t) => {
                kept.push(json!({"name": r.name, "number": r.number, key::LEVEL: r.level, "type": w,
                    "why": format!("given before ({}); force: true replaces it", r.ceiling_type_source.as_deref().unwrap_or("a type of its own"))}));
            }
            _ => {
                changed.push(row);
                set.push(i);
            }
        }
    }
    for i in &set {
        if let Some(r) = sp.rooms.get_mut(*i) {
            r.ceiling_type.clone_from(&ty);
            r.ceiling_type_source = ty.as_ref().map(|_| who.clone());
        }
    }
    // The built ceilings of those rooms take it now. One the reflected ceiling plan typed keeps
    // its type (the drawn type outranks a room's) unless `force`.
    let mut retag: Vec<(Handle, Vec<RawTag>)> = Vec::new();
    {
        let d = s.doc()?;
        for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("ceiling")).take(MAX_ITEMS * 10) {
            let lv = super::bspec::made_level(e).unwrap_or_default();
            let Some(room_tag) = super::bimlook::made_tag(e, key::ROOM).map(str::to_string) else { continue };
            let Some(r) =
                set.iter().filter_map(|i| sp.rooms.get(*i)).find(|r| r.level.as_deref().is_none_or(|l| eq(l, &lv)) && tag_is_room(&room_tag, r))
            else {
                continue;
            };
            let had = super::bimlook::made_tag(e, "type").map(str::to_string);
            let by_room = super::bimlook::made_tag(e, "type_source").is_some();
            if let Some(h) = had.as_deref().filter(|_| !by_room && !force)
                && ty.as_deref().is_none_or(|t| !eq(t, h))
            {
                kept.push(json!({"number": r.number, "name": r.name, key::LEVEL: lv, "type": h,
                    "why": "the reflected ceiling plan types this ceiling; force: true replaces it"}));
                continue;
            }
            let x: Vec<RawTag> = e.common.xdata.iter().cloned().collect();
            let Some(at) = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP)) else { continue };
            let end = x.iter().skip(at + 1).position(|t| t.code == 1001).map_or(x.len(), |k| at + 1 + k);
            let mut out: Vec<RawTag> = Vec::with_capacity(x.len() + 2);
            for (k, t) in x.iter().enumerate() {
                let ours = k > at + 3 && k < end && is_type_tag(&t.value);
                if !ours {
                    out.push(t.clone());
                }
                if k + 1 == end {
                    out.extend(room_type_tags(r));
                    // Its assembly and finish are the new type's (Q6595).
                    out.extend(type_detail_tags(&sp, r.ceiling_type.as_deref(), false));
                }
            }
            retag.push((e.handle, out));
        }
    }
    let ceilings = retag.len();
    let mut out = json!({"type": ty, "cleared": clear, "rooms": changed, "kept": kept, "ceilings": ceilings, "preview": preview});
    if preview {
        return Ok(out);
    }
    {
        let d = s.doc_mut()?;
        for (h, x) in retag {
            d.modify_entity(h, |e| e.common.xdata = x.into())?;
        }
        if !set.is_empty() {
            d.building_spec = Some(sp.to_json()).into();
        }
    }
    // The ceilings' boards, tiles and paint laid out again when the model has its trade pieces.
    let has_pieces = s.doc()?.model.iter().any(|e| super::tradeatoms::is_trade_piece(e));
    if relayout && ceilings > 0 && has_pieces {
        let only: std::collections::BTreeSet<String> = ["drywall", "finishes"].iter().map(|t| t.to_string()).collect();
        let d = s.doc_mut()?;
        super::tradeatoms::remove(d, Some(&only));
        let r = super::tradeatoms::build(d, &sp, Some(&only));
        out["relaid"] = r["tradePieces"].clone();
    }
    s.touch();
    Ok(out)
}

fn run_colour(s: &mut Session, p: &Value) -> Result<Value> {
    let by = str_param(p, "by").unwrap_or("type").to_ascii_lowercase();
    if !["type", "layers", "soffit", "head", "none"].contains(&by.as_str()) {
        return Err(bad("rcp.colour", "`by` is type, layers, soffit, head or none"));
    }
    let (sp, _) = current(s, "rcp.colour")?;
    let parts = ["ceiling", "soffit", "wall"];
    let mut keys: Vec<String> = Vec::new();
    let mut set: Vec<(Handle, cadaddy_doc::color::Color)> = Vec::new();
    for e in s.doc()?.model.iter() {
        if !super::wallgen::made_as(e).is_some_and(|p| parts.contains(&p.as_str())) {
            continue;
        }
        let colour = match colour_key(e, &sp, &by) {
            _ if by == "none" => cadaddy_doc::color::Color::ByLayer,
            Some(k) => {
                let i = match keys.iter().position(|x| *x == k) {
                    Some(i) => i,
                    None => {
                        keys.push(k);
                        keys.len() - 1
                    }
                };
                cadaddy_doc::color::Color::Index(PALETTE.get(i % PALETTE.len()).copied().unwrap_or(7))
            }
            // Not part of this view: grey.
            None => cadaddy_doc::color::Color::Index(8),
        };
        set.push((e.handle, colour));
    }
    let d = s.doc_mut()?;
    for (h, c) in &set {
        d.modify_entity(*h, |e| e.common.color = *c)?;
    }
    let legend: Vec<Value> =
        keys.iter().enumerate().map(|(i, k)| json!({"key": k, "color": PALETTE.get(i % PALETTE.len()).copied().unwrap_or(7)})).collect();
    Ok(json!({ "by": by, "legend": legend, "coloured": set.len() }))
}

/// A height tag: a ceiling height note.
fn height_tag(t: &str) -> Option<f64> {
    let up = t.to_ascii_uppercase();
    let tagged = up.contains("A.F.F") || up.contains("AFF") || up.contains("CLG") || up.contains("CEILING") || up.contains("CEIL.");
    if !tagged {
        return None;
    }
    feet_inches(&up).map(|i| i / 12.0).filter(|f| (6.0..=40.0).contains(f))
}

fn item_kind(block: &str, on_fixture_layer: bool) -> Option<ItemKind> {
    let up = block.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let starts = |p: &[&str]| words.iter().any(|w| p.iter().any(|x| w.starts_with(x)));
    if starts(&["DIFF", "GRILLE", "SUPPLY", "RETURN"]) || words.iter().any(|w| matches!(*w, "SD" | "RG" | "RA" | "SA" | "EG")) {
        Some(ItemKind::Diffuser)
    } else if on_fixture_layer || starts(&["LIGHT", "LITE", "LT", "FIX", "LUM", "TROFFER", "2X4", "2X2", "1X4", "DL", "CAN"]) {
        Some(ItemKind::Fixture)
    } else {
        None
    }
}

/// A plan of one family of parallel lines: direction (degrees, 0–180), the offsets across it.
fn families(segs: &[(Vec2, Vec2)]) -> Vec<(f64, Vec<f64>)> {
    let mut groups: std::collections::BTreeMap<i64, Vec<f64>> = std::collections::BTreeMap::new();
    for (a, b) in segs.iter().take(MAX_LINES) {
        let d = *b - *a;
        if d.len() <= 1e-9 {
            continue;
        }
        let ang = d.y.atan2(d.x).rem_euclid(std::f64::consts::PI);
        let key = (ang.to_degrees() * 2.0).round() as i64 % 360;
        let n = Vec2::new(-ang.sin(), ang.cos());
        groups.entry(key).or_default().push(n.dot(*a));
    }
    groups
        .into_iter()
        .map(|(k, mut o)| {
            o.sort_by(f64::total_cmp);
            o.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            (k as f64 / 2.0, o)
        })
        .collect()
}

/// The common spacing of sorted offsets (the median gap), if at least 3 lines are evenly spaced.
fn spacing(o: &[f64]) -> Option<f64> {
    if o.len() < 3 {
        return None;
    }
    let mut gaps: Vec<f64> = o.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 1e-6).collect();
    gaps.sort_by(f64::total_cmp);
    let g = *gaps.get(gaps.len() / 2)?;
    let even = gaps.iter().filter(|x| (*x / g - (*x / g).round()).abs() < 0.05).count();
    (even * 10 >= gaps.len() * 8).then_some(g)
}

fn run_read(s: &mut Session, p: &Value) -> Result<Value> {
    let (mut sp, _) = current(s, "rcp.read")?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let level = str_param(p, key::LEVEL).ok_or_else(|| bad("rcp.read", "`level` is required"))?;
    let level = sp.level(level).cloned().ok_or_else(|| bad("rcp.read", format!("there is no level named {level}")))?;
    let r: Vec<f64> = p.get("region").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    let [x0, y0, x1, y1] = r[..] else { return Err(bad("rcp.read", "`region` must be [x0, y0, x1, y1]")) };
    if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) || (x1 - x0).abs() < 1e-9 || (y1 - y0).abs() < 1e-9 {
        return Err(bad("rcp.read", "`region` must be a rectangle with an area"));
    }
    let region = Bounds2::new(Vec2::new(x0.min(x1), y0.min(y1)), Vec2::new(x0.max(x1), y0.max(y1)));
    let plan = super::verify::plan_session(s)?;
    let d: &Drawing = plan.doc()?;
    let all = plan_objects(d);
    let centre = |e: &Entity| {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        (!b.is_empty()).then(|| b.center())
    };
    let ents: Vec<&Arc<Entity>> = all.iter().copied().filter(|e| centre(e).is_some_and(|c| region.contains(c))).take(MAX_LINES).collect();
    let is_wall = |e: &Entity| sp.role(&e.common.layer).is_some_and(|r| matches!(r.role, Role::Wall | Role::CurtainWall | Role::Column));
    // The offset onto the floor plan: given, else the walls' lower-left corners.
    let offset = match p.get("offset").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()) {
        Some(v) => match v[..] {
            [dx, dy] if dx.is_finite() && dy.is_finite() => Vec2::new(dx, dy),
            _ => return Err(bad("rcp.read", "`offset` must be [dx, dy]")),
        },
        None => {
            let walls_in =
                |es: &[&Arc<Entity>]| es.iter().filter(|e| is_wall(e)).fold(Bounds2::EMPTY, |b, e| b.union(&cadaddy_doc::entity_bounds(d, e, 0)));
            let rcp_walls = walls_in(&ents);
            let floor: Vec<&Arc<Entity>> = all
                .iter()
                .copied()
                .filter(|e| !centre(e).is_some_and(|c| region.contains(c)))
                .filter(|e| centre(e).and_then(|c| level_at(&sp.levels, c.x, c.y)).is_some_and(|l| l.name == level.name))
                .collect();
            let plan_walls = walls_in(&floor);
            if rcp_walls.is_empty() || plan_walls.is_empty() { Vec2::new(0.0, 0.0) } else { plan_walls.min - rcp_walls.min }
        }
    };
    let moved = |q: &[Vec2]| q.iter().map(|p| [p.x + offset.x, p.y + offset.y]).collect::<Vec<[f64; 2]>>();
    // Tracing on the walls alone.
    let walls_only = {
        let mut wd = (*d).clone();
        let keep: std::collections::HashSet<Handle> = ents.iter().filter(|e| is_wall(e)).map(|e| e.handle).collect();
        let drop: Vec<Handle> = wd.model.iter().filter(|e| !keep.contains(&e.handle)).map(|e| e.handle).collect();
        for h in drop {
            wd.model.remove(h);
        }
        let mut t = Session::empty();
        t.open_drawing(wd, "RCP walls", None);
        t
    };
    let notes = texts(&ents);
    let plan_notes = texts(&all.iter().copied().filter(|e| !centre(e).is_some_and(|c| region.contains(c))).collect::<Vec<_>>());
    let hatches: Vec<(Vec<Vec2>, Bounds2)> = ents
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Hatch(h) => {
                let l = h.loops.first()?;
                let q = cadaddy_geom::Polyline { vertices: l.vertices.clone(), closed: true }.tessellate(1e-3);
                (q.len() >= 3).then(|| (q.clone(), Bounds2::from_points(q.iter().copied())))
            }
            _ => None,
        })
        .collect();
    let in_soffit = |p: Vec2| hatches.iter().any(|(q, _)| cadaddy_geom::point_in_polygon(q, p));
    let lines: Vec<(Vec2, Vec2)> =
        ents.iter().filter(|e| !is_wall(e)).flat_map(|e| super::perceive::geometry::segments(&[*e]).into_iter().map(|sg| (sg.a, sg.b))).collect();
    let mut ceilings: Vec<(CeilingArea, Vec<Vec2>)> = Vec::new();
    // Every spec room each area holds a tag of (on the RCP, or on the floor plan under it): the
    // area gives each its height (Q6805), not only the room it is named for.
    let mut rooms_in: Vec<Vec<usize>> = Vec::new();
    let mut outline_cache = None;
    // Each height tag's area, traced on the walls.
    let mut tagged: Vec<(f64, Vec2, Vec<Vec2>)> = Vec::new();
    for (_, t, at, _) in &notes {
        let Some(h) = height_tag(t) else { continue };
        if in_soffit(*at) {
            continue;
        }
        let Ok(loops) = super::hatch::loops_at_lazy(&walls_only, *at, &mut outline_cache) else { continue };
        let Some(outer) = loops.iter().find(|l| l.outer).or(loops.first()) else { continue };
        let q = cadaddy_geom::Polyline { vertices: outer.vertices.clone(), closed: true }.tessellate(1e-3);
        if q.len() >= 3 && tagged.len() < MAX_TAGS {
            tagged.push((h, *at, q));
        }
    }
    // Two heights in one area the walls close (a lay-in corridor with a gypsum ceiling over its
    // landing, Q6784): each ceiling zone of the plan is its own. A tag whose height differs from
    // the area's takes the zone its linework closes round it (the walls and the plan's ceiling
    // lines; a lay-in zone's grid closes only a tile round its tag, so that tag keeps the area),
    // when that is a real part of the area; the build takes the zones out of the area's ceiling.
    let same_outline =
        |o: &[Vec2], q: &[Vec2]| o.len() == q.len() && Bounds2::from_points(o.iter().copied()) == Bounds2::from_points(q.iter().copied());
    let mixed = tagged.iter().any(|(h, _, q)| tagged.iter().any(|(h2, _, q2)| (h - h2).abs() > ZONE_SAME_FT && same_outline(q, q2)));
    let ceiling_lines = mixed.then(|| {
        let mut wd = (*d).clone();
        let keep: std::collections::HashSet<Handle> = ents
            .iter()
            .filter(|e| {
                is_wall(e) || matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_) | EntityKind::Polyline3d(_) | EntityKind::Arc(_))
            })
            .map(|e| e.handle)
            .collect();
        let drop: Vec<Handle> = wd.model.iter().filter(|e| !keep.contains(&e.handle)).map(|e| e.handle).collect();
        for h in drop {
            wd.model.remove(h);
        }
        let mut t = Session::empty();
        t.open_drawing(wd, "RCP ceiling lines", None);
        t
    });
    let mut zone_cache = None;
    let mut zone_at = |at: Vec2, q: &[Vec2]| -> Option<Vec<Vec2>> {
        let s = ceiling_lines.as_ref()?;
        let loops = super::hatch::loops_at_lazy(s, at, &mut zone_cache).ok()?;
        let outer = loops.iter().find(|l| l.outer).or(loops.first())?;
        let z = cadaddy_geom::Polyline { vertices: outer.vertices.clone(), closed: true }.tessellate(1e-3);
        let (za, qa) = (cadaddy_geom::shoelace(&z).abs(), cadaddy_geom::shoelace(q).abs());
        let c = z.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / z.len().max(1) as f64);
        (z.len() >= 3 && za >= ZONE_MIN_SF * upf * upf && za <= qa * ZONE_MAX_SHARE && cadaddy_geom::point_in_polygon(q, c)).then_some(z)
    };
    // (tag height, its outline, the area it is a zone of)
    let mut areas: Vec<(f64, Vec<Vec2>, Option<usize>)> = Vec::new();
    let mut zones: Vec<(f64, Vec<Vec2>, Vec<Vec2>)> = Vec::new();
    for (i, (h, _, q)) in tagged.iter().enumerate() {
        let group: Vec<usize> = (0..tagged.len()).filter(|j| tagged.get(*j).is_some_and(|(_, _, o)| same_outline(o, q))).collect();
        let heights = |js: &[usize]| js.iter().filter_map(|j| tagged.get(*j).map(|t| t.0)).collect::<Vec<f64>>();
        let first = group.first().copied() == Some(i);
        if group.len() < 2 || heights(&group).iter().all(|g| (g - h).abs() <= ZONE_SAME_FT) {
            if first {
                areas.push((*h, q.clone(), None));
            }
            continue;
        }
        // The area's own tag: the first whose linework closes no zone of its own round it.
        let zoned: Vec<(usize, Option<Vec<Vec2>>)> = group.iter().map(|j| (*j, tagged.get(*j).and_then(|t| zone_at(t.1, q)))).collect();
        let owner = zoned.iter().find(|(_, z)| z.is_none()).or(zoned.first()).map(|(j, _)| *j);
        if owner == Some(i) {
            areas.push((*h, q.clone(), None));
            continue;
        }
        let owner_h = owner.and_then(|o| tagged.get(o)).map_or(*h, |t| t.0);
        let Some(z) = zoned.iter().find(|(j, _)| *j == i).and_then(|(_, z)| z.clone()) else { continue };
        // A second tag of the area's own height in a closed part of it: one ceiling still.
        if (owner_h - h).abs() <= ZONE_SAME_FT {
            continue;
        }
        zones.push((*h, z, q.clone()));
    }
    // Each zone after the areas, in the area it is a zone of.
    for (h, z, q) in zones {
        let parent = areas.iter().position(|a| a.2.is_none() && same_outline(&a.1, &q));
        areas.push((h, z, parent));
    }
    for (h, q, zone_of) in areas {
        let h = &h;
        // The grid: two families of evenly spaced lines inside the area.
        let inside: Vec<(Vec2, Vec2)> = lines.iter().copied().filter(|(a, b)| cadaddy_geom::point_in_polygon(&q, (*a + *b) * 0.5)).collect();
        let fams: Vec<(f64, f64, f64)> =
            families(&inside).into_iter().filter_map(|(ang, o)| spacing(&o).map(|g| (ang, g, o.first().copied().unwrap_or(0.0)))).collect();
        let grid = match fams.as_slice() {
            [a, b, ..] => {
                // `a` runs along `angle`; the crossing of a line of each family is the origin.
                let (ua, ub) = (Vec2::from_angle(a.0.to_radians()), Vec2::from_angle(b.0.to_radians()));
                let (na, nb) = (Vec2::new(-ua.y, ua.x), Vec2::new(-ub.y, ub.x));
                let det = na.cross(nb);
                let origin =
                    if det.abs() > 1e-9 { Vec2::new((a.2 * nb.y - b.2 * na.y) / det, (na.x * b.2 - nb.x * a.2) / det) } else { Vec2::new(0.0, 0.0) };
                let k = upf / 12.0;
                let r8 = |v: f64| (v / k * 8.0).round() / 8.0;
                // Spacing along the first family's lines is the second family's gap.
                Some(CeilingGrid { spacing_in: [r8(b.1), r8(a.1)], origin: [origin.x + offset.x, origin.y + offset.y], angle_deg: a.0 })
            }
            _ => None,
        };
        // The room: named inside the area on the RCP, else on the floor plan under it; a zone of
        // an area with none named inside it is in the area's room.
        let on_plan: Vec<Vec2> = q.iter().map(|p| *p + offset).collect();
        let parent_room = zone_of.and_then(|i| ceilings.get(i)).and_then(|(c, _)| c.room.clone());
        let room = sp
            .rooms
            .iter()
            .find(|r| notes.iter().any(|(_, n, nat, _)| cadaddy_geom::point_in_polygon(&q, *nat) && super::bspec::names_room(r, n)))
            .or_else(|| {
                sp.rooms.iter().find(|r| {
                    plan_notes.iter().any(|(_, n, nat, _)| cadaddy_geom::point_in_polygon(&on_plan, *nat) && super::bspec::names_room(r, n))
                })
            })
            // Known by its number alone: by that (every such room's name is blank).
            .map(|r| match r.number.as_deref().map(str::trim).filter(|n| !n.is_empty() && r.name.trim().is_empty()) {
                Some(n) => n.to_string(),
                None => r.name.clone(),
            });
        let (room, source) = match zone_of {
            Some(_) => {
                (room.or(parent_room), Some("a zone of the reflected ceiling plan inside the area round it, at its own height tag".to_string()))
            }
            None => (room, None),
        };
        let held: Vec<&str> = notes
            .iter()
            .filter(|(_, _, nat, _)| cadaddy_geom::point_in_polygon(&q, *nat))
            .chain(plan_notes.iter().filter(|(_, _, nat, _)| cadaddy_geom::point_in_polygon(&on_plan, *nat)))
            .map(|(_, n, _, _)| n.as_str())
            .take(MAX_ITEMS)
            .collect();
        rooms_in.push(
            sp.rooms
                .iter()
                .enumerate()
                .filter(|(_, r)| r.level.as_deref().is_none_or(|l| l.trim().eq_ignore_ascii_case(&level.name)))
                .filter(|(_, r)| held.iter().any(|n| super::bspec::names_room(r, n)))
                .map(|(i, _)| i)
                .collect(),
        );
        ceilings.push((
            CeilingArea { level: level.name.clone(), room, outline: moved(&q), height_ft: *h, grid, ceiling_type: None, guess: None, source },
            q,
        ));
    }
    // Soffits: hatched areas, at the note inside them (else a foot under the ceiling around).
    let mut soffits = Vec::new();
    for (q, _) in &hatches {
        let note = notes.iter().find(|(_, t, at, _)| {
            cadaddy_geom::point_in_polygon(q, *at) && (height_tag(t).is_some() || feet_inches(&t.to_ascii_uppercase()).is_some())
        });
        let around =
            ceilings.iter().find(|(_, o)| q.iter().all(|p| cadaddy_geom::point_in_polygon(o, *p) || o.contains(p))).map(|(c, _)| c.height_ft);
        let h = note
            .and_then(|(_, t, _, _)| feet_inches(&t.to_ascii_uppercase()))
            .map(|i| i / 12.0)
            .or(around.map(|a| a - 1.0))
            .unwrap_or(level.ceiling_ft - 1.0);
        soffits.push(Soffit {
            level: level.name.clone(),
            outline: moved(q),
            height_ft: h,
            soffit_type: None,
            top_ft: None,
            sides_ft: None,
            guess: None,
        });
    }
    // Fixtures and diffusers, centred in their grid tile.
    let mut items = Vec::new();
    for e in ents.iter().take(MAX_ITEMS) {
        let EntityKind::Insert(ins) = &e.kind else { continue };
        let on_layer = sp.role(&e.common.layer).is_some_and(|r| matches!(r.role, Role::Fixture | Role::Device)) || {
            let up = e.common.layer.to_ascii_uppercase();
            up.contains("LITE") || up.contains("LIGHT")
        };
        let Some(kind) = item_kind(&ins.block, on_layer) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let mut c = b.center();
        let in_area = ceilings.iter().find(|(_, q)| cadaddy_geom::point_in_polygon(q, c));
        if let Some(g) = in_area.and_then(|(a, _)| a.grid) {
            let k = upf / 12.0;
            let u = Vec2::from_angle(g.angle_deg.to_radians());
            let n = Vec2::new(-u.y, u.x);
            let o = Vec2::new(g.origin[0] - offset.x, g.origin[1] - offset.y);
            let (su, sn) = (g.spacing_in[0] * k, g.spacing_in[1] * k);
            let (cu, cn) = ((c - o).dot(u), (c - o).dot(n));
            let snap = |v: f64, s: f64| ((v / s - 0.5).round() + 0.5) * s;
            c = o + u * snap(cu, su) + n * snap(cn, sn);
        }
        let k = upf / 12.0;
        let r8 = |v: f64| (v / k * 8.0).round() / 8.0;
        items.push(CeilingItem {
            kind,
            block: ins.block.clone(),
            level: level.name.clone(),
            at: [c.x + offset.x, c.y + offset.y],
            size_in: [r8(b.width()), r8(b.height())],
            rotation_deg: ins.rotation.to_degrees(),
        });
    }
    let apply = bool_or(p, "apply", false);
    let result = json!({
        key::LEVEL: level.name,
        "offset": [offset.x, offset.y],
        "ceilings": ceilings.iter().map(|(c, _)| serde_json::to_value(c).unwrap_or(Value::Null)).collect::<Vec<_>>(),
        "soffits": serde_json::to_value(&soffits).unwrap_or(Value::Null),
        "items": serde_json::to_value(&items).unwrap_or(Value::Null),
        "applied": apply,
    });
    if apply {
        let lv = level.name.clone();
        sp.rcp.ceilings.retain(|c| c.level != lv);
        sp.rcp.soffits.retain(|c| c.level != lv);
        sp.rcp.items.retain(|c| c.level != lv);
        for ((c, _), held) in ceilings.iter().zip(&rooms_in) {
            for i in held {
                if let Some(r) = sp.rooms.get_mut(*i) {
                    r.ceiling_ft = Some(c.height_ft);
                }
            }
        }
        for (c, _) in &ceilings {
            let named = |r: &cadaddy_walk3d::SpecRoom, n: &str| {
                if r.name.trim().is_empty() { r.number.as_deref().is_some_and(|m| m.trim() == n) } else { r.name == n }
            };
            if let Some(r) = c.room.as_ref().filter(|n| !n.trim().is_empty()).and_then(|n| sp.rooms.iter_mut().find(|r| named(r, n))) {
                r.ceiling_ft = Some(c.height_ft);
            }
        }
        sp.rcp.ceilings.extend(ceilings.into_iter().map(|(c, _)| c));
        sp.rcp.soffits.extend(soffits);
        sp.rcp.items.extend(items);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(result)
}

// ---------------- building ----------------

/// The pieces of the line through `p` along `u` that lie inside the polygon (even-odd).
#[cfg(test)]
fn clip_line(poly: &[Vec2], p: Vec2, u: Vec2) -> Vec<(Vec2, Vec2)> {
    clip_line_loops(&[poly.to_vec()], p, u)
}

/// The pieces of the line through `p` along `u` that lie inside the loops (even-odd: a hole's
/// stretch is out).
fn clip_line_loops(loops: &[Vec<Vec2>], p: Vec2, u: Vec2) -> Vec<(Vec2, Vec2)> {
    let mut ts: Vec<f64> = Vec::new();
    for poly in loops {
        for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
            let e = *b - *a;
            let den = u.cross(e);
            if den.abs() < 1e-12 {
                continue;
            }
            let t = (*a - p).cross(e) / den;
            let s = (*a - p).cross(u) / den;
            if (0.0..1.0).contains(&s) {
                ts.push(t);
            }
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.chunks(2)
        .filter_map(|c| match c {
            [t0, t1] if t1 - t0 > 1e-9 => Some((p + u * *t0, p + u * *t1)),
            _ => None,
        })
        .collect()
}

/// A flat polygon at `z`, facing down.
fn panel(poly: &[Vec2], z: f64) -> Option<Mesh> {
    let tris = super::bspec::ear_clip(poly);
    if tris.is_empty() {
        return None;
    }
    let vertices = poly.iter().map(|q| Vec3::new(q.x, q.y, z)).collect();
    let id = |i: usize| u32::try_from(i).unwrap_or(0);
    let faces = tris.iter().map(|t| MeshFace { v: vec![id(t[0]), id(t[2]), id(t[1])], hidden: 0 }).collect();
    Some(super::bspec::seamless(Mesh { vertices, faces, kind: MeshKind::Polyface }))
}

/// An RCP area less the other areas of its level that lie inside it (its zones, Q6784), where
/// that leaves one outline with no hole (a zone against its walls); else the area as drawn (the
/// trade pieces take the zones out of its quantities either way).
fn without_zones<'a>(poly: &[Vec2], others: impl Iterator<Item = &'a CeilingArea>, upf: f64) -> Vec<Vec2> {
    use cadaddy_geom::PolyVertex;
    use cadaddy_geom::boolean::{BoolOp, boolean};
    let area = cadaddy_geom::shoelace(poly).abs();
    if poly.len() < 3 || area <= 0.0 {
        return poly.to_vec();
    }
    let ring = |p: &[Vec2]| p.iter().map(|q| PolyVertex { p: *q, ..PolyVertex::default() }).collect::<Vec<_>>();
    let tol = 1e-3 * upf / 12.0;
    let mut left = vec![ring(poly)];
    for o in others.take(64) {
        let z: Vec<Vec2> = o.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let za = cadaddy_geom::shoelace(&z).abs();
        let c = z.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / z.len().max(1) as f64);
        if z.len() < 3 || za >= area * ZONE_MAX_SHARE || !cadaddy_geom::point_in_polygon(poly, c) {
            continue;
        }
        let Ok(next) = boolean(&left, &[ring(&z)], BoolOp::Difference, tol) else { return poly.to_vec() };
        left = next;
    }
    match left.as_slice() {
        [one] if one.len() >= 3 && cadaddy_geom::shoelace(&one.iter().map(|v| v.p).collect::<Vec<_>>()) > 0.0 => one.iter().map(|v| v.p).collect(),
        _ => poly.to_vec(),
    }
}

// ---------------- a ceiling per room (Q6805) ----------------
//
// A reflected ceiling plan's height area gives a height (and a type) to every room inside it; the
// ceilings are still built per room, each bounded by its room's wall faces: an area drawn over
// several rooms (its partitions not on the RCP, or a tag whose area runs on through them) is never
// one ceiling across the walls between them. What of an area no traced room holds (a space the
// trace missed) is built as the area's own; what of a room no area covers keeps the room's ceiling.

/// A room (or corridor, stair) `model.build` traced on a level and built a ceiling over: its
/// outline (its walls' faces, plan units), the spec room it is, the label its ceiling is tagged
/// with, and that ceiling.
pub(crate) struct RoomSpace {
    pub(crate) level: String,
    pub(crate) outline: Vec<Vec2>,
    pub(crate) room: Option<usize>,
    pub(crate) label: String,
    pub(crate) ceiling: Option<Handle>,
}

/// A ceiling piece: its outer loop, then its holes (plan units).
type Piece = Vec<Vec<Vec2>>;

/// The least of a room's part under an area that is a ceiling (square feet, mean width feet): less
/// is the area's outline grazing past the room's wall face.
const ROOM_PART: (f64, f64) = (1.0, 0.5);
/// The least of an area no room holds, or of a room no area covers, that is a ceiling of its own
/// (a closet's floor; the strips under the walls between rooms are less).
const LEFTOVER: (f64, f64) = (16.0, 1.5);

/// `a` op `b` (each even-odd loops of straight sides), as loops; None when too complex to do.
pub(crate) fn boolean_loops(a: &[Vec<Vec2>], b: &[Vec<Vec2>], op: cadaddy_geom::boolean::BoolOp, tol: f64) -> Option<Vec<Vec<Vec2>>> {
    let pv = |q: &Vec<Vec2>| q.iter().map(|p| cadaddy_geom::PolyVertex { p: *p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect::<Vec<_>>();
    let (a, b): (Vec<_>, Vec<_>) = (a.iter().map(pv).collect(), b.iter().map(pv).collect());
    let out = cadaddy_geom::boolean::boolean(&a, &b, op, tol).ok()?;
    Some(out.into_iter().map(|l| l.into_iter().map(|v| v.p).collect::<Vec<_>>()).filter(|l| l.len() >= 3).collect())
}

/// Loops (outer counter-clockwise, holes clockwise) grouped as pieces: each outer loop with the
/// holes inside it.
fn pieces_of(loops: Vec<Vec<Vec2>>) -> Vec<Piece> {
    let (outer, holes): (Vec<Vec<Vec2>>, Vec<Vec<Vec2>>) = loops.into_iter().partition(|l| cadaddy_geom::shoelace(l) > 0.0);
    let mut out: Vec<Piece> = outer.into_iter().map(|o| vec![o]).collect();
    for h in holes {
        let Some(at) = h.first().copied() else { continue };
        // The smallest outer loop round it.
        let host = out
            .iter_mut()
            .filter(|p| p.first().is_some_and(|o| cadaddy_geom::point_in_polygon(o, at)))
            .min_by(|x, y| piece_area(x).total_cmp(&piece_area(y)));
        if let Some(p) = host {
            p.push(h);
        }
    }
    out
}

/// A piece's area (plan units²): its outer loop's less its holes'.
fn piece_area(p: &Piece) -> f64 {
    p.iter().map(|l| cadaddy_geom::shoelace(l).abs()).enumerate().map(|(i, a)| if i == 0 { a } else { -a }).sum::<f64>().max(0.0)
}

/// Whether a piece is at least `least` (square feet, mean width feet: twice its area over its
/// perimeter, a strip's width).
fn piece_kept(p: &Piece, upf: f64, least: (f64, f64)) -> bool {
    let a = piece_area(p);
    let perimeter: f64 = p.iter().map(|l| l.iter().zip(l.iter().cycle().skip(1)).map(|(x, y)| x.dist(*y)).sum::<f64>()).sum();
    perimeter > 0.0 && a / (upf * upf) >= least.0 && 2.0 * a / perimeter >= least.1 * upf
}

/// A piece as a flat mesh at `z`, facing down.
fn piece_panel(p: &Piece, z: f64) -> Option<Mesh> {
    match p.as_slice() {
        [outer] => panel(outer, z),
        _ => {
            let tris = cadaddy_doc::triangulate(p);
            if tris.is_empty() {
                return None;
            }
            let vertices = p.iter().flatten().map(|q| Vec3::new(q.x, q.y, z)).collect();
            let id = |i: usize| u32::try_from(i).unwrap_or(0);
            let faces = tris.iter().map(|t| MeshFace { v: vec![id(t[0]), id(t[2]), id(t[1])], hidden: 0 }).collect();
            Some(super::bspec::seamless(Mesh { vertices, faces, kind: MeshKind::Polyface }))
        }
    }
}

/// The tag of a piece's plan area, square feet.
fn piece_area_tag(p: &Piece, upf: f64) -> Option<RawTag> {
    let sf = piece_area(p) / (upf * upf);
    (sf.is_finite() && sf > 0.0 && upf.is_finite() && upf > 0.0).then(|| tag_of("area_sf", &format!("{}", (sf * 100.0).round() / 100.0)))
}

/// Each RCP area cut at the rooms on its level: per area, its pieces with the room space each is
/// in (None: no traced room holds it; an area on a level with no traced rooms is one piece);
/// and per room space, whether an area covers part of it.
fn area_pieces(sp: &BuildingSpec, spaces: &[RoomSpace], upf: f64) -> (Vec<Vec<(Option<usize>, Piece)>>, Vec<bool>) {
    use cadaddy_geom::boolean::BoolOp;
    let tol = upf / 12.0 * 0.05;
    let mut covered = vec![false; spaces.len()];
    let mut out = Vec::new();
    for c in sp.rcp.ceilings.iter().take(MAX_ITEMS) {
        let poly: Vec<Vec2> = c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        // The zones of the plan inside it are their own ceilings (Q6784): taken out of it.
        let poly = without_zones(&poly, sp.rcp.ceilings.iter().filter(|o| o.level == c.level && !std::ptr::eq(*o, c)), upf);
        let level = sp.level(&c.level).map_or(c.level.as_str(), |l| l.name.as_str());
        let bounds = Bounds2::from_points(poly.iter().copied());
        let mine: Vec<(usize, &RoomSpace)> = spaces
            .iter()
            .enumerate()
            .filter(|(_, s)| s.outline.len() >= 3 && s.level.trim().eq_ignore_ascii_case(level.trim()))
            .take(MAX_ITEMS)
            .collect();
        if poly.len() < 3 || mine.is_empty() || bounds.is_empty() {
            out.push(vec![(None, vec![poly])]);
            continue;
        }
        let mut pieces: Vec<(Option<usize>, Piece)> = Vec::new();
        let mut rest = Some(vec![poly.clone()]);
        for (si, s) in mine {
            if !bounds.intersects(&Bounds2::from_points(s.outline.iter().copied())) {
                continue;
            }
            let room = std::slice::from_ref(&s.outline);
            let Some(inside) = boolean_loops(room, std::slice::from_ref(&poly), BoolOp::Intersection, tol) else { continue };
            let parts: Vec<Piece> = pieces_of(inside).into_iter().filter(|p| piece_kept(p, upf, ROOM_PART)).collect();
            if parts.is_empty() {
                continue;
            }
            if let Some(c) = covered.get_mut(si) {
                *c = true;
            }
            pieces.extend(parts.into_iter().map(|p| (Some(si), p)));
            rest = rest.and_then(|r| boolean_loops(&r, room, BoolOp::Difference, tol));
        }
        // What no room holds: the area's own when room-sized (a space the trace missed), never the
        // strips under the walls between the rooms. Cut too complex: the area whole, as before.
        match rest {
            Some(r) => pieces.extend(pieces_of(r).into_iter().filter(|p| piece_kept(p, upf, LEFTOVER)).map(|p| (None, p))),
            None if pieces.is_empty() => pieces.push((None, vec![poly])),
            None => {}
        }
        out.push(pieces);
    }
    (out, covered)
}

/// What of a room space no RCP area on its level covers, room-sized.
fn uncovered(sp: &BuildingSpec, s: &RoomSpace, upf: f64) -> Vec<Piece> {
    use cadaddy_geom::boolean::BoolOp;
    let tol = upf / 12.0 * 0.05;
    let bounds = Bounds2::from_points(s.outline.iter().copied());
    let mut rest = vec![s.outline.clone()];
    for c in sp.rcp.ceilings.iter().take(MAX_ITEMS) {
        let level = sp.level(&c.level).map_or(c.level.as_str(), |l| l.name.as_str());
        let poly: Vec<Vec2> = c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        if poly.len() < 3 || !level.trim().eq_ignore_ascii_case(s.level.trim()) || !bounds.intersects(&Bounds2::from_points(poly.iter().copied())) {
            continue;
        }
        match boolean_loops(&rest, &[poly], BoolOp::Difference, tol) {
            Some(r) => rest = r,
            None => return Vec::new(),
        }
    }
    pieces_of(rest).into_iter().filter(|p| piece_kept(p, upf, LEFTOVER)).collect()
}

/// The RCP's ceilings, grids, soffits and items into model space (sheet units). On a level with
/// RCP ceilings they replace the level's ceiling and the ceilings of the rooms (`spaces`, the rooms
/// the build traced and ceiled) an area covers: each area cut at those rooms' outlines, a ceiling
/// per room at the area's height; the rest of a room an area covers part of keeps its own. The
/// counts.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec, spaces: &[RoomSpace]) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let k = upf / 12.0;
    let levels: Vec<&str> = sp.rcp.ceilings.iter().map(|c| c.level.as_str()).collect();
    let (cut, covered) = area_pieces(sp, spaces, upf);
    // A room no area covers keeps its ceiling; one an area covers part of keeps the rest of it
    // (its own tags and height).
    let kept: std::collections::HashSet<Handle> = spaces.iter().zip(&covered).filter(|(_, c)| !**c).filter_map(|(s, _)| s.ceiling).collect();
    let mut rest_of_rooms: Vec<(Vec<RawTag>, f64, Vec<Piece>)> = Vec::new();
    for (s, _) in spaces.iter().zip(&covered).filter(|(_, c)| **c) {
        let Some(e) = s.ceiling.and_then(|h| d.model.get(h)) else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let Some(z) = m.vertices.first().map(|v| v.z) else { continue };
        let left = uncovered(sp, s, upf);
        if !left.is_empty() {
            let tags: Vec<RawTag> = e.common.xdata.iter().filter(|t| !t.value.starts_with("area_sf:")).cloned().collect();
            rest_of_rooms.push((tags, z, left));
        }
    }
    let replaced: Vec<Handle> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).as_deref() == Some("ceiling") && !super::overrides::hand_made(e))
        .filter(|e| super::bspec::made_level(e).is_some_and(|l| levels.iter().any(|x| x.eq_ignore_ascii_case(&l))))
        .filter(|e| !kept.contains(&e.handle))
        .map(|e| e.handle)
        .collect();
    for h in &replaced {
        d.model.remove(*h);
    }
    for (layer, color) in [("3D-Ceiling-Grid", 252), ("3D-Lights", 2), ("3D-Diffusers", 251)] {
        if d.layer(layer).is_none() {
            d.layers.push(cadaddy_doc::Layer { name: layer.into(), color: cadaddy_doc::color::Color::Index(color), ..cadaddy_doc::Layer::default() });
        }
    }
    // After the source: `room:<name>`, `type:<ceiling or soffit type>` (IFC's materials, views).
    let tag = |part: &str, level: &str, extra: Vec<String>| {
        let t = |code: i32, v: String| RawTag { code, value: v };
        let mut x =
            vec![t(1001, super::wallgen::APP.into()), t(1000, part.into()), t(1000, level.chars().take(255).collect()), t(1000, Handle(0).hex())];
        x.extend(extra.into_iter().map(|v| t(1000, v.chars().take(255).collect())));
        x
    };
    let add = |d: &mut Drawing, layer: &str, xdata: Vec<RawTag>, m: Mesh| {
        !m.faces.is_empty()
            && d.add(&Space::Model, Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).is_ok()
    };
    let (mut ceilings, mut grids, mut soffits, mut lights, mut diffusers) = (0, 0, 0, 0, 0);
    for (c, pieces) in sp.rcp.ceilings.iter().take(MAX_ITEMS).zip(&cut) {
        let Some(level) = sp.level(&c.level) else { continue };
        let z = (level.elevation_ft + c.height_ft) * upf;
        // A piece no traced room holds is the area's room's, unless the area's pieces in rooms
        // already name the rooms it covers.
        let in_rooms = pieces.iter().any(|(s, _)| s.is_some());
        for (space, piece) in pieces {
            let (label, spec_room) = match space.and_then(|i| spaces.get(i)) {
                Some(s) => (Some(s.label.clone()).filter(|l| !l.trim().is_empty()), s.room.and_then(|i| sp.rooms.get(i))),
                None if in_rooms => (None, None),
                None => (c.room.clone(), c.room.as_deref().and_then(|room| spec_room_of(sp, &level.name, room))),
            };
            // A room its finish schedule leaves open to the structure gets no ceiling (Q6773).
            if spec_room.is_some_and(super::finishsched::no_ceiling) {
                continue;
            }
            let mut extra: Vec<String> = label.iter().map(|r| format!("room:{r}")).collect();
            extra.extend(c.ceiling_type.iter().map(|t| format!("type:{t}")));
            // An area the plan doesn't type takes its room's (`rcp.type`).
            let typed = c.ceiling_type.as_deref().is_some_and(|t| !t.trim().is_empty());
            if typed {
                extra.extend(c.guess.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(|g| tag_of("type_guess", g).value));
            } else if let Some(r) = spec_room {
                extra.extend(room_type_tags(r).into_iter().map(|t| t.value));
            }
            // What the build knew of it, its properties (Q6595): its room's number, name and
            // finish, the RCP's height and where it was read, its type's assembly and finish, its
            // area.
            let ty = if typed { c.ceiling_type.clone() } else { spec_room.and_then(|r| r.ceiling_type.clone()) };
            let mut known: Vec<RawTag> = spec_room.map(room_tags).unwrap_or_default();
            let from = c.source.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("the reflected ceiling plan's height tag");
            known.extend(height_tags(c.height_ft, cadaddy_doc::props::SourceKind::Print, from));
            known.extend(type_detail_tags(sp, ty.as_deref(), false));
            known.extend(piece_area_tag(piece, upf));
            extra.extend(known.into_iter().map(|t| t.value));
            if let Some(m) = piece_panel(piece, z)
                && add(d, "3D-Ceilings", tag("ceiling", &level.name, extra.clone()), m)
            {
                ceilings += 1;
            }
            if let Some(g) = c.grid {
                // Tees 1" wide and 1½" deep hanging from the ceiling, both ways across the piece.
                let u = Vec2::from_angle(g.angle_deg.to_radians());
                let n = Vec2::new(-u.y, u.x);
                let o = Vec2::new(g.origin[0], g.origin[1]);
                let mut m = super::wallgen::empty_mesh();
                for (dir, across, step) in [(u, n, g.spacing_in[1] * k), (n, u, g.spacing_in[0] * k)] {
                    let offs: Vec<f64> = piece.iter().flatten().map(|p| (*p - o).dot(across)).collect();
                    let (lo, hi) = offs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
                    if step.is_nan() || step <= 1e-9 || !lo.is_finite() || (hi - lo) / step > 2_000.0 {
                        continue;
                    }
                    let mut i = (lo / step).ceil();
                    while i * step <= hi {
                        for (a, b) in clip_line_loops(piece, o + across * (i * step), dir) {
                            super::wallgen::add_box(&mut m, a, b, k, z - 1.5 * k, z);
                        }
                        i += 1.0;
                    }
                }
                // The grid hangs in the piece's ceiling: it is that ceiling's (its room, height,
                // type as `ceiling_type:`: a `type:` tag would make the grid a covering of its own).
                let of_ceiling: Vec<String> = extra
                    .iter()
                    .filter(|v| !v.starts_with("area_sf:") && !v.starts_with("type_source:") && !v.starts_with("type_guess:"))
                    .map(|v| v.strip_prefix("type:").map_or_else(|| v.clone(), |t| format!("ceiling_type:{t}")))
                    .collect();
                if add(d, "3D-Ceiling-Grid", tag("grid", &level.name, of_ceiling), m) {
                    grids += 1;
                }
            }
        }
    }
    // The rest of each room an area covers part of: the room's own ceiling there.
    let mut room_parts = 0;
    for (tags, z, left) in rest_of_rooms {
        for piece in &left {
            let mut xdata = tags.clone();
            xdata.extend(piece_area_tag(piece, upf));
            if let Some(m) = piece_panel(piece, z)
                && add(d, super::wallgen::layer_of(cadaddy_walk3d::Part::Ceiling), xdata, m)
            {
                room_parts += 1;
            }
        }
    }
    for sf in sp.rcp.soffits.iter().take(MAX_ITEMS) {
        let Some(level) = sp.level(&sf.level) else { continue };
        let poly: Vec<Vec2> = sf.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        let z = (level.elevation_ft + sf.height_ft) * upf;
        let top = sf
            .top_ft
            .filter(|t| t.is_finite() && *t > sf.height_ft)
            .unwrap_or_else(|| sp.rcp.ceilings.iter().filter(|c| c.level == sf.level).map(|c| c.height_ft).fold(level.ceiling_ft, f64::max));
        // A soffit hung from the structure goes on past the ceiling.
        let st = sf.soffit_type.as_ref().and_then(|n| sp.soffit_types.iter().find(|t| t.name.eq_ignore_ascii_case(n)));
        let past = st.filter(|t| t.hangs_from == cadaddy_walk3d::Hang::Structure).map_or(0.0, |t| t.above_ceiling_in.clamp(0.0, 120.0) / 12.0);
        let mut extra: Vec<String> = sf.soffit_type.iter().map(|t| format!("type:{t}")).collect();
        // Its properties (Q6595): the room of the RCP ceiling it hangs in, its height, its type's
        // assembly and finish, its area.
        let mid = poly.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / poly.len().max(1) as f64);
        let host = sp
            .rcp
            .ceilings
            .iter()
            .filter(|c| c.level == sf.level)
            .find(|c| cadaddy_geom::point_in_polygon(&c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>(), mid));
        let mut known: Vec<RawTag> = Vec::new();
        if let Some(room) = host.and_then(|c| c.room.as_deref()).map(str::trim).filter(|r| !r.is_empty()) {
            known.push(tag_of(key::ROOM, room));
            known.extend(
                spec_room_of(sp, &level.name, room).map(room_tags).unwrap_or_default().into_iter().filter(|t| !t.value.starts_with("finish")),
            );
        }
        known.extend(height_tags(sf.height_ft, cadaddy_doc::props::SourceKind::Print, "the reflected ceiling plan's soffit"));
        known.extend(type_detail_tags(sp, sf.soffit_type.as_deref(), true));
        known.extend(area_tag(&poly, upf));
        extra.extend(known.into_iter().map(|t| t.value));
        // Its underside and the drop round its edge up to the ceiling.
        if let Some(m) = super::bspec::prism(&poly, z, (level.elevation_ft + top + past) * upf)
            && add(d, "3D-Ceilings", tag("soffit", &level.name, extra), m)
        {
            soffits += 1;
        }
    }
    for it in sp.rcp.items.iter().take(MAX_ITEMS) {
        let Some(level) = sp.level(&it.level) else { continue };
        let at = Vec2::new(it.at[0], it.at[1]);
        let h = sp
            .rcp
            .ceilings
            .iter()
            .find(|c| c.level == it.level && cadaddy_geom::point_in_polygon(&c.outline.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>(), at))
            .map_or(level.ceiling_ft, |c| c.height_ft);
        let z = (level.elevation_ft + h) * upf;
        let (w, dpt) = (it.size_in[0] * k, it.size_in[1] * k);
        let a = at - Vec2::new(w / 2.0, 0.0);
        let b = at + Vec2::new(w / 2.0, 0.0);
        let mut m = super::wallgen::empty_mesh();
        let depth = if it.kind == ItemKind::Fixture { 4.0 * k } else { 2.0 * k };
        super::wallgen::add_box(&mut m, a, b, dpt, z - depth, z);
        let (layer, part) = if it.kind == ItemKind::Fixture { ("3D-Lights", "light") } else { ("3D-Diffusers", "diffuser") };
        if add(d, layer, tag(part, &level.name, vec![format!("block:{}", it.block)]), m) {
            if it.kind == ItemKind::Fixture {
                lights += 1;
            } else {
                diffusers += 1;
            }
        }
    }
    json!({
        "rcpCeilings": ceilings, "grids": grids, "soffits": soffits, "lights": lights, "diffusers": diffusers,
        "replacedCeilings": replaced.len(), "roomCeilingsKept": kept.len(), "roomCeilingParts": room_parts
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_kinds_and_spacing() {
        assert_eq!(height_tag("9'-0\" A.F.F."), Some(9.0));
        assert_eq!(height_tag("CLG 8'-6\""), Some(8.5));
        assert_eq!(height_tag("9'-0\""), None);
        assert_eq!(item_kind("2X4 TROFFER", false), Some(ItemKind::Fixture));
        assert_eq!(item_kind("SD-1", false), Some(ItemKind::Diffuser));
        assert_eq!(item_kind("CHAIR", false), None);
        assert_eq!(item_kind("A", true), Some(ItemKind::Fixture));
        assert_eq!(spacing(&[0.0, 24.0, 48.0, 72.0]), Some(24.0));
        assert_eq!(spacing(&[0.0, 24.0]), None);
        let poly = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
        let pieces = clip_line(&poly, Vec2::new(-5.0, 4.0), Vec2::new(1.0, 0.0));
        assert_eq!(pieces.len(), 1);
        assert!((pieces[0].0.x - 0.0).abs() < 1e-9 && (pieces[0].1.x - 10.0).abs() < 1e-9);
    }

    /// An RCP area round a room wholly inside it (Q6805): the room's part, and the rest of the
    /// area a ring round it (a piece with a hole) built as the area's own, its mesh and grid
    /// lines leaving the room out; a room past the area untouched; a sliver dropped.
    #[test]
    fn an_area_is_cut_at_the_rooms_inside_it() {
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let sp: BuildingSpec = serde_json::from_value(json!({
            "units_per_foot": 12.0,
            "levels": [{"name": "L1", "elevation_ft": 0.0, "height_ft": 12.0, "ceiling_ft": 9.0}],
            "rcp": {"ceilings": [{"level": "L1", "outline": [[0, 0], [480, 0], [480, 480], [0, 480]], "height_ft": 8.0}]}
        }))
        .unwrap();
        let space = |outline: Vec<Vec2>| RoomSpace { level: "L1".into(), outline, room: None, label: String::new(), ceiling: None };
        // Inside; past the area's east side; grazing it by ½".
        let spaces = [space(sq(120.0, 120.0, 240.0, 240.0)), space(sq(600.0, 0.0, 700.0, 100.0)), space(sq(479.5, 300.0, 600.0, 400.0))];
        let (cut, covered) = area_pieces(&sp, &spaces, 12.0);
        assert_eq!(covered, vec![true, false, false]);
        let pieces = &cut[0];
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        let (room, ring) = (&pieces[0], &pieces[1]);
        assert_eq!(room.0, Some(0));
        assert!((piece_area(&room.1) - 120.0 * 120.0).abs() < 1e-6);
        assert_eq!((ring.0, ring.1.len()), (None, 2), "the area less the room: an outer loop and a hole");
        assert!((piece_area(&ring.1) - (480.0 * 480.0 - 120.0 * 120.0)).abs() < 1e-6, "a grazed room takes nothing of it");
        let m = piece_panel(&ring.1, 96.0).unwrap();
        let tri_area: f64 = m
            .faces
            .iter()
            .map(|f| {
                let p = |i: usize| m.vertices[f.v[i] as usize];
                let (a, b, c) = (p(0), p(1), p(2));
                ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() / 2.0
            })
            .sum();
        assert!((tri_area - piece_area(&ring.1)).abs() < 1e-6, "the mesh covers the ring only: {tri_area}");
        // A grid line across the middle stops at the room.
        let runs = clip_line_loops(&ring.1, Vec2::new(-10.0, 180.0), Vec2::new(1.0, 0.0));
        let xs: Vec<(f64, f64)> = runs.iter().map(|(a, b)| (a.x.round(), b.x.round())).collect();
        assert_eq!(xs, vec![(0.0, 120.0), (240.0, 480.0)]);
        // What of the room past the area isn't under it: nothing (it's all outside); the inside
        // room's rest: nothing.
        assert!(uncovered(&sp, &spaces[0], 12.0).is_empty());
        assert_eq!(uncovered(&sp, &spaces[1], 12.0).len(), 1);
    }
}
