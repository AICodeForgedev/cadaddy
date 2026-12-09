//! One building element by hand (Q6686): `element.add`, `element.edit`, `element.move`,
//! `element.delete` and `element.list` place, change, move or take out ANY building element —
//! a joist, beam, truss, column, wall, slab, door, window, cabinet run, bed, piece of equipment,
//! device or luminaire, or any other family — where the sheets put it, when the builders miss it
//! or get it wrong. An agent (or a person) completes the model the way the field does.
//!
//! **A normal model element.** What it is comes from the rules data (`elementadd.json`): its
//! family's shape (a member along a line, a body at a point, a slab of an outline, an opening in
//! a wall), the build part every reader takes it by (a framing piece is a `framing` trade piece
//! `atom:joist` as `bim.atoms.build` lays one, a cabinet `casework`, a bed `furniture`, a door
//! `door`…), its layer and its generic size and height, each with its basis. The element carries
//! the same build tags and properties its builder writes, so every view, the takeoff, the BOM,
//! the count index, `bim.clash`, `bim.element`, IFC and the AR export take it as they take the
//! builder's own. A family the data does not list is a generic element of that name.
//!
//! **Kept through every build.** It is hand-made (the build tag `hand:placed`) and recorded as an
//! `add` override when placed (`override.list`), so no build removes it — `model.build` of the
//! whole model or of OTHER parts, `bim.atoms.build`, a ceiling or hoistway rebuild — and every
//! rebuild puts it back as it stands, its later edits and properties included. `override.revert`
//! takes it back out; `element.delete` does the same. The command is deterministic, so a script
//! of corrections replays it on a rebuilt model.
//!
//! **Never passes for drawn by the engineer.** It carries its provenance (`made`: drawn, derived
//! or inferred, with its basis), the sheet it came from, who placed it (user or agent) and an
//! `unsure` flag; a value the rules data filled in has the rule as its source.
//!
//! How it was placed is kept on it (XDATA `CADADDY_PLACED`), so `element.edit` and
//! `element.move` lay its body out again from the changed values.

use cadaddy_mepfix::key;
use std::collections::BTreeMap;

use cadaddy_doc::overrides::{self, Author};
use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, RawTag, Space};
use cadaddy_geom::Vec2;
use cadaddy_walk3d::{BuildingSpec, Made};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

const RULES: &str = include_str!("elementadd.json");

const ADD: &str = "element.add";
const EDIT: &str = "element.edit";
const MOVE: &str = "element.move";
const DELETE: &str = "element.delete";
const LIST: &str = "element.list";

/// The XDATA application holding how an element was placed.
pub(crate) const PLACED_APP: &str = "CADADDY_PLACED";
/// The build tag value of an element placed by hand (`hand:placed`).
const PLACED: &str = "placed";

/// Points of a line or an outline, properties one call sets, characters of a text kept (hostile
/// input), largest size (inches), farthest coordinate, largest plan move (drawing units) and
/// elements listed per page.
const MAX_POINTS: usize = 500;
/// Openings one outline element takes.
const MAX_HOLES: usize = 200;
const MAX_PROPS: usize = 64;
const MAX_TEXT: usize = 200;
const MAX_KEY: usize = 64;
const MAX_SIZE_IN: f64 = 1200.0;
const MAX_COORD: f64 = 1e9;
const MAX_PAGE: usize = 500;
/// How far under its floor (feet) an element may sit, and how far above it at most.
const MAX_UNDER_FT: f64 = 50.0;
const MAX_OVER_FT: f64 = 1000.0;
/// How far (feet) a door or window looks for its wall when none is named.
const WALL_REACH_FT: f64 = 2.0;
/// The thickest wall a host is read as (feet).
const MAX_WALL_FT: f64 = 6.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new(ADD, "Add", run_add).params(concat!(
            "{family: text (joist, rim, blocking, truss, rafter, header, plate, stud, beam, column, footing, brace, wall, floor, ceiling, roof, soffit, railing, door, window, base_cabinet, wall_cabinet, tall_cabinet, countertop, shelving, casework, bed, desk, table, chair, sofa, dresser, wardrobe, furniture, equipment, device, light, plumbing_fixture, door_hardware (an item of a door's hardware set: hinge, lockset, closer… by `kind`), tree, shrub (a plant: a trunk under a round crown of its spread, size_in [spread, spread, height]; `points` its crown's outline on the plan), or any other name: a generic element of that name, taken off by the piece; ducts, pipes, terminals and conduit go in with mep.add / conduit.route), ",
            "level?: name (default the host's), ",
            "start?: [x, y], end?: [x, y] | points?: [[x, y], ...] (a member, wall, railing or cabinet run along a line; a slab, ceiling or roof by its closed outline) | at?: [x, y] (a column, piece, device, door or window; with rotation_deg), unit?: drawing|ft|in (of every plan coordinate; default drawing units), ",
            "holes?: [[[x, y], ...], ...] (an outline's openings, each a closed outline inside it: a pit, a shaft, a stair well, a hatch; its body, area and volume are the outline's less them), cut_by?: [hex] (elements whose plan outline is an opening in it: a shaft, pit, stair or hoistway, a closed polyline drawn round one), ",
            "host?: hex (a wall: a door or window in it, a piece against its face on the side of `at`, turned along it; a ceiling: hung under it; a floor, slab or roof: set on it; a door or window: an item of its hardware on it, at its middle unless `at`), justify?: center|left|right (a line's body beside its line, left = to the left going start to end; default center), rotation_deg?: degrees (a point's, counter-clockwise from +x), ",
            "size?: text (nominal lumber \"2x10\", or inches \"36x24x30\"), size_in?: [across, vertical] (a line) | [width, depth, height] or [width, depth] (a point) | [width, height] or [width, depth, height] (a door or window; depth default the wall's) | [thickness] (an outline): inches, a height of 0 = to the level above, ",
            "bottom_ft?: feet (its underside over its level's floor) | top_ft?: feet (its top over the floor) | elevation_ft?: feet (its underside, absolute); default the family's (a joist's top under the floor above, a cabinet on the floor, a light in the ceiling), ",
            "type?: text (type name or what it is bought as), kind?: text (a device's or equipment's kind: receptacle, smoke_detector, ahu…), tag?: text (its mark), type_mark?, material?, spec_section?, circuit?, panel?: text, properties?: object (name → value), ",
            "made?: drawn|derived|inferred (default drawn with a sheet, else inferred), sheet?: text (where it is drawn), basis?: text (why it is there), unsure?: bool, note?: text, by?: user|agent (default the caller), ",
            "repeat?: {count (at most 2000), spacing_in: inches, direction?: [dx, dy] (default square to a line, to its left; a point's +y), properties?: object (name → [one value per copy, in order]: a coat number, a mark; over `properties`)}, ",
            "plant?: {caliper_in?: inches (its trunk; default the family's, a shrub none), clear_trunk_ft?: feet (its branching height over its grade; default a third of its height)} (a tree or shrub), ",
            "truss?: {profile?: mono|common|peak|flat|<truss type words> (default from type, kind and tag: MONO, KICKER, JACK one slope; COMMON, GABLE, SCISSOR a peak; else flat), heel_in?: inches, pitch?: rise per 12, high_end?: start|end (a mono's; default end), top_chord?, bottom_chord?, webs?: nominal lumber (\"2x4\")} (a truss: its size_in vertical is its overall height; a sloped one is built as its chords and webs along its profile, a flat one as its envelope)",
            "} → {element: {handle, family, part, kind, level, type, size_in, bottom_ft, top_ft, length_ft, override}, elements: [handle], count}: a normal model element, kept through every build (an add override, override.list)"
        )),
        CommandSpec::new(EDIT, "Edit", run_edit).params(concat!(
            "{handle: hex (an element element.add placed), and any of element.add's values to change, type, kind, tag, size, size_in, start, end, points, at, rotation_deg, justify, bottom_ft, top_ft, elevation_ft, level, properties (null removes one), truss, plant, made, sheet, basis, unsure, note, by, unit, holes (all of an outline's openings; [] fills them in), cut_by, add_holes?: [[[x, y], ...], ...] (openings added to the ones it has), remove_holes?: [[x, y], ...] (each opening round one of these points is filled back in)}",
            " → {element}: laid out again from the changed values in place (its handle, properties and takeoff line kept); its other properties stay"
        )),
        CommandSpec::new(MOVE, "Move", run_move).params(concat!(
            "{handle: hex, delta_ft?: [dx, dy, dz?] (feet), to?: [x, y] (where its start or point goes; with unit), rotate_deg?: degrees (about its start or point), level?: name (onto another level, the same height over its floor), by?: user|agent (who a generated one's move override is recorded for; default the caller)}",
            " → {element}: an element element.add placed moves; a generated one is recorded as a move override (kept through rebuilds)"
        )),
        CommandSpec::new(DELETE, "Delete", run_delete).params(
            "{handle: hex, note?: text, by?: user|agent (who a generated one's delete override is recorded for; default the caller)} → {deleted, override?}: an element element.add placed is taken out (its add override with it); a generated one is recorded as a delete override (left out of every rebuild; override.revert puts it back)",
        ),
        CommandSpec::new(LIST, "Elements", run_list)
            .params(
                "{family?: text, level?: name, cursor?: offset, limit?: count (100, at most 500)} → {elements: [{handle, family, part, kind, level, type, tag, size_in, bottom_ft, top_ft, length_ft, made, sheet, basis, unsure, by, override}], total, families: {family: count}, next_cursor?}: the elements placed by hand",
            )
            .noundo(),
    ]
}

// ─── Rules data ──────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Z {
    from: String,
    anchor: String,
    offset_in: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Family {
    family: String,
    aliases: Vec<String>,
    shape: String,
    part: String,
    trade: String,
    atom: String,
    /// A trade's piece bought by its kind (an item of a door's hardware set: a hinge, a closer):
    /// the kind asked for is the piece, `atom` when none is.
    atom_from_kind: bool,
    element: String,
    layer: String,
    size: String,
    size_in: Vec<f64>,
    z: Z,
    /// A plant (a tree, a shrub): its body is a trunk under a round crown, not a box.
    plant: Option<PlantRule>,
    basis: String,
}

/// A plant family's trunk by rule (Q6975): its caliper when the schedule gives none (0: no
/// trunk) and its clear-trunk (branching) height as a share of its height.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
struct PlantRule {
    caliper_in: f64,
    clear_trunk_ratio: f64,
}

/// How a plant's body is faceted: its crown's sides round and bands up, its trunk's sides.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct PlantBody {
    crown_sides: usize,
    crown_bands: usize,
    trunk_sides: usize,
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Generic {
    line_size_in: Vec<f64>,
    point_size_in: Vec<f64>,
    outline_size_in: Vec<f64>,
    layer: String,
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Mep {
    families: Vec<String>,
    #[serde(rename = "use")]
    use_: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Rules {
    families: Vec<Family>,
    generic: Generic,
    mep: Mep,
    lumber: BTreeMap<String, Value>,
    hosted_proud_in: f64,
    hosted_proud_basis: String,
    max_repeat: usize,
    plant_body: PlantBody,
}

fn rules() -> Rules {
    serde_json::from_str(RULES).unwrap_or_default()
}

/// A family name as compared: lower case, `_` and `-` as spaces, single spaces.
fn norm(s: &str) -> String {
    s.to_ascii_lowercase().replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Nominal sawn lumber (`2x10`) as its dressed [across, deep] inches, by the rules' lumber table
/// (Q6742: a framing plan's `2X8 @ 16" O.C.`, a layout's `2X12 BY OTHERS`).
pub(crate) fn lumber_size(size: &str) -> Option<[f64; 2]> {
    rules().lumber(size)
}

/// The dressed sizes the rules' lumber table lists for a nominal thickness (`2` for 2x), shallowest
/// first: [across, deep] inches each.
pub(crate) fn lumber_sizes(thick: u32) -> Vec<[f64; 2]> {
    let r = rules();
    let prefix = format!("{thick}x");
    let mut out: Vec<[f64; 2]> = r.lumber.keys().filter(|k| k.starts_with(&prefix)).filter_map(|k| r.lumber(k)).collect();
    out.sort_by(|a, b| a[1].total_cmp(&b[1]));
    out
}

/// Whether a host is a door or window: what is placed on it (an item of its hardware) stands at
/// its family's height, not on the opening's top.
fn on_opening(h: &Entity) -> bool {
    matches!(super::wallgen::made_as(h).as_deref(), Some("door" | "window" | "glass"))
}

/// The family `name` is when it is one of a trade's pieces bought by their kind (an item of a
/// door's hardware set): its name. Its pieces, placed by hand or laid by the build, are atoms
/// that carry it as their `family` (Q6835), so the element finder takes the name as a kind.
pub(crate) fn kind_family(name: &str) -> Option<String> {
    let n = norm(name);
    rules().families.iter().find(|f| f.part == "atom" && f.atom_from_kind && norm(&f.family) == n).map(|f| f.family.clone())
}

impl Rules {
    fn family(&self, name: &str) -> Option<&Family> {
        let n = norm(name);
        self.families.iter().find(|f| norm(&f.family) == n || f.aliases.iter().any(|a| norm(a) == n))
    }
    fn is_mep(&self, name: &str) -> bool {
        let n = norm(name);
        self.mep.families.iter().any(|f| norm(f) == n)
    }
    /// Nominal lumber (`2x10`) as its dressed [across, deep] inches.
    fn lumber(&self, size: &str) -> Option<[f64; 2]> {
        let k = size.trim().to_ascii_lowercase().replace(' ', "");
        let a = self.lumber.get(&k)?.as_array()?;
        let (x, y) = (a.first()?.as_f64()?, a.get(1)?.as_f64()?);
        (x > 0.0 && y > 0.0).then_some([x, y])
    }
}

// ─── How an element was placed ───────────────────────────────────────────────

/// Everything an element's body and tags are laid out from (kept on it, `CADADDY_PLACED`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Placement {
    /// The rules' family (or the generic element's name) and the name it was asked for by.
    family: String,
    asked: String,
    shape: String,
    part: String,
    trade: String,
    atom: String,
    element: String,
    layer: String,
    level: String,
    /// Plan points, drawing units: a line's or an outline's; one for a point or an opening.
    points: Vec<[f64; 2]>,
    rotation_deg: f64,
    justify: String,
    /// Inches: a line's [across, vertical], a point's or opening's [width, depth, height], an
    /// outline's [thickness].
    size_in: Vec<f64>,
    /// The nominal size it was given as (`2x10`), if any.
    nominal: String,
    /// Its underside over its level's floor, feet.
    bottom_ft: f64,
    /// An outline's openings (Q6924: a pit, a shaft, a stair well), each a closed plan outline
    /// in drawing units; the body and its area and volume are the outline's less them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    holes: Vec<Vec<[f64; 2]>>,
    host: String,
    ty: String,
    kind: String,
    tag: String,
    props: BTreeMap<String, Value>,
    made: String,
    basis: String,
    sheet: String,
    unsure: bool,
    by: String,
    note: String,
    /// The values the rules data filled in (`size`, `height`): their source is the rule.
    defaulted: Vec<String>,
    rule_basis: String,
    /// A truss's profile (Q6917): its body is its chords and webs, not its envelope.
    truss: TrussPlace,
    /// A plant's trunk as given (Q6975); 0 = the family's rule.
    plant: PlantPlace,
}

/// A plant's trunk as the planting schedule gives it: its caliper (inches) and its clear-trunk
/// (branching) height over its grade (feet); 0 = the family's rule.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct PlantPlace {
    caliper_in: f64,
    clear_trunk_ft: f64,
}

/// What a truss is laid out from beside its line and size (its overall height is its vertical
/// size): its profile (`mono`, `common`, `flat`, a truss type's words; none: from its type,
/// kind and tag), heel (inches), pitch (rise per 12), which end is high (`start`, `end`), and its
/// chords' and webs' lumber (`2x4`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct TrussPlace {
    profile: String,
    heel_in: f64,
    pitch_in12: f64,
    high_end: String,
    top_chord: String,
    bottom_chord: String,
    webs: String,
}

/// A truss's profile as its body is built from it: none for a flat (parallel-chord) truss, whose
/// envelope is its shape, or for any other element.
fn truss_profile(pl: &Placement, a: Vec2, b: Vec2, inch: f64) -> Option<super::trussbody::Profile> {
    use super::trussbody::Shape;
    if pl.atom != "truss" && pl.family != "truss" {
        return None;
    }
    let r = super::trussbody::rule();
    let words = format!("{} {} {} {}", pl.truss.profile, pl.ty, pl.kind, pl.tag);
    let shape = match pl.truss.profile.trim().to_ascii_lowercase().as_str() {
        "peak" => Shape::Peak,
        "parallel" => Shape::Parallel,
        _ => r.shape_of(&words),
    };
    if shape == Shape::Parallel {
        return None;
    }
    let top = pl.size_in.get(1).copied().unwrap_or(0.0) * inch;
    let span = a.dist(b);
    let heel = if pl.truss.heel_in > 0.0 {
        pl.truss.heel_in * inch
    } else if pl.truss.pitch_in12 > 0.0 {
        super::trussbody::heel_from_pitch(shape, top, pl.truss.pitch_in12, span).unwrap_or(r.heel_in * inch)
    } else {
        r.heel_in * inch
    };
    let depth = |nominal: &str, d: f64| rules().lumber(nominal).map_or(d, |l| l[1]) * inch;
    Some(super::trussbody::Profile {
        shape,
        top,
        heel: heel.min(top),
        high_at_b: !pl.truss.high_end.eq_ignore_ascii_case("start"),
        width: pl.size_in.first().copied().unwrap_or(r.ply_in) * inch,
        top_chord: depth(&pl.truss.top_chord, r.chord_in),
        bottom_chord: depth(&pl.truss.bottom_chord, r.chord_in),
        web: depth(&pl.truss.webs, r.web_in),
        panel: r.panel_ft * 12.0 * inch,
    })
}

/// The call's `plant` values onto a placement's (an edit changes the ones it gives); only a
/// plant family takes them.
fn plant_param(cmd: &str, p: &Value, family: Option<&Family>, t: &mut PlantPlace) -> Result<()> {
    let Some(v) = p.get("plant").filter(|v| !v.is_null()) else { return Ok(()) };
    if family.is_none_or(|f| f.plant.is_none()) {
        return Err(bad(cmd, "`plant` is a tree's or shrub's trunk (family tree or shrub)"));
    }
    if !v.is_object() {
        return Err(bad(cmd, "`plant` is {caliper_in?, clear_trunk_ft?}"));
    }
    if let Some(x) = num(cmd, v, "caliper_in", 0.0, 120.0)? {
        t.caliper_in = x;
    }
    if let Some(x) = num(cmd, v, "clear_trunk_ft", 0.0, MAX_SIZE_IN / 12.0)? {
        t.clear_trunk_ft = x;
    }
    Ok(())
}

/// The call's `truss` values onto a placement's (an edit changes the ones it gives).
fn truss_param(cmd: &str, p: &Value, t: &mut TrussPlace) -> Result<()> {
    let Some(v) = p.get("truss").filter(|v| !v.is_null()) else { return Ok(()) };
    if !v.is_object() {
        return Err(bad(cmd, "`truss` is {profile?, heel_in?, pitch?, high_end?, top_chord?, bottom_chord?, webs?}"));
    }
    if let Some(x) = text(cmd, v, "profile")? {
        t.profile = x;
    }
    if let Some(x) = num(cmd, v, "heel_in", 0.0, 240.0)? {
        t.heel_in = x;
    }
    if let Some(x) = num(cmd, v, "pitch", 0.0, 24.0)? {
        t.pitch_in12 = x;
    }
    if let Some(x) = text(cmd, v, "high_end")? {
        let x = x.to_ascii_lowercase();
        if !matches!(x.as_str(), "start" | "end" | "") {
            return Err(bad(cmd, format!("`truss.high_end` is start or end, not {x:?}")));
        }
        t.high_end = x;
    }
    for (key, slot) in [("top_chord", &mut t.top_chord), ("bottom_chord", &mut t.bottom_chord), ("webs", &mut t.webs)] {
        if let Some(x) = text(cmd, v, key)? {
            if !x.is_empty() && rules().lumber(&x).is_none() {
                return Err(bad(cmd, format!("`truss.{key}` is nominal lumber (\"2x4\"), not {x:?}")));
            }
            *slot = x.to_ascii_lowercase();
        }
    }
    Ok(())
}

impl Placement {
    fn vertical_in(&self) -> f64 {
        let at = |i: usize| self.size_in.get(i).copied().unwrap_or(0.0);
        match self.shape.as_str() {
            "line" => at(1),
            "outline" => at(0),
            _ => at(2),
        }
    }
    fn top_ft(&self) -> f64 {
        self.bottom_ft + self.vertical_in() / 12.0
    }
    fn length_units(&self) -> f64 {
        match self.shape.as_str() {
            "line" => self.points.windows(2).map(|w| dist2(w[0], w[1])).sum(),
            _ => 0.0,
        }
    }
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    Vec2::new(a[0], a[1]).dist(Vec2::new(b[0], b[1]))
}

fn v2(a: [f64; 2]) -> Vec2 {
    Vec2::new(a[0], a[1])
}

/// JSON text as ASCII-only XDATA strings of at most 200 characters (as the property store
/// writes its own).
fn chunks(json: &str) -> Vec<String> {
    let mut safe = String::with_capacity(json.len());
    let mut it = json.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('\\') => safe.push_str("\\u005c"),
                Some(n) => {
                    safe.push('\\');
                    safe.push(n);
                }
                None => {}
            }
        } else if c == ' ' {
            safe.push_str("\\u0020");
        } else if c.is_ascii() {
            safe.push(c);
        } else {
            let mut buf = [0u16; 2];
            for u in c.encode_utf16(&mut buf) {
                safe.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    safe.as_bytes().chunks(200).map(|c| String::from_utf8_lossy(c).into_owned()).collect()
}

/// XDATA without one application's group.
fn strip_app(x: &[RawTag], app: &str) -> Vec<RawTag> {
    let mut out = Vec::with_capacity(x.len());
    let mut skipping = false;
    for t in x {
        if t.code == 1001 {
            skipping = t.value.trim().eq_ignore_ascii_case(app);
        }
        if !skipping {
            out.push(t.clone());
        }
    }
    out
}

/// How `e` was placed, if `element.add` placed it.
fn placement_of(e: &Entity) -> Option<Placement> {
    let x = &e.common.xdata;
    let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(PLACED_APP))?;
    let text: String = x.iter().skip(at + 1).take_while(|t| t.code != 1001).filter(|t| t.code == 1000).map(|t| t.value.as_str()).collect();
    serde_json::from_str(&text).ok()
}

// ─── Params ──────────────────────────────────────────────────────────────────

fn clip(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect::<String>().trim().to_string()
}

fn text(cmd: &str, p: &Value, key: &str) -> Result<Option<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(clip(s, MAX_TEXT))),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(bad(cmd, format!("`{key}` is text"))),
    }
}

fn num(cmd: &str, p: &Value, key: &str, lo: f64, hi: f64) -> Result<Option<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let x = v.as_f64().filter(|x| x.is_finite() && (lo..=hi).contains(x));
            x.map(Some).ok_or_else(|| bad(cmd, format!("`{key}` is a number from {lo} to {hi}")))
        }
    }
}

/// The factor from the call's plan units to drawing units.
fn unit_factor(cmd: &str, p: &Value, upf: f64) -> Result<f64> {
    match text(cmd, p, "unit")?.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("") | Some("drawing") | Some("units") => Ok(1.0),
        Some("ft") | Some("feet") | Some("foot") => Ok(upf),
        Some("in") | Some("inch") | Some("inches") => Ok(upf / 12.0),
        Some(o) => Err(bad(cmd, format!("`unit` is drawing, ft or in, not {o:?}"))),
    }
}

fn point(cmd: &str, v: &Value, key: &str, f: f64) -> Result<[f64; 2]> {
    let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| bad(cmd, format!("`{key}` is [x, y]")))?;
    let n = |i: usize| a.get(i).and_then(Value::as_f64).map(|x| x * f).filter(|x| x.is_finite() && x.abs() <= MAX_COORD);
    match (n(0), n(1)) {
        (Some(x), Some(y)) => Ok([x, y]),
        _ => Err(bad(cmd, format!("`{key}` is two finite numbers within the drawing"))),
    }
}

/// The plan points a call gives: `start`/`end`, `points` or `at`.
fn points_param(cmd: &str, p: &Value, f: f64) -> Result<Option<Vec<[f64; 2]>>> {
    if let Some(raw) = p.get("points").filter(|v| !v.is_null()) {
        let a = raw.as_array().ok_or_else(|| bad(cmd, "`points` is [[x, y], ...]"))?;
        if a.is_empty() || a.len() > MAX_POINTS {
            return Err(bad(cmd, format!("`points` holds 1 to {MAX_POINTS} points")));
        }
        return a.iter().map(|q| point(cmd, q, "points", f)).collect::<Result<Vec<_>>>().map(Some);
    }
    let start = p.get("start").filter(|v| !v.is_null());
    let end = p.get("end").filter(|v| !v.is_null());
    match (start, end) {
        (Some(a), Some(b)) => return Ok(Some(vec![point(cmd, a, "start", f)?, point(cmd, b, "end", f)?])),
        (Some(_), None) | (None, Some(_)) => return Err(bad(cmd, "`start` and `end` go together")),
        (None, None) => {}
    }
    match p.get("at").filter(|v| !v.is_null()) {
        Some(a) => Ok(Some(vec![point(cmd, a, "at", f)?])),
        None => Ok(None),
    }
}

/// Closed plan outlines (`holes`, `add_holes`): `[[[x, y], ...], ...]`.
fn outlines_param(cmd: &str, p: &Value, key: &str, f: f64) -> Result<Option<Vec<Vec<[f64; 2]>>>> {
    let Some(raw) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let a = raw
        .as_array()
        .filter(|a| a.len() <= MAX_HOLES)
        .ok_or_else(|| bad(cmd, format!("`{key}` is at most {MAX_HOLES} closed outlines [[[x, y], ...], ...]")))?;
    a.iter()
        .map(|o| {
            let q = o
                .as_array()
                .filter(|q| (3..=MAX_POINTS).contains(&q.len()))
                .ok_or_else(|| bad(cmd, format!("each of `{key}` is a closed outline of 3 to {MAX_POINTS} points [[x, y], ...]")))?;
            q.iter().map(|v| point(cmd, v, key, f)).collect::<Result<Vec<_>>>()
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

/// The plan outline an opening is cut for round a model element (`cut_by`, drawing units): a
/// placed outline element's, a closed polyline's, else its body's seen from above (the convex
/// hull of its points: a shaft's, a pit's, a stair's), else its plan extents.
fn plan_outline(d: &Drawing, e: &Entity) -> Option<Vec<[f64; 2]>> {
    if let Some(pl) = placement_of(e).filter(|pl| pl.shape == "outline") {
        return Some(pl.points);
    }
    let loop_of = |pts: Vec<Vec2>| (pts.len() >= 3).then(|| pts.iter().take(MAX_POINTS).map(|q| [q.x, q.y]).collect::<Vec<_>>());
    match &e.kind {
        EntityKind::LwPolyline(pl) if pl.closed => loop_of(pl.vertices.iter().map(|v| v.p).collect()),
        EntityKind::Polyline3d(pl) if pl.closed => loop_of(pl.points.iter().map(|v| Vec2::new(v.x, v.y)).collect()),
        EntityKind::Mesh(m) => loop_of(super::mep::hull(&m.vertices.iter().map(|v| Vec2::new(v.x, v.y)).collect::<Vec<_>>())),
        _ => {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            let ok = !b.is_empty() && b.width() > 0.0 && b.height() > 0.0;
            ok.then(|| vec![[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]])
        }
    }
}

/// Loops' area: outer ones (counter-clockwise) less holes (clockwise).
fn loops_area(loops: &[Vec<Vec2>]) -> f64 {
    loops.iter().map(|l| cadaddy_geom::shoelace(l)).sum()
}

/// An outline less its openings (drawing units): its loops, outer ones counter-clockwise and
/// holes clockwise, and the plan area each opening took out (none: it cuts nothing, lying
/// outside the outline or in an earlier opening). None when too complex to cut.
fn net_region(pl: &Placement, upf: f64) -> Option<(Vec<Vec<Vec2>>, Vec<f64>)> {
    let mut ring: Vec<Vec2> = pl.points.iter().map(|q| v2(*q)).collect();
    if cadaddy_geom::shoelace(&ring) < 0.0 {
        ring.reverse();
    }
    let mut left = vec![ring];
    let mut cut = Vec::with_capacity(pl.holes.len());
    let tol = upf / 12.0 * 1e-3;
    for h in &pl.holes {
        let hole: Vec<Vec2> = h.iter().map(|q| v2(*q)).collect();
        let before = loops_area(&left);
        left = super::ceilings::boolean_loops(&left, &[hole], cadaddy_geom::boolean::BoolOp::Difference, tol)?;
        cut.push((before - loops_area(&left)).max(0.0));
    }
    Some((left, cut))
}

/// An outline element's plan area (drawing units²): net of its openings, and gross.
fn outline_areas(pl: &Placement, upf: f64) -> (f64, f64) {
    let ring: Vec<Vec2> = pl.points.iter().map(|q| v2(*q)).collect();
    let gross = cadaddy_geom::shoelace(&ring).abs();
    if pl.holes.is_empty() {
        return (gross, gross);
    }
    (net_region(pl, upf).map_or(gross, |(l, _)| loops_area(&l).max(0.0)), gross)
}

/// The openings a call gives an outline element (Q6924): all of them (`holes`), more of them
/// (`add_holes`), cut round other elements (`cut_by`: a shaft, a pit, a stair well), or filled
/// back in round points (`remove_holes`). Each must cut something, and leave something.
fn holes_param(cmd: &str, d: &Drawing, p: &Value, f: f64, upf: f64, pl: &mut Placement) -> Result<()> {
    let all = outlines_param(cmd, p, "holes", f)?;
    let more = outlines_param(cmd, p, "add_holes", f)?;
    let cut_by = p.get("cut_by").filter(|v| !v.is_null());
    let fill = p.get("remove_holes").filter(|v| !v.is_null());
    if all.is_none() && more.is_none() && cut_by.is_none() && fill.is_none() {
        return Ok(());
    }
    if pl.shape != "outline" {
        return Err(bad(
            cmd,
            format!("{} ({}) takes no openings: only an outline element (a slab, pour, floor, ceiling or roof) does", pl.family, pl.shape),
        ));
    }
    if let Some(h) = all {
        pl.holes = h;
    }
    pl.holes.extend(more.into_iter().flatten());
    if let Some(v) = cut_by {
        let a =
            v.as_array().filter(|a| a.len() <= MAX_HOLES).ok_or_else(|| bad(cmd, format!("`cut_by` is at most {MAX_HOLES} handles [hex, ...]")))?;
        for x in a {
            let hx = x.as_str().unwrap_or_default();
            let e =
                Handle::parse_hex(hx).and_then(|h| d.model.get(h)).ok_or_else(|| bad(cmd, format!("`cut_by`: no element {hx:?} in the model")))?;
            let o = plan_outline(d, e).ok_or_else(|| bad(cmd, format!("`cut_by`: {hx} has no plan outline to cut round")))?;
            pl.holes.push(o);
        }
    }
    if let Some(v) = fill {
        let a = v
            .as_array()
            .filter(|a| a.len() <= MAX_HOLES)
            .ok_or_else(|| bad(cmd, format!("`remove_holes` is at most {MAX_HOLES} points [[x, y], ...]")))?;
        for q in a {
            let at = v2(point(cmd, q, "remove_holes", f)?);
            let n = pl.holes.len();
            pl.holes.retain(|h| !cadaddy_geom::point_in_polygon(&h.iter().map(|q| v2(*q)).collect::<Vec<_>>(), at));
            if pl.holes.len() == n {
                return Err(bad(cmd, format!("`remove_holes`: no opening round [{}, {}]", at.x / f, at.y / f)));
            }
        }
    }
    if pl.holes.len() > MAX_HOLES {
        return Err(bad(cmd, format!("an outline takes at most {MAX_HOLES} openings")));
    }
    if pl.holes.is_empty() {
        return Ok(());
    }
    let (left, cut) = net_region(pl, upf).ok_or_else(|| bad(cmd, "its openings are too complex to cut from its outline"))?;
    let gross = cadaddy_geom::shoelace(&pl.points.iter().map(|q| v2(*q)).collect::<Vec<_>>()).abs();
    if let Some(i) = cut.iter().position(|c| *c <= gross * 1e-9) {
        return Err(bad(cmd, format!("opening {} cuts nothing: it lies outside the outline or inside another opening", i + 1)));
    }
    if loops_area(&left) <= gross * 1e-9 {
        return Err(bad(cmd, "its openings take out the whole outline"));
    }
    Ok(())
}

/// `size_in`: 1 to 3 inch values, each from 0 to the cap (the first above 0).
fn size_in_param(cmd: &str, p: &Value) -> Result<Option<Vec<f64>>> {
    let Some(v) = p.get("size_in").filter(|v| !v.is_null()) else { return Ok(None) };
    let ok = |x: &Value| x.as_f64().filter(|x| x.is_finite() && (0.0..=MAX_SIZE_IN).contains(x));
    let a = v.as_array().filter(|a| (1..=3).contains(&a.len()) && a.iter().all(|x| ok(x).is_some()));
    match a.map(|a| a.iter().filter_map(ok).collect::<Vec<f64>>()) {
        Some(s) if s.first().is_some_and(|x| *x > 0.0) => Ok(Some(s)),
        _ => Err(bad(cmd, format!("`size_in` is 1 to 3 sizes in inches, the first above 0, each at most {MAX_SIZE_IN}"))),
    }
}

/// Text sizes: nominal lumber (`2x10`) or inches (`36x24x30`).
fn size_text(cmd: &str, r: &Rules, t: &str) -> Result<(Vec<f64>, String)> {
    if let Some(l) = r.lumber(t) {
        return Ok((l.to_vec(), t.trim().to_ascii_lowercase().replace(' ', "")));
    }
    let parts: Vec<Option<f64>> = t.split(['x', 'X', '×']).map(|w| w.trim().trim_end_matches('"').trim().parse::<f64>().ok()).collect();
    let vals: Vec<f64> = parts.iter().flatten().copied().filter(|x| x.is_finite() && *x >= 0.0 && *x <= MAX_SIZE_IN).collect();
    if vals.len() != parts.len() || !(1..=3).contains(&vals.len()) || vals.first().is_none_or(|x| *x <= 0.0) {
        return Err(bad(cmd, format!("`size` is nominal lumber (\"2x10\") or inches (\"36x24x30\"), not {t:?}")));
    }
    Ok((vals, String::new()))
}

fn made_word(cmd: &str, s: &str) -> Result<Made> {
    Made::parse(s).ok_or_else(|| bad(cmd, format!("`made` is drawn, derived or inferred, not {s:?}")))
}

fn by_param(cmd: &str, s: &Session, p: &Value) -> Result<String> {
    match text(cmd, p, "by")?.as_deref() {
        None | Some("") => Ok(if s.agent.from_agent { "agent".into() } else { "user".into() }),
        Some("user") => Ok("user".into()),
        Some("agent") => Ok("agent".into()),
        Some(o) => Err(bad(cmd, format!("`by` is user or agent, not {o:?}"))),
    }
}

/// The named properties and `properties`: name → value (text, number or bool; null removes one
/// on an edit).
fn props_param(cmd: &str, p: &Value, into: &mut BTreeMap<String, Value>) -> Result<()> {
    for key in [key::TYPE_MARK, "material", "spec_section", "circuit", "panel"] {
        if let Some(v) = text(cmd, p, key)? {
            into.insert(key.to_string(), Value::String(v));
        }
    }
    let Some(o) = p.get("properties").filter(|v| !v.is_null()) else { return Ok(()) };
    let o = o.as_object().ok_or_else(|| bad(cmd, "`properties` is an object: name → value"))?;
    if o.len() > MAX_PROPS {
        return Err(bad(cmd, format!("`properties` holds at most {MAX_PROPS} values")));
    }
    for (k, v) in o {
        let k = clip(k, MAX_KEY);
        if k.is_empty() {
            return Err(bad(cmd, "a property name is empty"));
        }
        match v {
            Value::Null => {
                into.remove(&k);
            }
            Value::String(s) => {
                into.insert(k, Value::String(clip(s, MAX_TEXT)));
            }
            Value::Bool(_) => {
                into.insert(k, v.clone());
            }
            Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => {
                into.insert(k, v.clone());
            }
            _ => return Err(bad(cmd, format!("property {k:?} is text, a number or true/false"))),
        }
    }
    if into.len() > MAX_PROPS {
        return Err(bad(cmd, format!("an element holds at most {MAX_PROPS} properties placed by hand")));
    }
    Ok(())
}

fn upf(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

// ─── Hosts ───────────────────────────────────────────────────────────────────

/// A wall's axis in plan: a point on its centreline, its direction, its extent along it (from
/// the point) and its thickness (drawing units).
#[derive(Clone, Copy, Debug)]
struct WallAxis {
    o: Vec2,
    u: Vec2,
    s0: f64,
    s1: f64,
    t: f64,
}

impl WallAxis {
    /// The nearest point of its centreline to `q`, and how far `q` is from it.
    fn foot(&self, q: Vec2) -> (Vec2, f64) {
        let s = (q - self.o).dot(self.u).clamp(self.s0, self.s1);
        let f = self.o + self.u * s;
        (f, f.dist(q))
    }
}

/// A wall element's axis: from how it was placed, else its body's longest horizontal edge near
/// `near` (its run), its thickness across it.
fn wall_axis(e: &Entity, near: Option<Vec2>) -> Option<WallAxis> {
    if let Some(pl) = placement_of(e).filter(|pl| pl.shape == "line" && pl.points.len() >= 2) {
        let (a, b) = (v2(*pl.points.first()?), v2(*pl.points.get(1)?));
        let u = (b - a).normalized();
        if u.len() < 0.5 {
            return None;
        }
        let k = pl.size_in.first().copied().unwrap_or(0.0);
        let shift = match pl.justify.as_str() {
            "left" => 0.5,
            "right" => -0.5,
            _ => 0.0,
        };
        let inch = pl.props.get("_upf").and_then(Value::as_f64).unwrap_or(12.0) / 12.0;
        let o = a + u.perp() * (shift * k * inch);
        return Some(WallAxis { o, u, s0: 0.0, s1: a.dist(b), t: k * inch });
    }
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let vs = &m.vertices;
    if vs.is_empty() || vs.len() > 200_000 {
        return None;
    }
    let mut best: Option<(f64, Vec2, Vec2)> = None;
    for f in m.faces.iter().take(100_000) {
        let n = f.v.len();
        for i in 0..n {
            let (Some(&ia), Some(&ib)) = (f.v.get(i), f.v.get((i + 1) % n)) else { continue };
            let (Some(a), Some(b)) = (vs.get(ia as usize), vs.get(ib as usize)) else { continue };
            if (a.z - b.z).abs() > 1e-6 {
                continue;
            }
            let (pa, pb) = (a.xy(), b.xy());
            let len = pa.dist(pb);
            if !(len > 1e-6 && len.is_finite()) {
                continue;
            }
            let away = near.map_or(0.0, |q| seg_dist(q, pa, pb));
            let score = len - 4.0 * away;
            if best.is_none_or(|(s, _, _)| score > s) {
                best = Some((score, pa, pb));
            }
        }
    }
    let (_, a, b) = best?;
    let u = (b - a).normalized();
    let n = u.perp();
    let (s0, s1) = (0.0, (b - a).dot(u).max(0.0));
    let (mut t0, mut t1) = (f64::INFINITY, f64::NEG_INFINITY);
    let reach = s1 - s0;
    for v in vs.iter().take(200_000) {
        let q = v.xy() - a;
        let (s, t) = (q.dot(u), q.dot(n));
        if s >= s0 - 1e-6 && s <= s1 + 1e-6 && t.abs() <= reach.max(1.0) {
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
    }
    if !(t0.is_finite() && t1.is_finite()) {
        return None;
    }
    Some(WallAxis { o: a + n * ((t0 + t1) / 2.0), u, s0, s1, t: t1 - t0 })
}

/// A body's lowest and highest z (drawing units).
fn z_span(e: &Entity) -> Option<(f64, f64)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let zs = m.vertices.iter().take(200_000).map(|v| v.z).filter(|z| z.is_finite());
    let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn seg_dist(q: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.len2();
    if l2 <= 1e-12 {
        return q.dist(a);
    }
    let t = ((q - a).dot(ab) / l2).clamp(0.0, 1.0);
    q.dist(a + ab * t)
}

/// The wall nearest `at` on `level` within reach (drawing units).
fn nearest_wall(d: &Drawing, level: &str, at: Vec2, reach: f64, thickest: f64) -> Option<(Handle, WallAxis)> {
    let mut best: Option<(f64, Handle, WallAxis)> = None;
    for e in d.model.iter() {
        if !matches!(super::wallgen::made_as(e).as_deref(), Some("wall" | "curtainwall")) {
            continue;
        }
        if !super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(level)) {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() || at.x < b.min.x - reach || at.x > b.max.x + reach || at.y < b.min.y - reach || at.y > b.max.y + reach {
            continue;
        }
        let Some(ax) = wall_axis(e, Some(at)) else { continue };
        if ax.t > thickest {
            continue;
        }
        let (_, dd) = ax.foot(at);
        if dd <= reach + ax.t / 2.0 && best.as_ref().is_none_or(|(x, _, _)| dd < *x) {
            best = Some((dd, e.handle, ax));
        }
    }
    best.map(|(_, h, a)| (h, a))
}

// ─── Laying out ──────────────────────────────────────────────────────────────

/// The element's body (drawing units).
fn body(pl: &Placement, sp: &BuildingSpec) -> Option<Mesh> {
    let upf = upf(sp);
    let inch = upf / 12.0;
    let floor = sp.level(&pl.level).map(|l| l.elevation_ft).filter(|e| e.is_finite())?;
    let z0 = (floor + pl.bottom_ft) * upf;
    let z1 = z0 + pl.vertical_in() * inch;
    if !(z1 > z0 && z0.is_finite() && z1.is_finite()) {
        return None;
    }
    let s = |i: usize| pl.size_in.get(i).copied().unwrap_or(0.0) * inch;
    let mut m = super::wallgen::empty_mesh();
    match pl.shape.as_str() {
        "line" => {
            let across = s(0);
            let shift = match pl.justify.as_str() {
                "left" => across / 2.0,
                "right" => -across / 2.0,
                _ => 0.0,
            };
            for w in pl.points.windows(2) {
                let (a, b) = (v2(w[0]), v2(w[1]));
                let n = (b - a).normalized().perp() * shift;
                // A truss of a sloped type (Q6917): its chords and webs along its profile.
                match truss_profile(pl, a + n, b + n, inch) {
                    Some(tp) => {
                        super::trussbody::add(&mut m, a + n, b + n, z0, &tp, None);
                    }
                    None => super::wallgen::add_box(&mut m, a + n, b + n, across, z0, z1),
                }
            }
        }
        "outline" => {
            if !pl.holes.is_empty() {
                // Its openings (Q6924): a pit, a shaft, a stair well.
                let (loops, _) = net_region(pl, upf)?;
                return super::bspec::prism_loops(&loops, z0, z1);
            }
            let ring: Vec<Vec2> = pl.points.iter().map(|q| v2(*q)).collect();
            return super::bspec::prism(&ring, z0, z1);
        }
        _ => {
            let at = v2(*pl.points.first()?);
            match plant_trunk(pl) {
                // A tree or shrub (Q6975): a trunk under a round crown, not a box.
                Some((caliper_in, clear_in)) => {
                    let pb = rules().plant_body;
                    let clear = (clear_in * inch).clamp(0.0, (z1 - z0) * 0.9);
                    let axes = (Vec2::from_angle(pl.rotation_deg.to_radians()), s(0) / 2.0, s(1) / 2.0);
                    if caliper_in > 0.0 && clear > 0.0 {
                        let r = (caliper_in * inch / 2.0).min(axes.1.min(axes.2));
                        add_cylinder(&mut m, at, r, z0, z0 + clear, pb.trunk_sides);
                    }
                    add_ellipsoid(&mut m, at, axes, z0 + clear, z1, pb.crown_sides, pb.crown_bands);
                }
                None => {
                    let u = Vec2::from_angle(pl.rotation_deg.to_radians()) * (s(0) / 2.0);
                    super::wallgen::add_box(&mut m, at - u, at + u, s(1), z0, z1);
                }
            }
        }
    }
    (!m.faces.is_empty()).then_some(m)
}

/// A plant's trunk: its caliper and clear-trunk height (inches), the schedule's when given, else
/// its family's rule; none for an element that is no plant.
fn plant_trunk(pl: &Placement) -> Option<(f64, f64)> {
    let rule = rules().family(&pl.family)?.plant?;
    let height = pl.vertical_in();
    let caliper = if pl.plant.caliper_in > 0.0 { pl.plant.caliper_in } else { rule.caliper_in.max(0.0) };
    let clear = if pl.plant.clear_trunk_ft > 0.0 {
        pl.plant.clear_trunk_ft * 12.0
    } else if caliper > 0.0 && rule.clear_trunk_ratio.is_finite() {
        height * rule.clear_trunk_ratio.clamp(0.0, 0.9)
    } else {
        0.0
    };
    (caliper.is_finite() && clear.is_finite()).then_some((caliper, clear))
}

/// Faces round a ring of `n` vertices from `base`: `k` the ring's vertex index wrapped.
fn ring_index(base: u32, n: usize, k: usize) -> u32 {
    base + u32::try_from(k % n.max(1)).unwrap_or(0)
}

/// A vertical `n`-sided cylinder of radius `r` about `c` from `z0` up to `z1`, added to `m`.
fn add_cylinder(m: &mut Mesh, c: Vec2, r: f64, z0: f64, z1: f64, n: usize) {
    let n = n.clamp(3, 64);
    if !(r > 1e-9 && z1 > z0) {
        return;
    }
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for z in [z0, z1] {
        for k in 0..n {
            let q = c + Vec2::from_angle(std::f64::consts::TAU * k as f64 / n as f64) * r;
            m.vertices.push(cadaddy_geom::Vec3::new(q.x, q.y, z));
        }
    }
    let top = base + u32::try_from(n).unwrap_or(0);
    let f = |v: Vec<u32>| cadaddy_doc::MeshFace { v, hidden: 0 };
    m.faces.push(f((0..n).rev().map(|k| ring_index(base, n, k)).collect()));
    m.faces.push(f((0..n).map(|k| ring_index(top, n, k)).collect()));
    for k in 0..n {
        m.faces.push(f(vec![ring_index(base, n, k), ring_index(base, n, k + 1), ring_index(top, n, k + 1), ring_index(top, n, k)]));
    }
}

/// A low-poly ellipsoid added to `m`: about `c` in plan, its plan semi-axes `a` along `u` and `b`
/// across it (`axes` = (u, a, b)), from `z0` up to `z1`; `n` sides round and `bands` (even, so a
/// ring lies at its widest) from pole to pole.
fn add_ellipsoid(m: &mut Mesh, c: Vec2, axes: (Vec2, f64, f64), z0: f64, z1: f64, n: usize, bands: usize) {
    let (u, a, b) = axes;
    let n = n.clamp(8, 96);
    let bands = (bands.clamp(4, 48) / 2) * 2;
    if !(a > 1e-9 && b > 1e-9 && z1 > z0) {
        return;
    }
    let v = u.perp();
    let (zc, h) = ((z0 + z1) / 2.0, (z1 - z0) / 2.0);
    let first = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.push(cadaddy_geom::Vec3::new(c.x, c.y, z0));
    // Rings 1..bands-1 from the bottom up.
    for j in 1..bands {
        let phi = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * j as f64 / bands as f64;
        let (cr, sz) = (phi.cos(), phi.sin());
        for k in 0..n {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            let q = c + u * (a * cr * t.cos()) + v * (b * cr * t.sin());
            m.vertices.push(cadaddy_geom::Vec3::new(q.x, q.y, zc + h * sz));
        }
    }
    let top = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.push(cadaddy_geom::Vec3::new(c.x, c.y, z1));
    let ring = |j: usize| first + 1 + u32::try_from((j - 1) * n).unwrap_or(0);
    let f = |v: Vec<u32>| cadaddy_doc::MeshFace { v, hidden: 0 };
    for k in 0..n {
        m.faces.push(f(vec![first, ring_index(ring(1), n, k + 1), ring_index(ring(1), n, k)]));
        m.faces.push(f(vec![top, ring_index(ring(bands - 1), n, k), ring_index(ring(bands - 1), n, k + 1)]));
    }
    for j in 1..bands - 1 {
        for k in 0..n {
            let (lo, hi) = (ring(j), ring(j + 1));
            m.faces.push(f(vec![ring_index(lo, n, k), ring_index(lo, n, k + 1), ring_index(hi, n, k + 1), ring_index(hi, n, k)]));
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn title(s: &str) -> String {
    let mut out = String::new();
    for (k, w) in s.split(['_', ' ']).filter(|w| !w.is_empty()).enumerate() {
        if k > 0 {
            out.push(' ');
        }
        let mut c = w.chars();
        if let Some(f) = c.next() {
            out.extend(f.to_uppercase());
            out.push_str(c.as_str());
        }
    }
    out
}

/// Its size as a builder writes it: nominal lumber as given, else inches (`36x24x30`).
fn size_label(pl: &Placement) -> String {
    if !pl.nominal.is_empty() {
        return pl.nominal.clone();
    }
    let used = match pl.shape.as_str() {
        "outline" => 1,
        "line" => 2,
        _ => 3,
    };
    pl.size_in.iter().take(used).map(|v| super::tradeatoms::num_text(round2(*v))).collect::<Vec<_>>().join("x")
}

/// What it is bought as, for a trade's piece (`2x10 joist`).
fn item_of(pl: &Placement) -> String {
    if !pl.ty.is_empty() {
        return pl.ty.clone();
    }
    format!("{} {}", size_label(pl), pl.atom.replace('_', " ")).trim().to_string()
}

/// The element's build tags and property store, as its builder writes them.
fn xdata_of(pl: &Placement, sp: &BuildingSpec, old: &[RawTag]) -> Vec<RawTag> {
    let upf = upf(sp);
    let inch = upf / 12.0;
    let t = |v: String| RawTag { code: 1000, value: v.chars().take(250).collect() };
    let mut tags = vec![
        RawTag { code: 1001, value: super::wallgen::APP.into() },
        t(pl.part.clone()),
        t(pl.level.clone()),
        t(if pl.host.is_empty() { Handle(0).hex() } else { pl.host.clone() }),
    ];
    let ty = if pl.ty.is_empty() { title(&pl.family) } else { pl.ty.clone() };
    if pl.part == "atom" {
        tags.push(t(format!("trade:{}", pl.trade)));
        tags.push(t(format!("part:atom:{}", pl.atom)));
        tags.push(t(format!("type:{}", item_of(pl))));
        tags.push(t(format!("size:{}", size_label(pl))));
    } else {
        if !pl.tag.is_empty() {
            tags.push(t(pl.tag.replace(':', " ")));
        }
        // A unit's build tag says `equipment`, as the builders' own (the clash and field readers
        // take its trade by it); its own kind is its `kind` property.
        let kind = if pl.part == "equipment" { "equipment" } else { pl.kind.as_str() };
        tags.push(t(format!("kind:{kind}")));
        tags.push(t(format!("type:{ty}")));
        tags.push(t(format!("size:{}", size_label(pl))));
    }
    if !pl.tag.is_empty() {
        tags.push(t(format!("tag:{}", pl.tag)));
    }
    if !pl.element.is_empty() {
        tags.push(t(format!("{}:{}", super::elemprops::ELEMENT_TAG, pl.element)));
    }
    if !pl.trade.is_empty() && pl.part != "atom" {
        tags.push(t(format!("trade:{}", pl.trade)));
    }
    if pl.shape == "hosted"
        && let Some(at) = pl.points.first().map(|q| v2(*q))
    {
        let u = Vec2::from_angle(pl.rotation_deg.to_radians()) * (pl.size_in.first().copied().unwrap_or(0.0) * inch / 2.0);
        let (a, b) = (at - u, at + u);
        if pl.part == "door" {
            tags.push(t(format!("opening:{},{},{},{}", a.x, a.y, b.x, b.y)));
        }
        let mark = pl.props.get(key::TYPE_MARK).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).unwrap_or_else(|| pl.tag.clone());
        if !mark.is_empty() {
            tags.push(t(format!("mark:{}", mark.chars().take(40).collect::<String>())));
        }
        tags.push(t(format!("sill:{}", pl.bottom_ft * upf)));
        tags.push(t(format!("head:{}", pl.top_ft() * upf)));
    }
    tags.push(t(format!("{}:{PLACED}", super::overrides::HAND_TAG)));
    let made = Made::parse(&pl.made).unwrap_or(Made::Inferred);
    tags.extend(super::provenance::tags(made, &pl.basis));
    if pl.unsure {
        tags.push(t("unsure:yes".into()));
    }
    // Other applications' data stays (an override's mark, bim.source's provenance); the build
    // tags, the properties and the placement are written again.
    let mut x = strip_app(&strip_app(&strip_app(old, super::wallgen::APP), props::APP), PLACED_APP);
    let keep = props::read(old);
    x.extend(tags);
    let store = props_of(pl, sp, keep);
    let mut x = props::write(&x, &store);
    if let Ok(j) = serde_json::to_string(pl) {
        x.push(RawTag { code: 1001, value: PLACED_APP.into() });
        x.extend(chunks(&j).into_iter().map(|value| RawTag { code: 1000, value }));
    }
    x
}

/// Its properties, each with its source: what it was placed with (the sheet's, else the
/// placer's), what the rules data filled in (the rule's), what follows from them (computed).
/// The properties set on it since (`bim.props.set`) stay.
fn props_of(pl: &Placement, sp: &BuildingSpec, mut ps: Props) -> Props {
    let given = if pl.sheet.is_empty() { Source::user() } else { Source::print(&pl.sheet, None) };
    let ruled = Source::from_doc(SourceKind::Rule, &pl.rule_basis);
    let src = |what: &str| if pl.defaulted.iter().any(|d| d == what) { ruled.clone() } else { given.clone() };
    let c = Source::computed;
    let upf = upf(sp);
    if pl.part == "atom" {
        ps.set(super::mepatoms::ATOM_KEY, Prop::new(pl.atom.clone(), c()));
        ps.set("trade", Prop::new(pl.trade.clone(), c()));
        ps.set("item", Prop::new(item_of(pl), src("size")));
        ps.set("size", Prop::new(size_label(pl), src("size")));
        if !pl.ty.is_empty() {
            ps.set("type", Prop::new(pl.ty.clone(), given.clone()));
        }
    } else {
        ps.set(key::KIND, Prop::new(pl.kind.clone(), given.clone()));
        ps.set("type", Prop::new(if pl.ty.is_empty() { title(&pl.family) } else { pl.ty.clone() }, given.clone()));
    }
    ps.set("family", Prop::new(pl.family.clone(), given.clone()));
    if !pl.tag.is_empty() {
        ps.set("tag", Prop::new(pl.tag.clone(), given.clone()));
    }
    let at = |i: usize| round2(pl.size_in.get(i).copied().unwrap_or(0.0));
    let inches = |v: f64, s: Source, note: &str| {
        let mut p = Prop::new(v, s).with_unit("in");
        p.note = Some(note.to_string());
        p
    };
    match pl.shape.as_str() {
        "line" => {
            ps.set("width", inches(at(0), src("size"), "across the member or run"));
            ps.set("height", inches(at(1), src("size"), "its vertical size"));
            let len = pl.length_units() / upf;
            if len > 0.0 && len.is_finite() {
                ps.set("length_ft", Prop::new(super::tradeatoms::num_text(len), c()).with_unit("ft"));
            }
            // A sloped truss's profile (Q6917): its shape and heel, given or the rule's.
            if let (Some(w0), Some(w1)) = (pl.points.first(), pl.points.get(1))
                && let Some(tp) = truss_profile(pl, v2(*w0), v2(*w1), upf / 12.0)
            {
                let rule = Source::from_doc(SourceKind::Rule, &super::trussbody::rule().basis);
                ps.set("truss_profile", Prop::new(tp.shape.name(), if pl.truss.profile.is_empty() { c() } else { given.clone() }));
                let heel_src = if pl.truss.heel_in > 0.0 {
                    given.clone()
                } else if pl.truss.pitch_in12 > 0.0 {
                    c()
                } else {
                    rule
                };
                ps.set("heel", inches(round2(tp.heel / (upf / 12.0)), heel_src, "the truss's heel at its low end"));
            }
        }
        "outline" => {
            ps.set("thickness", inches(at(0), src("size"), "its thickness"));
            // Its area and volume less its openings (Q6924), and what they take out.
            let (net, gross) = outline_areas(pl, upf);
            let (area, gross) = (net / (upf * upf), gross / (upf * upf));
            if area > 0.0 && area.is_finite() {
                ps.set("area_sf", Prop::new(super::tradeatoms::num_text(area), c()).with_unit("sf"));
                let cf = area * at(0) / 12.0;
                ps.set("volume_cf", Prop::new(super::tradeatoms::num_text(cf), c()).with_unit("cf"));
            }
            if pl.holes.is_empty() {
                for k in ["openings", "openings_area_sf", "gross_area_sf"] {
                    ps.remove(k);
                }
            } else {
                ps.set("openings", Prop::new(pl.holes.len(), c()));
                ps.set("openings_area_sf", Prop::new(super::tradeatoms::num_text(gross - area), c()).with_unit("sf"));
                ps.set("gross_area_sf", Prop::new(super::tradeatoms::num_text(gross), c()).with_unit("sf"));
            }
        }
        _ => {
            ps.set("width", inches(at(0), src("size"), "its width"));
            ps.set("depth", inches(at(1), src("size"), "its depth"));
            ps.set("height", inches(at(2), src("size"), "its height"));
            // A plant's spread and trunk (Q6975), the schedule's or the family's rule.
            if let Some((caliper, clear)) = plant_trunk(pl) {
                let rule = || ruled.clone();
                ps.set("spread", inches(round2(at(0).max(at(1))), src("size"), "its crown's spread"));
                ps.set("caliper", inches(round2(caliper), if pl.plant.caliper_in > 0.0 { given.clone() } else { rule() }, "its trunk's caliper"));
                ps.set(
                    "clear_trunk_height",
                    inches(
                        round2(clear),
                        if pl.plant.clear_trunk_ft > 0.0 { given.clone() } else { rule() },
                        "its trunk's height to its crown (branching height)",
                    ),
                );
            }
        }
    }
    let mut b = Prop::new(round2(pl.bottom_ft * 12.0), src("height")).with_unit("in");
    b.note = Some("its bottom above the floor".into());
    ps.set(key::MOUNT_HEIGHT, b);
    let mut top = Prop::new(round2(pl.top_ft() * 12.0), src("height")).with_unit("in");
    top.note = Some("its top above the floor".into());
    ps.set("top_height", top);
    ps.set(key::LEVEL, Prop::new(pl.level.clone(), c()));
    for (k, v) in &pl.props {
        if k.starts_with('_') {
            continue;
        }
        ps.set(k, Prop::new(v.clone(), given.clone()));
    }
    if !pl.sheet.is_empty() {
        ps.set("source_sheet", Prop::new(pl.sheet.clone(), given.clone()));
    }
    if !pl.basis.is_empty() {
        ps.set("basis", Prop::new(pl.basis.clone(), given.clone()));
    }
    ps.set("unsure", Prop::new(pl.unsure, given.clone()));
    let mut by = Prop::new(pl.by.clone(), c());
    by.note = Some("placed by hand (element.add): user or agent".into());
    ps.set("placed_by", by);
    if !pl.note.is_empty() {
        ps.set("note", Prop::new(pl.note.clone(), given));
    }
    ps
}

/// Make sure the element's layer is there (on: a piece placed by hand is meant to be seen).
/// Lay a placement out as a family of the rules data: its shape, part, layer and basis.
fn adopt(pl: &mut Placement, fam: &Family) {
    pl.family = fam.family.clone();
    pl.shape = fam.shape.clone();
    pl.part = fam.part.clone();
    pl.trade = fam.trade.clone();
    pl.atom = fam.atom.clone();
    pl.element = fam.element.clone();
    pl.layer = fam.layer.clone();
    pl.rule_basis = fam.basis.clone();
}

/// What a name says a piece is: a run piece that goes in with mep.add, or a family of the rules data.
enum Named<'a> {
    Mep,
    Family(&'a Family),
}

fn named_as<'a>(r: &'a Rules, words: &str) -> Option<Named<'a>> {
    if r.is_mep(words) {
        return Some(Named::Mep);
    }
    r.family(words).map(Named::Family)
}

/// The name a type starts with (`Cleanout C-1`, `Floor Drain FD-3`, `Register R-2`): the longest
/// of its first one to three words the rules data names, and those words.
fn type_leader<'a>(r: &'a Rules, ty: &str) -> Option<(String, Named<'a>)> {
    let n = norm(ty);
    let w: Vec<&str> = n.split(' ').take(3).collect();
    (1..=w.len()).rev().find_map(|k| {
        let lead = w.get(..k)?.join(" ");
        named_as(r, &lead).map(|x| (lead, x))
    })
}

/// Q6921: the kind a call names (else, for a family asked for by an alias, the name its type
/// starts with) says what the piece is, and an alias never outranks it. `fixture` is the light's
/// alias, so a cleanout or drain asked for as one is a plumbing fixture, and an air terminal asked
/// for as one is refused like `family: air_terminal`. A family named by its own name (or an
/// edit) with a kind of another family is an error, never a silent piece of the wrong trade. Only
/// pieces placed at a point are compared, and only families that are different things (another
/// part or another element); a kind of the same thing (a chair as furniture) stays a kind.
fn named_family(cmd: &str, r: &Rules, pl: &mut Placement, fresh: bool, kind: Option<&str>, ty: Option<&str>) -> Result<()> {
    let Some(cur) = r.family(&pl.family).cloned() else { return Ok(()) };
    if cur.shape != "point" {
        return Ok(());
    }
    let by_alias = fresh && norm(&pl.asked) != norm(&cur.family);
    let named = match (kind, ty) {
        (Some(k), _) => named_as(r, k).map(|n| (format!("kind {k:?}"), norm(k), n)),
        (None, Some(t)) if by_alias => type_leader(r, t).map(|(w, n)| (format!("type {t:?}"), w, n)),
        _ => None,
    };
    let Some((what, word, n)) = named else { return Ok(()) };
    let asked = if pl.asked.is_empty() { pl.family.clone() } else { pl.asked.clone() };
    match n {
        Named::Mep => Err(bad(cmd, format!("family {asked:?} is a {}; {what} names {word:?}: {}", cur.family, r.mep.use_))),
        Named::Family(f) if f.family == cur.family || f.shape != cur.shape || (f.part == cur.part && f.element == cur.element) => Ok(()),
        Named::Family(f) if by_alias => {
            adopt(pl, f);
            if kind.is_none() {
                pl.kind = word.replace(' ', "_");
            }
            Ok(())
        }
        Named::Family(f) => Err(bad(cmd, format!("family {asked:?} is a {}; {what} is a {}: use family {}", cur.family, f.family, f.family))),
    }
}

fn ensure_layer(d: &mut Drawing, name: &str) {
    if d.layer(name).is_none() {
        d.ensure_layer(name);
    }
}

// ─── Resolving a call into a placement ───────────────────────────────────────

/// `pl` with the call's values: a new element's (`fresh`) or the changes to one placed before.
fn resolve(cmd: &str, s: &Session, sp: &BuildingSpec, p: &Value, mut pl: Placement, fresh: bool) -> Result<Placement> {
    let r = rules();
    let upf = upf(sp);
    let f = unit_factor(cmd, p, upf)?;
    // The family (new elements only: an edit keeps what it is).
    if fresh {
        let asked = text(cmd, p, "family")?
            .filter(|x| !x.is_empty())
            .ok_or_else(|| bad(cmd, "`family` is required (joist, beam, door, base_cabinet, bed, …)"))?;
        if r.is_mep(&asked) {
            return Err(bad(cmd, format!("{asked:?}: {}", r.mep.use_)));
        }
        pl.asked = asked.clone();
        match r.family(&asked) {
            Some(fam) => adopt(&mut pl, fam),
            None => {
                let slug: String = norm(&asked).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect();
                let slug = slug.trim_matches('_').to_string();
                if slug.is_empty() || matches!(slug.as_str(), "mep" | "atom" | "hand" | "room" | "ground" | "site") {
                    return Err(bad(cmd, format!("{asked:?} is no family an element can be placed as")));
                }
                pl.family = slug.clone();
                pl.part = slug;
                pl.layer = r.generic.layer.clone();
                pl.rule_basis = r.generic.basis.clone();
            }
        }
        // A device or piece of equipment asked for by its kind's name (`receptacle`) is of that kind.
        let asked_kind = norm(&asked).replace(' ', "_");
        pl.kind = if asked_kind != pl.family && r.family(&asked).is_some() { asked_kind } else { pl.family.clone() };
    }
    let fam = r.family(&pl.family).cloned();
    // Where: the level and the plan points.
    if let Some(l) = text(cmd, p, key::LEVEL)?.filter(|x| !x.is_empty()) {
        pl.level = sp.level(&l).map(|x| x.name.clone()).ok_or_else(|| bad(cmd, format!("no level {l:?} in the building spec")))?;
    }
    let mut pts = points_param(cmd, p, f)?;
    let d = s.doc()?;
    let host = match text(cmd, p, key::HOST)? {
        Some(h) if !h.is_empty() => {
            let hh = Handle::parse_hex(&h).ok_or_else(|| bad(cmd, "`host` is a handle (hex)"))?;
            let e = d.model.get(hh).ok_or_else(|| bad(cmd, format!("no element {h} in the model")))?;
            if super::wallgen::made_as(e).is_none() {
                return Err(bad(cmd, format!("{h} is no model element (a wall, floor, ceiling or roof)")));
            }
            Some(std::sync::Arc::clone(e))
        }
        _ => None,
    };
    if pl.level.is_empty()
        && let Some(l) = host.as_ref().and_then(|e| super::bspec::made_level(e))
    {
        pl.level = sp.level(&l).map(|x| x.name.clone()).unwrap_or(l);
    }
    if pl.level.is_empty() {
        return Err(bad(cmd, "`level` is required (or a `host` on a level)"));
    }
    let level = sp.level(&pl.level).cloned().ok_or_else(|| bad(cmd, format!("no level {:?} in the building spec", pl.level)))?;
    // On a door or window named as its host (an item of its hardware): at its middle unless `at`
    // says where.
    if pts.is_none()
        && fresh
        && let Some(h) = host.as_ref().filter(|h| on_opening(h))
    {
        let b = cadaddy_doc::entity_bounds(d, h, 0);
        if !b.is_empty() {
            pts = Some(vec![[(b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0]]);
        }
    }
    if let Some(pts) = pts {
        if fresh && fam.is_none() {
            pl.shape = match pts.len() {
                1 => "point".into(),
                2 => "line".into(),
                _ if p.get("closed").and_then(Value::as_bool).unwrap_or(true) => "outline".into(),
                _ => "line".into(),
            };
        }
        pl.points = pts;
    }
    // A plant drawn as its crown's outline (Q6975): it stands at the outline's middle, its spread
    // the outline's extent (when no size is given).
    let mut crown_drawn: Option<[f64; 2]> = None;
    if fam.as_ref().is_some_and(|fm| fm.plant.is_some()) && pl.points.len() >= 3 {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for q in &pl.points {
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let inch = upf / 12.0;
        let (w, d) = ((hi[0] - lo[0]) / inch, (hi[1] - lo[1]) / inch);
        if !(w > 0.0 && d > 0.0 && w.is_finite() && d.is_finite()) {
            return Err(bad(cmd, "a plant's crown outline encloses no area"));
        }
        crown_drawn = Some([w, d]);
        pl.points = vec![[(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]];
        pl.rotation_deg = 0.0;
    }
    // Shape checks: what the points must be.
    let need = match pl.shape.as_str() {
        "line" => (2, "a line: `start` and `end`, or `points`"),
        "outline" => (3, "an outline: `points` (3 or more, closed)"),
        _ => (1, "a point: `at`"),
    };
    if pl.points.len() < need.0 || (need.0 == 1 && pl.points.len() != 1) {
        return Err(bad(cmd, format!("{} ({}) needs {}", pl.family, pl.shape, need.1)));
    }
    if pl.shape == "line" {
        pl.points.dedup_by(|a, b| dist2(*a, *b) <= 1e-9);
        if pl.points.len() < 2 {
            return Err(bad(cmd, "a line needs two distinct points"));
        }
    }
    if pl.shape == "outline" && cadaddy_geom::shoelace(&pl.points.iter().map(|q| v2(*q)).collect::<Vec<_>>()).abs() <= 1e-9 {
        return Err(bad(cmd, "the outline encloses no area"));
    }
    holes_param(cmd, d, p, f, upf, &mut pl)?;
    if let Some(j) = text(cmd, p, "justify")? {
        let j = j.to_ascii_lowercase();
        if !matches!(j.as_str(), "center" | "centre" | "left" | "right") {
            return Err(bad(cmd, format!("`justify` is center, left or right, not {j:?}")));
        }
        pl.justify = if j == "centre" { "center".into() } else { j };
    }
    if let Some(a) = num(cmd, p, "rotation_deg", -36_000.0, 36_000.0)? {
        pl.rotation_deg = a.rem_euclid(360.0);
    }
    // What: type, kind, tag, properties.
    let ty_given = text(cmd, p, "type")?;
    if let Some(t) = &ty_given {
        pl.ty = t.clone();
    }
    let kind_given = text(cmd, p, key::KIND)?.filter(|k| !k.is_empty());
    if let Some(k) = &kind_given {
        pl.kind = norm(k).replace(' ', "_");
    }
    named_family(cmd, &r, &mut pl, fresh, kind_given.as_deref(), ty_given.as_deref())?;
    let fam = r.family(&pl.family).cloned();
    if fam.as_ref().is_some_and(|fm| fm.atom_from_kind) && !pl.kind.is_empty() && pl.kind != pl.family {
        pl.atom = pl.kind.chars().take(MAX_KEY).collect();
    }
    if let Some(t) = text(cmd, p, "tag")? {
        pl.tag = t;
    }
    props_param(cmd, p, &mut pl.props)?;
    truss_param(cmd, p, &mut pl.truss)?;
    plant_param(cmd, p, fam.as_ref(), &mut pl.plant)?;
    // Size: the call's, else the family's, else the generic one's.
    let given = match (text(cmd, p, "size")?.filter(|x| !x.is_empty()), size_in_param(cmd, p)?) {
        (_, Some(v)) => Some((v, String::new())),
        (Some(t), None) => Some(size_text(cmd, &r, &t)?),
        (None, None) => None,
    };
    let default_size = || -> Vec<f64> {
        match &fam {
            Some(fm) if !fm.size.is_empty() => r.lumber(&fm.size).map(|l| l.to_vec()).unwrap_or_default(),
            Some(fm) => fm.size_in.clone(),
            None => match pl.shape.as_str() {
                "line" => r.generic.line_size_in.clone(),
                "outline" => r.generic.outline_size_in.clone(),
                _ => r.generic.point_size_in.clone(),
            },
        }
    };
    let base = if fresh || pl.size_in.is_empty() { default_size() } else { pl.size_in.clone() };
    let mut size = match &given {
        Some((v, nominal)) => {
            pl.nominal = nominal.clone();
            pl.defaulted.retain(|x| x != "size");
            let mut out = base.clone();
            out.resize(3, 0.0);
            match (pl.shape.as_str(), v.len()) {
                ("hosted", 2) => {
                    out[0] = v[0];
                    out[2] = v[1];
                }
                _ => {
                    for (i, x) in v.iter().enumerate().take(3) {
                        out[i] = *x;
                    }
                }
            }
            out
        }
        None => match crown_drawn {
            // The crown's spread as drawn; its height the family's (or the one it had).
            Some([w, d]) => {
                pl.defaulted.retain(|x| x != "size");
                let mut out = base.clone();
                out.resize(3, 0.0);
                out[0] = w;
                out[1] = d;
                out
            }
            None => {
                if fresh {
                    pl.nominal = fam.as_ref().map(|fm| fm.size.clone()).unwrap_or_default();
                    pl.defaulted.push("size".into());
                }
                base
            }
        },
    };
    size.resize(3, 0.0);
    // A hosted or point piece against a wall: turned along it, at its face (or in it).
    let wall = match (&host, pl.shape.as_str()) {
        (Some(h), "hosted" | "point") if matches!(super::wallgen::made_as(h).as_deref(), Some("wall" | "curtainwall")) => {
            let at = pl.points.first().map(|q| v2(*q));
            wall_axis(h, at).map(|ax| (h.handle, ax))
        }
        (None, "hosted") => {
            let at = pl.points.first().map(|q| v2(*q)).ok_or_else(|| bad(cmd, "a door or window needs `at`"))?;
            if fresh || p.get("at").is_some() {
                Some(
                    nearest_wall(d, &pl.level, at, WALL_REACH_FT * upf, MAX_WALL_FT * upf)
                        .ok_or_else(|| bad(cmd, format!("no wall within {WALL_REACH_FT} ft of `at` on {}: name its wall (`host`)", pl.level)))?,
                )
            } else {
                None
            }
        }
        _ => None,
    };
    let inch = upf / 12.0;
    if let Some((wh, ax)) = wall {
        let at = pl.points.first().map(|q| v2(*q)).unwrap_or(ax.o);
        let (foot, _) = ax.foot(at);
        pl.rotation_deg = ax.u.angle().to_degrees().rem_euclid(360.0);
        pl.host = wh.hex();
        if pl.shape == "hosted" {
            if given.as_ref().is_none_or(|(v, _)| v.len() != 3) {
                let proud = if r.hosted_proud_in.is_finite() { r.hosted_proud_in.max(0.0) } else { 0.0 };
                size[1] = ax.t / inch + proud;
            }
            pl.points = vec![[foot.x, foot.y]];
        } else {
            // Against the face on `at`'s side.
            let side = if (at - foot).dot(ax.u.perp()) >= 0.0 { 1.0 } else { -1.0 };
            let c = foot + ax.u.perp() * (side * (ax.t / 2.0 + size[1] * inch / 2.0));
            pl.points = vec![[c.x, c.y]];
        }
    } else if let Some(h) = &host {
        pl.host = h.handle.hex();
    }
    // Height: the storey's where the size says 0.
    let vi = match pl.shape.as_str() {
        "line" => 1,
        "outline" => 0,
        _ => 2,
    };
    // Where it sits: the call's, else the host's face, else the family's (kept on an edit).
    let z = fam.as_ref().map(|fm| fm.z.clone()).unwrap_or_else(|| Z { from: "floor".into(), anchor: "bottom".into(), offset_in: 0.0 });
    let base_ft = match z.from.as_str() {
        "ceiling" => level.ceiling_ft,
        "next_floor" => level.height_ft,
        _ => 0.0,
    } + z.offset_in / 12.0;
    let storey = |bottom: f64| ((level.height_ft - bottom) * 12.0).max(0.0);
    let bottom = num(cmd, p, "bottom_ft", -MAX_UNDER_FT, MAX_OVER_FT)?;
    let top = num(cmd, p, "top_ft", -MAX_UNDER_FT, MAX_OVER_FT)?;
    let elev = num(cmd, p, "elevation_ft", -MAX_OVER_FT, MAX_OVER_FT * 2.0)?;
    if [bottom.is_some(), top.is_some(), elev.is_some()].iter().filter(|x| **x).count() > 1 {
        return Err(bad(cmd, "give one of bottom_ft, top_ft or elevation_ft"));
    }
    let vert = |size: &[f64], bottom: f64| {
        let v = size.get(vi).copied().unwrap_or(0.0);
        if v > 0.0 { v } else { storey(bottom) }
    };
    let host_face = host.as_ref().and_then(|h| {
        let part = super::wallgen::made_as(h)?;
        if matches!(part.as_str(), "wall" | "curtainwall") || on_opening(h) {
            return None;
        }
        Some((part, z_span(h)?))
    });
    let explicit = bottom.is_some() || top.is_some() || elev.is_some();
    let new_bottom = if let Some(b) = bottom {
        Some(b)
    } else if let Some(t) = top {
        let v = size.get(vi).copied().unwrap_or(0.0);
        if v <= 0.0 {
            return Err(bad(cmd, "top_ft needs the element's height (size_in): it can't reach the level above from its top"));
        }
        Some(t - v / 12.0)
    } else if let Some(e) = elev {
        Some(e - level.elevation_ft)
    } else if let Some((part, (lo, hi))) = &host_face {
        // The host's span is drawing units, absolute.
        let (lo, hi) = (lo / upf - level.elevation_ft, hi / upf - level.elevation_ft);
        if part == "ceiling" || part == "soffit" { Some(lo - vert(&size, lo) / 12.0) } else { Some(hi) }
    } else if fresh {
        let anchor_top = z.anchor == "top";
        let b = if anchor_top { base_ft - vert(&size, base_ft) / 12.0 } else { base_ft };
        Some(b)
    } else {
        None
    };
    if let Some(b) = new_bottom {
        if !(-MAX_UNDER_FT..=MAX_OVER_FT).contains(&b) {
            return Err(bad(cmd, format!("its bottom would be {b:.2} ft above {}'s floor: out of reach", pl.level)));
        }
        pl.bottom_ft = b;
        if explicit || host_face.is_some() {
            pl.defaulted.retain(|x| x != "height");
        } else if fresh {
            pl.defaulted.push("height".into());
        }
    }
    if size.get(vi).copied().unwrap_or(0.0) <= 0.0 {
        let v = storey(pl.bottom_ft);
        if let Some(x) = size.get_mut(vi) {
            *x = v;
        }
    }
    let used = match pl.shape.as_str() {
        "outline" => 1,
        "line" => 2,
        _ => 3,
    };
    size.truncate(used);
    if size.iter().any(|x| !(x.is_finite() && *x > 0.0 && *x <= MAX_SIZE_IN)) {
        return Err(bad(
            cmd,
            format!(
                "its size {size:?} in is not a body (each size above 0, at most {MAX_SIZE_IN} in; a height of 0 reaches the level above, so it must start under it)"
            ),
        ));
    }
    pl.size_in = size;
    if pl.plant.clear_trunk_ft > 0.0 && pl.plant.clear_trunk_ft * 12.0 >= pl.vertical_in() {
        return Err(bad(cmd, format!("its clear trunk ({} ft) reaches its top: a plant's crown is above its trunk", pl.plant.clear_trunk_ft)));
    }
    // Provenance.
    if let Some(sh) = text(cmd, p, "sheet")? {
        pl.sheet = sh;
    }
    if let Some(b) = text(cmd, p, "basis")? {
        pl.basis = b;
    }
    if let Some(n) = text(cmd, p, "note")? {
        pl.note = n;
    }
    if let Some(u) = p.get("unsure").filter(|v| !v.is_null()) {
        pl.unsure = u.as_bool().ok_or_else(|| bad(cmd, "`unsure` is true or false"))?;
    }
    match text(cmd, p, "made")?.filter(|x| !x.is_empty()) {
        Some(m) => pl.made = made_word(cmd, &m)?.as_str().into(),
        None if fresh => pl.made = if pl.sheet.is_empty() { Made::Inferred.as_str().into() } else { Made::Drawn.as_str().into() },
        None => {}
    }
    if fresh || p.get("by").is_some() {
        pl.by = by_param(cmd, s, p)?;
    }
    if pl.basis.is_empty() && pl.made != Made::Drawn.as_str() {
        pl.basis = format!("placed by hand ({}): {}", pl.by, if pl.note.is_empty() { pl.rule_basis.clone() } else { pl.note.clone() });
    }
    pl.props.remove("_upf");
    pl.props.insert("_upf".into(), json!(upf));
    Ok(pl)
}

// ─── Commands ────────────────────────────────────────────────────────────────

fn spec_of(s: &Session, cmd: &str) -> Result<BuildingSpec> {
    let (sp, stored) = super::bspec::current(s, cmd)?;
    if !stored && sp.levels.is_empty() {
        return Err(bad(cmd, "the drawing has no building spec with levels: set them first (bspec.set) so the element knows its floor"));
    }
    Ok(sp)
}

/// The element's summary.
fn element_json(d: &Drawing, h: Handle, pl: &Placement, sp: &BuildingSpec) -> Value {
    let upf = upf(sp);
    let ov = d.model.get(h).map(|e| overrides::applied_ids(&e.common.xdata)).unwrap_or_default();
    json!({
        "handle": h.hex(), "family": pl.family, "part": if pl.part == "atom" { format!("atom:{}", pl.atom) } else { pl.part.clone() },
        key::KIND: if pl.part == "atom" { pl.atom.clone() } else { pl.kind.clone() }, key::LEVEL: pl.level,
        "type": if pl.part == "atom" { item_of(pl) } else if pl.ty.is_empty() { title(&pl.family) } else { pl.ty.clone() },
        "tag": pl.tag, "size_in": pl.size_in, "size": size_label(pl), "points": pl.points, "holes": pl.holes, "rotation_deg": round2(pl.rotation_deg),
        "bottom_ft": round2(pl.bottom_ft), "top_ft": round2(pl.top_ft()), "length_ft": round2(pl.length_units() / upf),
        key::HOST: if pl.host.is_empty() { Value::Null } else { json!(pl.host) }, "made": pl.made, "basis": pl.basis, "sheet": pl.sheet,
        "unsure": pl.unsure, "by": pl.by, "defaulted": pl.defaulted,
        "override": ov.first().map(|id| overrides::label(*id)),
    })
}

/// Put a placement in the model as a hand-made element, recorded as an `add` override.
fn put(s: &mut Session, cmd: &str, pl: &Placement, sp: &BuildingSpec) -> Result<Handle> {
    let m = body(pl, sp).ok_or_else(|| bad(cmd, "its body is empty (check its size, its points and its level's elevation)"))?;
    let x = xdata_of(pl, sp, &[]);
    let author = if pl.by == "agent" { Author::Agent } else { Author::User };
    let d = s.doc_mut()?;
    ensure_layer(d, &pl.layer);
    let h = d
        .add(&Space::Model, Common { layer: pl.layer.as_str().into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m))
        .map_err(|e| bad(cmd, e.to_string()))?;
    let note = format!("placed by hand ({cmd}: {})", pl.family);
    let ids = super::overrides::adopt(d, &[h], author, &note).map_err(|e| bad(cmd, e))?;
    if ids.is_empty() {
        d.model.remove(h);
        return Err(bad(
            cmd,
            format!(
                "it could not be recorded as an added item: the overrides are hidden (override.show: show them first) or the drawing holds the most overrides it can ({})",
                overrides::MAX_OVERRIDES
            ),
        ));
    }
    Ok(h)
}

fn run_add(s: &mut Session, p: &Value) -> Result<Value> {
    let sp = spec_of(s, ADD)?;
    let pl = resolve(ADD, s, &sp, p, Placement::default(), true)?;
    let r = rules();
    let upf = upf(&sp);
    // Copies side by side (a joist layout): count, spacing, direction.
    let (count, step) = match p.get("repeat").filter(|v| !v.is_null()) {
        None => (1usize, Vec2::new(0.0, 0.0)),
        Some(rp) => {
            let max = if r.max_repeat > 0 { r.max_repeat } else { 2000 };
            let n = rp
                .get("count")
                .and_then(Value::as_u64)
                .filter(|n| (1..=max as u64).contains(n))
                .ok_or_else(|| bad(ADD, format!("`repeat.count` is 1 to {max}")))?;
            let sp_in = rp
                .get("spacing_in")
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite() && *x > 0.0 && *x <= MAX_SIZE_IN * 10.0)
                .ok_or_else(|| bad(ADD, "`repeat.spacing_in` is inches above 0"))?;
            let dir = match rp.get("direction").filter(|v| !v.is_null()) {
                Some(v) => v2(point(ADD, v, "repeat.direction", 1.0)?).normalized(),
                None => match (pl.shape.as_str(), pl.points.first(), pl.points.get(1)) {
                    ("line", Some(a), Some(b)) => (v2(*b) - v2(*a)).normalized().perp(),
                    _ => Vec2::from_angle(pl.rotation_deg.to_radians()).perp(),
                },
            };
            if dir.len() < 0.5 {
                return Err(bad(ADD, "`repeat.direction` is a direction [dx, dy], not zero"));
            }
            (n as usize, dir * (sp_in * upf / 12.0))
        }
    };
    // Each copy's own values, checked before anything is placed.
    let per_copy = copy_props(p.get("repeat"), count, &pl.props)?;
    let mut handles = Vec::with_capacity(count);
    let mut first: Option<(Handle, Placement)> = None;
    for i in 0..count {
        let mut one = pl.clone();
        if let Some(ps) = per_copy.get(i) {
            one.props.clone_from(ps);
        }
        let off = step * (i as f64);
        for q in one.points.iter_mut().chain(one.holes.iter_mut().flatten()) {
            *q = [q[0] + off.x, q[1] + off.y];
        }
        let h = put(s, ADD, &one, &sp)?;
        handles.push(h.hex());
        if first.is_none() {
            first = Some((h, one));
        }
    }
    let Some((h, one)) = first else { return Err(bad(ADD, "nothing placed")) };
    let d = s.doc()?;
    let el = element_json(d, h, &one, &sp);
    s.echo(format!("Placed {} {} on {} by hand (kept through rebuilds).", count, pl.family, pl.level));
    Ok(json!({"element": el, "elements": handles, "count": count}))
}

/// Each copy's properties when `repeat.properties` gives a property one value per copy (layered
/// pieces made in one command: primer, coat 2, coat 3), over the add's own `properties`; empty
/// when it gives none (every copy carries the add's values).
fn copy_props(rp: Option<&Value>, count: usize, base: &BTreeMap<String, Value>) -> Result<Vec<BTreeMap<String, Value>>> {
    let Some(o) = rp.and_then(|r| r.get("properties")).filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let o = o.as_object().ok_or_else(|| bad(ADD, "`repeat.properties` is an object: name → [one value per copy]"))?;
    if o.len() > MAX_PROPS {
        return Err(bad(ADD, format!("`repeat.properties` holds at most {MAX_PROPS} values")));
    }
    for (k, v) in o {
        if k.starts_with('_') {
            return Err(bad(ADD, format!("property {k:?}: a name starting with _ is kept for CADaddy")));
        }
        if v.as_array().is_none_or(|a| a.len() != count) {
            return Err(bad(ADD, format!("`repeat.properties.{k}` is a list of {count} values, one per copy")));
        }
    }
    (0..count)
        .map(|i| {
            let one: serde_json::Map<String, Value> = o.iter().map(|(k, v)| (k.clone(), v[i].clone())).collect();
            let mut ps = base.clone();
            props_param(ADD, &json!({"properties": one}), &mut ps)?;
            Ok(ps)
        })
        .collect()
}

fn handle_param(cmd: &str, p: &Value) -> Result<Handle> {
    str_param(p, "handle").and_then(Handle::parse_hex).ok_or_else(|| bad(cmd, "`handle` (hex) is required"))
}

/// Lay a placed element out again from `pl` in place (its handle, its override marks and other
/// applications' data kept), and keep its `add` override as it is now.
fn replace(s: &mut Session, cmd: &str, h: Handle, pl: &Placement, sp: &BuildingSpec) -> Result<()> {
    let m = body(pl, sp).ok_or_else(|| bad(cmd, "its body would be empty (check its size, its points and its level's elevation)"))?;
    let d = s.doc_mut()?;
    let old = d.model.get(h).map(|e| e.common.xdata.to_vec()).ok_or_else(|| bad(cmd, format!("no element {} in the model", h.hex())))?;
    let x = xdata_of(pl, sp, &old);
    ensure_layer(d, &pl.layer);
    d.modify_entity(h, |e| {
        e.kind = EntityKind::Mesh(m);
        e.common.xdata = x.into();
        e.common.layer = pl.layer.as_str().into();
    })
    .map_err(|e| bad(cmd, e.to_string()))?;
    super::overrides::keep_as_now(d, h).map_err(|e| bad(cmd, e))?;
    Ok(())
}

fn placed(cmd: &str, s: &Session, h: Handle) -> Result<Option<Placement>> {
    let d = s.doc()?;
    let e = d.model.get(h).ok_or_else(|| bad(cmd, format!("no element {} in the model", h.hex())))?;
    Ok(if super::overrides::hand_made(e) { placement_of(e) } else { None })
}

fn run_edit(s: &mut Session, p: &Value) -> Result<Value> {
    let h = handle_param(EDIT, p)?;
    let sp = spec_of(s, EDIT)?;
    let pl = placed(EDIT, s, h)?.ok_or_else(|| {
        bad(
            EDIT,
            format!(
                "{} was not placed with element.add: set a generated element's properties with bim.props.set, its type with override.add",
                h.hex()
            ),
        )
    })?;
    let mut q = p.clone();
    if let Some(o) = q.as_object_mut() {
        o.remove("family");
        o.remove("repeat");
    }
    let pl = resolve(EDIT, s, &sp, &q, pl, false)?;
    replace(s, EDIT, h, &pl, &sp)?;
    let el = element_json(s.doc()?, h, &pl, &sp);
    Ok(json!({"element": el}))
}

fn run_move(s: &mut Session, p: &Value) -> Result<Value> {
    let h = handle_param(MOVE, p)?;
    let sp = spec_of(s, MOVE)?;
    let upf = upf(&sp);
    let delta = match p.get("delta_ft").filter(|v| !v.is_null()) {
        Some(v) => {
            let a = v.as_array().filter(|a| (2..=3).contains(&a.len())).ok_or_else(|| bad(MOVE, "`delta_ft` is [dx, dy] or [dx, dy, dz] in feet"))?;
            let n: Vec<f64> = a.iter().filter_map(Value::as_f64).filter(|x| x.is_finite() && x.abs() <= MAX_OVER_FT * 10.0).collect();
            if n.len() != a.len() {
                return Err(bad(MOVE, "`delta_ft` holds finite numbers of feet"));
            }
            Some([n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0), n.get(2).copied().unwrap_or(0.0)])
        }
        None => None,
    };
    let Some(mut pl) = placed(MOVE, s, h)? else {
        // A generated element: a move override, kept through rebuilds.
        let dl = delta.ok_or_else(|| bad(MOVE, "a generated element moves by `delta_ft` (recorded as a move override)"))?;
        let by = by_param(MOVE, s, p)?;
        let r = super::overrides::record(
            s,
            &json!({"handle": h.hex(), key::KIND: "move", "delta": [dl[0] * upf, dl[1] * upf, dl[2] * upf], "author": by, "note": "moved by hand (element.move)"}),
        )?;
        return Ok(json!({"element": {"handle": h.hex(), "generated": true}, "override": r["override"]}));
    };
    let f = unit_factor(MOVE, p, upf)?;
    let anchor = pl.points.first().copied().map(v2).unwrap_or(Vec2::new(0.0, 0.0));
    let mut shift = Vec2::new(0.0, 0.0);
    if let Some(dl) = delta {
        shift = Vec2::new(dl[0] * upf, dl[1] * upf);
        pl.bottom_ft += dl[2];
    }
    if let Some(to) = p.get("to").filter(|v| !v.is_null()) {
        shift += v2(point(MOVE, to, "to", f)?) - anchor;
    }
    let turn = num(MOVE, p, "rotate_deg", -36_000.0, 36_000.0)?.unwrap_or(0.0);
    for q in pl.points.iter_mut().chain(pl.holes.iter_mut().flatten()) {
        let r = v2(*q).rotate_about(anchor, turn.to_radians()) + shift;
        *q = [r.x, r.y];
    }
    pl.rotation_deg = (pl.rotation_deg + turn).rem_euclid(360.0);
    if let Some(l) = text(MOVE, p, key::LEVEL)?.filter(|x| !x.is_empty()) {
        pl.level = sp.level(&l).map(|x| x.name.clone()).ok_or_else(|| bad(MOVE, format!("no level {l:?} in the building spec")))?;
    }
    if !(-MAX_UNDER_FT..=MAX_OVER_FT).contains(&pl.bottom_ft)
        || pl.points.iter().chain(pl.holes.iter().flatten()).any(|q| !(q[0].abs() <= MAX_COORD && q[1].abs() <= MAX_COORD))
    {
        return Err(bad(MOVE, "that moves it out of reach"));
    }
    // A door or window moved along its wall stays in it: its jambs follow.
    replace(s, MOVE, h, &pl, &sp)?;
    let el = element_json(s.doc()?, h, &pl, &sp);
    Ok(json!({"element": el}))
}

fn run_delete(s: &mut Session, p: &Value) -> Result<Value> {
    let h = handle_param(DELETE, p)?;
    if placed(DELETE, s, h)?.is_none() {
        let by = by_param(DELETE, s, p)?;
        let note = text(DELETE, p, "note")?.filter(|n| !n.is_empty()).unwrap_or_else(|| "deleted by hand (element.delete)".into());
        let r = super::overrides::record(s, &json!({"handle": h.hex(), key::KIND: "delete", "author": by, "note": note}))?;
        return Ok(json!({"deleted": h.hex(), "generated": true, "override": r["override"]}));
    }
    let d = s.doc_mut()?;
    let ids = d.model.get(h).map(|e| overrides::applied_ids(&e.common.xdata)).unwrap_or_default();
    d.remove_entity(h);
    let gone = super::overrides::let_go(d, &ids).map_err(|e| bad(DELETE, e))?;
    s.echo(format!("Element {} taken out (its add override with it).", h.hex()));
    Ok(json!({"deleted": h.hex(), "overrides_removed": gone}))
}

fn run_list(s: &mut Session, p: &Value) -> Result<Value> {
    // A drawing with no spec lists nothing (no element could be placed in it).
    let (sp, _) = super::bspec::current(s, LIST)?;
    let fam = text(LIST, p, "family")?.filter(|x| !x.is_empty()).map(|f| norm(&f));
    let lvl = text(LIST, p, key::LEVEL)?.filter(|x| !x.is_empty());
    let cursor = p.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = p.get("limit").and_then(Value::as_u64).map_or(100, |n| (n as usize).clamp(1, MAX_PAGE));
    let d = s.doc()?;
    let mut all: Vec<(Handle, Placement)> = Vec::new();
    let mut families: BTreeMap<String, usize> = BTreeMap::new();
    for e in d.model.iter() {
        if !super::overrides::hand_made(e) {
            continue;
        }
        let Some(pl) = placement_of(e) else { continue };
        if fam.as_ref().is_some_and(|f| *f != norm(&pl.family) && *f != norm(&pl.asked)) {
            continue;
        }
        if lvl.as_ref().is_some_and(|l| !l.eq_ignore_ascii_case(&pl.level)) {
            continue;
        }
        *families.entry(pl.family.clone()).or_default() += 1;
        all.push((e.handle, pl));
    }
    let total = all.len();
    let page: Vec<Value> = all.iter().skip(cursor).take(limit).map(|(h, pl)| element_json(d, *h, pl, &sp)).collect();
    let next = (cursor + limit < total).then_some(cursor + limit);
    Ok(json!({"elements": page, "total": total, "families": families, "next_cursor": next}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_of_the_rules_data_lays_out() {
        let r = rules();
        assert!(r.families.len() >= 30, "{}", r.families.len());
        for f in &r.families {
            assert!(matches!(f.shape.as_str(), "line" | "point" | "outline" | "hosted"), "{}: {}", f.family, f.shape);
            assert!(!f.part.is_empty() && !f.layer.is_empty() && !f.basis.is_empty(), "{}", f.family);
            assert!(f.part != "atom" || (!f.trade.is_empty() && !f.atom.is_empty()), "{}", f.family);
            assert!(!f.size.is_empty() || !f.size_in.is_empty(), "{}", f.family);
            if !f.size.is_empty() {
                assert!(r.lumber(&f.size).is_some(), "{}: {}", f.family, f.size);
            }
            assert!(matches!(f.z.from.as_str(), "floor" | "ceiling" | "next_floor"), "{}", f.family);
            assert!(matches!(f.z.anchor.as_str(), "bottom" | "top"), "{}", f.family);
            assert!(!r.is_mep(&f.family), "{}", f.family);
            if let Some(pr) = f.plant {
                assert!(f.shape == "point" && pr.caliper_in >= 0.0 && (0.0..0.9).contains(&pr.clear_trunk_ratio), "{}", f.family);
            }
        }
        assert!(r.plant_body.crown_sides >= 16 && r.plant_body.crown_bands >= 4 && r.plant_body.trunk_sides >= 6 && !r.plant_body.basis.is_empty());
        assert_eq!(r.family("Shade Tree").map(|f| f.family.as_str()), Some("tree"));
        assert_eq!(r.family("Floor Joist").map(|f| f.family.as_str()), Some("joist"));
        assert_eq!(r.family("base-cabinet").map(|f| f.family.as_str()), Some("base_cabinet"));
        assert!(r.is_mep("Cable Tray") && r.is_mep("duct"));
        assert_eq!(r.lumber("2X10"), Some([1.5, 9.25]));
    }

    #[test]
    fn a_placement_survives_its_xdata_text() {
        let pl = Placement { family: "bed".into(), points: vec![[1.5, -2.0]], note: "naïve \\ text with spaces".into(), ..Placement::default() };
        let j = serde_json::to_string(&pl).unwrap_or_default();
        let mut x = vec![RawTag { code: 1001, value: PLACED_APP.into() }];
        x.extend(chunks(&j).into_iter().map(|value| RawTag { code: 1000, value }));
        assert!(x.iter().all(|t| t.value.is_ascii() && t.value.len() <= 200 && !t.value.contains(' ')));
        let mut e = Entity::new(Handle(0x200), EntityKind::Mesh(super::super::wallgen::empty_mesh()));
        e.common.xdata = x.into();
        assert_eq!(placement_of(&e), Some(pl));
    }

    #[test]
    fn sizes_read_as_lumber_or_inches_and_refuse_nonsense() {
        let r = rules();
        assert_eq!(size_text("t", &r, "2x10").ok().map(|x| x.0), Some(vec![1.5, 9.25]));
        assert_eq!(size_text("t", &r, "36x24x30").ok().map(|x| x.0), Some(vec![36.0, 24.0, 30.0]));
        for bad_size in ["", "x", "0x4", "1x2x3x4", "-3x4", "abc", "1e9x2"] {
            assert!(size_text("t", &r, bad_size).is_err(), "{bad_size}");
        }
    }
}
