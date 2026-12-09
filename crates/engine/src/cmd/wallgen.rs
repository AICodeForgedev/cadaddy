//! WALLGEN: the building of a 2D plan as model-space 3D objects, MESH objects on their own layers
//! at the levels' elevations. Walls are the plan's wall face pairs (`plan.walls`: two parallel
//! lines a wall's thickness apart make one wall, its ends run on into the walls they meet), cut by
//! the openings `plan.openings` finds: a door swing or door block gets a header above its head and
//! its leaf, a window block a sill, a header and glass. Levels, floors and ceilings come from Walk
//! mode's reading of the plan (`cadaddy-walk3d`); a level whose plan has no wall pairs (single-line
//! walls, or a level on another sheet) keeps Walk mode's walls, one per wall line. It uses the same rules
//! file Walk mode does (`<drawing>.walk.json` beside the drawing) and, while associative, builds
//! again whenever an object on a rules layer changes.

use cadaddy_mepfix::key;
use std::collections::HashMap;
use std::sync::Arc;

use cadaddy_doc::{Common, Drawing, Entity, EntityKind, Handle, Mesh, MeshFace, MeshKind, RawTag};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::{Part, Rules, Scene};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

mod above;
mod bywidth;
mod cutpen;
mod doortags;
mod dupes;
mod freestanding;
mod heads;
mod outline;
mod storefront;
mod swings;
pub(crate) mod winframe;

pub(crate) use heads::RoomCeiling;
pub(crate) use outline::{EXTERIOR_REACH_FT, ExteriorEdges, Floors, OFF_THE_GRID};

/// The extended data application that marks what WALLGEN made (part, level, source object).
pub const APP: &str = "CADADDY_WALLGEN";
/// Floor slab thickness when none is given, feet.
pub(crate) const SLAB_FT: f64 = 0.5;
/// A door leaf's thickness, inches.
const LEAF_IN: f64 = 1.75;
/// A door or window frame: jamb and head width along the opening, and how far its casing
/// stands proud of each wall face, inches.
const FRAME_IN: f64 = 2.0;
const CASING_IN: f64 = 0.75;
/// Most objects one WALLGEN makes.
const MAX_OBJECTS: usize = 4_000_000;

/// The settings of the last WALLGEN of a drawing: what it builds again from.
#[derive(Clone, Debug, PartialEq)]
pub struct WallGen {
    pub rules: Rules,
    /// Build again when the plan changes.
    pub auto: bool,
    pub slab_ft: f64,
    /// Wall layers given to WALLGEN (wildcards, comma-separated) instead of the rules'.
    pub layers: Option<String>,
    /// The building spec `model.build` built from (its wall types, families and the parts it
    /// adds); none for a plain WALLGEN.
    pub spec: Option<cadaddy_walk3d::BuildingSpec>,
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new("wallgen", "3D Building from Plan", run)
        .menu(&["Draw", "Modeling", "3D Building from Plan"])
        .params(
            "{rules?: object (walk rules, as in <drawing>.walk.json), rulesFile?: path, layers?: wall layers (wildcards, comma-separated; default the rules' wall layers), slabThickness?: feet (0.5), auto?: bool (default true: build again when the plan changes), clear?: true (remove what WALLGEN made)} → {walls, doors, windows, floors, ceilings, levels, removed, notes: [why walls were or weren't found]}",
        ),
        CommandSpec::new("model.update", "Update Model from Plans", run_update).long()
            .params("{} → {behind: bool (the plan had changed since the associative model was last built), rebuilt: bool}: build the model again now when edits to the plan have left it behind (it is built again anyway before the next command that reads it, and when editing stops for a moment)")
            .noundo(),
        CommandSpec::new("wallgen.plan", "Planned Walls", run_plan)
            .params("{level: name (of the building spec), window?: [[x,y],[x,y]] (only walls with an end inside), limit?: walls listed (2000, at most 20000)} → {level, walls: [{a: [x,y], b: [x,y], thickness, pens: [left face, right face] (the faces' line weights read, 0 none), type}], total, truncated, notes}: what the level's plan was read as — the walls model.build would build there (centrelines and thickness, sheet units, before openings are cut)")
            .noundo(),
    ]
}

/// Most walls `wallgen.plan` lists.
const MAX_PLAN_LIST: usize = 20_000;

fn run_plan(s: &mut Session, p: &Value) -> Result<Value> {
    let (sp, _) = super::bspec::current(s, "wallgen.plan")?;
    let name = p.get(key::LEVEL).and_then(Value::as_str).ok_or_else(|| bad("wallgen.plan", "`level` is required"))?;
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let level =
        g.rules.levels.iter().find(|l| l.name.eq_ignore_ascii_case(name.trim())).ok_or_else(|| bad("wallgen.plan", format!("no level {name:?}")))?;
    let window = p.get("window").and_then(Value::as_array).and_then(|w| {
        let pt = |v: &Value| Some(Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?));
        let (a, b) = (pt(w.first()?)?, pt(w.get(1)?)?);
        Some((Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y))))
    });
    let limit = p.get("limit").and_then(Value::as_u64).map_or(2000, |n| (n as usize).min(MAX_PLAN_LIST));
    let mut notes = Vec::new();
    let pl = plan_level(s.doc()?, &g, level, upf, &mut notes);
    let inside = |q: Vec2| window.is_none_or(|(lo, hi)| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y);
    let walls: Vec<Value> = pl
        .walls
        .iter()
        .filter(|w| inside(w.a) || inside(w.b))
        .map(|w| json!({"a": [w.a.x, w.a.y], "b": [w.b.x, w.b.y], "thickness": w.thickness, "pens": w.faces, "type": w.wall_type}))
        .collect();
    let total = walls.len();
    Ok(
        json!({key::LEVEL: level.name, "walls": walls.into_iter().take(limit).collect::<Vec<_>>(), "total": total, "truncated": total > limit, "notes": notes}),
    )
}

/// The layer each part goes on.
pub(crate) fn layer_of(part: Part) -> &'static str {
    match part {
        Part::Wall => "3D-Walls",
        Part::Floor => "3D-Floors",
        Part::Ceiling => "3D-Ceilings",
        Part::Glass => "3D-Windows",
        Part::Door => "3D-Doors",
        Part::Device => "3D-Devices",
        Part::Stair => "3D-Stairs",
    }
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Wall => "wall",
        Part::Floor => "floor",
        Part::Ceiling => "ceiling",
        Part::Glass => "window",
        Part::Door => "door",
        Part::Device => "device",
        Part::Stair => "stair",
    }
}

/// What WALLGEN made an object as: its part (`wall`, `floor`…), if it did.
pub fn made_as(e: &Entity) -> Option<String> {
    let x = &e.common.xdata;
    let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(APP))?;
    x.get(at + 1).filter(|t| t.code == 1000).map(|t| t.value.clone())
}

pub(crate) fn tag(part: Part, level: &str, source: Handle) -> Vec<RawTag> {
    let t = |code: i32, v: String| RawTag { code, value: v };
    vec![t(1001, APP.into()), t(1000, part_name(part).into()), t(1000, level.chars().take(255).collect()), t(1000, source.hex())]
}

/// Spatial grid for fast wall lookups by position.  Cell size = search radius; each wall
/// is inserted into every cell its bounding box (grown by one cell) touches, so looking up
/// the single cell at a query point finds every wall within one cell of that point.
struct WallGrid {
    cell: f64,
    map: HashMap<(i64, i64), Vec<usize>>,
}

impl WallGrid {
    fn build(walls: &[PlanWall], cell: f64) -> Self {
        Self::of(walls.iter().map(|w| (w.a, w.b)), cell)
    }

    /// The grid of any lines (centreline ends), indexed in the order given.
    fn of(lines: impl Iterator<Item = (Vec2, Vec2)>, cell: f64) -> Self {
        let cell = cell.max(1.0);
        let mut map: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, (a, b)) in lines.enumerate() {
            let (x0, x1) = (Self::k(a.x.min(b.x) - cell, cell), Self::k(a.x.max(b.x) + cell, cell));
            let (y0, y1) = (Self::k(a.y.min(b.y) - cell, cell), Self::k(a.y.max(b.y) + cell, cell));
            if (x1 - x0 + 1).unsigned_abs().saturating_mul((y1 - y0 + 1).unsigned_abs()) > 10_000 {
                continue;
            }
            for cx in x0..=x1 {
                for cy in y0..=y1 {
                    map.entry((cx, cy)).or_default().push(i);
                }
            }
        }
        Self { cell, map }
    }

    fn k(v: f64, cell: f64) -> i64 {
        (v / cell).floor() as i64
    }

    /// Wall indices whose expanded bbox covers the cell at `p`.
    fn at(&self, p: Vec2) -> &[usize] {
        self.map.get(&(Self::k(p.x, self.cell), Self::k(p.y, self.cell))).map(Vec::as_slice).unwrap_or_default()
    }
}

/// A built door's swing tag (after the source; a wall's carries its wall type, `type:<name>`, for
/// IFC's materials).
const SWING_TAG: &str = "swing:";
/// A built door's opening tag: its frame's two jambs on the plan (`x0,y0,x1,y1`).
const OPENING_TAG: &str = "opening:";

/// A built window's type mark, how it was found ([`WindowBasis`]; its provenance is the
/// `status:`/`basis:` pair, [`super::provenance::tags`]), and its sill and head above its floor
/// (sheet units).
const MARK_TAG: &str = "mark:";
const FOUND_TAG: &str = "found:";
/// How a drawn door no tag names was given its door schedule row: by its size (Q6874).
pub(crate) const SCHEDULE_SIZE_FOUND: &str = "schedule_size";
const SILL_TAG: &str = "sill:";
/// A built window that is a storefront assembly (`assembly:storefront`), and the mullions the plan
/// draws in it (`mullions:<n>`, Q6904).
const ASSEMBLY_TAG: &str = "assembly:";
const MULLIONS_TAG: &str = "mullions:";
const HEAD_TAG: &str = "head:";
/// A window's frame (Q6828): its depth (inches), the plane it is set at, what it is by the
/// documents (`derived` from a detail or an approved product, `inferred` from trade practice)
/// and why.
const FRAME_DEPTH_TAG: &str = "frame_depth:";
const FRAME_PLANE_TAG: &str = "frame_plane:";
const FRAME_STATUS_TAG: &str = "frame_status:";
const FRAME_BASIS_TAG: &str = "frame_basis:";
/// Why a window's frame is its approved product's depth over its detail's.
const FRAME_RULE: &str = "a window is built as the approved product that is installed; the detail's frame depth is kept as the design value";
/// A door built at its schedule tag (Q6609, [`doortags`]): how it opens (`rolling`, `sliding`,
/// `folding`, `pair`, `swing`), and that it closes onto a counter (`counter:yes`). Its `mark:`,
/// `found:`, `sill:` and `head:` are as a window's.
const OPERATION_TAG: &str = "operation:";
/// The trade practice rule doors built at their schedule tags carry ([`doortags::RULE_ID`]).
pub(crate) const DOOR_AT_TAG_RULE: &str = doortags::RULE_ID;
/// A door placed again by its mark this close to its old tag (feet) is moved, not a second door.
pub(crate) const DOOR_TAG_MOVE_FT: f64 = 6.0;
const COUNTER_TAG: &str = "counter:";

/// Most of a built opening's mesh points looked at for its plan width.
const MAX_OPENING_POINTS: usize = 100_000;

/// A built door's or window's plan width along its wall, its depth across it and the direction
/// along it (Q6827): a door's jambs ([`door_opening`]; its mesh also holds its leaf standing
/// open), else the long and short sides of the smallest rectangle round its mesh's plan points
/// (its frame, in a wall at any angle; a box's x or y extent is the wall's thickness on a wall
/// along the other way, and neither on a slanted one). Its size text and its `width` property
/// are both this.
pub(crate) fn opening_plan_width(e: &Entity) -> Option<(f64, f64, Vec2)> {
    if let Some([a, b]) = door_opening(e).filter(|[a, b]| a.dist(*b) > 1e-6 && a.dist(*b).is_finite()) {
        let EntityKind::Mesh(m) = &e.kind else { return Some((a.dist(b), 0.0, (b - a) * (1.0 / a.dist(b)))) };
        let along = (b - a) * (1.0 / a.dist(b));
        let n = along.perp();
        let (lo, hi) = m
            .vertices
            .iter()
            .take(MAX_OPENING_POINTS)
            .map(|v| Vec2::new(v.x, v.y).dot(n))
            .filter(|x| x.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        return Some((a.dist(b), if hi >= lo { hi - lo } else { 0.0 }, along));
    }
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let pts: Vec<Vec2> = m.vertices.iter().take(MAX_OPENING_POINTS).map(|v| Vec2::new(v.x, v.y)).filter(|p| p.is_finite()).collect();
    let h = super::mep::hull(&pts);
    let mut best: Option<(f64, f64, f64, Vec2)> = None;
    for (a, b) in h.iter().zip(h.iter().cycle().skip(1)) {
        let len = a.dist(*b);
        if !(len > 1e-9 && len.is_finite()) {
            continue;
        }
        let u = (*b - *a) * (1.0 / len);
        let n = u.perp();
        let span = |d: Vec2| h.iter().map(|p| p.dot(d)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        let ((u0, u1), (n0, n1)) = (span(u), span(n));
        let (w, dp) = (u1 - u0, n1 - n0);
        let area = w * dp;
        if area.is_finite() && best.is_none_or(|(ba, ..)| area < ba - 1e-9) {
            best = Some(if w >= dp { (area, w, dp, u) } else { (area, dp, w, n) });
        }
    }
    best.map(|(_, w, dp, u)| (w, dp, u))
}

/// A built door's opening: its frame's two jambs on its level's plan. A door shut closes it, so
/// a room traced on the built walls runs across it.
pub(crate) fn door_opening(e: &Entity) -> Option<[Vec2; 2]> {
    let v = e.common.xdata.iter().find_map(|t| t.value.strip_prefix(OPENING_TAG))?;
    let n: Vec<f64> = v.split(',').filter_map(|p| p.parse().ok()).collect();
    match n.as_slice() {
        [a, b, c, d] if n.iter().all(|x| x.is_finite()) => Some([Vec2::new(*a, *b), Vec2::new(*c, *d)]),
        _ => None,
    }
}

/// A built door's swing: hinge, open end, shut end, on its level's plan.
pub(crate) fn door_swing(e: &Entity) -> Option<[Vec2; 3]> {
    let v = e.common.xdata.iter().find_map(|t| t.value.strip_prefix(SWING_TAG))?;
    let n: Vec<f64> = v.split(',').filter_map(|p| p.parse().ok()).collect();
    match n.as_slice() {
        [a, b, c, d, e, f] if n.iter().all(|x| x.is_finite()) => Some([Vec2::new(*a, *b), Vec2::new(*c, *d), Vec2::new(*e, *f)]),
        _ => None,
    }
}

/// A built door's two faces on its level's plan (Q6765): the middle of its opening on its wall's
/// line, the unit normal square to the wall (towards the side its leaf opens into, when that is
/// known), half its wall's thickness and the opening's width. Taken from the opening's jambs
/// (else the swing's hinge and shut end): its mesh's box holds the leaf standing open across the
/// wall, so the box's short side says nothing of which way the wall runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoorFaces {
    pub mid: Vec2,
    pub normal: Vec2,
    pub half: f64,
    pub width: f64,
    /// `normal` points into the side the leaf opens into (its swing, else its leaves' side).
    pub swing_known: bool,
}

/// [`DoorFaces`] of a built door; `None` for an element with neither an opening nor a swing.
pub(crate) fn door_faces(e: &Entity) -> Option<DoorFaces> {
    // The opening and swing are recorded on the level's plan; a stacked level's mesh (and its
    // rooms) moved by the stacking move it records.
    let moved = super::bspec::stacked_by(e);
    let moved = if moved.is_finite() { moved } else { Vec2::ZERO };
    let swing = door_swing(e).map(|ps| ps.map(|p| p + moved));
    let (a, b) = match (door_opening(e).map(|ps| ps.map(|p| p + moved)), swing) {
        (Some([a, b]), _) => (a, b),
        (None, Some([hinge, _, shut])) => (hinge, shut),
        _ => return None,
    };
    let width = a.dist(b);
    if !(width.is_finite() && width > 1e-9) {
        return None;
    }
    let mid = a.mid(b);
    let mut normal = ((b - a) * (1.0 / width)).perp();
    // Its mesh square to the wall: the frame stands half the wall out on each side, the open
    // leaf further on the side it opens into.
    let (lo, hi) = match &e.kind {
        EntityKind::Mesh(m) => m
            .vertices
            .iter()
            .take(100_000)
            .map(|v| (Vec2::new(v.x, v.y) - mid).dot(normal))
            .filter(|t| t.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), t| (l.min(t), h.max(t))),
        _ => (f64::NAN, f64::NAN),
    };
    let measured = lo.is_finite() && hi.is_finite();
    let swung = swing
        .map(|[_, open, _]| (open - mid).dot(normal))
        .filter(|t| t.is_finite() && t.abs() > 1e-9)
        .or_else(|| (measured && (hi + lo).abs() > 0.25 * width).then_some(hi + lo));
    if swung.is_some_and(|t| t < 0.0) {
        normal = -normal;
    }
    // The side without the leaf is the frame's alone: half the wall.
    let half = if measured { (-lo).min(hi).clamp(0.0, width) } else { 0.0 };
    Some(DoorFaces { mid, normal, half, width, swing_known: swung.is_some() })
}

/// The points a door's rooms are looked up at (Q6765): for each face of its wall, square to the
/// wall from the opening's middle, a few inches past the face, then further (18", and past the
/// swing: a room traced round a drawn swing leaves its quarter circle out), nearest first. First
/// the side the door opens from, then the side its leaf opens into. `upf`: units per foot.
pub(crate) fn door_face_probes(f: &DoorFaces, upf: f64) -> [Vec<Vec2>; 2] {
    let inch = if upf.is_finite() && upf > 0.0 { upf / 12.0 } else { 1.0 };
    let steps = [3.0 * inch, 6.0 * inch, 18.0 * inch, 0.95 * f.width, 1.25 * f.width];
    let side = |sign: f64| steps.iter().map(|t| f.mid + f.normal * (sign * (f.half + t))).filter(|p| p.is_finite()).collect::<Vec<_>>();
    [side(-1.0), side(1.0)]
}

/// The rooms on a door's two sides from its [`door_face_probes`] (`at`: the room holding a
/// point): the side it opens from by its nearest room; the side its leaf opens into by its
/// nearest room other than that one, else that one (a cross-corridor door's). A room traced
/// through the open doorway takes the swing's quarter circle from the room the door opens into;
/// that lobe never makes the door open into the room it opens from.
pub(crate) fn door_side_rooms<'a, R>(probes: &[Vec<Vec2>; 2], at: impl Fn(Vec2) -> Option<&'a R>) -> (Option<&'a R>, Option<&'a R>) {
    let [behind, ahead] = probes;
    let from = behind.iter().find_map(|p| at(*p));
    let found: Vec<&R> = ahead.iter().filter_map(|p| at(*p)).collect();
    let to = found.iter().copied().find(|r| from.is_none_or(|f| !std::ptr::eq(*r, f))).or_else(|| found.first().copied());
    (from, to)
}

/// The rules: given, from a file, beside the drawing, from the last WALLGEN, else Walk mode's
/// defaults.
pub(crate) fn rules_for(s: &Session, p: &Value) -> Result<Rules> {
    if let Some(r) = p.get("rules").filter(|v| !v.is_null()) {
        return Rules::from_json(&r.to_string()).map_err(|e| bad("wallgen", e));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let read = |path: &std::path::Path| -> Option<std::result::Result<Rules, String>> {
            let bytes = crate::readfile::read(path).ok()?;
            Some(Rules::from_json(&String::from_utf8_lossy(&bytes)))
        };
        if let Some(f) = str_param(p, "rulesFile") {
            return match read(std::path::Path::new(f)) {
                Some(r) => r.map_err(|e| bad("wallgen", format!("{f}: {e}"))),
                None => Err(bad("wallgen", format!("{f}: the file can't be read"))),
            };
        }
        if let Some(path) = s.state()?.path.clone() {
            let side = Rules::sidecar_path(std::path::Path::new(&path));
            if let Some(r) = read(&side) {
                return r.map_err(|e| bad("wallgen", format!("{}: {e}", side.display())));
            }
        }
    }
    if let Some(g) = &s.state()?.wallgen {
        return Ok(g.rules.clone());
    }
    Ok(Rules::fallback())
}

/// One group of triangles: a part of one source object (or one floor or ceiling).
struct Group {
    part: Part,
    level: usize,
    source: Handle,
    /// Triangles, each three scene points (feet).
    tris: Vec<[[f32; 3]; 3]>,
}

/// The level a scene point (feet) belongs to: the one whose storey holds its height (at a floor
/// line, the storey above: a level's floor is at the top of the one below).
fn level_of(scene: &Scene, z: f64) -> usize {
    scene
        .levels
        .iter()
        .enumerate()
        .filter(|(_, l)| z >= l.elevation_ft - 1e-3 && z <= l.elevation_ft + l.height_ft.max(0.0) + 1e-3)
        .max_by(|a, b| a.1.elevation_ft.total_cmp(&b.1.elevation_ft))
        .map(|(i, _)| i)
        .or_else(|| {
            // Below every level (a slab's underside): the nearest above it.
            scene.levels.iter().enumerate().min_by(|a, b| (a.1.elevation_ft - z).abs().total_cmp(&(b.1.elevation_ft - z).abs())).map(|(i, _)| i)
        })
        .unwrap_or(0)
}

/// The scene's triangles grouped into objects: walls, doors and windows by their source line,
/// each floor and ceiling quad its own slab.
fn groups(scene: &Scene) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let mut index: HashMap<(Part, u64, usize), usize> = HashMap::new();
    let n = scene.owners.len().min(scene.parts.len()).min(scene.tris.len() / 3);
    for t in 0..n {
        let (Some(owner), Some(part)) = (scene.owners.get(t), scene.parts.get(t)) else { continue };
        // Devices aren't building elements; stairs are built whole by `model.build`.
        if matches!(part, Part::Device | Part::Stair) {
            continue;
        }
        let tri = [0, 1, 2].map(|k| scene.tris.get(t * 3 + k).map_or([0.0; 3], |v| v.p));
        let zc = f64::from(tri[0][2] + tri[1][2] + tri[2][2]) / 3.0;
        let level = level_of(scene, zc);
        // Floors and ceilings: one slab per quad (two triangles in a row).
        let key = match part {
            Part::Floor | Part::Ceiling => (*part, u64::MAX - (t / 2) as u64, level),
            _ => (*part, owner.handle.0, level),
        };
        let gi = *index.entry(key).or_insert_with(|| {
            out.push(Group { part: *part, level, source: owner.handle, tris: Vec::new() });
            out.len() - 1
        });
        if let Some(g) = out.get_mut(gi) {
            g.tris.push(tri);
        }
    }
    out
}

/// A mesh from triangles mapped onto the sheet: shared corners welded, and each pair of triangles
/// that walk3d drew as one quad (`a b c`, `a c d`) put back as that quad.
fn mesh(tris: &[[[f32; 3]; 3]], to_sheet: &dyn Fn([f32; 3]) -> Vec3) -> Option<Mesh> {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut at: HashMap<[i64; 3], u32> = HashMap::new();
    let mut id = |p: [f32; 3]| -> u32 {
        let v = to_sheet(p);
        let key = [(v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64];
        *at.entry(key).or_insert_with(|| {
            vertices.push(v);
            u32::try_from(vertices.len() - 1).unwrap_or(u32::MAX)
        })
    };
    let ids: Vec<[u32; 3]> = tris.iter().map(|t| [id(t[0]), id(t[1]), id(t[2])]).collect();
    let mut faces = Vec::new();
    let mut i = 0;
    while let Some(a) = ids.get(i) {
        match ids.get(i + 1) {
            Some(b) if b[0] == a[0] && b[1] == a[2] => {
                faces.push(MeshFace { v: vec![a[0], a[1], a[2], b[2]], hidden: 0 });
                i += 2;
            }
            _ => {
                faces.push(MeshFace { v: a.to_vec(), hidden: 0 });
                i += 1;
            }
        }
    }
    faces.retain(|f| {
        let mut v = f.v.clone();
        v.sort_unstable();
        v.dedup();
        v.len() >= 3
    });
    (!faces.is_empty()).then(|| super::bspec::seamless(Mesh { vertices, faces, kind: MeshKind::Polyface }))
}

/// A floor slab: the floor quad (its top) and its underside `t` lower, closed round the sides:
/// round its outline only (an edge two of its faces share is inside it, no side), its flat
/// surfaces' seams hidden.
fn slab(top: &Mesh, t: f64) -> Mesh {
    let n = top.vertices.len() as u32;
    let mut vertices = top.vertices.clone();
    vertices.extend(top.vertices.iter().map(|v| Vec3::new(v.x, v.y, v.z - t)));
    let mut uses: HashMap<(u32, u32), usize> = HashMap::new();
    for f in &top.faces {
        for (k, a) in f.v.iter().enumerate() {
            let b = f.v.get((k + 1) % f.v.len()).copied().unwrap_or(*a);
            *uses.entry((*a.min(&b), *a.max(&b))).or_default() += 1;
        }
    }
    let mut faces: Vec<MeshFace> = top.faces.iter().map(|f| MeshFace { v: f.v.clone(), hidden: 0 }).collect();
    for f in &top.faces {
        let mut under: Vec<u32> = f.v.iter().map(|i| i + n).collect();
        under.reverse();
        faces.push(MeshFace { v: under, hidden: 0 });
        for (k, a) in f.v.iter().enumerate() {
            let b = f.v.get((k + 1) % f.v.len()).copied().unwrap_or(*a);
            if uses.get(&(*a.min(&b), *a.max(&b))).copied().unwrap_or(0) == 1 {
                faces.push(MeshFace { v: vec![b, *a, a + n, b + n], hidden: 0 });
            }
        }
    }
    super::bspec::seamless(Mesh { vertices, faces, kind: MeshKind::Polyface })
}

/// A floor plate's faces at `z`: its rectangles, facing up (`down` facing down: a ceiling).
/// Only the plate's outline draws: a rectangle's edge that touches no stretch of the boundary is
/// a seam inside the one flat plate (hidden), even where it meets two other rectangles' edges.
fn plate_faces(o: &outline::Outline, z: f64, down: bool) -> Mesh {
    // The boundary's straight runs by line: (runs along x, its y) or (along y, its x).
    let key = |c: f64| c.is_finite().then(|| (c * 1e3).round() as i64);
    let mut runs: HashMap<(bool, i64), Vec<(f64, f64)>> = HashMap::new();
    for (p, q) in &o.edges {
        let (along_x, at, s0, s1) = if (p.y - q.y).abs() < 1e-9 {
            (true, p.y, p.x, q.x)
        } else if (p.x - q.x).abs() < 1e-9 {
            (false, p.x, p.y, q.y)
        } else {
            continue;
        };
        if let Some(k) = key(at) {
            runs.entry((along_x, k)).or_default().push((s0.min(s1), s0.max(s1)));
        }
    }
    let on_boundary = |along_x: bool, at: f64, s0: f64, s1: f64| {
        let (lo, hi) = (s0.min(s1), s0.max(s1));
        key(at).and_then(|k| runs.get(&(along_x, k))).is_some_and(|rs| rs.iter().any(|(a, b)| a.max(lo) < b.min(hi) - 1e-6))
    };
    let mut m = empty_mesh();
    for [a, b] in &o.rects {
        let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
        m.vertices.extend([Vec3::new(a.x, a.y, z), Vec3::new(b.x, a.y, z), Vec3::new(b.x, b.y, z), Vec3::new(a.x, b.y, z)]);
        // Its sides in corner order: bottom, right, top, left.
        let outline = [
            on_boundary(true, a.y, a.x, b.x),
            on_boundary(false, b.x, a.y, b.y),
            on_boundary(true, b.y, a.x, b.x),
            on_boundary(false, a.x, a.y, b.y),
        ];
        let mut v = vec![base, base + 1, base + 2, base + 3];
        // Reversed (facing down), its edge k is side (6 - k) % 4.
        let side = |k: usize| if down { (6 - k) % 4 } else { k };
        if down {
            v.reverse();
        }
        let hidden = (0..4).filter(|k| !outline.get(side(*k)).copied().unwrap_or(true)).fold(0u64, |h, k| h | 1 << k);
        m.faces.push(MeshFace { v, hidden });
    }
    m
}

/// A floor slab over a floor plate: its top at `z`, its underside `t` lower, closed round the
/// plate's boundary only (no sides between its rectangles).
fn plate_slab(o: &outline::Outline, z: f64, t: f64) -> Mesh {
    let mut m = plate_faces(o, z, false);
    if t <= 0.0 {
        return super::bspec::seamless(m);
    }
    let under = plate_faces(o, z - t, true);
    let n = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    m.vertices.extend(under.vertices);
    m.faces.extend(under.faces.into_iter().map(|f| MeshFace { v: f.v.iter().map(|i| i.saturating_add(n)).collect(), hidden: 0 }));
    // The rectangles' edges are seams of one flat top and underside (meeting each other even
    // where one rectangle's side runs past two others'): the sides round the boundary draw the
    // outline, so none of the rectangles' own edges draw.
    for f in &mut m.faces {
        f.hidden = (1u64 << f.v.len().min(63)) - 1;
    }
    for (a, b) in &o.edges {
        let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
        m.vertices.extend([Vec3::new(a.x, a.y, z), Vec3::new(b.x, b.y, z), Vec3::new(a.x, a.y, z - t), Vec3::new(b.x, b.y, z - t)]);
        m.faces.push(MeshFace { v: vec![base + 1, base, base + 2, base + 3], hidden: 0 });
    }
    // A straight run of the boundary in pieces: the sides' joints along it are seams too.
    super::bspec::seamless(m)
}

/// Remove what WALLGEN made from model space; how many objects. The copies a person made of its
/// objects stay (Q6620: they are theirs, recorded as added items).
pub(crate) fn remove_made(d: &mut Drawing) -> usize {
    let hs: Vec<Handle> = d.model.iter().filter(|e| super::revise3d::built_object(e)).map(|e| e.handle).collect();
    for h in &hs {
        d.model.remove(*h);
    }
    hs.len()
}

/// How many models this process has built (WALLGEN, `model.build` and their rebuilds).
static BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many models this process has built so far (diagnostics: a rebuild nobody needed shows).
pub fn builds_so_far() -> usize {
    BUILDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Build the drawing's 3D building from `g`; the counts.
pub(crate) fn build(s: &mut Session, g: &WallGen) -> Result<Value> {
    build_with_progress(s, g, &(web_time::Instant::now() + std::time::Duration::from_secs(3600)), &[], &[])
}

/// Whether a room's name is an outdoor space's (rule data `levels.outdoor_room_words`, a word of
/// the name: `UPPER PATIO`, `TERRACE 210`): its slab is its own, never the storey's floor.
pub(crate) fn outdoor_room(name: &str) -> bool {
    let words: Vec<String> =
        name.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    cadaddy_mepfix::wordrules::words("levels.outdoor_room_words").iter().any(|w| words.iter().any(|x| x.eq_ignore_ascii_case(w)))
}

/// The tag key of an outdoor room's slab of its own (Q6879): `outdoor:<room>`.
const OUTDOOR_SLAB: &str = "outdoor";

/// The outdoor room a floor element is the slab of its own of (a patio's, a terrace's, Q6879):
/// exterior flatwork beside the building, never part of the storey's floor slab (Q6943). None:
/// not a floor, or the storey's own floor.
pub(crate) fn outdoor_slab(e: &Entity) -> Option<&str> {
    (made_as(e).as_deref() == Some("floor")).then(|| super::bimlook::made_tag(e, OUTDOOR_SLAB)).flatten()
}

/// A traced room a level's floor is under (Q6879): its level, outline (sheet units) and name,
/// and whether it is outdoors ([`outdoor_room`]: a slab of its own).
pub(crate) struct RoomFloor {
    pub level: String,
    pub outline: Vec<Vec2>,
    pub name: String,
    pub outdoor: bool,
}

/// Most outdoor rooms given a slab of their own on one level.
const MAX_OUTDOOR_SLABS: usize = 200;
/// An outdoor room this much on its storey's floor already gets no slab of its own.
const OUTDOOR_ON_FLOOR: f64 = 0.5;

/// The share of `outline` (sampled on a grid of about 50 a side, at least `step` apart) inside
/// the plate `o`'s rectangles.
fn share_on_plate(o: &outline::Outline, outline: &[Vec2], step: f64) -> f64 {
    let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in outline {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let step = step.max((hi.x - lo.x).max(hi.y - lo.y) / 50.0);
    if !(step.is_finite() && step > 0.0) {
        return 0.0;
    }
    let (mut all, mut on) = (0usize, 0usize);
    let mut y = lo.y + step / 2.0;
    while y < hi.y {
        let mut x = lo.x + step / 2.0;
        while x < hi.x {
            let p = Vec2::new(x, y);
            if cadaddy_geom::point_in_polygon(outline, p) {
                all += 1;
                on += usize::from(o.rects.iter().any(|[a, b]| p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y));
            }
            x += step;
        }
        y += step;
    }
    if all == 0 { 0.0 } else { on as f64 / all as f64 }
}

/// [`build`] with per-level progress events and a deadline (Q6029 MUST 2/3), the traced rooms'
/// ceilings the walls built to the ceiling stop at, and the traced rooms (outdoor ones not) the
/// floors are under.
pub(crate) fn build_with_progress(
    s: &mut Session,
    g: &WallGen,
    deadline: &web_time::Instant,
    ceilings: &[RoomCeiling],
    rooms: &[RoomFloor],
) -> Result<Value> {
    BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scene = cadaddy_walk3d::derive(s.doc()?, &g.rules);
    let upf = if scene.units_per_foot.is_finite() && scene.units_per_foot > 0.0 { scene.units_per_foot } else { 12.0 };
    let gs = groups(&scene);
    // Walls from the plan's face pairs, level by level (levels drawn on this sheet).
    let build_start = web_time::Instant::now();
    let mut notes = Vec::new();
    let mut planned: Vec<(usize, PlanLevel)> = Vec::new();
    let total_levels = g.rules.levels.iter().filter(|l| l.sheet.is_none()).count();
    let mut levels_done = 0usize;
    let mut total_walls = 0usize;
    let mut budget_exceeded = false;
    // The spaces open to the storey under them, on each level above the lowest (Q6322).
    let lowest = g.rules.levels.iter().filter(|l| l.sheet.is_none()).map(|l| l.elevation_ft).fold(f64::INFINITY, f64::min);
    let mut open_below: HashMap<usize, (Vec<Vec2>, Vec<(Vec2, Vec2)>)> = HashMap::new();
    for (i, level) in g.rules.levels.iter().enumerate() {
        if level.sheet.is_some() {
            continue;
        }
        let Some(si) = scene.levels.iter().position(|l| l.name == level.name) else { continue };
        // A roof plan's lines are its edge, parapet and curbs, never a storey's walls: the
        // exterior build reads the roof off it.
        if roof_level(&g.rules.levels, &level.name) {
            continue;
        }
        // Q6029 MUST 3: stop if the time budget is exceeded.
        if web_time::Instant::now() > *deadline {
            let secs = build_start.elapsed().as_secs();
            notes.push(format!(
                "Build stopped at level {}/{}: {} s exceeded the time budget. {} walls built so far.",
                levels_done, total_levels, secs, total_walls
            ));
            budget_exceeded = true;
            break;
        }
        // Q6029 MUST 2: per-level progress with ETA.
        let eta_s = if levels_done > 0 {
            let avg = build_start.elapsed().as_secs_f64() / levels_done as f64;
            let remaining = total_levels.saturating_sub(levels_done);
            Some((avg * remaining as f64).round() as u64)
        } else {
            None
        };
        s.event(
            "build.progress",
            json!({
                "step": key::LEVEL,
                key::LEVEL: level.name,
                "level_num": levels_done + 1,
                "total_levels": total_levels,
                "walls_so_far": total_walls,
                "eta_s": eta_s,
            }),
        );
        super::guided::progress_line(&format!(
            "  model.build: walls level {} ({}/{total_levels}) at {:.1} s",
            level.name,
            levels_done + 1,
            build_start.elapsed().as_secs_f64()
        ));
        let level_start = web_time::Instant::now();
        let pl = plan_level_with(s.doc()?, g, level, upf, &mut notes, ceilings);
        let level_ms = level_start.elapsed().as_millis();
        if !pl.walls.is_empty() {
            let walls = pl.walls.len();
            let openings = pl.leaves.len();
            total_walls += walls;
            if level.elevation_ft > lowest + 1e-6 {
                let open = open_below_labels(s.doc()?, level);
                if !open.is_empty() {
                    let edges = open_below_edges(s.doc()?, level, &pl, upf);
                    open_below.insert(si, (open, edges));
                }
            }
            if level_ms > 100 {
                notes.push(format!("{}: built {} walls, {} openings in {} ms.", level.name, walls, openings, level_ms));
            }
            planned.push((si, pl));
        } else if i == 0 && g.rules.levels.len() == 1 && scene.tris.is_empty() {
            notes.push("Nothing to build.".into());
        }
        levels_done += 1;
    }
    if total_levels > 1 {
        let plan_ms = build_start.elapsed().as_millis();
        if plan_ms > 200 {
            notes.push(format!("Planning {} levels took {} ms.", total_levels, plan_ms));
        }
    }
    // Each planned level's floor plate: inside its exterior walls' outside faces (an L plan's
    // slab is its L), else the walls' extents when they do not close round it.
    let mut plates: HashMap<usize, outline::Outline> = HashMap::new();
    for (si, pl) in &planned {
        let Some((lo, hi)) = pl.footprint() else { continue };
        let walls: Vec<(Vec2, Vec2, f64)> = pl.walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
        let level_name = scene.levels.get(*si).map_or("", |l| l.name.as_str());
        // Its rooms (each has floor under it) and window panes (no way into a space), Q6879.
        let level_rooms: Vec<Vec<Vec2>> = rooms.iter().filter(|r| r.level == level_name && !r.outdoor).map(|r| r.outline.clone()).collect();
        let panes: Vec<(Vec2, Vec2, f64)> =
            pl.leaves.iter().filter(|l| l.window).map(|l| l.frame.map_or((l.a, l.b, l.thickness), |(a, b)| (a, b, l.thickness))).collect();
        let (at, edges) = open_below.get(si).map_or((&[][..], &[][..]), |(at, edges)| (at.as_slice(), edges.as_slice()));
        // A flight going down from an upper floor is an opening in it; the lowest stands on its.
        let upper = scene.levels.get(*si).is_some_and(|l| l.elevation_ft > lowest + 1e-6);
        let flights: &[(Vec2, Vec2)] = if upper { &pl.treads } else { &[] };
        let open =
            outline::PlateHints { at, edges, rooms: &level_rooms, panes: &panes, flights, deck: cadaddy_walk3d::levels::is_mezzanine(level_name) };
        let (plate, tally) = outline::building_open(&walls, lo, hi, upf, &open);
        if let Some(level) = scene.levels.get(*si) {
            if tally.rooms_added > 0 {
                notes.push(format!(
                    "{}: its floor slab takes in {} space(s) ({} sq ft) with a room in them that its walls close round only across a gap wider than a door (an outside wall the plan's linework leaves open): every room has floor under it.",
                    level.name, tally.rooms_added, tally.rooms_sf
                ));
            }
            if tally.closed > 0 {
                notes.push(format!(
                    "{}: {} closed space(s) ({} sq ft) with no way in, no room in them and mostly the outside past their walls left out of the mezzanine's floor (its floor is its rooms and the spaces open to them: a low roof drawn beside it is none).",
                    level.name, tally.closed, tally.closed_sf
                ));
            }
            if tally.flights_sf > 0 {
                notes.push(format!(
                    "{}: {} sq ft of stair flights going down from it left out of its floor (the flight's opening).",
                    level.name, tally.flights_sf
                ));
            }
            if tally.trimmed_sf > 0 {
                notes.push(format!(
                    "{}: {} sq ft of strips narrower than 2' hung off the walls' outside faces trimmed off its floor slab.",
                    level.name, tally.trimmed_sf
                ));
            }
        }
        if tally.missed > 0
            && let Some(level) = scene.levels.get(*si)
        {
            notes.push(format!(
                "{}: {} space(s) labelled open to below could not be traced to an edge (no wall, guardrail or slab edge drawn round the label closes a room-sized space); the slab is kept there.",
                level.name, tally.missed
            ));
        }
        match plate {
            Some(o) => {
                if let Some(level) = scene.levels.get(*si) {
                    if tally.bridged {
                        notes.push(format!(
                            "{}: the walls close round the building only across a gap wider than a door (an entry or storefront with no wall drawn across it); its floor slab is traced round the walls across that gap, not their extents.",
                            level.name
                        ));
                    }
                    if tally.on_extents {
                        notes.push(format!(
                            "{}: the walls do not close round the building; its floor slab is their extents less {} space(s) labelled open to below.",
                            level.name, tally.carved
                        ));
                    } else if tally.carved > 0 {
                        notes.push(format!("{}: the floor slab leaves out {} space(s) labelled open to below.", level.name, tally.carved));
                    }
                }
                plates.insert(*si, o);
            }
            None => {
                if let Some(level) = scene.levels.get(*si) {
                    notes.push(format!("{}: the walls do not close round the building; its floor slab is their extents.", level.name));
                }
            }
        }
    }
    // Each level's floor as its documents build it (Q6408): a slab its notes' thickness, a framed
    // floor its topping and deck (the joists under it are their own pieces); the build's slab
    // only where nothing gives the floor, marked a default.
    let assemblies: HashMap<String, super::floorasm::Assembly> = {
        let d = s.doc()?;
        let trade_rules = g.spec.as_ref().map_or_else(super::tradeatoms::Rules::default, |sp| super::tradeatoms::Rules::of(d, sp));
        // A slab thickness other than the build's own is a person's (`slabThickness`): every
        // storey's. A plain WALLGEN (no spec) lays out no trades: its slab is every storey's.
        let given = g.slab_ft.is_finite() && (g.slab_ft - SLAB_FT).abs() > 1e-9;
        let cx = super::floorasm::Context {
            spec: g.spec.as_ref(),
            rules: &trade_rules,
            default_in: g.slab_ft.max(0.0) * 12.0,
            slab_everywhere: given || g.spec.is_none(),
        };
        super::floorasm::by_level(d, &g.rules.levels, &cx).into_iter().map(|a| (a.level.clone(), a)).collect()
    };
    let slab_of = |level: &str| assemblies.get(level).map_or(g.slab_ft.max(0.0) * upf, |a| a.thickness_in() / 12.0 * upf);
    for l in g.rules.levels.iter().filter(|l| l.sheet.is_none()) {
        if let Some(a) = assemblies.get(&l.name) {
            notes.push(format!("{}: its floor is {} ({}, {}).", a.level, a.describe(), cadaddy_walk3d::inches(a.thickness_in()), a.status().word()));
            notes.extend(a.notes.iter().map(|n| format!("{}: {n}.", a.level)));
        }
    }
    // A mezzanine in a storey (Q6322): built once, the storey's walls under its slab stop there.
    let bases = cadaddy_walk3d::level_bases(s.doc()?, &g.rules);
    fit_mezzanines(&mut planned, &plates, &scene, &bases, &slab_of, upf, &mut notes);
    // The scheduled window types no plan placed that an exterior elevation draws (Q6929).
    let level_names: Vec<String> = planned.iter().map(|(si, _)| scene.levels.get(*si).map_or_else(String::new, |l| l.name.clone())).collect();
    let from_elevations = place_from_elevations(g.spec.as_ref(), &mut planned, &level_names, upf, &mut notes);
    let d = s.doc_mut()?;
    let removed = remove_made(d);
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for part in [Part::Wall, Part::Floor, Part::Ceiling, Part::Glass, Part::Door] {
        let name = layer_of(part);
        if d.layer(name).is_none() {
            let color = match part {
                Part::Wall => cadaddy_doc::color::Color::Index(8),
                Part::Floor => cadaddy_doc::color::Color::Index(9),
                Part::Ceiling => cadaddy_doc::color::Color::Index(254),
                Part::Glass => cadaddy_doc::color::Color::Index(4),
                _ => cadaddy_doc::color::Color::Index(32),
            };
            d.layers.push(cadaddy_doc::Layer { name: name.into(), color, ..cadaddy_doc::Layer::default() });
        }
    }
    for (si, pl) in &planned {
        let Some(level) = scene.levels.get(*si) else { continue };
        for (part, m, source, extra, fit) in pl.meshes() {
            let mut xdata = tag(part, &level.name, source);
            xdata.extend(extra.into_iter().map(|value| RawTag { code: 1000, value }));
            if let Some(c) = fit {
                xdata = super::provenance::with_corrections(xdata, &[c]);
            }
            let common = Common { layer: layer_of(part).into(), xdata: xdata.into(), ..Common::default() };
            if d.add(&cadaddy_doc::Space::Model, common, EntityKind::Mesh(m)).is_ok() {
                *counts.entry(part_name(part)).or_insert(0) += 1;
            }
        }
    }
    for grp in gs.iter().take(MAX_OBJECTS) {
        // Levels built from the plan's pairs keep only Walk mode's floors and ceilings.
        if matches!(grp.part, Part::Wall | Part::Door | Part::Glass) && planned.iter().any(|(si, _)| *si == grp.level) {
            continue;
        }
        let Some(level) = scene.levels.get(grp.level) else { continue };
        if roof_level(&g.rules.levels, &level.name) {
            continue;
        }
        let base = level.base;
        let to_sheet = |p: [f32; 3]| Vec3::new(base.x + f64::from(p[0]) * upf, base.y + f64::from(p[1]) * upf, f64::from(p[2]) * upf);
        let Some(mut m) = mesh(&grp.tris, &to_sheet) else { continue };
        // Walk mode pads its floors and ceilings 2' past the walls (room to walk round); a level
        // built from its plan ends them at the walls' outside faces.
        if matches!(grp.part, Part::Floor | Part::Ceiling)
            && let Some((lo, hi)) = planned.iter().find(|(si, _)| *si == grp.level).and_then(|(_, pl)| pl.footprint())
        {
            for v in &mut m.vertices {
                v.x = v.x.clamp(lo.x, hi.x);
                v.y = v.y.clamp(lo.y, hi.y);
            }
        }
        let plate = plates.get(&grp.level).filter(|_| matches!(grp.part, Part::Floor | Part::Ceiling));
        let z = m.vertices.first().map_or(0.0, |v| v.z);
        let mut xdata = tag(grp.part, &level.name, grp.source);
        if grp.part == Part::Floor {
            let t = slab_of(&level.name);
            m = match plate {
                Some(o) => plate_slab(o, z, t),
                None => slab(&m, t),
            };
            if let Some(a) = assemblies.get(&level.name) {
                xdata.extend(a.tags().into_iter().map(|value| RawTag { code: 1000, value }));
            }
        } else if let Some(o) = plate {
            m = super::bspec::seamless(plate_faces(o, z, true));
        }
        if grp.part == Part::Ceiling {
            // A level's own ceiling: at the level's ceiling height, a default (Q6595).
            xdata.extend(super::ceilings::height_tags(
                level.ceiling_ft,
                cadaddy_doc::props::SourceKind::Default,
                "the level's ceiling height (no room or reflected ceiling plan height)",
            ));
        }
        let common = Common { layer: layer_of(grp.part).into(), xdata: xdata.into(), ..Common::default() };
        if d.add(&cadaddy_doc::Space::Model, common, EntityKind::Mesh(m)).is_ok() {
            *counts.entry(part_name(grp.part)).or_insert(0) += 1;
        }
    }
    // Each outdoor room's slab (a patio, a terrace, Q6879): an element of its own under the room
    // the plan draws and tags, at its storey's floor and its slab's thickness, never part of the
    // storey's floor inside the walls.
    for (si, pl) in &planned {
        let Some(level) = scene.levels.get(*si) else { continue };
        let t = slab_of(&level.name);
        let mut made = Vec::new();
        let mut leaked = Vec::new();
        // The storey's floor, square sheet units: an outdoor room traced bigger is a trace that got
        // out into the site, no patio.
        let floor_area = plates.get(si).map_or(0.0, |o| o.rects.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>());
        for r in rooms.iter().filter(|r| r.outdoor && r.level == level.name).take(MAX_OUTDOOR_SLABS) {
            if plates.get(si).is_some_and(|o| share_on_plate(o, &r.outline, upf) >= OUTDOOR_ON_FLOOR) {
                continue;
            }
            let area = cadaddy_geom::shoelace(&r.outline).abs();
            if !area.is_finite() || area > floor_area {
                leaked.push(r.name.clone());
                continue;
            }
            let Some(m) = super::bspec::prism(&r.outline, pl.z0 - t.max(0.0), pl.z0) else { continue };
            let inches = cadaddy_walk3d::inches(t / upf * 12.0);
            let name: String = r.name.replace(':', " -").chars().take(100).collect();
            let mut xdata = tag(Part::Floor, &level.name, Handle(0));
            xdata.extend(
                [
                    "floor:slab".to_string(),
                    format!("thick_in:{}", (t / upf * 12.0 * 1000.0).round() / 1000.0),
                    "thick_from:default".to_string(),
                    format!("{OUTDOOR_SLAB}:{name}"),
                ]
                .into_iter()
                .map(|value| RawTag { code: 1000, value }),
            );
            xdata.extend(super::provenance::tags(
                cadaddy_walk3d::Made::Derived,
                &format!("a slab of its own under the outdoor room {name} the plan draws and tags ({inches}: the storey's slab, no slab note of its own read)"),
            ));
            let common = Common { layer: layer_of(Part::Floor).into(), xdata: xdata.into(), ..Common::default() };
            if d.add(&cadaddy_doc::Space::Model, common, EntityKind::Mesh(m)).is_ok() {
                *counts.entry(part_name(Part::Floor)).or_insert(0) += 1;
                made.push(name);
            }
        }
        if !made.is_empty() {
            notes.push(format!(
                "{}: {} outdoor room(s) given a slab of their own, not the storey's floor: {}.",
                level.name,
                made.len(),
                made.join(", ")
            ));
        }
        if !leaked.is_empty() {
            notes.push(format!(
                "{}: {} outdoor room(s) traced bigger than the storey's floor (the trace got out into the site) given no slab: {}.",
                level.name,
                leaked.len(),
                leaked.join(", ")
            ));
        }
    }
    let c = |k: &str| counts.get(k).copied().unwrap_or(0);
    // Each planned level's window tags against its windows (Q6311).
    let window_tags: Vec<Value> = planned.iter().filter_map(|(si, pl)| scene.levels.get(*si).map(|l| pl.window_tally.to_json(&l.name))).collect();
    // Each level built from its plan: its walls and the doors and windows cut in them (a floor of
    // walls with almost no openings is read from a plan that draws none: see the guided job).
    let by_level: Vec<Value> = planned
        .iter()
        .filter_map(|(si, pl)| {
            let level = scene.levels.get(*si)?;
            let windows = pl.leaves.iter().filter(|l| l.window).count();
            Some(json!({key::LEVEL: level.name, "walls": pl.walls.len(), "doors": pl.leaves.len() - windows, "windows": windows}))
        })
        .collect();
    // The window types the schedule gives against the windows built (Q6911).
    let short: Vec<Value> = window_types_short(g.spec.as_ref(), &planned)
        .into_iter()
        .map(|(mark, built, scheduled)| json!({"mark": mark, "built": built, "scheduled": scheduled}))
        .collect();
    let mut r = json!({
        "walls": c("wall"), "doors": c("door"), "windows": c("window"), "floors": c("floor"), "ceilings": c("ceiling"),
        "levels": scene.levels.len(), "removed": removed, "notes": notes, "window_tags": window_tags, "openings_by_level": by_level,
        "window_types_short": short, "elevation_windows": from_elevations,
    });
    // Each level's doors built at door schedule tags with no opening drawn (Q6609).
    let schedule_doors: Vec<Value> = planned
        .iter()
        .filter_map(|(si, pl)| scene.levels.get(*si).filter(|_| !pl.door_tags.is_empty()).map(|l| pl.door_tags.to_json(&l.name)))
        .collect();
    if !schedule_doors.is_empty() {
        r["schedule_doors"] = Value::Array(schedule_doors);
    }
    let mut floor_assemblies: Vec<&super::floorasm::Assembly> = assemblies.values().collect();
    floor_assemblies.sort_by(|a, b| a.level.cmp(&b.level));
    r["floor_assemblies"] = Value::Array(floor_assemblies.iter().map(|a| a.to_json()).collect());
    if budget_exceeded {
        r["budget_exceeded"] = json!(true);
        r["levels_built"] = json!(levels_done);
    }
    Ok(r)
}

/// A storey before anything is built in it: its shell (the outline of the building its walls
/// stand round, rectangles in sheet units) and its corridors, stairs and elevator hoistways.
pub(crate) struct Storey {
    pub level: String,
    pub shell: Vec<[Vec2; 2]>,
    /// The lower-left corner of its closed loop of exterior walls, stray pieces outside it left
    /// out ([`outline::loop_corner`]): what the storeys are stacked by (Q6735).
    pub corner: Option<Vec2>,
    /// Its walls' extents (their faces'): a label outside them is outside the building.
    pub extents: [Vec2; 2],
    pub circulation: Vec<cadaddy_walk3d::Circulation>,
    /// The circulation labels of its plan not traced, and why.
    pub missed: Vec<String>,
}

/// Each storey's shell and circulation, before anything is built, its walls planned from the
/// plan as `model.build` plans them; the circulation traced from its labels on the plan
/// ([`circulation_label`]), and a hoistway or stair traced on one storey traced again where it
/// stands on the others (it runs through them: a storey whose plan doesn't label it still has
/// it). The roof, and a storey whose walls don't close round the building even across a side the
/// plan leaves open ([`open_side_shells`]), have none.
pub(crate) fn shells(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec) -> Vec<Storey> {
    use cadaddy_walk3d::CirculationKind;
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut notes = Vec::new();
    // Each storey: its walls, its shell and its circulation labels (kind, text, middle).
    let mut plans: Vec<(String, Vec<(Vec2, Vec2, f64)>, Vec<[Vec2; 2]>, Vec<(CirculationKind, String, Vec2)>)> = Vec::new();
    let mut corners: Vec<Option<Vec2>> = Vec::new();
    let mut extents: Vec<[Vec2; 2]> = Vec::new();
    for level in g.rules.levels.iter().filter(|l| l.sheet.is_none() && !roof_level(&g.rules.levels, &l.name)) {
        let pl = plan_level(d, &g, level, upf, &mut notes);
        let Some((lo, hi)) = pl.footprint() else { continue };
        let walls: Vec<(Vec2, Vec2, f64)> = pl.walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
        // Walls that close round the building only across a side the plan leaves open (Q6853: a
        // storefront or a patio side with no wall across it): the plate across it.
        let Some(o) = outline::building_whole(&walls, lo, hi, upf)
            .or_else(|| outline::open_side_plates(&walls, &shut_leaves(&pl), lo, hi, upf).into_iter().next())
        else {
            continue;
        };
        corners.push(outline::loop_corner(&walls, lo, hi, upf));
        extents.push([lo, hi]);
        plans.push((level.name.clone(), walls, o.rects, circulation_labels(d, level)));
    }
    let trace = |walls: &[(Vec2, Vec2, f64)], shell: &[[Vec2; 2]], labels: &[(CirculationKind, String, Vec2)]| {
        let seeds: Vec<(CirculationKind, Vec2)> = labels.iter().map(|(k, _, at)| (*k, *at)).collect();
        outline::spaces(walls, shell, upf, &seeds)
    };
    let first: Vec<Vec<std::result::Result<Vec<[Vec2; 2]>, String>>> =
        plans.iter().map(|(_, walls, shell, labels)| trace(walls, shell, labels)).collect();
    let shell_list: Vec<&[[Vec2; 2]]> = plans.iter().map(|p| p.2.as_slice()).collect();
    let found: Vec<Vec<(CirculationKind, String, Option<Vec<[Vec2; 2]>>)>> = plans
        .iter()
        .zip(&first)
        .map(|(p, traced)| p.3.iter().zip(traced).map(|((k, name, _), r)| (*k, name.clone(), r.clone().ok())).collect())
        .collect();
    let mut stacked = stacked_seeds(&shell_list, &found, upf);
    let mut out = Vec::new();
    for (b, (level, walls, shell, labels)) in plans.iter().enumerate() {
        let mut labels = labels.clone();
        let own = labels.len();
        labels.extend(stacked.get_mut(b).map(std::mem::take).unwrap_or_default());
        let traced = if labels.len() > own { trace(walls, shell, &labels) } else { first.get(b).cloned().unwrap_or_default() };
        let mut missed = Vec::new();
        let mut circulation = Vec::new();
        for (n, ((kind, name, at), rects)) in labels.into_iter().zip(traced).enumerate() {
            match rects {
                Ok(rects) => circulation.push(cadaddy_walk3d::Circulation {
                    kind,
                    level: level.clone(),
                    name,
                    at: [at.x, at.y],
                    rects: rects.iter().map(|[a, b]| [[a.x, a.y], [b.x, b.y]]).collect(),
                }),
                // Another storey's stair or hoistway this one already has (or can't hold): no news.
                Err(_) if n >= own => {}
                Err(why) => missed.push(format!("'{name}' at {:?}: {why}", [at.x.round(), at.y.round()])),
            }
        }
        let extents = extents.get(b).copied().unwrap_or([Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), Vec2::new(f64::INFINITY, f64::INFINITY)]);
        out.push(Storey { level: level.clone(), shell: shell.clone(), corner: corners.get(b).copied().flatten(), extents, circulation, missed });
    }
    out
}

/// A level's door and window leaves shut across their openings (their frames' ends; else a
/// door's leaf turned shut, a pane where it is): what closes a face the plan breaks for them.
fn shut_leaves(pl: &PlanLevel) -> Vec<(Vec2, Vec2, f64)> {
    pl.leaves
        .iter()
        .map(|l| {
            let (a, b) = l.frame.or_else(|| l.along.map(|u| (l.a, l.a + u * l.a.dist(l.b)))).unwrap_or((l.a, l.b));
            (a, b, l.thickness)
        })
        .collect()
}

/// The shells a level's walls close round across a side its plan leaves open, for when its own
/// shell ([`shells`]) holds too few of its rooms (Q6853: the walls close round the back of the
/// house, the storefront or patio side has no wall across it): its walls with the doors, windows
/// and storefront panes shut across their openings, then the outline its walls give round the
/// open side ([`outline::open_side_plates`]), the smallest first; each bigger than the one before.
pub(crate) fn open_side_shells(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, level: &str) -> Vec<Vec<[Vec2; 2]>> {
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let Some(lv) = g.rules.levels.iter().find(|l| l.sheet.is_none() && l.name.eq_ignore_ascii_case(level) && !roof_level(&g.rules.levels, &l.name))
    else {
        return Vec::new();
    };
    let pl = plan_level(d, &g, lv, upf, &mut Vec::new());
    let Some((lo, hi)) = pl.footprint() else { return Vec::new() };
    let walls: Vec<(Vec2, Vec2, f64)> = pl.walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
    outline::open_side_plates(&walls, &shut_leaves(&pl), lo, hi, upf).into_iter().map(|o| o.rects).collect()
}

/// A storey's floor to trace its rooms on ([`Floors`]): its walls planned as `model.build` plans
/// them, inside its shell, its circulation (`sp.circulation`) taken. None for the roof, a storey
/// whose walls don't close round the building, or one whose shell wasn't trusted: neither its
/// circulation traced nor its shell kept in the spec (`sp.shells`). A small building with no
/// corridor, stair or hoistway has a trusted shell and no circulation: its rooms are traced on
/// its floor too (Q6413), not round their tags on the plan's linework (dimension strings, leaders
/// and notes across it).
pub(crate) fn room_floors(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, level: &str) -> Option<Floors> {
    let traced = sp.circulation.iter().any(|c| c.level.eq_ignore_ascii_case(level));
    let trusted = sp.shells.iter().any(|(l, rects)| l.eq_ignore_ascii_case(level) && !rects.is_empty());
    if !traced && !trusted {
        return None;
    }
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let lv = g.rules.levels.iter().find(|l| l.sheet.is_none() && l.name.eq_ignore_ascii_case(level) && !roof_level(&g.rules.levels, &l.name))?;
    let pl = plan_level(d, &g, lv, upf, &mut Vec::new());
    let (lo, hi) = pl.footprint()?;
    let walls: Vec<(Vec2, Vec2, f64)> = pl.walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
    // Each door and window shut across its opening (its frame's ends; else a door's leaf turned
    // shut, a pane where it is): the outside comes in through none of them.
    let shut = shut_leaves(&pl);
    let shell = floor_shell(sp, level, &walls, &shut, lo, hi, upf)?;
    let taken: Vec<[Vec2; 2]> = sp
        .circulation
        .iter()
        .filter(|c| c.level.eq_ignore_ascii_case(level))
        .flat_map(|c| c.rects.iter().map(|[a, b]| [Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1])]))
        .collect();
    Floors::with_openings(&walls, &shell, upf, &taken, &shut)
}

/// The shell a level's rooms are traced in: the one the build trusted (`sp.shells`, the boxes
/// added for the other buildings of the set left out). Its walls' own plate
/// ([`outline::building_whole`]) unless that is none, or the trusted shell is bigger: then the
/// plate across the plan's open side nearest the trusted shell's area ([`open_side_shells`],
/// Q6853), so the rooms are traced in the shell the room share confirmed.
fn floor_shell(
    sp: &cadaddy_walk3d::BuildingSpec,
    level: &str,
    walls: &[(Vec2, Vec2, f64)],
    shut: &[(Vec2, Vec2, f64)],
    lo: Vec2,
    hi: Vec2,
    upf: f64,
) -> Option<Vec<[Vec2; 2]>> {
    let added: Vec<&[f64; 4]> = sp.buildings.added_shells.values().flatten().collect();
    let kept: f64 = sp
        .shells
        .iter()
        .filter(|(l, _)| l.eq_ignore_ascii_case(level))
        .flat_map(|(_, r)| r.iter())
        .filter(|r| !added.contains(r))
        .map(|r| ((r[2] - r[0]) * (r[3] - r[1])).abs())
        .filter(|a| a.is_finite())
        .sum();
    let own = outline::building_whole(walls, lo, hi, upf);
    let own_area = own.as_ref().map_or(0.0, outline::Outline::area);
    // No shell trusted (its circulation traced alone), or its walls' own: their plate, as before.
    if kept <= 0.0 || (own.is_some() && kept <= own_area * OPEN_SIDE_KEPT) {
        return own.map(|o| o.rects);
    }
    let mut plates: Vec<outline::Outline> = own.into_iter().collect();
    plates.extend(outline::open_side_plates(walls, shut, lo, hi, upf));
    plates.into_iter().min_by(|a, b| (a.area() - kept).abs().total_cmp(&(b.area() - kept).abs())).map(|o| o.rects)
}

/// A trusted shell this many times its walls' own plate is one traced across the plan's open side
/// ([`floor_shell`]).
const OPEN_SIDE_KEPT: f64 = 1.03;

/// A level's walls as its plan reads them: centreline ends and thickness (sheet units). What a
/// wall tag on the plan types.
pub(crate) fn planned_walls(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, level: &str) -> Vec<(Vec2, Vec2, f64)> {
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let Some(lv) = g.rules.levels.iter().find(|l| l.sheet.is_none() && l.name.eq_ignore_ascii_case(level) && !roof_level(&g.rules.levels, &l.name))
    else {
        return Vec::new();
    };
    plan_level(d, &g, lv, upf, &mut Vec::new()).walls.iter().map(|w| (w.a, w.b, w.thickness)).collect()
}

/// Whether a wall of the level's plan (or one an earlier wall edit placed) is built on the line
/// `from` (plan units): what a wall edit taking a wall from there finds (Q6613).
pub(crate) fn wall_on_line(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, level: &str, from: [[f64; 2]; 2]) -> bool {
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let Some(lv) = g.rules.levels.iter().find(|l| l.sheet.is_none() && l.name.eq_ignore_ascii_case(level)) else { return false };
    let (a, b) = (Vec2::new(from[0][0], from[0][1]), Vec2::new(from[1][0], from[1][1]));
    plan_level(d, &g, lv, upf, &mut Vec::new()).walls.iter().any(|w| on_edit_line(w, a, b, upf))
}

/// What `model.build` makes of one storey's openings: the extents of its planned walls (none
/// when it has no walls) and the openings of its plan it built no door or window for, and why.
pub(crate) struct StoreyOpenings {
    pub level: String,
    pub footprint: Option<(Vec2, Vec2)>,
    pub skipped: Vec<Skipped>,
}

/// Each storey's openings as `model.build` plans them (the roof's plan has none).
pub(crate) fn opening_fates(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec) -> Vec<StoreyOpenings> {
    let g = WallGen { rules: sp.to_rules(), auto: false, slab_ft: 0.0, layers: None, spec: Some(sp.clone()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    g.rules
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && !roof_level(&g.rules.levels, &l.name))
        .map(|level| {
            let pl = plan_level(d, &g, level, upf, &mut Vec::new());
            StoreyOpenings { level: level.name.clone(), footprint: pl.footprint(), skipped: pl.skipped }
        })
        .collect()
}

/// How much two storeys' shells may differ in size (feet) and still be the same building, their
/// stairs and hoistways one above the other.
const STACK_TOL_FT: f64 = 2.0;

/// For each storey (its shell), where the hoistways and stairs traced on the others (`found`:
/// kind, name, floor) stand on its plan: their largest rectangle's middle moved by the shells'
/// corners. Only between storeys whose shells are the same size ([`STACK_TOL_FT`]).
fn stacked_seeds(
    shells: &[&[[Vec2; 2]]],
    found: &[Vec<(cadaddy_walk3d::CirculationKind, String, Option<Vec<[Vec2; 2]>>)>],
    upf: f64,
) -> Vec<Vec<(cadaddy_walk3d::CirculationKind, String, Vec2)>> {
    let corner = |shell: &[[Vec2; 2]]| {
        let lo = Vec2::new(shell.iter().map(|r| r[0].x).fold(f64::INFINITY, f64::min), shell.iter().map(|r| r[0].y).fold(f64::INFINITY, f64::min));
        let hi =
            Vec2::new(shell.iter().map(|r| r[1].x).fold(f64::NEG_INFINITY, f64::max), shell.iter().map(|r| r[1].y).fold(f64::NEG_INFINITY, f64::max));
        (lo, hi - lo)
    };
    let area = |r: &[Vec2; 2]| (r[1] - r[0]).x * (r[1] - r[0]).y;
    shells
        .iter()
        .enumerate()
        .map(|(b, shell_b)| {
            let (at_b, size_b) = corner(shell_b);
            let mut seeds = Vec::new();
            for (a, shell_a) in shells.iter().enumerate().filter(|(a, s)| *a != b && !s.is_empty()) {
                let (at_a, size_a) = corner(shell_a);
                if shell_b.is_empty()
                    || !matches!(
                        (size_a - size_b).len().partial_cmp(&(STACK_TOL_FT * upf)),
                        Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                    )
                {
                    continue;
                }
                for (kind, name, rects) in found.get(a).into_iter().flatten() {
                    if *kind == cadaddy_walk3d::CirculationKind::Corridor {
                        continue;
                    }
                    // Its largest rectangle's middle: on its floor whatever its shape.
                    let Some([lo, hi]) = rects.iter().flatten().max_by(|p, q| area(p).total_cmp(&area(q))) else { continue };
                    seeds.push((*kind, name.clone(), (*lo + *hi) * 0.5 - at_a + at_b));
                }
            }
            seeds
        })
        .collect()
}

/// Most circulation labels read on a level's plan.
const MAX_CIRCULATION_LABELS: usize = 200;

/// The circulation labels on a level's plan (inside its region): what each names, its text and
/// where it is set (its insertion point: a print's text box can be far bigger than its letters,
/// its middle in the next room).
fn circulation_labels(d: &Drawing, level: &cadaddy_walk3d::Level) -> Vec<(cadaddy_walk3d::CirculationKind, String, Vec2)> {
    let ents: Vec<&Arc<Entity>> =
        d.model.iter().filter(|e| made_as(e).is_none() && matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_))).collect();
    let mut out = Vec::new();
    for (_, text, at, _) in super::perceive::texts(&ents) {
        let Some(kind) = circulation_label(&text) else { continue };
        let on = level.region.is_none_or(|[x0, y0, x1, y1]| at.x >= x0.min(x1) && at.x <= x0.max(x1) && at.y >= y0.min(y1) && at.y <= y0.max(y1));
        if at.is_finite() && on {
            out.push((kind, text, at));
        }
        if out.len() >= MAX_CIRCULATION_LABELS {
            break;
        }
    }
    out
}

/// What a plan label names when it is a corridor's, a stair's or an elevator's: `CORRIDOR`,
/// `CORR.`, `HALL`, `HALLWAY`, `STAIR 01`, `STAIRS`, `STAIR #2`, `ELEV.`, `ELEVATOR 1` — the word
/// and at most a short mark. Not an elevation's `ELEV. 100'-0"` or a note about a stair.
pub(crate) fn circulation_label(text: &str) -> Option<cadaddy_walk3d::CirculationKind> {
    use cadaddy_walk3d::CirculationKind::{Corridor, Hoistway, Stair};
    let t = text.trim().to_ascii_uppercase();
    let mut words = t.split_whitespace();
    let head = words.next()?;
    let rest: Vec<&str> = words.collect();
    let mark = |m: &str| {
        let m = m.trim_start_matches('#');
        !m.is_empty() && m.len() <= 3 && m.chars().all(|c| c.is_ascii_alphanumeric())
    };
    if !(rest.is_empty() || (rest.len() == 1 && rest.iter().all(|m| mark(m)))) {
        return None;
    }
    let head = head.trim_end_matches('.');
    let kind = cadaddy_mepfix::wordrules::groups("rooms.space_kind_words").iter().find(|(_, words)| words.contains(&head)).map(|(kind, _)| *kind)?;
    match kind {
        "corridor" => Some(Corridor),
        "stair" => Some(Stair),
        "hoistway" => Some(Hoistway),
        _ => None,
    }
}

/// A mezzanine's wall repeating a wall of the storey it is in this much of its length is that wall.
const REPEAT_SHARE: f64 = 0.8;
/// How far off a storey's wall a mezzanine's repeat of it may be drawn, feet (registration).
const REPEAT_REACH_FT: f64 = 0.5;

/// Each mezzanine among the `planned` levels (Q6322), fitted into the storey it is in (the highest
/// storey under it): its walls that repeat the storey's walls running up past its floor (the
/// outside walls of a tall storey, drawn again on a mezzanine plan of the whole building) are left
/// to the storey, built once; and the storey's walls standing under the mezzanine's slab (its
/// `plates`, the open-to-below spaces left out) stop at the slab's underside. Plans are compared
/// in building coordinates (each level's `bases`).
fn fit_mezzanines(
    planned: &mut [(usize, PlanLevel)],
    plates: &HashMap<usize, outline::Outline>,
    scene: &Scene,
    bases: &[(String, Vec2)],
    slab: &dyn Fn(&str) -> f64,
    upf: f64,
    notes: &mut Vec<String>,
) {
    let info: Vec<(String, f64, Vec2)> = planned
        .iter()
        .map(|(si, _)| {
            let l = scene.levels.get(*si);
            let name = l.map(|l| l.name.clone()).unwrap_or_default();
            let base = bases.iter().find(|(n, _)| *n == name).map_or(Vec2::new(0.0, 0.0), |(_, b)| *b);
            (name, l.map_or(f64::NAN, |l| l.elevation_ft), base)
        })
        .collect();
    let mezzanine = |i: usize| info.get(i).is_some_and(|x| cadaddy_walk3d::levels::is_mezzanine(&x.0));
    for m in 0..planned.len() {
        let (Some((m_name, m_el, m_base)), true) = (info.get(m).cloned(), mezzanine(m)) else { continue };
        // The storey it is in: the highest one under it.
        let Some(st) = (0..planned.len())
            .filter(|&j| j != m && !mezzanine(j) && info.get(j).is_some_and(|x| x.1 < m_el))
            .max_by(|a, b| info.get(*a).map_or(f64::NAN, |x| x.1).total_cmp(&info.get(*b).map_or(f64::NAN, |x| x.1)))
        else {
            continue;
        };
        let Some((st_name, _, st_base)) = info.get(st).cloned() else { continue };
        let Some(z0) = planned.get(m).map(|(_, pl)| pl.z0) else { continue };
        // The storey's walls standing under the mezzanine's slab stop at its underside: wholly
        // under it (the wall's middle with its faces and a little more round it).
        let top = z0 - slab(&m_name);
        let plate = planned.get(m).and_then(|(si, _)| plates.get(si));
        // On a side two of its rectangles share is under it too (a plate of several).
        let under = |p: Vec2| plate.is_some_and(|o| o.rects.iter().any(|[a, b]| p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y));
        let caps: Vec<bool> = planned
            .get(st)
            .map(|(_, pl)| {
                pl.walls
                    .iter()
                    .map(|w| {
                        let mid = (w.a + w.b) * 0.5 - st_base + m_base;
                        let r = w.thickness / 2.0 + REPEAT_REACH_FT * upf;
                        let inside = [Vec2::new(r, 0.0), Vec2::new(-r, 0.0), Vec2::new(0.0, r), Vec2::new(0.0, -r)].iter().all(|d| under(mid + *d));
                        inside && w.top > top + 1e-6 && top > pl.z0
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The storey's walls in building coordinates (with their index among its walls) that run
        // up past the mezzanine's floor: not those stopping under its slab, which the
        // mezzanine's walls on them stand on (Q6451).
        let (tall_at, tall): (Vec<usize>, Vec<(Vec2, Vec2, f64)>) = planned
            .get(st)
            .map(|(_, pl)| {
                pl.walls
                    .iter()
                    .enumerate()
                    .filter(|(i, w)| w.top > z0 + 1e-6 && !caps.get(*i).copied().unwrap_or(false))
                    .map(|(i, w)| (i, (w.a - st_base, w.b - st_base, w.thickness)))
                    .unzip()
            })
            .unwrap_or_default();
        let mut gone: Vec<PlanWall> = Vec::new();
        if let Some((_, pl)) = planned.get_mut(m) {
            let (repeated, kept): (Vec<PlanWall>, Vec<PlanWall>) =
                std::mem::take(&mut pl.walls).into_iter().partition(|w| repeats(w.a - m_base, w.b - m_base, w.thickness, &tall, upf));
            pl.walls = kept;
            gone = repeated;
        }
        if !gone.is_empty() {
            notes.push(format!(
                "{m_name}: {} wall(s) the storey under it builds full height (the mezzanine plan draws them again) are built once, by {st_name}.",
                gone.len()
            ));
        }
        // What those walls carried, and any opening of the mezzanine standing in one of the
        // storey's full-height walls, goes to that wall (Q6451).
        rehost_mezzanine_openings(planned, (m, m_base, &m_name), (st, st_base, &st_name), (&tall_at, &tall), &gone, upf, notes);
        let mut capped = 0;
        if let Some((_, pl)) = planned.get_mut(st) {
            for (w, cap) in pl.walls.iter_mut().zip(&caps) {
                if *cap {
                    w.top = top;
                    capped += 1;
                }
            }
        }
        if capped > 0 {
            notes.push(format!("{st_name}: {capped} wall(s) under the {m_name} slab stop at its underside."));
        }
    }
}

/// A mezzanine's openings (its doors' leaves, its windows' panes) standing in walls of the
/// storey it is in that run up past its floor (`tall`: building coordinates, with each one's
/// index among the storey's walls), or left in walls of its own built once by the storey
/// (`gone`): each re-hosted in the storey's wall it stands in (cut there at the mezzanine's floor
/// and heights, on that wall's centreline), or left out with a note when no wall stands there to
/// hold it. Never an opening without a wall, or a pane buried in a solid wall (Q6451).
fn rehost_mezzanine_openings(
    planned: &mut [(usize, PlanLevel)],
    (m, m_base, m_name): (usize, Vec2, &str),
    (st, st_base, st_name): (usize, Vec2, &str),
    (tall_at, tall): (&[usize], &[(Vec2, Vec2, f64)]),
    gone: &[PlanWall],
    upf: f64,
    notes: &mut Vec<String>,
) {
    let Some((m_z0, m_sill, m_head, m_door_head)) = planned.get(m).map(|(_, pl)| (pl.z0, pl.sill, pl.head, pl.door_head)) else { return };
    let Some(st_z0) = planned.get(st).map(|(_, pl)| pl.z0) else { return };
    let in_building = |ws: &[PlanWall]| ws.iter().map(|w| (w.a - m_base, w.b - m_base, w.thickness)).collect::<Vec<_>>();
    let kept = planned.get(m).map(|(_, pl)| in_building(&pl.walls)).unwrap_or_default();
    let removed = in_building(gone);
    let Some(leaves) = planned.get_mut(m).map(|(_, pl)| std::mem::take(&mut pl.leaves)) else { return };
    let (mut stay, mut moved, mut dropped) = (Vec::new(), Vec::new(), 0usize);
    for l in leaves {
        // Where it stands in the wall (building coordinates): its frame's jambs, else a pane's
        // ends, a door leaf's hinge.
        let (p0, p1) = l.frame.unwrap_or(if l.window { (l.a, l.b) } else { (l.a, l.a) });
        let (p0, p1) = (p0 - m_base, p1 - m_base);
        // Beside a wall's end counts for its own walls (a gap between two of its pieces).
        let beside = p0.dist(p1) / 2.0 + REPEAT_REACH_FT * upf;
        if let Some((j, s0, s1, onto)) = wall_holding(p0, p1, tall, 0.0, upf) {
            let Some(&wi) = tall_at.get(j) else {
                stay.push(l);
                continue;
            };
            // Into the storey's plan, onto its wall's centreline.
            let shift = st_base - m_base + onto;
            let sill = if l.window { Some(l.sill.unwrap_or(m_sill)) } else { l.sill };
            let head = Some(l.head.unwrap_or(if l.window { m_head } else { m_door_head }));
            let lift = l.lift + m_z0 - st_z0;
            let cut = l.frame.map(|_| Cut { s0, s1, window: l.window, head, sill, lift });
            let thickness = tall.get(j).map_or(l.thickness, |t| t.2);
            let leaf = Leaf {
                a: l.a + shift,
                b: l.b + shift,
                pair: l.pair.map(|(a, b)| (a + shift, b + shift)),
                frame: l.frame.map(|(a, b)| (a + shift, b + shift)),
                thickness,
                sill,
                head,
                lift,
                ..l
            };
            moved.push((wi, cut, leaf));
        } else if wall_holding(p0, p1, &removed, beside, upf).is_some() && wall_holding(p0, p1, &kept, beside, upf).is_none() {
            dropped += 1;
        } else {
            stay.push(l);
        }
    }
    if let Some((_, pl)) = planned.get_mut(m) {
        pl.leaves = stay;
    }
    let n = moved.len();
    if let Some((_, pl)) = planned.get_mut(st) {
        for (wi, cut, leaf) in moved {
            if let (Some(c), Some(w)) = (cut, pl.walls.get_mut(wi)) {
                w.cuts.push(c);
            }
            pl.leaves.push(leaf);
        }
    }
    if n > 0 {
        notes.push(format!(
            "{m_name}: {n} opening(s) standing in walls {st_name} builds full height are re-hosted in those walls: cut there at the mezzanine's floor and heights."
        ));
    }
    if dropped > 0 {
        notes.push(format!(
            "{m_name}: {dropped} opening(s) in walls built once by {st_name} stand where {st_name} builds no wall: left out, no wall to hold them."
        ));
    }
}

/// The wall of `walls` (centreline ends, thickness) the opening `p0`–`p1` stands in: along its
/// line (within half its thickness and [`REPEAT_REACH_FT`]), its middle on the wall or within
/// `beside` of its ends. Its index, the opening's ends along it (clamped to it), and the move
/// that puts the opening on its centreline; the nearest when several hold it.
fn wall_holding(p0: Vec2, p1: Vec2, walls: &[(Vec2, Vec2, f64)], beside: f64, upf: f64) -> Option<(usize, f64, f64, Vec2)> {
    let span = p0.dist(p1);
    let mut best: Option<(f64, (usize, f64, f64, Vec2))> = None;
    for (i, (sa, sb, t)) in walls.iter().enumerate().take(MAX_OBJECTS) {
        let sl = sa.dist(*sb);
        if !(sl > 1e-9 && sl.is_finite() && p0.is_finite() && p1.is_finite()) {
            continue;
        }
        let su = (*sb - *sa) * (1.0 / sl);
        let n = su.perp();
        let off = |p: Vec2| (p - *sa).dot(n);
        let reach = t / 2.0 + REPEAT_REACH_FT * upf;
        if off(p0).abs() > reach || off(p1).abs() > reach || (span > 1e-9 && ((p1 - p0) * (1.0 / span)).cross(su).abs() > 0.05) {
            continue;
        }
        let (ta, tb) = ((p0 - *sa).dot(su), (p1 - *sa).dot(su));
        let mid = (ta + tb) / 2.0;
        if mid < -beside || mid > sl + beside {
            continue;
        }
        let d = off((p0 + p1) * 0.5);
        if best.as_ref().is_none_or(|(bd, _)| d.abs() < *bd) {
            best = Some((d.abs(), (i, ta.min(tb).max(0.0), ta.max(tb).min(sl), n * -d)));
        }
    }
    best.map(|(_, b)| b)
}

/// Whether a wall (centreline ends, thickness; building coordinates) repeats walls of `tall`: on
/// their line (within half the thicker one and [`REPEAT_REACH_FT`]), along [`REPEAT_SHARE`] of
/// its length.
fn repeats(a: Vec2, b: Vec2, t: f64, tall: &[(Vec2, Vec2, f64)], upf: f64) -> bool {
    let len = a.dist(b);
    if !(len > 1e-9 && len.is_finite()) {
        return false;
    }
    let u = (b - a) * (1.0 / len);
    let mut covered = 0.0;
    for (sa, sb, st) in tall.iter().take(MAX_OBJECTS) {
        let sl = sa.dist(*sb);
        if !(sl > 1e-9 && sl.is_finite()) {
            continue;
        }
        let su = (*sb - *sa) * (1.0 / sl);
        let off = |p: Vec2| (p - *sa).dot(su.perp()).abs();
        let reach = t.max(*st) / 2.0 + REPEAT_REACH_FT * upf;
        if u.cross(su).abs() > 0.05 || off(a) > reach || off(b) > reach {
            continue;
        }
        let (ta, tb) = ((a - *sa).dot(su), (b - *sa).dot(su));
        covered += (ta.max(tb).min(sl) - ta.min(tb).max(0.0)).max(0.0);
    }
    covered >= REPEAT_SHARE * len
}

/// Most open-to-below labels read on a level's plan.
const MAX_OPEN_BELOW_LABELS: usize = 64;

/// Where a level's plan (inside its region) labels a space open to the storey under it (rule data
/// `levels.open_below_words`, the whole label word for word): its insertion point.
pub(crate) fn open_below_labels(d: &Drawing, level: &cadaddy_walk3d::Level) -> Vec<Vec2> {
    let words = |t: &str| t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let list: Vec<String> = cadaddy_mepfix::wordrules::words("levels.open_below_words").iter().map(|w| words(w)).collect();
    let ents: Vec<&Arc<Entity>> =
        d.model.iter().filter(|e| made_as(e).is_none() && matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_))).collect();
    let mut out = Vec::new();
    for (_, text, at, _) in super::perceive::texts(&ents) {
        let on = level.region.is_none_or(|[x0, y0, x1, y1]| at.x >= x0.min(x1) && at.x <= x0.max(x1) && at.y >= y0.min(y1) && at.y <= y0.max(y1));
        if at.is_finite() && on && list.contains(&words(&text)) {
            out.push(at);
        }
        if out.len() >= MAX_OPEN_BELOW_LABELS {
            break;
        }
    }
    out
}

/// Most lines read off a level's plan as the edges of its spaces open to below.
const MAX_OPEN_BELOW_EDGES: usize = 200_000;
/// The shortest line taken for the edge of a space open to below, feet (a tick, an arrowhead, a
/// symbol's side is no slab edge; a gap this wide or a door's is closed tracing the space).
const OPEN_EDGE_MIN_FT: f64 = 2.0;
/// How near a wall's direction an edge line of a space open to below runs, radians' sine: a
/// guardrail or a slab edge runs along the building's walls; the cross a plan marks an opening
/// with runs corner to corner, across them.
const OPEN_EDGE_PARALLEL: f64 = 0.035;
/// How far from a line a dimension's figure is lettered over it, inches.
const DIMENSION_FIGURE_OFF_IN: f64 = 18.0;

/// The lines of a level's plan (inside its region, in its walls' extents) that may edge a space
/// labelled open to below (Q6397): a guardrail, a slab edge, a wall drawn as a single line, on
/// any layer, running along a wall's direction and [`OPEN_EDGE_MIN_FT`] or longer. A dimension
/// string (a line with a dimension's figure lettered along it) and its extension lines (crossing
/// it) are no edge.
fn open_below_edges(d: &Drawing, level: &cadaddy_walk3d::Level, pl: &PlanLevel, upf: f64) -> Vec<(Vec2, Vec2)> {
    let Some((lo, hi)) = pl.footprint() else { return Vec::new() };
    // The walls' directions (half a degree apart at most).
    let mut dirs: Vec<Vec2> = Vec::new();
    for w in &pl.walls {
        let len = w.a.dist(w.b);
        if !(len.is_finite() && len > 1e-9) {
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        if !dirs.iter().any(|v| v.cross(u).abs() < 0.008) && dirs.len() < 64 {
            dirs.push(u);
        }
    }
    let ents: Vec<&Arc<Entity>> = d
        .model
        .iter()
        .filter(|e| made_as(e).is_none())
        .filter(|e| match level.region {
            None => true,
            Some([x0, y0, x1, y1]) => {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                let c = b.center();
                !b.is_empty() && c.x >= x0.min(x1) && c.x <= x0.max(x1) && c.y >= y0.min(y1) && c.y <= y0.max(y1)
            }
        })
        .take(MAX_OBJECTS)
        .collect();
    let figures: Vec<Vec2> = ents
        .iter()
        .filter(|e| is_dimension_figure(e))
        .map(|e| cadaddy_doc::entity_bounds(d, e, 0))
        .filter(|b| !b.is_empty())
        .map(|b| b.center())
        .take(MAX_OPEN_BELOW_EDGES)
        .collect();
    let pad = OPEN_EDGE_MIN_FT * upf;
    let lines: Vec<(Vec2, Vec2)> = super::perceive::geometry::segments(&ents)
        .into_iter()
        .map(|sg| (sg.a, sg.b))
        .filter(|(a, b)| {
            let len = a.dist(*b);
            let u = (*b - *a) * (1.0 / len);
            len >= OPEN_EDGE_MIN_FT * upf
                && a.x.max(b.x) >= lo.x - pad
                && a.x.min(b.x) <= hi.x + pad
                && a.y.max(b.y) >= lo.y - pad
                && a.y.min(b.y) <= hi.y + pad
                && dirs.iter().any(|v| v.cross(u).abs() <= OPEN_EDGE_PARALLEL)
        })
        .take(MAX_OPEN_BELOW_EDGES)
        .collect();
    split_dimensions(lines, &figures, upf).1
}

/// The shortest run (its pieces joined) taken for the edge of a room outside the building, feet:
/// a table's or a planter's side, a tag's box or a leader is none.
const EXTERIOR_EDGE_MIN_FT: f64 = 4.0;
/// The widest break joined in one run of an exterior room's edge, feet: a dashed line's gaps, a
/// railing's posts.
const EXTERIOR_RUN_GAP_FT: f64 = 1.0;
/// How far off one line two pieces of a run may stand, inches (and off a grid line, a run on it).
const EXTERIOR_RUN_OFF_IN: f64 = 1.0;
/// How near a grid line's direction a run on it is, radians' sine.
const EXTERIOR_GRID_PARALLEL: f64 = 0.01;
/// The shortest piece of a line read for an exterior room's edge, inches (a dashed line's dash).
const EXTERIOR_PIECE_MIN_IN: f64 = 1.0;

/// The lines of a level's plan (inside its region and `lo`–`hi`) that may bound a room outside the
/// building (Q6855: a patio's slab edge, a railing, a fence, the dashed outline drawn round it), on
/// any layer: each straight run of collinear pieces joined (a dashed line's dashes, a rail between
/// its posts, [`EXTERIOR_RUN_GAP_FT`]), [`EXTERIOR_EDGE_MIN_FT`] or longer. No edge: text,
/// hatching, what a build made, the level's grid lines (and any run past the building's extents
/// `shell` at both ends: a reference line across the plan), the dimension strings and their
/// extension lines. With the level's region ([`outline::ExteriorEdges`]).
pub(crate) fn exterior_edges(d: &Drawing, sp: &cadaddy_walk3d::BuildingSpec, level: &str, lo: Vec2, hi: Vec2, shell: (Vec2, Vec2)) -> ExteriorEdges {
    let Some(lv) = sp.level(level) else { return ExteriorEdges::default() };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let grid: Vec<(Vec2, Vec2)> = super::grids::level_grid_lines(d, sp, level).into_iter().map(|(_, a, b)| (a, b)).collect();
    let drawn = exterior_runs(d, upf, (lo, hi), lv.region, &grid, shell);
    let region = lv.region.map(|[x0, y0, x1, y1]| (Vec2::new(x0.min(x1), y0.min(y1)), Vec2::new(x0.max(x1), y0.max(y1))));
    ExteriorEdges { drawn, region }
}

/// The edges another plan of a level draws round a room outside the building (Q6855: a partial
/// site or patio plan on a sheet of its own, where the level's plan draws none), read as
/// [`exterior_edges`] reads the level's plan, inside `lo`–`hi` of the sheet without its grid lines
/// `grid`, and shifted onto the level's plan by `t` (the sheets are drawn in building units). `upf`
/// and `shell` (the building's extents) are the level's plan's.
pub(crate) fn exterior_view_edges(
    d: &Drawing,
    upf: f64,
    (lo, hi): (Vec2, Vec2),
    t: Vec2,
    grid: &[(Vec2, Vec2)],
    shell: (Vec2, Vec2),
) -> Vec<(Vec2, Vec2)> {
    if !(upf.is_finite() && upf > 0.0 && t.x.is_finite() && t.y.is_finite()) {
        return Vec::new();
    }
    let shell_here = (shell.0 - t, shell.1 - t);
    exterior_runs(d, upf, (lo, hi), None, grid, shell_here).into_iter().map(|(a, b)| (a + t, b + t)).collect()
}

/// [`exterior_edges`]'s runs: the lines inside `lo`–`hi` (and `region`, by their middles) at `upf`
/// drawing units a foot, without the grid lines `grid`, the runs past `shell` at both ends, and the
/// dimension strings with their extension lines.
fn exterior_runs(
    d: &Drawing,
    upf: f64,
    (lo, hi): (Vec2, Vec2),
    region: Option<[f64; 4]>,
    grid: &[(Vec2, Vec2)],
    shell: (Vec2, Vec2),
) -> Vec<(Vec2, Vec2)> {
    let k = upf / 12.0;
    let in_box = |b: &cadaddy_geom::Bounds2| !b.is_empty() && b.max.x >= lo.x && b.min.x <= hi.x && b.max.y >= lo.y && b.min.y <= hi.y;
    let ents: Vec<&Arc<Entity>> = d
        .model
        .iter()
        .filter(|e| made_as(e).is_none() && super::rooms3d::room_of(&e.common).is_none())
        .filter(|e| {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            let c = b.center();
            in_box(&b) && region.is_none_or(|[x0, y0, x1, y1]| c.x >= x0.min(x1) && c.x <= x0.max(x1) && c.y >= y0.min(y1) && c.y <= y0.max(y1))
        })
        .take(MAX_OBJECTS)
        .collect();
    // Each dimension's figure: where, and the way its text runs (a figure letters the line it runs
    // along, not one it stands beside).
    let figures: Vec<(Vec2, f64)> = ents
        .iter()
        .filter(|e| is_dimension_figure(e))
        .filter_map(|e| {
            let rotation = match &e.kind {
                EntityKind::Text(t) => t.rotation,
                EntityKind::MText(t) => t.rotation,
                _ => return None,
            };
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (!b.is_empty() && rotation.is_finite()).then(|| (b.center(), rotation))
        })
        .take(MAX_OPEN_BELOW_EDGES)
        .collect();
    let pieces: Vec<(Vec2, Vec2)> = super::perceive::geometry::segments(&ents)
        .into_iter()
        .map(|sg| (sg.a, sg.b))
        .filter(|(a, b)| a.dist(*b) >= EXTERIOR_PIECE_MIN_IN * k)
        .take(MAX_OPEN_BELOW_EDGES)
        .collect();
    // Dimension strings piece by piece (their extension lines cross one near its end).
    let (dims, rest) = split_dimension_pieces(pieces, &figures, upf);
    let on_grid = |(a, b): &(Vec2, Vec2)| {
        let u = (*b - *a) * (1.0 / a.dist(*b));
        grid.iter().any(|(c, e)| {
            let len = c.dist(*e);
            len > 1e-9 && {
                let v = (*e - *c) * (1.0 / len);
                u.cross(v).abs() <= EXTERIOR_GRID_PARALLEL && v.cross(a.mid(*b) - *c).abs() <= EXTERIOR_RUN_OFF_IN * k
            }
        })
    };
    // Past the building's extents at both ends, along its own direction.
    let corners = [shell.0, Vec2::new(shell.1.x, shell.0.y), shell.1, Vec2::new(shell.0.x, shell.1.y)];
    let pad = DOOR_PAD_FT * upf;
    let across = |(a, b): &(Vec2, Vec2)| {
        let u = (*b - *a) * (1.0 / a.dist(*b));
        let (s0, s1) = corners.iter().map(|c| c.dot(u)).fold((f64::INFINITY, f64::NEG_INFINITY), |(x, y), s| (x.min(s), y.max(s)));
        let (t0, t1) = (a.dot(u).min(b.dot(u)), a.dot(u).max(b.dot(u)));
        t0 < s0 - pad && t1 > s1 + pad
    };
    let drawn: Vec<(Vec2, Vec2)> = collinear_runs(&rest, EXTERIOR_RUN_GAP_FT * upf, EXTERIOR_RUN_OFF_IN * k)
        .into_iter()
        .filter(|l| l.0.dist(l.1) >= EXTERIOR_EDGE_MIN_FT * upf && !on_grid(l) && !across(l))
        .collect();
    split_extension_lines(drawn, &dims, upf).0
}

/// How far past the building's extents a reference line runs at both ends to be one, feet.
const DOOR_PAD_FT: f64 = 2.0;
/// Most runs a level's lines are joined into.
const MAX_RUNS: usize = 200_000;

/// The lines (ends) joined into straight runs: pieces in one direction (half a degree) on one line
/// (`off` apart at most) whose breaks are no wider than `gap` (a dashed line's dashes, a rail
/// between its posts): each run's ends.
fn collinear_runs(lines: &[(Vec2, Vec2)], gap: f64, off: f64) -> Vec<(Vec2, Vec2)> {
    use std::f64::consts::PI;
    if !(off.is_finite() && off > 0.0 && gap.is_finite() && gap >= 0.0) {
        return Vec::new();
    }
    let mut lines_of: HashMap<(i64, i64), Vec<(f64, f64, f64)>> = HashMap::new();
    for (a, b) in lines.iter().take(MAX_RUNS) {
        let v = *b - *a;
        if !(v.len() > 1e-9 && v.len().is_finite()) {
            continue;
        }
        let bucket = ((v.y.atan2(v.x).rem_euclid(PI).to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let ang = (bucket as f64 / 2.0).to_radians();
        let u = Vec2::new(ang.cos(), ang.sin());
        let o = u.perp().dot(a.mid(*b));
        let (s0, s1) = (a.dot(u).min(b.dot(u)), a.dot(u).max(b.dot(u)));
        lines_of.entry((bucket, (o / off).round() as i64)).or_default().push((s0, s1, o));
    }
    let mut out = Vec::new();
    for ((bucket, _), mut pieces) in lines_of {
        let ang = (bucket as f64 / 2.0).to_radians();
        let u = Vec2::new(ang.cos(), ang.sin());
        pieces.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut run: Option<(f64, f64, f64)> = None;
        for (s0, s1, o) in pieces {
            run = match run {
                Some((r0, r1, ro)) if s0 <= r1 + gap => Some((r0, r1.max(s1), ro)),
                Some((r0, r1, ro)) => {
                    out.push((u * r0 + u.perp() * ro, u * r1 + u.perp() * ro));
                    Some((s0, s1, o))
                }
                None => Some((s0, s1, o)),
            };
        }
        if let Some((r0, r1, ro)) = run {
            out.push((u * r0 + u.perp() * ro, u * r1 + u.perp() * ro));
        }
    }
    out
}

/// How near a line's direction a dimension's figure runs to letter it, sine of the angle.
const FIGURE_PARALLEL: f64 = 0.1;

/// The pieces of lines that are dimension strings (a dimension's figure lettered over the piece,
/// within its span, its text running along it: `figures` are (where, rotation)) apart from the
/// rest: (dimension strings, the rest).
fn split_dimension_pieces(lines: Vec<(Vec2, Vec2)>, figures: &[(Vec2, f64)], upf: f64) -> (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) {
    let off = DIMENSION_FIGURE_OFF_IN * upf / 12.0;
    lines.into_iter().partition(|(a, b)| {
        let len = a.dist(*b);
        let u = (*b - *a) * (1.0 / len);
        figures.iter().any(|(f, rot)| {
            let along = (*f - *a).dot(u);
            along >= 0.0 && along <= len && u.cross(*f - *a).abs() <= off && u.cross(Vec2::new(rot.cos(), rot.sin())).abs() <= FIGURE_PARALLEL
        })
    })
}

/// `lines` apart from the extension lines of the dimension strings `dims` (a line across a string
/// near one of its ends, [`OPEN_EDGE_MIN_FT`], ending just past it): (the rest, the extension
/// lines).
fn split_extension_lines(lines: Vec<(Vec2, Vec2)>, dims: &[(Vec2, Vec2)], upf: f64) -> (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) {
    let reach = OPEN_EDGE_MIN_FT * upf;
    let slack = EXTERIOR_RUN_OFF_IN * upf / 12.0;
    lines.into_iter().partition(|(a, b)| {
        !dims.iter().any(|(c, e)| {
            let (u, v) = (*b - *a, *e - *c);
            let den = u.cross(v);
            if den.abs() <= 1e-9 * u.len() * v.len() {
                return false;
            }
            let t = (*c - *a).cross(v) / den;
            let s = (*c - *a).cross(u) / den;
            let at = *c + v * s;
            // (Meeting the string at its very end counts: its tick is on the extension line.)
            let (tt, ts) = (slack / u.len(), slack / v.len());
            (-tt..=1.0 + tt).contains(&t)
                && (-ts..=1.0 + ts).contains(&s)
                && (at.dist(*c) <= reach || at.dist(*e) <= reach)
                && (at.dist(*a) <= reach || at.dist(*b) <= reach)
        })
    })
}

/// The lines (ends) that are dimension strings (a dimension's figure lettered over the line,
/// within its span) apart from the rest, less the dimension strings' extension lines (across a
/// string near one of its ends, ending just past it): (dimension strings, the rest).
fn split_dimensions(lines: Vec<(Vec2, Vec2)>, figures: &[Vec2], upf: f64) -> (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) {
    let k = upf / 12.0;
    let off = DIMENSION_FIGURE_OFF_IN * k;
    let lettered = |(a, b): &(Vec2, Vec2)| {
        let len = a.dist(*b);
        let u = (*b - *a) * (1.0 / len);
        figures.iter().any(|f| {
            let along = (*f - *a).dot(u);
            along >= 0.0 && along <= len && u.cross(*f - *a).abs() <= off
        })
    };
    let (dims, rest): (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) = lines.into_iter().partition(|l| lettered(l));
    if dims.is_empty() {
        return (dims, rest);
    }
    // Its extension lines: across a dimension string near one of its ends, ending just past it.
    let reach = OPEN_EDGE_MIN_FT * upf;
    let crosses = |(a, b): &(Vec2, Vec2)| {
        dims.iter().any(|(c, e)| {
            let (u, v) = (*b - *a, *e - *c);
            let den = u.cross(v);
            if den.abs() <= 1e-9 * u.len() * v.len() {
                return false;
            }
            let t = (*c - *a).cross(v) / den;
            let s = (*c - *a).cross(u) / den;
            let at = *c + v * s;
            // An extension line runs a little past the string; a rail or a wall the string
            // measures to runs on.
            (0.0..=1.0).contains(&t)
                && (0.0..=1.0).contains(&s)
                && (at.dist(*c) <= reach || at.dist(*e) <= reach)
                && (at.dist(*a) <= reach || at.dist(*b) <= reach)
        })
    };
    let rest = rest.into_iter().filter(|l| !crosses(l)).collect();
    (dims, rest)
}

/// Whether `name` is the roof of a building with storeys under it (`Roof`, `MAIN ROOF`, `LOW
/// ROOF`): it holds the roof, its parapets and what stands on it, not walls, a floor or rooms. A
/// drawing of one level named so is still built as a storey.
pub(crate) fn roof_level(levels: &[cadaddy_walk3d::Level], name: &str) -> bool {
    levels.len() > 1 && cadaddy_walk3d::levels::canonical_level(name).is_some_and(|(_, k)| k == cadaddy_walk3d::levels::DatumKind::Roof)
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    if p.get("clear").and_then(Value::as_bool) == Some(true) {
        let n = remove_made(s.doc_mut()?);
        s.state_mut()?.wallgen = None;
        return Ok(json!({ "removed": n }));
    }
    let rules = rules_for(s, p)?;
    let slab_ft = match p.get("slabThickness") {
        None | Some(Value::Null) => s.state()?.wallgen.as_ref().map_or(SLAB_FT, |g| g.slab_ft),
        Some(v) => v
            .as_f64()
            .filter(|t| t.is_finite() && (0.0..=10.0).contains(t))
            .ok_or_else(|| bad("wallgen", "`slabThickness` must be from 0 to 10 feet"))?,
    };
    let auto = p.get("auto").and_then(Value::as_bool).unwrap_or(true);
    let layers = str_param(p, "layers").filter(|l| !l.trim().is_empty()).map(str::to_string);
    let g = WallGen { rules, auto, slab_ft, layers, spec: None };
    let r = build(s, &g)?;
    super::revise3d::record(s, &g);
    s.state_mut()?.wallgen = Some(g);
    s.echo(format!(
        "3D building: {} walls, {} doors, {} windows, {} floors, {} ceilings on {} level(s).",
        r["walls"], r["doors"], r["windows"], r["floors"], r["ceilings"], r["levels"]
    ));
    for n in r["notes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        s.echo(n.to_string());
    }
    Ok(r)
}

/// Whether `layer` holds plan objects the model is built from (the rules' layers, the spec's
/// roles other than ignored ones).
fn watched(g: &WallGen, layer: &str) -> bool {
    g.rules.layer(layer).is_some() || g.spec.as_ref().and_then(|sp| sp.role(layer)).is_some_and(|r| r.role != cadaddy_walk3d::Role::Ignore)
}

/// Whether a plan object (an object on the rules' layers that the build didn't make) differs
/// between `a` and `b`: added, removed, changed, or moved to or from a plan layer. Only the
/// objects that changed are looked at (shared chunks are skipped whole), so the cost follows the
/// edit, not the drawing's size.
fn plan_touched(a: &Drawing, b: &Drawing, g: &WallGen) -> Vec<Handle> {
    if a.model.unchanged_from(&b.model) {
        return Vec::new();
    }
    let (added, modified, erased) = a.model.changes(&b.model);
    let plan_obj = |e: &Entity| made_as(e).is_none() && watched(g, &e.common.layer);
    added
        .into_iter()
        .chain(modified)
        .chain(erased)
        .filter(|h| a.model.get(*h).is_some_and(|e| plan_obj(e)) || b.model.get(*h).is_some_and(|e| plan_obj(e)))
        .collect()
}

/// Whether object `h`, different between `before` (where a command started) and `now`, differs
/// only because a sheet change during the command (`moves`, [`crate::sheetstore::SheetMove`])
/// loaded it into memory or put it out (Q6570): put out as it was when the command started, or
/// loaded and unchanged since, or both. That is no edit of the plan.
fn sheet_moved(moves: &[crate::sheetstore::SheetMove], before: &Drawing, now: &Drawing, h: Handle) -> bool {
    let put_out = |b: &Arc<Entity>| moves.iter().any(|m| m.put_out(h, b));
    let loaded = |n: &Arc<Entity>| moves.iter().any(|m| m.loaded(h, n));
    match (before.model.get(h), now.model.get(h)) {
        (Some(b), None) => put_out(b),
        (None, Some(n)) => loaded(n),
        (Some(b), Some(n)) => put_out(b) && loaded(n),
        (None, None) => true,
    }
}

/// [`plan_touched`] between `a` and `b`, less what the active drawing's sheet changes during the
/// command only moved in or out of memory ([`sheet_moved`]).
fn plan_edited(st: &crate::DocState, a: &Drawing, b: &Drawing, g: &WallGen) -> Vec<Handle> {
    let mut touched = plan_touched(a, b, g);
    if !st.sheet_moves.is_empty() {
        touched.retain(|h| !sheet_moved(&st.sheet_moves, a, b, *h));
    }
    touched
}

/// Whether object `h` is the very same in `a` and `b` (or in neither).
fn same_object(a: &Drawing, b: &Drawing, h: Handle) -> bool {
    match (a.model.get(h), b.model.get(h)) {
        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

/// How long a person or agent must stop editing before a model the plan has moved past is built
/// again ([`Session::update_model_when_idle`] in the app's frame loop and the MCP server).
pub const IDLE_REBUILD: std::time::Duration = std::time::Duration::from_millis(1500);

/// Most drawing states remembered as behind their model.
const MAX_BEHIND: usize = 4096;

/// The drawing states (the drawing as one command left it, shared with undo) whose plan has
/// changed since the associative model was last built: an edit to the plan marks the model
/// behind instead of building it again on the spot (a large building takes minutes to build; 10
/// wall lines took 10 builds). The model is built again once, before the next command that reads
/// it, or when editing stops for [`IDLE_REBUILD`]. Undo and redo bring back states as they are,
/// so a state left behind is still known as one when undo returns to it.
#[derive(Clone, Debug, Default)]
pub struct Behind {
    /// Each state, with the build it is behind (the drawing that build left).
    states: Vec<(std::sync::Weak<Drawing>, Option<std::sync::Weak<Drawing>>)>,
    /// When the last command in a state behind the plan ran.
    last_edit: Option<web_time::Instant>,
}

fn same_state(w: &std::sync::Weak<Drawing>, d: &Arc<Drawing>) -> bool {
    std::ptr::eq(w.as_ptr(), Arc::as_ptr(d))
}

impl Behind {
    fn find(&self, d: &Arc<Drawing>) -> Option<&Option<std::sync::Weak<Drawing>>> {
        self.states.iter().find(|(w, _)| same_state(w, d)).map(|(_, b)| b)
    }
    fn holds(&self, d: &Arc<Drawing>) -> bool {
        self.find(d).is_some()
    }
    /// Whether `d` is a state behind and `built` (the last build's drawing) is newer than the
    /// build it is behind.
    fn rebuilt_since(&self, d: &Arc<Drawing>, built: Option<&Arc<Drawing>>) -> bool {
        match (self.find(d), built) {
            (Some(Some(was)), Some(b)) => !same_state(was, b),
            (Some(None), Some(_)) => true,
            _ => false,
        }
    }
    fn add(&mut self, d: &Arc<Drawing>, built: Option<&Arc<Drawing>>) {
        if self.holds(d) {
            return;
        }
        // States nothing holds any more (undo forgot them) can't come back.
        self.states.retain(|(w, _)| w.strong_count() > 0);
        if self.states.len() >= MAX_BEHIND {
            self.states.remove(0);
        }
        self.states.push((Arc::downgrade(d), built.map(Arc::downgrade)));
    }
    fn forget(&mut self, d: &Arc<Drawing>) {
        self.states.retain(|(w, _)| !same_state(w, d));
    }
    /// `to` is `from` with a change that is no edit of the model or its plan: behind as `from` is.
    fn carry(&mut self, from: &Arc<Drawing>, to: &Arc<Drawing>) {
        let Some(built) = self.find(from).cloned() else { return };
        let built = built.and_then(|w| w.upgrade());
        self.add(to, built.as_ref());
    }
    /// Whether `d` (a drawing state) is one the plan has moved past the model in.
    pub fn holds_doc(&self, d: &Arc<Drawing>) -> bool {
        self.holds(d)
    }
    /// How long since the last command in a state behind the plan (none yet: long ago).
    pub fn since_last_edit(&self) -> std::time::Duration {
        self.last_edit.map_or(std::time::Duration::MAX, |t| t.elapsed())
    }
}

/// `to` is drawing state `from` with a change that is no edit of the model or its plan (its
/// associative state written into it on saving): behind as `from` is, and from the same build.
pub(crate) fn carry_state(st: &mut crate::DocState, from: &Arc<Drawing>, to: &Arc<Drawing>) {
    st.model_behind.carry(from, to);
    super::revise3d::carry(st, from, to);
}

/// Drawing state `d` is behind its associative model's plan, with no build of this session it is
/// behind (a model opened with a plan changed since it was built).
pub(crate) fn mark_behind(st: &mut crate::DocState, d: &Arc<Drawing>) {
    st.model_behind.add(d, None);
    st.model_behind.last_edit = Some(web_time::Instant::now());
}

/// Whether the active drawing's associative model is behind its plan (built again before the
/// next command that reads it, [`update_model`]).
pub fn model_behind(s: &Session) -> bool {
    s.state().is_ok_and(|st| st.model_behind.holds(&st.doc))
}

/// After a command: when the drawing has an associative model and an object on its rules'
/// layers changed, the model is behind the plan: marked so (built again later, [`Behind`]).
/// `uid` (when known) is the drawing the command started in: one that left another drawing
/// current (`open`, a new drawing, a switch) edited no model, so nothing compares the drawing
/// before with this one (it took a whole opened model for added: a step "open" in its build
/// record and a second on a large model, Q6567); a build the command made is still recorded.
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    let switched = uid.is_some_and(|u| s.state().is_ok_and(|st| st.uid != u));
    if !switched {
        // First the copies a person made of generated elements, recorded as theirs (Q6620): what
        // follows takes them for no build's.
        super::overrides::after_command(s, before);
        behind_after_command(s, before);
    }
    // The outermost command is over: the sheet changes it made are forgotten (they hold the
    // objects they loaded).
    if s.journal.at_top() && s.running.is_none() && s.suspended.is_none() {
        for st in &mut s.docs {
            st.sheet_moves.clear();
        }
    }
    // Then the drawing state now follows the build it comes from (and a build this command
    // made takes the model as the command left it).
    super::revise3d::after_command(s, before, switched);
    // Last, the saved model's record (Q6403): the spec it is written into is no edit of the
    // model or its plan, so the state it makes is the one the command left, behind or built.
    let left = s.state().ok().map(|st| Arc::clone(&st.doc));
    super::buildrec::after_command(s, before, switched);
    if let Some(left) = left
        && let Ok(st) = s.state_mut()
        && !Arc::ptr_eq(&left, &st.doc)
    {
        let now = Arc::clone(&st.doc);
        st.model_behind.carry(&left, &now);
        super::revise3d::carry(st, &left, &now);
    }
}

fn behind_after_command(s: &mut Session, before: Option<&Arc<Drawing>>) {
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    let Some(g) = st.wallgen.as_ref().filter(|g| g.auto) else { return };
    if Arc::ptr_eq(before, &st.doc) {
        touch(s);
        return;
    }
    // The build this command made, else the one its starting state comes from (after an undo,
    // not the last build made).
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    if st.model_behind.rebuilt_since(before, built.map(|b| &b.0)) {
        // A drawing behind, and a build newer than the one it was behind (this command's:
        // `model.update`, `model.revise`, `model.build`; or one on another branch of the undo
        // history): current when that build's plan objects are the plan's now.
        if built.is_some_and(|b| plan_edited(st, &b.0, &st.doc, g).is_empty()) {
            return;
        }
    } else if !st.model_behind.holds(before) {
        // Model space untouched (a command that drew on a sheet's paper space), or no plan
        // object changed: the model is as current as it was.
        let touched = plan_edited(st, before, &st.doc, g);
        if touched.is_empty() {
            return;
        }
        // Built during this command (a guided job builds as one of its steps) from the plan as
        // it is now: the model is current. (Only the plan objects this command changed are
        // compared with the build's: the rest of the drawing may have changed a lot since.)
        if built.is_some_and(|b| touched.iter().all(|h| same_object(&b.0, &st.doc, *h))) {
            return;
        }
    }
    // Otherwise a drawing behind stays behind whatever changed (no plan to compare).
    let built = built.map(|b| Arc::clone(&b.0));
    let Ok(st) = s.state_mut() else { return };
    let doc = Arc::clone(&st.doc);
    st.model_behind.add(&doc, built.as_ref());
    st.model_behind.last_edit = Some(web_time::Instant::now());
}

/// A command ran (undo and redo too): editing hasn't stopped, so an idle rebuild waits.
pub(crate) fn touch(s: &mut Session) {
    if let Ok(st) = s.state_mut()
        && st.model_behind.holds(&st.doc)
    {
        st.model_behind.last_edit = Some(web_time::Instant::now());
    }
}

/// Commands that run before a model behind its plan is built again: plain 2D drawing and editing,
/// layers, views, selection, undo and redo, the session's drawing list. They don't read the model,
/// so they don't wait for a build. Every other command (anything that reads, lists, counts,
/// checks, saves or plots the model) builds it first: a command missing here only waits for the
/// build, it never reads a model behind its plan.
pub(crate) fn runs_with_model_behind(id: &str) -> bool {
    const PLAIN: &[&str] = &[
        "line",
        "xline",
        "ray",
        "pline",
        "polyline",
        "lwpolyline",
        "circle",
        "arc",
        "ellipse",
        "rectang",
        "rectangle",
        "polygon",
        "donut",
        "spline",
        "point",
        "text",
        "mtext",
        "dtext",
        "leader",
        "mleader",
        "qleader",
        "hatch",
        "gradient",
        "boundary",
        "revcloud",
        "wipeout",
        "solid",
        "trace",
        "move",
        "copy",
        "rotate",
        "scale",
        "mirror",
        "offset",
        "trim",
        "extend",
        "fillet",
        "chamfer",
        "break",
        "join",
        "stretch",
        "lengthen",
        "explode",
        "erase",
        "delete",
        "oops",
        "align",
        "arrayrect",
        "arraypolar",
        "arraypath",
        "array",
        "properties.set",
        "chprop",
        "change",
        "matchprop",
        "draworder",
        "block",
        "insert",
        "attdef",
        "undo",
        "redo",
        "u",
        "mredo",
        "regen",
        "regenall",
        "redraw",
        "redrawall",
        "select",
        "pselect",
        "qselect",
        "id",
        "dist",
        "list",
        "area",
        "measuregeom",
        "cancel",
        "zoom",
        "pan",
        "view",
        "ddim",
        "dimstyle",
        "style",
        "ltscale",
        "units",
        "model.update",
        // The session's drawings: listing, switching and closing them read no model (the MCP
        // server lists them after every call).
        "document.list",
        "document.switch",
        "document.close",
        "document.closeall",
        "new",
        "qnew",
        "open",
        // A LISP routine: the commands it runs follow this list one by one; what it reads
        // itself (entget, ssget) is the drawing as it is.
        "lisp",
    ];
    // Builds that replace the model whole (building it first would be thrown away), and
    // `model.revise`, which compares the plan with the last build itself.
    const REBUILDS: &[&str] = &["model.build", "wallgen", "model.revise"];
    let id = id.to_ascii_lowercase();
    PLAIN.contains(&id.as_str())
        || REBUILDS.contains(&id.as_str())
        || ["layer.", "view.", "zoom.", "pan.", "dim", "select.", "selection.", "draw.", "osnap", "snap", "grid", "ortho", "polar"]
            .iter()
            .any(|p| id.starts_with(p))
}

/// Build the active drawing's associative model again when the plan has moved past it, keeping
/// the hand edits whose plan objects didn't change (the edits that conflict are echoed and kept
/// in the drawing's last revision, `model.revise {last: true}`). The rebuild joins the drawing
/// state it was made for: no undo step of its own (the plan edit's undo takes it back too).
/// True when it built.
pub fn update_model(s: &mut Session) -> bool {
    if s.model_updating {
        return false;
    }
    let Ok(st) = s.state() else { return false };
    if !st.model_behind.holds(&st.doc) {
        return false;
    }
    // The plan is the whole print set, whatever part of it is in memory (Q6570): a build from
    // the sheets in memory alone would drop the rest of the building. The set goes out of
    // memory again when the interface is idle; the state loaded is behind as the one before.
    if st.wallgen.as_ref().is_some_and(|g| g.auto) && s.has_parked_sheets() {
        match s.load_all_sheets() {
            Ok(_) => s.note_whole_set_load("model.update"),
            Err(e) => {
                s.echo(e.to_string());
                return false;
            }
        }
    }
    let Ok(st) = s.state() else { return false };
    if !st.model_behind.holds(&st.doc) {
        return false;
    }
    let behind = Arc::clone(&st.doc);
    let Some(g) = st.wallgen.clone().filter(|g| g.auto) else {
        if let Ok(st) = s.state_mut() {
            st.model_behind.forget(&behind);
        }
        return false;
    };
    // The plan of the build this state comes from: after an undo, not the last build's.
    let (old, rooms) = st.model_records.for_state(&behind).map_or_else(|| (Vec::new(), Some(Vec::new())), |r| r.plan_and_rooms());
    let how = super::revise3d::Revise { by_handle: true, tolerance: None, rebuild: true, auto: true };
    s.model_updating = true;
    let r = super::revise3d::revise(s, &g, old, rooms, &how);
    s.model_updating = false;
    if let Err(e) = &r {
        s.echo(e.to_string());
    }
    // Built (the drawing is a new state now), or nothing to build, or the build failed: either
    // way this state isn't built again before every command.
    if let Ok(st) = s.state_mut()
        && Arc::ptr_eq(&st.doc, &behind)
    {
        st.model_behind.forget(&behind);
    }
    r.is_ok_and(|v| v.get("rebuilt").and_then(Value::as_bool).unwrap_or(false))
}

/// `model.update`: build an associative model behind its plan now ([`update_model`]).
fn run_update(s: &mut Session, _p: &Value) -> Result<Value> {
    let behind = model_behind(s);
    let built = update_model(s);
    Ok(json!({ "behind": behind, "rebuilt": built }))
}

// ---------- walls from the plan's face pairs ----------

/// An opening cut in a wall: from `s0` to `s1` along its centreline.
#[derive(Clone, Debug)]
struct Cut {
    s0: f64,
    s1: f64,
    window: bool,
    /// A family's head and sill above the floor (sheet units); none = the level's.
    head: Option<f64>,
    sill: Option<f64>,
    /// How far above the wall's level the floor the opening serves stands (sheet units): 0 but
    /// for a mezzanine's opening cut into the storey's full-height wall (Q6451).
    lift: f64,
}

/// A wall from a face pair: centreline (sheet units), thickness, the openings cut in it.
#[derive(Clone, Debug)]
struct PlanWall {
    a: Vec2,
    b: Vec2,
    thickness: f64,
    /// Top of the wall (sheet units).
    top: f64,
    source: Handle,
    cuts: Vec<Cut>,
    /// Boxes across the gaps after it (headers, sills): centreline ends, bottom, top.
    extra: Vec<(Vec2, Vec2, f64, f64)>,
    /// Its wall type's name: from the spec's wall marks (the tags on the plans), else its layer's.
    wall_type: Option<String>,
    /// Its top is a number the spec gives (its mark's height, else its type's): no head rule
    /// moves it.
    fixed_top: bool,
    /// How its type's head rule set its top, and from what ceiling (the build tag `head:`).
    head: Option<String>,
    /// Why it stands where the plan draws no wall (an inferred wall's basis, its provenance);
    /// None for a wall the plan draws.
    basis: Option<&'static str>,
    /// The wall edit that put it here (Q6613): built to its ends as the edit gives them.
    edit: Option<Box<EditedWall>>,
    /// The pens its faces are drawn with (hundredths of a millimetre; 0: not read from a pair of
    /// lines): the face on the left of `a`→`b` first (Q6764).
    faces: [u16; 2],
    /// Its body set to its type's thickness where the drawn faces disagree with the legend
    /// (Q6764): the design value kept beside the built one.
    fit: Option<Box<ThicknessFit>>,
}

/// A wall built to its type's thickness, not the thickness its drawn lines give (Q6764): the
/// drawn thickness (sheet units) and why.
#[derive(Clone, Debug, PartialEq)]
struct ThicknessFit {
    drawn: f64,
    reason: String,
}

/// What a wall edit's wall carries: the edit's id, its basis (its provenance), and where the
/// plan built the wall it moved (the design's place, kept beside the corrected one).
#[derive(Clone, Debug, PartialEq)]
struct EditedWall {
    id: String,
    basis: String,
    design: Option<(Vec2, Vec2)>,
}

/// A built wall's tag: the wall edit that put it there (`edit:WE-1`).
pub(crate) const EDIT_TAG: &str = "edit:";
/// A moved wall's tag: where the plan built it (`edited_from:x0,y0,x1,y1`, plan units).
pub(crate) const EDITED_FROM_TAG: &str = "edited_from:";
/// A wall edit's line finds the wall built on it this close (inches across it).
const EDIT_MATCH_IN: f64 = 1.0;

/// A door leaf (hinge to its open end) or a window pane, with what it came from.
struct Leaf {
    a: Vec2,
    b: Vec2,
    window: bool,
    /// The wall's thickness (a pane sits in the middle of it).
    thickness: f64,
    source: Handle,
    head: Option<f64>,
    sill: Option<f64>,
    /// A door swing's closing direction: from the hinge `a` along the wall to where the leaf
    /// shuts. `None` for panes and leaves drawn in the wall.
    along: Option<Vec2>,
    /// The other leaf of a pair (a double door): one door, two leaves.
    pair: Option<(Vec2, Vec2)>,
    /// The opening it fills, its ends on the wall's centreline: framed (jambs, head, a window's
    /// sill). None when another leaf frames it.
    frame: Option<(Vec2, Vec2)>,
    /// A window's type mark (its tag's, or the typical window's it stands for), and why it is a
    /// window there ([`WindowBasis`]).
    mark: Option<String>,
    basis: Option<WindowBasis>,
    /// A door the door schedule tags where the plan draws no opening, built at its tag (Q6609):
    /// how it was placed, how it opens, its basis. Its `mark` is the schedule's.
    at_tag: Option<doortags::AtTag>,
    /// How far above its level's floor the floor it serves stands (sheet units): 0 but for a
    /// mezzanine's opening re-hosted in the storey's full-height wall (Q6451).
    lift: f64,
    /// A glazed opening built as a storefront assembly by its width (Q6904): the mullions the
    /// plan draws in it. `None` for a window (a storefront by its mark is told by its mark).
    storefront: Option<usize>,
}

/// How a window was found where it is (`found:` tag on the built element).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowBasis {
    /// A window tag marks the plan's opening (drawn).
    Tag,
    /// Glazing lines drawn across the opening (drawn).
    Glazing,
    /// Glazing lines drawn across an opening with no tag, the width of one of the set's
    /// scheduled window types: that type (drawn, its type derived, Q6711).
    GlazingType,
    /// Glazing lines drawn across an opening with no tag, of no scheduled type's width: its sill
    /// and head those most of the set's window types share (drawn, its heights derived, Q6711).
    GlazingTypeHeights,
    /// A window block or a scheduled opening's symbol (drawn).
    Symbol,
    /// The width of a window drawn or tagged elsewhere on the level, in an untagged opening
    /// (inferred: a typical window).
    Typical,
    /// A window tag by an outside wall drawn through, with no opening of its own: the tag's
    /// window cut there at its type's width (inferred position).
    TagOnWall,
    /// As [`Self::TagOnWall`], for a mark with no width of its own (no schedule row, no opening
    /// tagged): the width between the jambs the plan draws across the wall there (Q6369), the
    /// window standing between them (Q6450).
    TagJambs,
    /// As [`Self::TagJambs`] with no jambs drawn: the level's typical window width (inferred
    /// position and width, Q6369).
    TagTypicalWidth,
    /// A window tag at an open end of the plan (two walls ending at the outside, no wall drawn
    /// across them): the end wall built with the tag's window in it (inferred, Q6510).
    TagOpenEnd,
    /// A window tag by a wall the plan draws through with the window's opening drawn in it (its
    /// jambs across the wall): the tag's window centred in that opening, the one nearest the tag
    /// (drawn, Q6730), never at the tag.
    TagOpening,
    /// A scheduled window type no plan places, drawn on an exterior elevation (above the plan's
    /// cut): cut into the facade's wall where the elevation draws it, at its sill and head there
    /// (derived, Q6929).
    Elevation,
    /// A scheduled type no plan tags anywhere, set in the outside wall run as long as it is wide
    /// with no other opening in it (inferred from the schedule by width, Q6955).
    ScheduleWidth,
}

impl WindowBasis {
    fn as_str(self) -> &'static str {
        match self {
            Self::Tag => "tag",
            Self::Glazing => "glazing",
            Self::GlazingType => "glazing_type",
            Self::GlazingTypeHeights => "glazing_type_heights",
            Self::Symbol => "symbol",
            Self::Typical => "typical",
            Self::TagOnWall => "tag_on_wall",
            Self::TagJambs => "tag_jambs",
            Self::TagTypicalWidth => "tag_typical_width",
            Self::TagOpenEnd => "tag_open_end",
            Self::TagOpening => "tag_opening",
            Self::Elevation => "elevation",
            Self::ScheduleWidth => "schedule_width",
        }
    }

    /// Drawn on the plan (else inferred from the plan's other windows or its tag alone).
    pub(crate) fn drawn(self) -> bool {
        matches!(self, Self::Tag | Self::Glazing | Self::Symbol | Self::TagOpening)
    }

    /// Its provenance: drawn, derived (drawn glazing typed from the schedule) or inferred.
    fn made(self) -> cadaddy_walk3d::Made {
        match self {
            _ if self.drawn() => cadaddy_walk3d::Made::Drawn,
            Self::GlazingType | Self::GlazingTypeHeights | Self::Elevation => cadaddy_walk3d::Made::Derived,
            _ => cadaddy_walk3d::Made::Inferred,
        }
    }

    /// The basis of an inferred window (its provenance).
    fn why(self) -> &'static str {
        match self {
            Self::Typical => {
                "a typical window: the level's plan tags or glazes a window of this opening's width, this opening has no tag or glazing of its own"
            }
            Self::TagOnWall => {
                "a window tag printed by an outside wall the plan draws through: the tag's window cut there at its type's width, centred at the tag (or slid along the wall to stand between its ends)"
            }
            Self::TagJambs => {
                "a window tag printed by an outside wall the plan draws through, its type with no width given (no schedule row, no opening of its own): the window cut there between the jambs the plan draws across the wall"
            }
            Self::TagTypicalWidth => {
                "a window tag printed by an outside wall the plan draws through, its type with no width given (no schedule row, no opening of its own, no jambs drawn): the window cut there at the level's typical window width; a window schedule or the elevations would give its own"
            }
            Self::TagOpenEnd => {
                "a window tag printed at an open end of the plan (a corridor's or a space's two walls ending at the outside, no wall drawn across them): the end wall built across where the first of them ends, the tag's window centred in it at its type's width (the opening's when that is narrower)"
            }
            Self::GlazingType => {
                "glazing drawn across the opening with no window tag: the window type the set schedules at the opening's width (the schedule's or its elevations'), its sill and head that type's; of several types scheduled at that width, the first no window of the level has yet (each scheduled type built once before any repeats: which opening is which type the plan doesn't say)"
            }
            Self::GlazingTypeHeights => {
                "glazing drawn across the opening with no window tag, no type scheduled at its width: its sill and head those most of the set's window types share (the schedule's or its elevations'), not the building's default"
            }
            Self::Elevation => {
                "from the elevation: a scheduled window type no plan places (above the plan's cut), drawn on an exterior elevation by its tag: cut into the outermost wall of that facade where the elevation draws it (its distance from the facade's end as seen from outside), at the sill and head the elevation draws, its width the schedule's"
            }
            Self::ScheduleWidth => storefront::rules().untagged_type_basis.as_str(),
            Self::Tag | Self::Glazing | Self::Symbol | Self::TagOpening => "",
        }
    }
}

/// Why no door or window was built for an opening of the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skip {
    /// A swing with no open wall where it shuts, or on a wall drawn solid through it: a
    /// fixture's, equipment's or furniture's arc, not a door.
    NotADoor,
    /// A door or window drawn where no wall was found within its frame depth: the wall it is
    /// drawn in is missing (a wall finding, not a dropped door).
    NoWall,
    /// The same opening as another door or window (drawn twice, or a double door's other leaf).
    Same,
}

/// An opening of the plan no door or window was built for, and why.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Skipped {
    pub source: Handle,
    pub kind: &'static str,
    pub at: Vec2,
    pub why: Skip,
}

/// One level built from its plan.
struct PlanLevel {
    walls: Vec<PlanWall>,
    leaves: Vec<Leaf>,
    /// The plan's openings no door or window was built for.
    skipped: Vec<Skipped>,
    /// Floor, wall top, door head, window sill and head (sheet units).
    z0: f64,
    top: f64,
    door_head: f64,
    sill: f64,
    head: f64,
    /// Drawing units per inch.
    k: f64,
    /// The level's window tags against the windows built (Q6311).
    window_tally: WindowTally,
    /// The doors built at door schedule tags where the plan draws no opening (Q6609).
    door_tags: doortags::DoorTagReport,
    /// What sets each window's frame: its depth and the plane it stands at (Q6828).
    frames: Arc<winframe::Frames>,
    /// The tread lines of the stair flights the plan draws (Q6879): no floor over a flight
    /// going down from an upper floor.
    treads: Vec<(Vec2, Vec2)>,
    /// The window marks whose tags reach this plan only through registrations the build made
    /// itself (typing what the plan draws by them) and which got no window here, though the same
    /// registration stored builds them (Q6955): [`plan_level_with`] plans the level once more
    /// with them as the plan's own tags.
    promotable: Vec<String>,
}

/// A box on the centreline `a`–`b`, `t` thick, from `z0` up to `z1`, added to `m`.
pub(crate) fn add_box(m: &mut Mesh, a: Vec2, b: Vec2, t: f64, z0: f64, z1: f64) {
    let len = a.dist(b);
    if !(len > 1e-9 && t > 1e-9 && z1 > z0) {
        return;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp() * (t / 2.0);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for p in [a - n, b - n, b + n, a + n] {
        m.vertices.push(Vec3::new(p.x, p.y, z0));
    }
    for p in [a - n, b - n, b + n, a + n] {
        m.vertices.push(Vec3::new(p.x, p.y, z1));
    }
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
}

/// What a build makes (part name, mesh) of one wall `a`–`b`, `t` thick and `top` high off a floor
/// at 0, with one window cut in it: `cut` = (from, to) along it, then its sill and head.
#[cfg(test)]
pub(crate) fn wall_with_window(a: Vec2, b: Vec2, t: f64, top: f64, cut: (f64, f64, f64, f64)) -> Vec<(&'static str, Mesh)> {
    let (s0, s1, sill, head) = cut;
    let len = a.dist(b).max(1e-12);
    let at = |s: f64| a + (b - a) * (s / len);
    let wall = PlanWall {
        a,
        b,
        thickness: t,
        top,
        source: Handle(1),
        cuts: vec![Cut { s0, s1, window: true, head: Some(head), sill: Some(sill), lift: 0.0 }],
        extra: Vec::new(),
        wall_type: None,
        fixed_top: false,
        head: None,
        basis: None,
        edit: None,
        faces: [0, 0],
        fit: None,
    };
    let leaf = Leaf {
        a: at(s0),
        b: at(s1),
        window: true,
        thickness: t,
        source: Handle(2),
        head: Some(head),
        sill: Some(sill),
        along: None,
        pair: None,
        frame: Some((at(s0), at(s1))),
        mark: None,
        basis: None,
        at_tag: None,
        lift: 0.0,
        storefront: None,
    };
    let pl = PlanLevel {
        walls: vec![wall],
        leaves: vec![leaf],
        skipped: Vec::new(),
        z0: 0.0,
        top,
        door_head: 80.0,
        sill: 36.0,
        head: 84.0,
        k: 1.0,
        window_tally: WindowTally::default(),
        door_tags: doortags::DoorTagReport::default(),
        frames: Arc::default(),
        treads: Vec::new(),
        promotable: Vec::new(),
    };
    pl.meshes().into_iter().map(|(p, m, ..)| (part_name(p), m)).collect()
}

pub(crate) fn empty_mesh() -> Mesh {
    Mesh { vertices: Vec::new(), faces: Vec::new(), kind: MeshKind::Polyface }
}

impl PlanLevel {
    /// The extents of the walls' faces (their outside faces), when it has walls.
    fn footprint(&self) -> Option<(Vec2, Vec2)> {
        let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
        for w in &self.walls {
            let len = w.a.dist(w.b);
            if !(len > 1e-9 && w.thickness.is_finite()) {
                continue;
            }
            let n = ((w.b - w.a) * (1.0 / len)).perp() * (w.thickness / 2.0);
            for p in [w.a - n, w.a + n, w.b - n, w.b + n] {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
        }
        (lo.x.is_finite() && lo.y.is_finite() && hi.x > lo.x && hi.y > lo.y).then_some((lo, hi))
    }

    /// The level's meshes: one per wall (its pieces, headers and sills, with its wall type), one
    /// per door leaf (with its swing and its frame's opening) and window pane (with its mark, why
    /// it is there, its sill and head): each with its extra tags, and a wall built to its type's
    /// thickness its drawn thickness as the design value (Q6764).
    fn meshes(&self) -> Vec<(Part, Mesh, Handle, Vec<String>, Option<cadaddy_walk3d::RunCorrection>)> {
        let mut out = Vec::new();
        for w in &self.walls {
            let len = w.a.dist(w.b);
            if len <= 1e-9 {
                continue;
            }
            let u = (w.b - w.a) * (1.0 / len);
            let at = |s: f64| w.a + u * s;
            let mut m = empty_mesh();
            let cuts: Vec<Cut> =
                w.cuts.iter().take(MAX_OBJECTS).map(|c| Cut { s0: c.s0.max(0.0), s1: c.s1.min(len), ..c.clone() }).filter(|c| c.s1 > c.s0).collect();
            // Along the wall from end to end, between every opening's ends: solid from the floor
            // to its top less the openings over that stretch (one, or openings stacked: a
            // storey's window under a mezzanine's in the same wall, Q6451); stretches with the
            // same openings over them are one.
            let mut stops: Vec<f64> = std::iter::once(0.0).chain(std::iter::once(len)).chain(cuts.iter().flat_map(|c| [c.s0, c.s1])).collect();
            stops.sort_by(f64::total_cmp);
            stops.dedup_by(|x, y| (*x - *y).abs() <= 1e-9);
            let holes_at = |mid: f64| {
                let mut h: Vec<(f64, f64)> =
                    cuts.iter().filter(|c| c.s0 < mid && c.s1 > mid).map(|c| self.opening(c.window, c.sill, c.head, c.lift)).collect();
                h.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
                h.dedup_by(|x, y| (x.0 - y.0).abs() <= 1e-9 && (x.1 - y.1).abs() <= 1e-9);
                h
            };
            let mut run: Option<(f64, f64, Vec<(f64, f64)>)> = None;
            for pair in stops.windows(2) {
                let &[p, q] = pair else { continue };
                if q - p <= 1e-9 {
                    continue;
                }
                let holes = holes_at((p + q) / 2.0);
                match &mut run {
                    Some((_, end, h)) if *h == holes => *end = q,
                    _ => {
                        if let Some((s0, s1, h)) = run.take() {
                            self.add_stretch(&mut m, at(s0), at(s1), w, &h);
                        }
                        run = Some((p, q, holes));
                    }
                }
            }
            if let Some((s0, s1, h)) = run {
                self.add_stretch(&mut m, at(s0), at(s1), w, &h);
            }
            for (a, b, lo, hi) in &w.extra {
                add_box(&mut m, *a, *b, w.thickness, *lo, *hi);
            }
            if !m.faces.is_empty() {
                let extra = w
                    .wall_type
                    .iter()
                    .map(|n| format!("type:{}", n.chars().take(250).collect::<String>()))
                    .chain(w.head.iter().map(|h| format!("{}{}", heads::HEAD_TAG, h.chars().take(240).collect::<String>())))
                    .chain(w.basis.into_iter().flat_map(|b| super::provenance::tags(made_of(b), b)).map(|t| t.value))
                    .chain(w.edit.iter().flat_map(|x| edited_tags(x)))
                    .collect();
                let fit = w.fit.as_ref().map(|f| cadaddy_walk3d::RunCorrection {
                    key: "thickness".into(),
                    design: format!("{:.3}", f.drawn / self.k.max(1e-9)),
                    corrected: format!("{:.3}", w.thickness / self.k.max(1e-9)),
                    reason: f.reason.clone(),
                    rule: TYPE_FIT_RULE.into(),
                });
                out.push((Part::Wall, m, w.source, extra, fit));
            }
        }
        for l in &self.leaves {
            let mut m = empty_mesh();
            let (lo, hi) = self.opening(l.window, l.sill, l.head, l.lift);
            let mut window_frame = None;
            if l.window {
                // A window's body is its frame at the plane it is installed in, not the wall's
                // depth (Q6828): the pane in the frame's middle.
                let (shift, depth, f) = self.window_set(l);
                add_box(&mut m, l.a + shift, l.b + shift, (0.5 * self.k).min(depth), lo, hi);
                if let Some((a, b)) = l.frame {
                    self.add_window_frame(&mut m, a + shift, b + shift, depth, lo, hi);
                }
                window_frame = Some(f);
            } else {
                for (a, b) in std::iter::once((l.a, l.b)).chain(l.pair) {
                    add_box(&mut m, a, b, LEAF_IN * self.k, lo, hi);
                }
                if let Some((a, b)) = l.frame {
                    // A door over a sill is framed round like a window (its sill member too).
                    self.add_frame(&mut m, a, b, l.thickness, lo, hi, lo > self.z0);
                }
            }
            // A single door's swing as drawn, for what must keep clear of it.
            let swing = l.along.filter(|_| !l.window && l.pair.is_none()).map(|along| {
                let shut = l.a + along * l.a.dist(l.b);
                format!("{SWING_TAG}{},{},{},{},{},{}", l.a.x, l.a.y, l.b.x, l.b.y, shut.x, shut.y)
            });
            let mut extra: Vec<String> = swing.into_iter().collect();
            // A door's opening: its frame's two jambs on the plan.
            if let Some((a, b)) = l.frame.filter(|(a, b)| !l.window && a.is_finite() && b.is_finite()) {
                extra.push(format!("{OPENING_TAG}{},{},{},{}", a.x, a.y, b.x, b.y));
            }
            if l.window {
                // A window's type mark and why it is there (its provenance), its sill and head
                // above the floor (sheet units).
                extra.extend(l.mark.iter().map(|m| format!("{MARK_TAG}{}", m.chars().take(40).collect::<String>())));
                if let Some(b) = l.basis {
                    extra.push(format!("{FOUND_TAG}{}", b.as_str()));
                    extra.extend(super::provenance::tags(b.made(), b.why()).into_iter().map(|t| t.value));
                }
                // A storefront assembly (by its width, its mark or its type's words, Q6904) and
                // the mullions the plan draws in it.
                if l.storefront.is_some() || self.frames.storefront(l.mark.as_deref()) || l.mark.as_deref().is_some_and(|m| storefront_mark(m, None))
                {
                    extra.push(format!("{ASSEMBLY_TAG}storefront"));
                    extra.extend(l.storefront.map(|m| format!("{MULLIONS_TAG}{m}")));
                }
                // Above the floor it serves (a mezzanine's, for one re-hosted in the storey's wall).
                extra.push(format!("{SILL_TAG}{}", lo - self.z0 - l.lift));
                extra.push(format!("{HEAD_TAG}{}", hi - self.z0 - l.lift));
                // Its frame: how deep, at what plane, what it is by the documents and why.
                if let Some(f) = &window_frame {
                    extra.push(format!("{FRAME_DEPTH_TAG}{}", f.depth_in));
                    extra.push(format!("{FRAME_PLANE_TAG}{}", f.plane.as_str()));
                    extra.push(format!("{FRAME_STATUS_TAG}{}", f.made.as_str()));
                    extra.push(format!("{FRAME_BASIS_TAG}{}", f.basis.chars().take(240).collect::<String>()));
                }
            } else if let Some(m) = l.mark.as_ref().filter(|_| l.at_tag.is_none()) {
                // A drawn door no tag names, given the door row no plan tags by its size (Q6874):
                // its mark, how it was found and its provenance (inferred: no tag ties them).
                extra.push(format!("{MARK_TAG}{m}"));
                extra.push(format!("{FOUND_TAG}{SCHEDULE_SIZE_FOUND}"));
                let why = format!("door schedule mark {m}: no plan tags it, and this is the one drawn door no tag names of its row's width");
                extra.extend(super::provenance::tags(cadaddy_walk3d::Made::Inferred, &why).into_iter().map(|t| t.value));
            } else if let Some(t) = &l.at_tag {
                // A door built at its schedule tag (Q6609): its mark, how it was placed and opens,
                // whether it closes onto a counter, its provenance, its sill and head.
                extra.extend(l.mark.iter().map(|m| format!("{MARK_TAG}{m}")));
                extra.push(format!("{FOUND_TAG}{}", t.placed.as_str()));
                extra.push(format!("{OPERATION_TAG}{}", t.operation));
                if t.counter {
                    extra.push(format!("{COUNTER_TAG}yes"));
                }
                extra.extend(super::provenance::tags(cadaddy_walk3d::Made::Inferred, &t.basis).into_iter().map(|t| t.value));
                extra.push(format!("{SILL_TAG}{}", lo - self.z0 - l.lift));
                extra.push(format!("{HEAD_TAG}{}", hi - self.z0 - l.lift));
            }
            // An approved product's depth over its detail's: the detail's kept as the design value.
            let fix = window_frame.as_ref().and_then(|f| {
                f.design.as_ref().map(|(d, why)| cadaddy_walk3d::RunCorrection {
                    key: "frame_depth".into(),
                    design: format!("{d:.3}"),
                    corrected: format!("{:.3}", f.depth_in),
                    reason: format!("the approved product's frame is {} deep; {why}", cadaddy_walk3d::inches(f.depth_in)),
                    rule: FRAME_RULE.into(),
                })
            });
            out.push((if l.window { Part::Glass } else { Part::Door }, m, l.source, extra, fix));
        }
        out
    }

    /// An opening's bottom and top (sheet units): a window from its sill to its head, a door from
    /// the floor (or its sill) to its head (each its family's, else the level's), on the floor it
    /// serves, `lift` above the level's.
    fn opening(&self, window: bool, sill: Option<f64>, head: Option<f64>, lift: f64) -> (f64, f64) {
        let floor = self.z0 + lift;
        if window {
            (floor + sill.unwrap_or(self.sill), floor + head.unwrap_or(self.head))
        } else {
            // A door from the floor, or from its sill (a counter shutter's counter top, Q6609).
            (floor + sill.unwrap_or(0.0), floor + head.unwrap_or(self.door_head))
        }
    }

    /// The wall `w` from `a` to `b` (on its centreline), solid from the floor to its top but for
    /// the `holes` over that stretch (bottoms and tops, sorted): the pieces between them.
    fn add_stretch(&self, m: &mut Mesh, a: Vec2, b: Vec2, w: &PlanWall, holes: &[(f64, f64)]) {
        let mut z = self.z0;
        for (lo, hi) in holes {
            add_box(m, a, b, w.thickness, z, lo.min(w.top));
            z = z.max(hi.min(w.top));
        }
        add_box(m, a, b, w.thickness, z, w.top);
    }

    /// The frame of the opening `a`–`b` (on the wall's centreline, wall `t` thick) from `lo` up
    /// to `hi`: two jambs and a head, a window's sill too, inside the opening, casings proud of
    /// both faces.
    #[allow(clippy::too_many_arguments)]
    fn add_frame(&self, m: &mut Mesh, a: Vec2, b: Vec2, t: f64, lo: f64, hi: f64, window: bool) {
        let len = a.dist(b);
        let w = FRAME_IN * self.k;
        if !(len > 2.0 * w && hi - lo > 2.0 * w && t.is_finite() && t > 0.0) {
            return;
        }
        let u = (b - a) * (1.0 / len);
        let depth = t + 2.0 * CASING_IN * self.k;
        add_box(m, a, a + u * w, depth, lo, hi);
        add_box(m, b - u * w, b, depth, lo, hi);
        add_box(m, a + u * w, b - u * w, depth, hi - w, hi);
        if window {
            add_box(m, a + u * w, b - u * w, depth, lo, lo + w);
        }
    }

    /// Where a window's frame stands across its wall (Q6828): how far its centre is off the
    /// wall's centreline (toward the outside), its depth (sheet units), and the frame as
    /// [`winframe::Frames::frame`] gives it, its plane the one built. Its outer face is on the
    /// plane: the sheathing's face (the wall type's layers outside it in from the outside face;
    /// none: the outside face), the outside or inside face, or the middle. A wall with walls
    /// beyond both faces, or neither, has no outside: the frame is centred and its basis says so.
    fn window_set(&self, l: &Leaf) -> (Vec2, f64, winframe::Frame) {
        let mut f = self.frames.frame_as(l.mark.as_deref(), l.storefront.is_some());
        let (a, b) = l.frame.unwrap_or((l.a, l.b));
        let len = a.dist(b);
        let t = l.thickness.max(0.0);
        let depth = (f.depth_in * self.k).min(t).max(0.0);
        if !(len > 1e-9 && t > 1e-9 && depth > 1e-9) {
            return (Vec2::new(0.0, 0.0), depth.max(0.5 * self.k).min(t.max(1e-9)), f);
        }
        let u = (b - a) * (1.0 / len);
        let (mid, nrm) = ((a + b) * 0.5, u.perp());
        let out = outside_of(mid, nrm, t, self.k, &self.walls);
        if out.is_none() && f.plane != winframe::Plane::Centre {
            f.plane = winframe::Plane::Centre;
            f.basis = format!("{}; centred: walls stand beyond both its wall's faces, or neither (no outside)", f.basis);
        }
        let host = self
            .walls
            .iter()
            .filter(|w| {
                let wl = w.a.dist(w.b);
                if wl <= 1e-9 {
                    return false;
                }
                let wu = (w.b - w.a) * (1.0 / wl);
                let s = wu.dot(mid - w.a);
                wu.cross(u).abs() < 0.01 && wu.perp().dot(mid - w.a).abs() <= w.thickness / 2.0 + TOUCH_IN * self.k && s >= -len && s <= wl + len
            })
            .min_by(|x, y| (x.thickness - t).abs().total_cmp(&(y.thickness - t).abs()));
        let room = t - depth;
        let inset = match f.plane {
            winframe::Plane::ExteriorFace => 0.0,
            winframe::Plane::InteriorFace => room,
            winframe::Plane::Centre => room / 2.0,
            winframe::Plane::Sheathing => {
                let at = self.frames.sheathing_in(host.and_then(|w| w.wall_type.as_deref())).map(|i| i * self.k);
                if at.is_none() {
                    f.basis = format!("{}; its wall type gives no layers: the fin at the wall's outside face", f.basis);
                }
                at.unwrap_or(0.0)
            }
        }
        .clamp(0.0, room.max(0.0));
        // From the centreline to the frame's middle, toward the outside.
        let off = t / 2.0 - inset - depth / 2.0;
        (out.unwrap_or(nrm) * off, depth, f)
    }

    /// A window's frame of the opening `a`–`b` (on the frame's own centre line, `depth` deep)
    /// from `lo` up to `hi`: two jambs, a head and a sill, no deeper than the frame (Q6828).
    fn add_window_frame(&self, m: &mut Mesh, a: Vec2, b: Vec2, depth: f64, lo: f64, hi: f64) {
        let len = a.dist(b);
        let w = FRAME_IN * self.k;
        if !(len > 2.0 * w && hi - lo > 2.0 * w && depth.is_finite() && depth > 0.0) {
            return;
        }
        let u = (b - a) * (1.0 / len);
        add_box(m, a, a + u * w, depth, lo, hi);
        add_box(m, b - u * w, b, depth, lo, hi);
        add_box(m, a + u * w, b - u * w, depth, hi - w, hi);
        add_box(m, a + u * w, b - u * w, depth, lo, lo + w);
    }
}

/// Two walls side by side are one when their bodies overlap across by more than this, inches: two
/// walls can't stand in each other (Q6583); touching, or a joint apart, they are two.
const BODY_OVERLAP_IN: f64 = 0.5;

/// Whether the wall `a` is the same wall as `b`: parallel, their bodies overlapping across (their
/// centrelines nearer than their half-thicknesses together, by over [`BODY_OVERLAP_IN`]; on the
/// same line within the thicker one's half at least), and along over half the shorter. Two
/// readings of one wall (its faces and a finish line, a stripe of linework read as several
/// walls) are one; two walls back to back, sharing a face, stay two. `k` drawing units an inch.
fn same_wall(a: &PlanWall, b: &PlanWall, k: f64) -> bool {
    let (la, lb) = (a.a.dist(a.b), b.a.dist(b.b));
    if la <= 1e-9 || lb <= 1e-9 {
        return false;
    }
    let (ua, ub) = ((a.b - a.a) * (1.0 / la), (b.b - b.a) * (1.0 / lb));
    if ua.cross(ub).abs() > 0.01 {
        return false;
    }
    let across = ua.perp().dot(b.a - a.a).abs();
    let overlap = (a.thickness + b.thickness) / 2.0 - BODY_OVERLAP_IN * k.max(0.0);
    if across > overlap.max(a.thickness.max(b.thickness) / 2.0) {
        return false;
    }
    let (s0, s1) = (ua.dot(b.a - a.a), ua.dot(b.b - a.a));
    let (lo, hi) = (s0.min(s1).max(0.0), s0.max(s1).min(la));
    hi - lo > 0.5 * la.min(lb)
}

/// A jamb is at least this long, inches: a shorter pair of faces is a jog in a face or a line's
/// end, no wall.
const JAMB_MIN_IN: f64 = 1.0;
/// The opening beside a jamb is at least and at most this wide, inches (a pass-through to a
/// pair of doors or a storefront bay).
const JAMB_OPENING_IN: (f64, f64) = (12.0, 192.0);
/// Short face pairs looked at for jambs, at most (hostile drawings).
const MAX_JAMB_PAIRS: usize = 20_000;

/// The pairs of `squat` (face pairs too short for a wall, [`pairs_and_squat`]) that are jambs
/// (Q6614): one end meets a crossing wall of `walls` (the end's corners on that wall's body or at its face,
/// the wall ahead of it) and the other end is an opening's side: a wall of the same thickness on
/// the pair's line beyond a gap [`JAMB_OPENING_IN`] wide that no wall crosses (another jamb
/// counts), or a drawn door swing's hinge or leaf end (`swings`) on its end line; and that end is
/// drawn closed by a line of `segs` across it from face to face. A pair inside a wall's
/// body is a reading of that wall; one overlapping a pair `set_aside` (read as a window's frame,
/// a symbol, casework) is part of that. Lone pairs, and pairs held at one end only, are left out: the
/// minimum length is for them. `k` is drawing units per inch. Returns indices into `squat`.
///
/// [`pairs_and_squat`]: super::perceive::geometry::pairs_and_squat
fn jamb_pairs(
    squat: &[super::perceive::geometry::Pair],
    segs: &[super::perceive::geometry::Seg],
    set_aside: &[(Vec2, Vec2, f64)],
    walls: &[PlanWall],
    swings: &[Vec2],
    k: f64,
) -> Vec<usize> {
    if !(k.is_finite() && k > 0.0) || squat.is_empty() || walls.is_empty() {
        return Vec::new();
    }
    let tol = k;
    let (open_min, open_max) = (JAMB_OPENING_IN.0 * k, JAMB_OPENING_IN.1 * k);
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    let near = WallGrid::build(walls, (2.0 * max_thick).max(2.0 * tol));
    let aside = WallGrid::of(set_aside.iter().map(|l| (l.0, l.1)), (2.0 * max_thick).max(2.0 * tol));
    // Each pair held by a crossing wall at one end: (pair, its other end, outward there).
    let mut held: Vec<(usize, Vec2, Vec2)> = Vec::new();
    for (i, p) in squat.iter().enumerate().take(MAX_JAMB_PAIRS) {
        let len = p.c0.dist(p.c1);
        if !(len > 1e-9 && p.thickness.is_finite() && p.c0.is_finite() && p.c1.is_finite()) {
            continue;
        }
        let u = (p.c1 - p.c0) * (1.0 / len);
        let mid = p.c0.mid(p.c1);
        if near.at(mid).iter().filter_map(|&j| walls.get(j)).any(|w| seg_dist(mid, w.a, w.b) < w.thickness / 2.0) {
            continue;
        }
        // Over a pair set aside as something else (a window's frame across its opening, a
        // symbol, a counter): part of that, no wall.
        let (s0, s1) = (u.dot(p.c0), u.dot(p.c1));
        let over = |l: &(Vec2, Vec2, f64)| {
            let ll = l.0.dist(l.1);
            if ll <= 1e-9 || ((l.1 - l.0) * (1.0 / ll)).cross(u).abs() > 0.02 || u.perp().dot(l.0 - p.c0).abs() > tol {
                return false;
            }
            let (l0, l1) = (u.dot(l.0).min(u.dot(l.1)), u.dot(l.0).max(u.dot(l.1)));
            l1.min(s1) - l0.max(s0) > tol
        };
        if aside.at(mid).iter().filter_map(|&j| set_aside.get(j)).any(over) {
            continue;
        }
        // A crossing wall at the end `e` (outward `out`): at least 30° across, the end's corners
        // on its body or at its face (at a tee its faces stop where the pair meets them, so its
        // pieces stop at the end's corners), the wall ahead.
        let crossing = |e: Vec2, out: Vec2| {
            near.at(e).iter().filter_map(|&j| walls.get(j)).any(|w| {
                let lw = w.a.dist(w.b);
                if lw <= 1e-9 {
                    return false;
                }
                let n = (w.b - w.a).perp() * (1.0 / lw);
                let s = n.dot(out);
                s.abs() >= 0.5 && seg_dist(e, w.a, w.b) <= (w.thickness + p.thickness) / 2.0 + tol && -n.dot(e - w.a) / s > -tol
            })
        };
        match (crossing(p.c0, u * -1.0), crossing(p.c1, u)) {
            (true, false) => held.push((i, p.c1, u)),
            (false, true) => held.push((i, p.c0, u * -1.0)),
            _ => {}
        }
    }
    // The lines an opening's other side may be: the walls, then the held pairs.
    let mut lines: Vec<(Vec2, Vec2, f64)> = walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
    lines.extend(held.iter().filter_map(|&(i, _, _)| squat.get(i)).map(|p| (p.c0, p.c1, p.thickness)));
    let far = WallGrid::of(lines.iter().map(|l| (l.0, l.1)), open_max);
    let lines_of_segs = WallGrid::of(segs.iter().map(|g| (g.a, g.b)), (2.0 * max_thick).max(2.0 * tol));
    let mut out = Vec::new();
    for &(i, e, o) in &held {
        let Some(p) = squat.get(i) else { continue };
        let half = p.thickness / 2.0;
        // The end at the opening is drawn closed: a line across it from face to face (the jamb
        // line, a frame's edge). Two stray parallel lines are no jamb.
        let capped = lines_of_segs.at(e).iter().filter_map(|&j| segs.get(j)).any(|g| {
            let (a, b) = (g.a - e, g.b - e);
            let (sa, sb) = (o.perp().dot(a), o.perp().dot(b));
            o.dot(a).abs() <= tol && o.dot(b).abs() <= tol && sa.min(sb) <= -half + tol && sa.max(sb) >= half - tol
        });
        if !capped {
            continue;
        }
        // A door's hinge or leaf end on the jamb's end line, within its thickness.
        let swing = swings.iter().any(|s| o.dot(*s - e).abs() <= 2.0 * k && o.perp().dot(*s - e).abs() <= half + tol);
        let beyond = || {
            let ids = far.at(e);
            // The nearest side across the gap: a line of the pair's thickness on its line.
            let side = ids
                .iter()
                .filter_map(|&j| lines.get(j))
                .filter(|l| {
                    let ll = l.0.dist(l.1);
                    ll > 1e-9
                        && ((l.1 - l.0) * (1.0 / ll)).cross(o).abs() < 0.02
                        && o.perp().dot(l.0 - e).abs() <= tol
                        && (l.2 - p.thickness).abs() <= tol
                })
                .map(|l| o.dot(l.0 - e).min(o.dot(l.1 - e)))
                .filter(|&g| g >= open_min && g <= open_max)
                .fold(f64::INFINITY, f64::min);
            if !side.is_finite() {
                return false;
            }
            // No wall crosses the gap before it (else the line beyond is another room's wall).
            !ids.iter().filter(|&&j| j < walls.len()).filter_map(|&j| lines.get(j)).any(|l| {
                let ll = l.0.dist(l.1);
                if ll <= 1e-9 {
                    return false;
                }
                let lu = (l.1 - l.0) * (1.0 / ll);
                let n = lu.perp();
                let s = n.dot(o);
                if s.abs() < 0.5 {
                    return false;
                }
                let t = -n.dot(e - l.0) / s;
                let at = lu.dot(e + o * t - l.0);
                t > tol && t < side - tol && at >= -l.2 / 2.0 && at <= ll + l.2 / 2.0
            })
        };
        if swing || beyond() {
            out.push(i);
        }
    }
    out
}

/// Two readings of one wall's layers lie face to face (sharing a line) along at least this share
/// of the shorter one.
const STACKED_SHARE: f64 = 0.8;
/// A reading beside a wall no thicker than this (and [`LAYER_SLACK_IN`]) is one of its layers (a
/// lining, a furring, sheathing drawn apart, a grab bar or a leaf against it), inches: a 2x4's
/// depth. A thicker one is a wall standing on its own (a 2x4 with one board, 4⅛", a plumbing wall
/// against an outside wall).
const LAYER_MAX_IN: f64 = 3.5;
/// How far a drawing's lines may be off the layer's thickness, inches.
const LAYER_SLACK_IN: f64 = 0.25;
/// Readings face to face make one wall up to this thick, inches (a wall's studs, sheathing and
/// veneer, or a lining or a furring on a block wall); past it they are two walls side by side.
const STACKED_MAX_IN: f64 = 24.0;
/// Passes over the walls joining layers, at most (a wall read with three layers takes two).
const STACKED_ROUNDS: usize = 8;

/// Joins the readings of one wall's layers (Q6713): a reading no thicker than a layer
/// ([`LAYER_MAX_IN`]) face to face with a wall (one line the face of both, on its two sides), or
/// one inside another (one reading taking a layer more), side by side along most of the shorter
/// one, is the wall drawn with its layers (a lining, a furring, sheathing drawn apart), not a
/// second wall. Over the same stretch they make one wall as thick as both; a shorter one against
/// a longer wall is a layer on part of it (a lining in one room) and goes into it, whatever layer
/// either is drawn on. Walls an edit gives stay as they are. Returns the readings joined into
/// another (centreline ends and thickness).
fn join_stacked_layers(walls: &mut Vec<PlanWall>, k: f64) -> Vec<(Vec2, Vec2, f64)> {
    let most = STACKED_MAX_IN * k;
    let tol = 0.75 * k;
    let mut joined: Vec<(Vec2, Vec2, f64)> = Vec::new();
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < STACKED_ROUNDS {
        changed = false;
        rounds += 1;
        let n = walls.len();
        let mut gone = vec![false; n];
        // Each reading looks only at the walls round its middle (a wall's body reaches it).
        let grid = WallGrid::build(walls, most.max(k));
        for j in 0..n {
            let near: Vec<usize> = walls.get(j).map(|w| grid.at(w.a.mid(w.b)).to_vec()).unwrap_or_default();
            for i in near {
                if i == j || gone.get(i).copied().unwrap_or(true) || gone.get(j).copied().unwrap_or(true) {
                    continue;
                }
                let (Some(wi), Some(wj)) = (walls.get(i), walls.get(j)) else { continue };
                let (li, lj) = (wi.a.dist(wi.b), wj.a.dist(wj.b));
                // `i` the longer (the first of two the same length).
                if lj > li || (lj == li && j < i) || li <= 1e-9 || lj <= 1e-9 {
                    continue;
                }
                if wi.edit.is_some() || wj.edit.is_some() {
                    continue;
                }
                let u = (wi.b - wi.a) * (1.0 / li);
                let uj = (wj.b - wj.a) * (1.0 / lj);
                if u.cross(uj).abs() > 0.02 {
                    continue;
                }
                // Across the wall (offsets to the right of `a`→`b`): `i` from `-ti/2` to `ti/2`,
                // `j` about `off`. Touching (face to face) or one inside the other (sharing a
                // face: one reading with a layer more than the other), as thick as one wall.
                let mid_j = (wj.a + wj.b) * 0.5;
                let off = (mid_j - wi.a).cross(u);
                let (lo, hi) = ((-wi.thickness / 2.0).min(off - wj.thickness / 2.0), (wi.thickness / 2.0).max(off + wj.thickness / 2.0));
                let gap = (off - wj.thickness / 2.0 - wi.thickness / 2.0).max(-wi.thickness / 2.0 - off - wj.thickness / 2.0);
                if gap > tol || hi - lo > most || !(hi - lo).is_finite() {
                    continue;
                }
                // Side by side, the other reading is a layer only when no thicker than a layer (a
                // wall back to back with another, a bath's wet wall against a demising wall, stays
                // a wall); one inside the other is one wall however thick.
                let inside = (off - wj.thickness / 2.0) >= -wi.thickness / 2.0 - tol && (off + wj.thickness / 2.0) <= wi.thickness / 2.0 + tol;
                if !inside && wj.thickness > (LAYER_MAX_IN + LAYER_SLACK_IN) * k {
                    continue;
                }
                let (s0, s1) = {
                    let (x, y) = ((wj.a - wi.a).dot(u), (wj.b - wi.a).dot(u));
                    (x.min(y), x.max(y))
                };
                let overlap = s1.min(li) - s0.max(0.0);
                if overlap < STACKED_SHARE * lj {
                    continue;
                }
                let reading = (wj.a, wj.b, wj.thickness);
                if overlap >= STACKED_SHARE * li {
                    // One wall over both: from the far face of one to the far face of the other,
                    // over both their lengths.
                    let centre = (lo + hi) / 2.0;
                    let normal = Vec2::new(-u.y, u.x);
                    let (t0, t1) = (s0.min(0.0), s1.max(li));
                    let base = wi.a + normal * (-centre);
                    let thickness = hi - lo;
                    if let Some(w) = walls.get_mut(i) {
                        // `cross(u)` above is (p - a) × u: positive to the right of a→b.
                        w.a = base + u * t0;
                        w.b = base + u * t1;
                        w.thickness = thickness;
                    }
                }
                if let Some(g) = gone.get_mut(j) {
                    *g = true;
                }
                joined.push(reading);
                changed = true;
            }
        }
        let mut it = gone.iter();
        walls.retain(|_| !it.next().copied().unwrap_or(false));
    }
    joined
}

/// Joins the walls that are pieces of one: on one centreline, of one thickness, type and height,
/// overlapping, touching or a joint apart (at most [`JOINT_MAX_IN`]). A wall drawn unit by unit
/// whose faces were found piece by piece is one wall between its corners and openings, so its
/// length, the walls counted and the finishes on it are the real wall's. Each keeps its first
/// piece's source and the direction it runs. A door's jamb ends a wall: two pieces meeting where a
/// drawn swing hangs or shuts (`jambs`: its hinges and leaf ends) stay apart, as the one between
/// is a header drawn across the opening. `k` is drawing units per inch. Returns how many pieces
/// were joined away.
///
/// [`JOINT_MAX_IN`]: super::perceive::geometry::JOINT_MAX_IN
fn join_wall_pieces(walls: &mut Vec<PlanWall>, jambs: &[Vec2], k: f64) -> usize {
    use std::f64::consts::PI;
    if !(k.is_finite() && k > 0.0) {
        return 0;
    }
    let (joint, line_tol, thick_tol) = (super::perceive::geometry::JOINT_MAX_IN * k, 0.5 * k, 0.25 * k);
    // The jambs by 2' cell.
    let cell = 24.0 * k;
    let at = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut jamb_cells: HashMap<(i64, i64), Vec<Vec2>> = HashMap::new();
    for &p in jambs.iter().filter(|p| p.is_finite()).take(MAX_OBJECTS) {
        jamb_cells.entry(at(p)).or_default().push(p);
    }
    // A jamb within `r` (under a cell) of `q`.
    let jamb_at = |q: Vec2, r: f64| {
        let (cx, cy) = at(q);
        (cx - 1..=cx + 1).any(|x| (cy - 1..=cy + 1).any(|y| jamb_cells.get(&(x, y)).is_some_and(|ps| ps.iter().any(|p| p.dist(q) <= r))))
    };
    // The walls by line: direction (half degrees), centreline and thickness; each wall's extent
    // along the line.
    let mut lines: HashMap<(i64, i64, i64), Vec<(f64, f64, usize)>> = HashMap::new();
    for (i, w) in walls.iter().enumerate() {
        let d = w.b - w.a;
        if !(d.len() > 1e-9 && w.thickness.is_finite() && w.thickness > 0.0) {
            continue;
        }
        let half_degrees = ((d.y.atan2(d.x).rem_euclid(PI).to_degrees() * 2.0).round() as i64).rem_euclid(360);
        let ang = (half_degrees as f64 / 2.0).to_radians();
        let u = Vec2::new(ang.cos(), ang.sin());
        let off = (u.perp().dot(w.a.mid(w.b)) / line_tol).round() as i64;
        let thick = (w.thickness / thick_tol).round() as i64;
        let (s0, s1) = (u.dot(w.a).min(u.dot(w.b)), u.dot(w.a).max(u.dot(w.b)));
        lines.entry((half_degrees, off, thick)).or_default().push((s0, s1, i));
    }
    let mut gone = vec![false; walls.len()];
    let mut joined = 0usize;
    // In a fixed order: which piece keeps the wall doesn't depend on the map's.
    let mut keys: Vec<(i64, i64, i64)> = lines.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let Some(line) = lines.get_mut(&key) else { continue };
        if line.len() < 2 {
            continue;
        }
        line.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        let ang = (key.0 as f64 / 2.0).to_radians();
        let u = Vec2::new(ang.cos(), ang.sin());
        // Each group: its pieces, and how far along the line it reaches.
        let mut groups: Vec<(Vec<usize>, f64, f64)> = Vec::new();
        for &(s0, s1, i) in line.iter() {
            let Some(w) = walls.get(i) else { continue };
            let fits = groups.last().is_some_and(|(g, _, end)| {
                s0 <= end + joint
                    && g.first().and_then(|&f| walls.get(f)).is_some_and(|f| {
                        // Where they meet, on the first piece's centreline.
                        let meet = f.a - u * u.dot(f.a) + u * (0.5 * (s0 + end.min(s1)));
                        f.wall_type == w.wall_type
                            && (f.top - w.top).abs() <= 1e-6 * f.top.abs().max(1.0)
                            && !jamb_at(meet, (w.thickness / 2.0 + 2.0 * k).min(cell))
                    })
            });
            match groups.last_mut() {
                Some((g, _, end)) if fits => {
                    g.push(i);
                    *end = end.max(s1);
                }
                _ => groups.push((vec![i], s0, s1)),
            }
        }
        for (g, start, end) in groups.into_iter().filter(|(g, _, _)| g.len() > 1) {
            let Some(&keep) = g.iter().min() else { continue };
            let Some(w) = walls.get_mut(keep) else { continue };
            // On the kept piece's centreline, running the way it ran.
            let c = w.a - u * u.dot(w.a);
            let (a, b) = (c + u * start, c + u * end);
            (w.a, w.b) = if u.dot(w.b - w.a) >= 0.0 { (a, b) } else { (b, a) };
            for i in g.into_iter().filter(|&i| i != keep) {
                if let Some(x) = gone.get_mut(i) {
                    *x = true;
                    joined += 1;
                }
            }
        }
    }
    let mut it = gone.iter();
    walls.retain(|_| !it.next().copied().unwrap_or(false));
    joined
}
use crate::cmd::helpers::seg_dist;

/// A stretch of a door's gap beside its door shorter than this (inches) is left as it is (the
/// frame and the gap's jamb a hair apart).
const DOOR_GAP_FILL_MIN_IN: f64 = 0.5;

/// The stretches of the span `s0`–`s1` (along a gap) outside every door frame `frames` (from–to
/// along the gap) that overlaps it, each longer than `min`. None when no frame overlaps the span:
/// a gap with no door frame in it keeps its opening.
fn beside_frames(s0: f64, s1: f64, frames: &[(f64, f64)], min: f64) -> Vec<(f64, f64)> {
    let mut inside: Vec<(f64, f64)> =
        frames.iter().map(|&(f0, f1)| (f0.max(s0), f1.min(s1))).filter(|(f0, f1)| f1 > f0 && f0.is_finite() && f1.is_finite()).collect();
    if inside.is_empty() {
        return Vec::new();
    }
    inside.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut from = s0;
    for (f0, f1) in inside {
        if f0 - from > min {
            out.push((from, f0));
        }
        from = from.max(f1);
    }
    if s1 - from > min {
        out.push((from, s1));
    }
    out
}

/// Whether the box `e0`–`e1` (along a wall `t` thick) stands in a window's span: its middle on
/// the window's line (through `mid`, along `u`) within `half` of the window's middle, and the box
/// running along that line (a perpendicular wall's box at the corner is that wall's).
fn in_window_span(e0: Vec2, e1: Vec2, mid: Vec2, u: Vec2, half: f64, t: f64) -> bool {
    let m = (e0 + e1) * 0.5 - mid;
    let len = e0.dist(e1);
    let along = len <= 1e-9 || u.cross((e1 - e0) * (1.0 / len)).abs() <= DOOR_ALONG_SIN;
    along && u.perp().dot(m).abs() <= t / 2.0 && u.dot(m).abs() < half
}

/// Whether the door `l` stands along the line through `g0` in the direction `u` (a wall's `t`
/// thick): its frame on that line (else its closing direction along it). A door with neither
/// (a pair's other leaf) is taken as along it.
fn door_along(l: &Leaf, g0: Vec2, u: Vec2, t: f64) -> bool {
    match (l.frame, l.along) {
        (Some((f0, f1)), _) => {
            let len = f0.dist(f1);
            len > 1e-9 && u.cross((f1 - f0) * (1.0 / len)).abs() <= DOOR_ALONG_SIN && u.perp().dot((f0 + f1) * 0.5 - g0).abs() <= t
        }
        (None, Some(along)) => along.len() > 1e-9 && u.cross(along * (1.0 / along.len())).abs() <= DOOR_ALONG_SIN,
        (None, None) => true,
    }
}

/// A door's frame is along a wall line when it turns off it by at most this (the sine: ~6°).
const DOOR_ALONG_SIN: f64 = 0.1;

/// Whether the swing `sw` hangs one of the doors `leaves` already: the door found from it (its
/// handle), or hinged where it is with its leaf as long (a flattened swing's copy). One drawn
/// swing is one door: hung in the wall its frame lies along, it hangs no second door the width of
/// a gap by its hinge (Q6756: a door in the wall at a gap's end, its leaf drawn open along the
/// gap's line, made a door of the gap too).
fn swing_hangs_a_door(sw: &Swing, leaves: &[Leaf], k: f64) -> bool {
    leaves.iter().any(|l| {
        !l.window
            && l.along.is_some()
            && (l.source == sw.handle || (l.a.dist(sw.c) <= (LEAF_IN + 2.0) * k && (l.a.dist(l.b) - sw.r).abs() <= 0.1 * sw.r + 2.0 * k))
    })
}

/// Whether a tag at `at` is in the gap `g0`–`g1`: its foot on the gap's line between the gap's
/// ends, at most `reach` off the line.
fn tag_in_gap(at: Vec2, g0: Vec2, g1: Vec2, reach: f64) -> bool {
    let len = g0.dist(g1);
    if !(len.is_finite() && len > 1e-9 && at.is_finite()) {
        return false;
    }
    let u = (g1 - g0) * (1.0 / len);
    let s = u.dot(at - g0);
    s >= 0.0 && s <= len && u.perp().dot(at - g0).abs() <= reach
}

/// The build tags of a wall an edit placed: its provenance (not drawn there), the edit, and the
/// plan's place of a wall it moved.
fn edited_tags(x: &EditedWall) -> Vec<String> {
    let mut v: Vec<String> = super::provenance::tags(cadaddy_walk3d::Made::Inferred, &x.basis).into_iter().map(|t| t.value).collect();
    v.push(format!("{EDIT_TAG}{}", x.id.chars().take(40).collect::<String>()));
    if let Some((a, b)) = x.design {
        v.push(format!("{EDITED_FROM_TAG}{},{},{},{}", a.x, a.y, b.x, b.y));
    }
    v
}

/// Whether the wall `w` is the one built on the line `a`–`b`: along it, its centreline within
/// [`EDIT_MATCH_IN`] (or a tenth of its thickness) of it, overlapping most of the shorter.
fn on_edit_line(w: &PlanWall, a: Vec2, b: Vec2, upf: f64) -> bool {
    let (len, ml) = (w.a.dist(w.b), a.dist(b));
    if !(len > 1e-9 && ml > 1e-9 && len.is_finite() && ml.is_finite()) {
        return false;
    }
    let u = (w.b - w.a) * (1.0 / len);
    if u.cross((b - a) * (1.0 / ml)).abs() > 0.02 {
        return false;
    }
    let tol = (EDIT_MATCH_IN * upf / 12.0).max(0.1 * w.thickness);
    if u.perp().dot(a - w.a).abs() > tol || u.perp().dot(b - w.a).abs() > tol {
        return false;
    }
    let (s0, s1) = (u.dot(a - w.a), u.dot(b - w.a));
    let overlap = s0.max(s1).min(len) - s0.min(s1).max(0.0);
    overlap >= 0.5 * len.min(ml)
}

/// Apply the spec's wall edits of this level to its walls, in the order made (Q6613): each takes
/// away the walls built on its `from` line (those the plan gives, and those an earlier edit
/// placed), then builds its wall on its `to` line: of its type (else the wall's it moved), to
/// the ends it gives, with its basis. An edit whose `from` finds no wall is said (the plan
/// changed under it); its `to` wall is still built.
fn edit_walls(sp: &cadaddy_walk3d::BuildingSpec, level: &str, pl: &mut PlanLevel, upf: f64, notes: &mut Vec<String>) {
    let edits: Vec<&cadaddy_walk3d::WallEdit> = sp
        .wall_edits
        .iter()
        .filter(|e| e.level.trim().eq_ignore_ascii_case(level.trim()) && e.finite())
        .take(cadaddy_walk3d::walledits::MAX_EDITS)
        .collect();
    if edits.is_empty() {
        return;
    }
    let v = |p: [f64; 2]| Vec2::new(p[0], p[1]);
    let k = upf / 12.0;
    let (mut applied, mut lost) = (Vec::new(), Vec::new());
    for e in edits {
        let mut taken: Vec<PlanWall> = Vec::new();
        if let Some([a, b]) = e.from {
            pl.walls.retain(|w| {
                let hit = on_edit_line(w, v(a), v(b), upf);
                if hit {
                    taken.push(w.clone());
                }
                !hit
            });
        }
        let was = taken.first();
        if let Some([a, b]) = e.to.filter(|[a, b]| v(*a).dist(v(*b)) > 1e-9)
            && pl.walls.len() < MAX_OBJECTS
        {
            let ty = Some(e.wall_type.trim())
                .filter(|t| !t.is_empty())
                .map(|t| sp.wall_types.iter().find(|x| x.name.eq_ignore_ascii_case(t)).map_or_else(|| t.to_string(), |x| x.name.clone()))
                .or_else(|| was.and_then(|w| w.wall_type.clone()));
            let of_type = ty.as_deref().and_then(|t| sp.wall_types.iter().find(|x| x.name.eq_ignore_ascii_case(t)));
            let thickness = of_type
                .map(|t| t.thickness_in)
                .or(e.thickness_in)
                .filter(|t| t.is_finite() && *t > 0.0)
                .map(|t| t * k)
                .or_else(|| was.map(|w| w.thickness))
                .unwrap_or(6.0 * k);
            let height = e.height_ft.or(of_type.and_then(|t| t.height_ft)).filter(|h| h.is_finite() && *h > 0.0);
            let design = e.from.filter(|_| e.op != "add").map(|[a, b]| (v(a), v(b)));
            let design = was.and_then(|w| w.edit.as_ref()).and_then(|x| x.design).or(design);
            pl.walls.push(PlanWall {
                a: v(a),
                b: v(b),
                thickness,
                top: height.map_or_else(|| was.map_or(pl.top, |w| w.top), |h| pl.z0 + h * upf),
                source: was.map_or(Handle(0), |w| w.source),
                cuts: Vec::new(),
                extra: Vec::new(),
                wall_type: ty,
                fixed_top: height.is_some() || was.is_some_and(|w| w.fixed_top),
                head: None,
                basis: None,
                edit: Some(Box::new(EditedWall { id: e.id.clone(), basis: e.basis(), design })),
                faces: [0, 0],
                fit: None,
            });
        }
        if e.from.is_some() && taken.is_empty() {
            lost.push(e.id.clone());
        } else {
            applied.push(e.id.clone());
        }
    }
    let mut note = format!("{level}: wall edits applied: {}", if applied.is_empty() { "none".to_string() } else { applied.join(", ") });
    if !lost.is_empty() {
        note.push_str(&format!(
            "; found no wall where these took one from (the plan changed under them; their walls are still built where they say): {}",
            lost.join(", ")
        ));
    }
    notes.push(format!("{note}."));
}

/// The wall type mark of `marks` that names the wall `w`: along it, its centreline within the
/// wall's thickness (or 6"), over at least half the shorter of the two (the most overlap).
fn mark_of<'a>(marks: &[&'a cadaddy_walk3d::WallMark], w: &PlanWall, upf: f64) -> Option<&'a cadaddy_walk3d::WallMark> {
    let len = w.a.dist(w.b);
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    let u = (w.b - w.a) * (1.0 / len);
    marks
        .iter()
        .filter_map(|m| {
            let (a, b) = (Vec2::new(m.a[0], m.a[1]), Vec2::new(m.b[0], m.b[1]));
            let ml = a.dist(b);
            if ml.is_nan() || ml <= 1e-9 || u.cross((b - a) * (1.0 / ml)).abs() > 0.05 {
                return None;
            }
            // Across: the mark's centreline within the wall's thickness (or 6").
            let off = u.perp().dot((a + b) * 0.5 - w.a).abs();
            if off > (w.thickness / 2.0).max(6.0 * upf / 12.0) {
                return None;
            }
            let (s0, s1) = (u.dot(a - w.a), u.dot(b - w.a));
            let overlap = s0.max(s1).min(len) - s0.min(s1).max(0.0);
            (overlap >= 0.5 * len.min(ml)).then_some((*m, overlap))
        })
        .max_by(|x, y| x.1.total_cmp(&y.1))
        .map(|(m, _)| m)
}

/// Give each wall the spec's wall mark on its centreline (on this level, along it and within its
/// thickness, overlapping most of the shorter): the mark's wall type, and its height when it has
/// one (else its type's).
fn mark_walls(sp: &cadaddy_walk3d::BuildingSpec, level: &str, z0: f64, upf: f64, walls: &mut [PlanWall]) {
    let marks: Vec<&cadaddy_walk3d::WallMark> = sp.walls.iter().filter(|m| m.level.eq_ignore_ascii_case(level)).take(MAX_OBJECTS).collect();
    if marks.is_empty() {
        return;
    }
    for w in walls.iter_mut() {
        // A wall an edit placed with its type keeps it: a mark beside it is the wall it moved.
        if w.edit.is_some() && w.wall_type.is_some() {
            continue;
        }
        let Some(m) = mark_of(&marks, w, upf) else { continue };
        let Some(t) = sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(&m.wall_type)) else { continue };
        w.wall_type = Some(t.name.clone());
        if let Some(h) = m.height_ft.or(t.height_ft).filter(|h| h.is_finite() && *h > 0.0) {
            w.top = z0 + h * upf;
            w.fixed_top = true;
        }
    }
}

/// What a wall the plan draws no solid wall for is by the documents (its `basis`): derived where a
/// note on the plan gives what it is built to (a wall above an opening at the note's head height,
/// Q6823), else inferred.
fn made_of(basis: &str) -> cadaddy_walk3d::Made {
    if basis == above::NOTED_HEAD_WHY { cadaddy_walk3d::Made::Derived } else { cadaddy_walk3d::Made::Inferred }
}

/// The rule a wall built to its type's legend thickness, not its drawn lines', carries (Q6764).
const TYPE_FIT_RULE: &str = "a wall's faces are its heavy outline lines and its body its type's legend thickness (layer lines inside are no faces)";
/// Wall types named in one note, at most.
const MAX_NOTE_TYPES: usize = 8;

/// A wall type's total thickness by its legend, inches: its assembly's layers (cavity insulation
/// shares the studs' place), else the type's thickness when the legend gives the type. None with
/// no legend (a pair of lines gives the wall's thickness then).
pub(crate) fn legend_thickness(t: &cadaddy_walk3d::WallType) -> Option<f64> {
    let a = t.assembly.as_ref()?;
    let sum: f64 = a.layers.iter().filter(|l| !l.in_cavity).map(|l| l.thickness_in).filter(|v| v.is_finite() && *v > 0.0).sum();
    let total = if sum > 0.0 { sum } else { t.thickness_in };
    (total.is_finite() && total > 0.0).then_some(total)
}

/// The pen a plan draws its walls' outlines with (Q6764): the lightest pen drawing at least
/// `share` of the faces of `walls` read from pairs of lines, by length. A face drawn
/// lighter is a layer line inside a wall (a stud's face, a channel) read as its face. None when
/// the faces are all in one pen (nothing tells a layer line).
fn wall_pen(walls: &[PlanWall], share: f64) -> Option<u16> {
    let faces: Vec<(f64, u16)> = walls.iter().filter(|w| w.faces != [0, 0]).flat_map(|w| w.faces.map(|p| (w.a.dist(w.b), p))).collect();
    let mut pens = faces.iter().map(|f| f.1).filter(|p| *p > 0);
    let first = pens.next()?;
    if pens.all(|p| p == first) {
        return None;
    }
    lightest_pen(faces.into_iter(), share)
}

/// The lightest pen drawing at least `share` of `pens` ((length, pen) each), by length (one pen:
/// that one).
fn lightest_pen(pens: impl Iterator<Item = (f64, u16)>, share: f64) -> Option<u16> {
    let mut by: std::collections::BTreeMap<u16, f64> = std::collections::BTreeMap::new();
    for (len, p) in pens {
        if len.is_finite() && p > 0 {
            *by.entry(p).or_default() += len;
        }
    }
    let total: f64 = by.values().sum();
    by.iter().find(|(_, l)| **l >= share * total).map(|(p, _)| *p)
}

/// Readings of walls left out against a wall, looked at for a heavier one at most (hostile
/// drawings).
const MAX_PAIRS_LEFT_OUT: usize = 200_000;
/// A heavier reading stands in for a wall only along at least this share of it (Q6818).
const HEAVIER_ALONG: f64 = 0.75;
/// A face of a wall and a reading's face are on one line within this, inches.
const SAME_FACE_IN: f64 = 0.125;

/// The walls of `walls` read with a face lighter than the plan's wall pen (a layer line inside
/// the wall, a stud's face or a channel) moved onto a reading of them with more faces on
/// wall-pen lines (Q6764: a wall's faces are its heavy outline). `left_out` gives, for each
/// reading of `found` left out against a wall, (the wall, the reading). A reading stands in for
/// its wall only where (Q6818) it has more faces in the wall pen than the wall as read, it runs
/// along at least [`HEAVIER_ALONG`] of the wall, it keeps every face of the wall drawn in the
/// wall pen where it is, each face it moves to is in the wall pen and no other wall's face, and
/// its body stands in no other wall: a heavy face paired with the next wall's face is no reading
/// of this one, and choosing never moves or drops another wall. The wall keeps its ends; the
/// first such reading (the most confident, longest) is taken. A wall whose two faces are in the
/// wall pen stays as read; a plan in one pen is left as read. `k` is sheet units per inch.
/// Returns how many walls moved.
fn heavier_readings(walls: &mut [PlanWall], found: &[super::perceive::geometry::Pair], left_out: &[(usize, usize)], share: f64, k: f64) -> usize {
    // The plan's wall pen (Q6818): of each wall, the heaviest pair of lines any reading of it
    // gives (its lighter face's pen); the lightest of those drawing `share` of the walls. Read
    // off the walls as kept, a wall taken between its outline and a layer line counts the layer
    // line's pen and the thin pen looks like the wall pen.
    let mut best: Vec<u16> = walls.iter().map(|w| w.faces[0].min(w.faces[1])).collect();
    for &(wi, fi) in left_out {
        if let (Some(b), Some(p)) = (best.get_mut(wi), found.get(fi)) {
            *b = (*b).max(p.weights[0].min(p.weights[1]));
        }
    }
    let pens = walls.iter().zip(&best).filter(|(w, _)| w.faces != [0, 0]).map(|(w, b)| (w.a.dist(w.b), *b));
    let Some(pen) = lightest_pen(pens, share) else { return 0 };
    let heavy = |faces: [u16; 2]| faces.iter().filter(|f| **f >= pen).count();
    let tol = SAME_FACE_IN * k.max(0.0) + 1e-9;
    let mut moved = 0usize;
    for &(wi, fi) in left_out {
        let (Some(w), Some(p)) = (walls.get(wi), found.get(fi)) else { continue };
        if w.faces == [0, 0] || w.edit.is_some() || w.basis.is_some() || heavy(p.weights) <= heavy(w.faces) {
            continue;
        }
        let (len, plen) = (w.a.dist(w.b), p.c0.dist(p.c1));
        if !(len > 1e-9 && plen > 1e-9 && p.thickness.is_finite()) {
            continue;
        }
        let (u, pu) = ((w.b - w.a) * (1.0 / len), (p.c1 - p.c0) * (1.0 / plen));
        // Along the wall: how much of it the reading runs beside.
        let (s0, s1) = (u.dot(p.c0 - w.a), u.dot(p.c1 - w.a));
        if s0.max(s1).min(len) - s0.min(s1).max(0.0) < HEAVIER_ALONG * len {
            continue;
        }
        // The wall's ends on the reading's centreline, run the wall's way; the faces' pens
        // left of it first.
        let on = |q: Vec2| p.c0 + pu * pu.dot(q - p.c0);
        let same_way = pu.dot(u) >= 0.0;
        let faces = if same_way { p.weights } else { [p.weights[1], p.weights[0]] };
        // Across the wall (its left normal): where its faces and the reading's lie.
        let n = u.perp();
        let c = n.dot(p.c0 - w.a);
        let theirs = [(c + p.thickness / 2.0, faces[0]), (c - p.thickness / 2.0, faces[1])];
        let mine = [(w.thickness / 2.0, w.faces[0]), (-w.thickness / 2.0, w.faces[1])];
        let is_mine = |at: f64| mine.iter().any(|m| (m.0 - at).abs() <= tol);
        // Every wall-pen face of the wall kept; every face moved to a wall-pen line.
        if !mine.iter().filter(|m| m.1 >= pen).all(|m| theirs.iter().any(|t| (t.0 - m.0).abs() <= tol))
            || theirs.iter().any(|t| !is_mine(t.0) && t.1 < pen)
        {
            continue;
        }
        let cand = PlanWall { a: on(w.a), b: on(w.b), thickness: p.thickness, faces, ..w.clone() };
        // A face moved to lies on no other wall's face; the body stands in no other wall.
        let new_faces: Vec<(Vec2, Vec2)> =
            theirs.iter().filter(|t| !is_mine(t.0)).map(|t| (cand.a + n * (t.0 - c), cand.b + n * (t.0 - c))).collect();
        if walls.iter().enumerate().any(|(j, x)| j != wi && (same_wall(x, &cand, k) || new_faces.iter().any(|f| on_face_of(x, *f, tol)))) {
            continue;
        }
        if let Some(slot) = walls.get_mut(wi) {
            *slot = cand;
            moved += 1;
        }
    }
    moved
}

/// Whether the line `f` lies along one of wall `x`'s faces (parallel, within `tol` across, and
/// beside it along by more than `tol`).
fn on_face_of(x: &PlanWall, f: (Vec2, Vec2), tol: f64) -> bool {
    let (lx, lf) = (x.a.dist(x.b), f.0.dist(f.1));
    if !(lx > 1e-9 && lf > 1e-9) {
        return false;
    }
    let (ux, uf) = ((x.b - x.a) * (1.0 / lx), (f.1 - f.0) * (1.0 / lf));
    if ux.cross(uf).abs() > 0.01 {
        return false;
    }
    let across = ux.perp().dot(f.0.mid(f.1) - x.a);
    if ((across.abs() - x.thickness / 2.0).abs()) > tol {
        return false;
    }
    let (s0, s1) = (ux.dot(f.0 - x.a), ux.dot(f.1 - x.a));
    s0.max(s1).min(lx) - s0.min(s1).max(0.0) > tol
}

/// Each typed wall read from a pair of lines, checked against its type's legend thickness
/// (Q6764). Within the wall rules' `type_fit_in` it stands as drawn. Otherwise: both faces in the plan's wall
/// pen ([`wall_pen`]) stay as drawn (the plan's choice, reported); one face in it stays where it
/// is drawn and the type's thickness is laid from it (the other line is a layer line inside the
/// wall); neither, the type's thickness centred on the drawn centre. A wall built to its type
/// keeps the drawn thickness beside it as the design value. `k` is sheet units per inch.
fn fit_type_thickness(sp: &cadaddy_walk3d::BuildingSpec, level: &str, k: f64, walls: &mut [PlanWall], notes: &mut Vec<String>) {
    let rules = super::wallcheck::rules();
    let pen = wall_pen(walls, rules.wall_pen_share);
    let heavy = |p: u16| pen.is_none_or(|w| p >= w);
    let (mut kept, mut from_face, mut centred) = (0usize, 0usize, 0usize);
    let mut kept_types: Vec<String> = Vec::new();
    for w in walls.iter_mut() {
        // Walls not read from a pair of lines (centrelines, edits, walls the build infers) are
        // built to their type already.
        if w.faces == [0, 0] || w.edit.is_some() || w.basis.is_some() {
            continue;
        }
        let Some(t) = w.wall_type.as_deref().and_then(|n| sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(n))) else { continue };
        let Some(total) = legend_thickness(t) else { continue };
        let (drawn, want, len) = (w.thickness, total * k, w.a.dist(w.b));
        if !(drawn.is_finite() && want.is_finite() && len > 1e-9) || (drawn - want).abs() <= rules.type_fit_in * k {
            continue;
        }
        let n = ((w.b - w.a) * (1.0 / len)).perp();
        let (drawn_in, type_in) = (cadaddy_walk3d::inches(drawn / k), cadaddy_walk3d::inches(total));
        let (shift, reason) = match (heavy(w.faces[0]), heavy(w.faces[1])) {
            (true, true) => {
                kept += 1;
                if kept_types.len() < MAX_NOTE_TYPES && !kept_types.contains(&t.name) {
                    kept_types.push(t.name.clone());
                }
                continue;
            }
            // The face on the left stays: the centre moves right.
            (true, false) => (
                n * (-(want - drawn) / 2.0),
                format!(
                    "drawn {drawn_in} between its heavy outline line and a thin layer line inside it; built to type {}'s {type_in} from the heavy face",
                    t.name
                ),
            ),
            (false, true) => (
                n * ((want - drawn) / 2.0),
                format!(
                    "drawn {drawn_in} between its heavy outline line and a thin layer line inside it; built to type {}'s {type_in} from the heavy face",
                    t.name
                ),
            ),
            (false, false) => (
                Vec2::ZERO,
                format!("drawn {drawn_in} between two thin lines (no heavy outline line); built to type {}'s {type_in} centred on them", t.name),
            ),
        };
        if shift == Vec2::ZERO {
            centred += 1;
        } else {
            from_face += 1;
        }
        w.a += shift;
        w.b += shift;
        w.thickness = want;
        w.fit = Some(Box::new(ThicknessFit { drawn, reason }));
    }
    if from_face > 0 {
        notes.push(format!(
            "{level}: {from_face} walls with one face on a heavy outline line and the other on a thin layer line inside the wall: built to their type's legend thickness from the heavy face (the drawn thickness kept as the design value)."
        ));
    }
    if centred > 0 {
        notes.push(format!(
            "{level}: {centred} walls drawn between thin lines only, thicker or thinner than their type's legend: built to its thickness centred on the drawn centre (the drawn thickness kept as the design value); check them on the plan."
        ));
    }
    if kept > 0 {
        notes.push(format!(
            "{level}: {kept} walls drawn with both faces heavy outline lines, thicker or thinner than their type's legend by over {}: the drawn faces kept; check the type or the plan (types {}).",
            cadaddy_walk3d::inches(rules.type_fit_in),
            kept_types.join(", ")
        ));
    }
}

/// The spec's wall type of a wall layer.
fn wall_type<'a>(g: &'a WallGen, layer: &str) -> Option<&'a cadaddy_walk3d::WallType> {
    let sp = g.spec.as_ref()?;
    let role = sp.role(layer).filter(|r| matches!(r.role, cadaddy_walk3d::Role::Wall | cadaddy_walk3d::Role::CurtainWall))?;
    sp.wall_type_of(role)
}

/// A length in inches from an attribute value: `36`, `3'-0"`, `36"`.
fn inches(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().or_else(|| super::perceive::feet_inches(v)).filter(|x| x.is_finite() && *x > 0.0)
}

/// A door block's swing: the first door-sized arc (60°–100°, 16"–54") of its block as the insert
/// places it: the hinge (the arc's centre), the degrees, the arc's two ends and its radius.
fn block_swing(d: &Drawing, e: &Entity, k: f64) -> Option<(Vec2, f64, [Vec2; 2], f64)> {
    let EntityKind::Insert(ins) = &e.kind else { return None };
    let blk = d.block(&ins.block)?;
    let m = ins.transform(blk.base.xy());
    blk.entities.iter().take(10_000).find_map(|be| {
        if !matches!(be.kind, EntityKind::Arc(_)) {
            return None;
        }
        let mut kind = be.kind.clone();
        kind.transform(&m);
        // A non-uniform scale turns the arc into an ellipse: not a swing.
        let EntityKind::Arc(a) = kind else { return None };
        let mut sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
        if sweep < 1e-9 {
            sweep = std::f64::consts::TAU;
        }
        let deg = sweep.to_degrees();
        if !(60.0..=100.0).contains(&deg) || !(16.0 * k..=54.0 * k).contains(&a.radius) {
            return None;
        }
        let c = a.center.xy();
        Some((c, deg, [c + Vec2::from_angle(a.start) * a.radius, c + Vec2::from_angle(a.end) * a.radius], a.radius))
    })
}

/// Door and window blocks by the spec's families (and its door and window layers): their kind,
/// width (the family's, an attribute's, else as found) and head and sill heights.
pub(crate) fn fit_families(
    d: &Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    ents: &[&Arc<Entity>],
    ops: &mut Vec<super::perceive::geometry::Opening>,
    fitted: &mut HashMap<Handle, (Option<f64>, Option<f64>)>,
    upf: f64,
) {
    use cadaddy_walk3d::{FamilyKind, Role};
    let k = upf / 12.0;
    for e in ents {
        let EntityKind::Insert(ins) = &e.kind else { continue };
        let family = sp.family(&ins.block);
        let by_layer = sp.role(&e.common.layer).map(|r| r.role).filter(|r| matches!(r, Role::Door | Role::Window));
        let window = match (family.map(|f| f.kind), by_layer) {
            (Some(kind), _) => kind == FamilyKind::Window,
            (None, Some(r)) => r == Role::Window,
            (None, None) => continue,
        };
        let attr = |tag: &Option<String>| {
            tag.as_ref().and_then(|t| ins.attribs.iter().find(|a| a.tag.eq_ignore_ascii_case(t))).and_then(|a| inches(&a.text.value))
        };
        let width = family.and_then(|f| f.width_in.or_else(|| attr(&f.width_attr))).map(|w| w * k);
        let (head, sill) = match family {
            Some(f) => {
                let sill = if window { f.sill_ft.unwrap_or(sp.openings.window_sill_ft) } else { 0.0 };
                let head = match attr(&f.height_attr) {
                    Some(h) => sill + h / 12.0,
                    None => f.head_ft.unwrap_or(if window { sp.openings.window_head_ft } else { sp.openings.door_head_ft }),
                };
                (Some(head * upf), window.then_some(sill * upf))
            }
            None => (None, None),
        };
        let kind = if window { "window" } else { "door" };
        match ops.iter_mut().find(|o| o.handle == e.handle) {
            Some(o) => {
                o.kind = kind;
                if let Some(w) = width {
                    o.width = w;
                }
            }
            None => {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                let found = if b.is_empty() { 0.0 } else { b.width().max(b.height()) };
                ops.push(super::perceive::geometry::Opening {
                    kind,
                    at: ins.insert.xy(),
                    width: width.unwrap_or(found),
                    layer: e.common.layer.to_string(),
                    handle: e.handle,
                    swing: None,
                    block: Some(ins.block.clone()),
                    confidence: 1.0,
                    leaf: false,
                    open_end: None,
                });
            }
        }
        fitted.insert(e.handle, (head, sill));
    }
}

/// Whether `pattern` (comma-separated wildcards) matches `layer`.
fn layer_matches(pattern: &str, layer: &str) -> bool {
    pattern.split(',').any(|q| super::qselect::wildcard(q.trim(), layer))
}

/// The walls and openings of one level's plan, with notes on what was found.
/// How far past its storey's shell a wall line may reach, feet (an exterior wall's outside face is
/// the shell's edge).
const PAST_SHELL_FT: f64 = 5.0;
/// The share of a storey's wall lines the shell may leave out at most, past a few: more, and
/// the shell is what is wrong (it missed part of the building), so none are.
const MAX_PAST_SHELL_SHARE: f64 = 0.1;
const FEW_PAST_SHELL: usize = 4;

/// A storey's wall lines without those reaching more than [`PAST_SHELL_FT`] past its shell (the
/// spec's `shells`; none: all of them): either end of a line's box out there is no wall of the
/// storey (a site wall, a stray line), and it would stretch the slab and the roof.
fn inside_shell<'a>(
    d: &Drawing,
    g: &WallGen,
    level: &cadaddy_walk3d::Level,
    ents: Vec<&'a Arc<Entity>>,
    upf: f64,
    notes: &mut Vec<String>,
) -> Vec<&'a Arc<Entity>> {
    let Some(rects) = g.spec.as_ref().and_then(|sp| sp.shells.get(&level.name)).filter(|r| !r.is_empty()) else { return ents };
    let reach = PAST_SHELL_FT * upf;
    let near = |p: Vec2| {
        rects.iter().any(|r| {
            let (x0, x1, y0, y1) = (r[0].min(r[2]), r[0].max(r[2]), r[1].min(r[3]), r[1].max(r[3]));
            let dx = (x0 - p.x).max(p.x - x1).max(0.0);
            let dy = (y0 - p.y).max(p.y - y1).max(0.0);
            dx.hypot(dy) <= reach
        })
    };
    let (keep, out): (Vec<&Arc<Entity>>, Vec<&Arc<Entity>>) = ents.into_iter().partition(|e| {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        b.is_empty() || (near(b.min) && near(b.max))
    });
    if out.is_empty() {
        return keep;
    }
    if out.len() > FEW_PAST_SHELL && out.len() as f64 > MAX_PAST_SHELL_SHARE * (keep.len() + out.len()) as f64 {
        notes.push(format!(
            "{}: {} of {} wall lines reach past the storey's shell: the shell missed part of the building, so all are built.",
            level.name,
            out.len(),
            keep.len() + out.len()
        ));
        return keep.into_iter().chain(out).collect();
    }
    notes.push(format!(
        "{}: {} wall lines reaching more than {PAST_SHELL_FT}' past the storey's shell left out (no walls of it).",
        level.name,
        out.len()
    ));
    keep
}

fn plan_level(d: &Drawing, g: &WallGen, level: &cadaddy_walk3d::Level, upf: f64, notes: &mut Vec<String>) -> PlanLevel {
    plan_level_with(d, g, level, upf, notes, &[])
}

/// [`plan_level`] with the traced rooms' ceilings (a wall built to the ceiling stops at theirs).
///
/// A build before the sheets are registered registers them by their tags itself, and another
/// sheet's window tags put onto the plan so only type the windows it draws (Q6930). A type whose
/// every tag came so and that got no window on the level, though the same registration once
/// stored (the job's tag identity, after the build) builds its tags as the plan's own, is planned
/// once more with them as the plan's own tags (Q6955): the windows the build after registration
/// would make, in the job's first build.
fn plan_level_with(
    d: &Drawing,
    g: &WallGen,
    level: &cadaddy_walk3d::Level,
    upf: f64,
    notes: &mut Vec<String>,
    ceilings: &[RoomCeiling],
) -> PlanLevel {
    let mut first = Vec::new();
    let pl = plan_level_pass(d, g, level, upf, &mut first, ceilings, &[]);
    if pl.promotable.is_empty() {
        notes.extend(first);
        return pl;
    }
    let promote = pl.promotable.clone();
    let mut again = Vec::new();
    let pl = plan_level_pass(d, g, level, upf, &mut again, ceilings, &promote);
    notes.extend(again);
    notes.push(format!(
        "{}: window tags of {} printed on a sheet the build registered onto this plan by their tags built no window of their types: planned again with them as the plan's own tags, as the build after the sheets' registration builds them (Q6955).",
        level.name,
        promote.join(", ")
    ));
    pl
}

/// One planning of the level ([`plan_level_with`]); `promote`: the window marks whose tags on
/// sheets the build registered itself are the plan's own (Q6955).
fn plan_level_pass(
    d: &Drawing,
    g: &WallGen,
    level: &cadaddy_walk3d::Level,
    upf: f64,
    notes: &mut Vec<String>,
    ceilings: &[RoomCeiling],
    promote: &[String],
) -> PlanLevel {
    use super::perceive::geometry::{Limits, openings, pairs, pairs_and_squat, segments, segments_in};
    let k = upf / 12.0;
    let oz = &g.rules.openings;
    // A spec gives each wall layer its type's height (see `top_of`); the rules, one for all.
    let height_ft = g
        .rules
        .layers
        .iter()
        .filter(|_| g.spec.is_none())
        .find_map(|r| match r.kind {
            cadaddy_walk3d::LayerKind::Wall { height_ft: Some(h), .. } => Some(h),
            _ => None,
        })
        .unwrap_or(level.height_ft);
    let z0 = level.elevation_ft * upf;
    let mut pl = PlanLevel {
        walls: Vec::new(),
        leaves: Vec::new(),
        skipped: Vec::new(),
        z0,
        // Just under the next floor, as Walk mode leaves 0.1' for its structure.
        top: z0 + (height_ft - 0.1).max(0.1) * upf,
        door_head: oz.door_head_ft * upf,
        sill: oz.window_sill_ft * upf,
        head: oz.window_head_ft * upf,
        k,
        window_tally: WindowTally::default(),
        door_tags: doortags::DoorTagReport::default(),
        frames: Arc::new(winframe::Frames::of(g.spec.as_ref())),
        treads: Vec::new(),
        promotable: Vec::new(),
    };
    // The level's objects: those inside its region (all of model space without one).
    let ents: Vec<&Arc<Entity>> = d
        .model
        .iter()
        .filter(|e| made_as(e).is_none())
        .filter(|e| match level.region {
            None => true,
            Some([x0, y0, x1, y1]) => {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                let c = b.center();
                !b.is_empty() && c.x >= x0.min(x1) && c.x <= x0.max(x1) && c.y >= y0.min(y1) && c.y <= y0.max(y1)
            }
        })
        .take(MAX_OBJECTS)
        .collect();
    let on_walls = |layer: &str| match &g.layers {
        Some(p) => layer_matches(p, layer),
        None => matches!(g.rules.layer(layer), Some(cadaddy_walk3d::LayerKind::Wall { .. })),
    };
    let wall_ents: Vec<&Arc<Entity>> = ents.iter().copied().filter(|e| on_walls(&e.common.layer)).collect();
    let wall_ents = inside_shell(d, g, level, wall_ents, upf, notes);
    // A print screens what isn't built there in grey (furniture, fixtures, grids, other trades'
    // work): on a plan with solid linework, a screened line is no wall's face.
    let solid = wall_ents.iter().filter(|e| !screened(e.common.color)).count();
    let (wall_ents, screened_ents): (Vec<&Arc<Entity>>, Vec<&Arc<Entity>>) = if solid > 0 && solid as f64 >= SOLID_SHARE * wall_ents.len() as f64 {
        wall_ents.into_iter().partition(|e| !screened(e.common.color))
    } else {
        (wall_ents, Vec::new())
    };
    let rule_names = || match &g.layers {
        Some(p) => p.clone(),
        None => g
            .rules
            .layers
            .iter()
            .filter(|r| matches!(r.kind, cadaddy_walk3d::LayerKind::Wall { .. }))
            .map(|r| r.layer.clone())
            .collect::<Vec<_>>()
            .join(", "),
    };
    let lim = Limits { min_thick: 2.5 * k, max_thick: 20.0 * k, min_len: 12.0 * k };
    if wall_ents.is_empty() {
        // Say why, and where walls seem to be.
        let all = pairs(d, &segments(&ents), &lim);
        let mut layers: Vec<String> = Vec::new();
        for p in all.iter().take(500) {
            if !layers.contains(&p.layer) && layers.len() < 5 {
                layers.push(p.layer.clone());
            }
        }
        notes.push(if layers.is_empty() {
            format!("{}: no objects on the wall layers ({}), and no wall face pairs on any layer.", level.name, rule_names())
        } else {
            format!(
                "{}: no objects on the wall layers ({}); wall face pairs are on {} — run WALLGEN with layers, or add them to the rules.",
                level.name,
                rule_names(),
                layers.join(", ")
            )
        });
        // A wall edit adds walls where the plan has none (Q6613).
        if let Some(sp) = &g.spec {
            edit_walls(sp, &level.name, &mut pl, upf, notes);
            mark_walls(sp, &level.name, z0, upf, &mut pl.walls);
        }
        return pl;
    }
    // Layers whose wall type draws the centreline aren't paired: each line is a wall.
    let (centre_ents, pair_ents): (Vec<&Arc<Entity>>, Vec<&Arc<Entity>>) =
        wall_ents.iter().copied().partition(|e| wall_type(g, &e.common.layer).is_some_and(|t| t.from == cadaddy_walk3d::WallFrom::Centerline));
    // A rounded outline with no wall's other face beside it all along (a callout's boundary, a
    // door swing) is no wall's face.
    let alone = super::perceive::geometry::rounded_outlines_alone(&pair_ents, k, &lim);
    if !alone.is_empty() {
        notes.push(format!(
            "{}: {} rounded outlines (callout boundaries, swings) with no wall's other face along them not taken for wall faces.",
            level.name,
            alone.len()
        ));
    }
    let (alone_ents, pair_ents): (Vec<&Arc<Entity>>, Vec<&Arc<Entity>>) = pair_ents.into_iter().partition(|e| alone.contains(&e.handle));
    let mut segs = segments_in(d, &pair_ents);
    // A dashed line (an overhead or hidden line drawn in pieces) is no wall's face.
    let dashes = super::perceive::geometry::drop_dashes(&mut segs, k);
    if dashes > 0 {
        notes.push(format!("{}: {dashes} dashes of dashed lines (overhead, hidden) not taken for wall faces.", level.name));
    }
    // A wall drawn unit by unit (masonry): one face, not a row of block-long walls.
    let joined = super::perceive::geometry::join_unit_runs(&mut segs, k);
    if joined > 0 {
        notes.push(format!("{}: {joined} block-long pieces of wall faces joined.", level.name));
    }
    // A grid drawn over the floor (the reflected ceiling's on a plan printed with it, a tile
    // pattern): its lines are no wall faces (Q6659).
    let grid = super::perceive::geometry::drop_grid_lines(&mut segs, &lim, k);
    if grid > 0 {
        notes
            .push(format!("{}: {grid} lines of a grid drawn over the floor (a ceiling grid, a floor pattern) not taken for wall faces.", level.name));
    }
    // The rounded outlines left out stay in sight until the symbols are read: a tub's or a basin's
    // rounded inner outline is the symbol's, and its pairs with the symbol's outline show the
    // outline is one (left out, the outline's edge paired with the wall face beside it as a wall).
    // Their pairs go after that.
    let own_segs = segs.len();
    segs.extend(segments_in(d, &alone_ents));
    // Pairs too short for a wall come too: a jamb between an opening and a crossing wall is a
    // wall however short (Q6614), kept below once the walls it stands between are known.
    let (mut found, mut squat) = pairs_and_squat(&segs, &lim, Some(JAMB_MIN_IN * k));
    squat.retain(|p| p.faces.iter().all(|&f| f < own_segs));
    // Every pair as first read: those the passes below take out (a window's frame, a symbol, a
    // counter, stair treads) are no wall, and no squat pair over one is a jamb.
    let read_as: Vec<([usize; 2], Vec2, Vec2, f64)> = found.iter().map(|p| (p.faces, p.c0, p.c1, p.thickness)).collect();
    // A thin outline's side paired with another wall's face is the air beside that wall.
    let slivers = super::perceive::geometry::drop_sliver_pairs(&segs, &mut found, &lim);
    if slivers > 0 {
        notes.push(format!("{}: {slivers} line pairs between a thin outline (trim, a shelf) and another wall's face left out.", level.name));
    }
    // A dimension string run beside a wall (or a toilet partition) pairs with its face: a line
    // with ticks across it is a dimension's, no wall's face (Q6713). Taken out before the strings
    // below, which a dimension line paired with a wall's face would pass for (and take the wall
    // with them as an extension line across them).
    let dimension = dimension_lines(&segs, &tick_strokes(d, &ents, k), &dimension_figures(d, &ents), k);
    let extension = extension_lines(&segs, &dimension, k);
    // A pair with a face on a dimension line, or both on extension lines (a wall's face may run
    // through a dimension's tick, but never both its faces).
    let on_dimension = |f: usize| dimension.get(f).is_some_and(Option::is_some);
    let on_extension = |f: usize| extension.get(f).copied().unwrap_or(false);
    let dimension_pair = |p: &super::perceive::geometry::Pair| {
        let [f0, f1] = p.faces;
        on_dimension(f0) || on_dimension(f1) || (on_extension(f0) && on_extension(f1))
    };
    let both_dimension = |p: &super::perceive::geometry::Pair| {
        let [f0, f1] = p.faces;
        (on_dimension(f0) || on_extension(f0)) && (on_dimension(f1) || on_extension(f1))
    };
    let before_dim = found.len();
    found.retain(|p| !dimension_pair(p) || both_dimension(p));
    // Two dimension strings side by side pair up like a wall's faces, and their extension lines too.
    let figures: Vec<Vec2> = ents
        .iter()
        .filter(|e| is_dimension_figure(e))
        .map(|e| cadaddy_doc::entity_bounds(d, e, 0))
        .filter(|b| !b.is_empty())
        .map(|b| b.center())
        .collect();
    let strings = drop_dimension_strings(&mut found, &figures, k);
    if strings > 0 {
        notes.push(format!("{}: {strings} line pairs of dimension strings and their extension lines not taken for walls.", level.name));
    }
    found.retain(|p| !dimension_pair(p));
    let dim_pairs = before_dim.saturating_sub(strings).saturating_sub(found.len());
    squat.retain(|p| !dimension_pair(p));
    if dim_pairs > 0 {
        notes.push(format!("{}: {dim_pairs} line pairs with a face on a dimension line (ticks across it) not taken for walls.", level.name));
    }
    // Two thin panels side by side (a toilet partition and the leaf beside it) pair up like a
    // thin wall's faces: the air between them (Q6713).
    let panels = drop_between_panels(&segs, &mut found, &lim, k);
    if panels > 0 {
        notes.push(format!(
            "{}: {panels} line pairs between two thin panels (toilet partitions, a leaf against its partition) not taken for walls.",
            level.name
        ));
    }
    // Equipment and fixtures drawn on the plan (a through-wall unit, a tub, a counter, a tag's
    // frame) pair up like walls: a pair in an outline holding lettering, a fill or an inner
    // outline, joining no wall, is the symbol's (Q6423), left to the equipment and plumbing readers.
    let marks = super::perceive::geometry::symbol_marks(d, &ents, k);
    let symbols = super::perceive::geometry::drop_symbol_pairs(&segs, &mut found, &marks, k);
    if symbols > 0 {
        notes.push(format!(
            "{}: {symbols} line pairs inside equipment and fixture symbols (outlines holding lettering, a fill or an inner outline, joining no wall) not taken for walls.",
            level.name
        ));
    }
    found.retain(|p| p.faces.iter().all(|&f| f < own_segs));
    segs.truncate(own_segs);
    // A stair drawn as linework (no stair block): its tread lines a tread apart pair up like a
    // wall's faces. They are the stair's, read by the stair reader (Q6429).
    let (treads, tread_lines) = drop_stair_treads(&segs, &mut found, k);
    pl.treads = tread_lines;
    // Nor are short pairs side by side in a ladder (a flight's tread lines between a stringer and
    // the wall) jambs.
    drop_ladders(&mut squat, k);
    if treads > 0 {
        notes.push(format!("{}: {treads} line pairs of stair treads (a flight's tread lines) not taken for walls.", level.name));
    }
    // Counters, cabinets, appliances and equipment drawn as closed outlines deeper than any wall
    // and no deeper than casework: what pairs up inside one (its edge and its top's or its
    // sink's line, its inner outline) is the thing drawn there, no wall (Q6583).
    let casework = super::perceive::geometry::casework_outlines(&ents, &lim, super::wallcheck::rules().casework_depth_max_in * k);
    let cased = super::perceive::geometry::drop_casework_pairs(&segs, &mut found, &casework, k);
    if cased > 0 {
        notes.push(format!("{}: {cased} line pairs inside casework and equipment outlines (counters, appliances) not taken for walls.", level.name));
    }
    // A pair with another wall against each of its faces is the air between them (a chase, a
    // stripe between rows of parallel linework): one line is no wall's face on both its sides.
    let air = super::perceive::geometry::drop_air_between(&segs, &mut found);
    if air > 0 {
        notes.push(format!(
            "{}: {air} line pairs between two walls (the air between them: a chase, parallel linework) not taken for walls.",
            level.name
        ));
    }
    // A window drawn across a gap in a wall (its frame's outline the wall's depth, its sill and
    // glazing lines, or two glazing lines from jamb to jamb): its lines are no wall bridging the
    // gap, which stays the window's opening (Q6424).
    let all_segs = segments(&ents);
    let range = (oz.min_ft * upf, oz.max_ft * upf);
    let frames = frames_in_gaps(&found, &segs, &found, true, &all_segs, range, k);
    let mut it = frames.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    let mut frame_pairs = frames.iter().filter(|x| **x).count();
    // A print the import sorted by what it draws (Q6487): where its leftover layers hold the
    // building's casework they are no wall layers (`bspec.draft`), but a stretch of the outside
    // wall drawn lighter (round a service window) is on them too. A pair of their lines along the
    // building's outside, in line from a wall's end, is that wall run on; its windows' frames
    // across its gaps are left out as below.
    let sorted = found.iter().any(|p| p.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::content_wall_layer()));
    let leftover_ents: Vec<&Arc<Entity>> = if sorted {
        ents.iter().copied().filter(|e| cadaddy_io::pdf_read::is_content_leftover_layer(&e.common.layer) && !on_walls(&e.common.layer)).collect()
    } else {
        Vec::new()
    };
    if !leftover_ents.is_empty() {
        let leftover_segs = segments_in(d, &leftover_ents);
        let mut runs = outside_runs(pairs(d, &leftover_segs, &lim), &found, k);
        let frames = frames_in_gaps(&runs, &leftover_segs, &found, false, &all_segs, range, k);
        let mut it = frames.iter();
        runs.retain(|_| !it.next().copied().unwrap_or(false));
        frame_pairs += frames.iter().filter(|x| **x).count();
        if !runs.is_empty() {
            notes.push(format!(
                "{}: {} stretches of outside wall drawn lighter (on an imported print's leftover layers, in line from a wall's end) taken for walls.",
                level.name,
                runs.len()
            ));
        }
        found.extend(runs);
    }
    // A screened pair in line with a solid wall and meeting its end fills a gap in the wall (a
    // storefront's glazing drawn lighter): it is wall too, unless it is a window's across the gap.
    if !screened_ents.is_empty() && !found.is_empty() {
        let screened_segs = segments_in(d, &screened_ents);
        let mut fills: Vec<_> = pairs(d, &screened_segs, &lim).into_iter().filter(|p| fills_a_wall(p.c0, p.c1, p.thickness, &found, k)).collect();
        // A fixture or a cabinet drawn lighter against a wall's end (a vanity round its basin, a
        // counter round its sink): its outline holds the fixture's marks, which glazing doesn't
        // (Q6276). Its fills don't count: a wall drawn lighter may be filled.
        let fixtures = super::perceive::geometry::drop_held_symbols(&screened_segs, &mut fills, &marks, k);
        if fixtures > 0 {
            notes.push(format!(
                "{}: {fixtures} line pairs drawn lighter in line with a wall's end but holding a fixture (a basin, a sink, lettering) not taken for walls.",
                level.name
            ));
        }
        let frames = frames_in_gaps(&fills, &screened_segs, &found, false, &all_segs, range, k);
        let mut it = frames.iter();
        fills.retain(|_| !it.next().copied().unwrap_or(false));
        frame_pairs += frames.iter().filter(|x| **x).count();
        found.extend(fills);
    }
    // A window drawn as its unit, standing proud of its wall (Q6911): its outline is no wall.
    let unit_widths: Vec<f64> = window_types(g.spec.as_ref(), k).into_iter().map(|(_, w)| w).collect();
    let (unit_pairs, units) = window_units(&found, &all_segs, &unit_widths, k);
    let mut it = unit_pairs.iter();
    found.retain(|_| !it.next().copied().unwrap_or(false));
    if !units.is_empty() {
        notes.push(format!(
            "{}: {} window units drawn in plan (a scheduled window type's width, standing proud of the wall in line with them, sashes or glazing drawn in them) taken for windows, not walls.",
            level.name,
            units.len()
        ));
    }
    if frame_pairs > 0 {
        notes.push(format!(
            "{}: {frame_pairs} line pairs of window frames and glazing drawn across wall gaps not taken for walls (the gaps are the windows' openings).",
            level.name
        ));
    }
    if found.is_empty() && centre_ents.is_empty() {
        notes.push(format!(
            "{}: {} objects on the wall layers, but no parallel faces 2½\"–20\" apart (single-line walls are built one per line).",
            level.name,
            wall_ents.len()
        ));
        return pl;
    }
    let kept: std::collections::HashSet<[usize; 2]> = found.iter().map(|p| p.faces).collect();
    let mut set_aside: Vec<(Vec2, Vec2, f64)> = read_as.iter().filter(|r| !kept.contains(&r.0)).map(|r| (r.1, r.2, r.3)).collect();
    // Each wall once: the most confident, longest reading of each (the order `pairs` gives).
    // Pens never reorder the walls (Q6818: taking every heavy reading first let a heavy face
    // paired with the next wall's face take that wall's place); a heavier reading of a wall
    // stands in for it after ([`heavier_readings`]).
    let source = wall_ents.first().map_or(Handle(0), |e| e.handle);
    let level_top = pl.top;
    let top_of = |layer: &str| wall_type(g, layer).and_then(|t| t.height_ft).map_or(level_top, |h| z0 + h * upf);
    let fixed_of = |layer: &str| wall_type(g, layer).and_then(|t| t.height_ft).is_some();
    let mut overlapping = 0usize;
    // The readings left out against a wall: (the wall, the reading).
    let mut readings_of: Vec<(usize, usize)> = Vec::new();
    for (fi, p) in found.iter().enumerate() {
        let w = PlanWall {
            a: p.c0,
            b: p.c1,
            thickness: p.thickness,
            top: top_of(&p.layer),
            source,
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: wall_type(g, &p.layer).map(|t| t.name.clone()),
            fixed_top: fixed_of(&p.layer),
            head: None,
            basis: None,
            edit: None,
            faces: p.weights,
            fit: None,
        };
        if let Some(wi) = pl.walls.iter().position(|x| same_wall(x, &w, k)) {
            overlapping += 1;
            if readings_of.len() < MAX_PAIRS_LEFT_OUT {
                readings_of.push((wi, fi));
            }
        } else {
            pl.walls.push(w);
        }
        if pl.walls.len() >= MAX_OBJECTS {
            break;
        }
    }
    if overlapping > 0 {
        notes.push(format!("{}: {overlapping} more readings of walls already found (their bodies overlapping) left out.", level.name));
    }
    // A wall read with a face on a line lighter than the plan's wall pen (a layer line inside
    // it): its reading between two wall-pen lines instead (Q6764), only where that is a reading
    // of this wall alone and keeps its wall-pen faces (Q6818).
    let heavier = heavier_readings(&mut pl.walls, &found, &readings_of, super::wallcheck::rules().wall_pen_share, k);
    if heavier > 0 {
        notes.push(format!(
            "{}: {heavier} walls read with one face on a thin line inside them (a layer line) moved onto their heavy outline lines.",
            level.name
        ));
    }
    // Pieces of one wall in line (a wall drawn unit by unit, found piece by piece): one wall.
    let jambs: Vec<Vec2> = drawn_swings(&ents, k).iter().flat_map(|sw| [sw.c, sw.ends[0], sw.ends[1]]).collect();
    let pieces = join_wall_pieces(&mut pl.walls, &jambs, k);
    if pieces > 0 {
        notes.push(format!("{}: {pieces} wall pieces in line joined into the walls they're part of.", level.name));
    }
    // One wall drawn with its layers (studs and sheathing, a furring, a lining, a veneer) reads as
    // walls face to face: one wall (Q6713).
    let layers = join_stacked_layers(&mut pl.walls, k);
    let stacked = layers.len();
    // The layers' readings are part of their walls: no short pair over one is a jamb.
    set_aside.extend(layers);
    if stacked > 0 {
        notes.push(format!(
            "{}: {stacked} walls face to face with another (one wall's layers: sheathing, a furring, a lining) joined into it.",
            level.name
        ));
    }
    // A level drawn on a sheet among others (its region): what pairs up outside the building is
    // no wall (grid lines out to their bubbles, dimension strings, match lines, the border).
    if let Some(region) = level.region {
        let before = pl.walls.len();
        let shell = g.spec.as_ref().and_then(|sp| sp.shells.get(&level.name)).map_or(&[][..], Vec::as_slice);
        keep_building(&mut pl.walls, region, upf, shell);
        if pl.walls.len() < before {
            notes.push(format!("{}: {} line pairs outside the building left out (grids, dimensions, border).", level.name, before - pl.walls.len()));
        }
    }
    // The walls read from face pairs come first; single-line walls and jambs after.
    let pair_walls = pl.walls.len();
    // The source of each wall: the line it was found on (the nearest wall-layer object).
    // (Each object's centre worked out once: per wall and comparison it was most of a big plan's build.)
    let centres: Vec<(Vec2, Handle)> = wall_ents.iter().map(|e| (cadaddy_doc::entity_bounds(d, e, 0).center(), e.handle)).collect();
    for w in &mut pl.walls {
        let mid = (w.a + w.b) * 0.5;
        if let Some((_, h)) = centres.iter().min_by(|x, y| x.0.dist(mid).total_cmp(&y.0.dist(mid))) {
            w.source = *h;
        }
    }
    // Each line of a centreline layer is a wall, but never a revision cloud's scallops, a dashed
    // or dash-dot line's pieces, nor a lone piece shorter than the narrowest opening (Q6676).
    let others: Vec<(Vec2, Vec2, f64)> = pl.walls.iter().map(|w| (w.a, w.b, w.thickness)).collect();
    let centre_thickness = |i: usize| centre_ents.get(i).and_then(|e| wall_type(g, &e.common.layer)).map_or(6.0, |t| t.thickness_in) * k;
    let (centre_pieces, left_out) = super::perceive::geometry::centreline_pieces(&centre_ents, &centre_thickness, k, oz.min_ft * upf, &others);
    if left_out != super::perceive::geometry::CentrelineLeftOut::default() {
        notes.push(format!(
            "{}: on the centreline wall layers, {} revision cloud scallops, {} dashes of dashed or dash-dot lines and {} lone pieces shorter than an opening not taken for walls.",
            level.name, left_out.scallops, left_out.dashes, left_out.lone
        ));
    }
    for (i, sg) in centre_pieces {
        let Some(e) = centre_ents.get(i) else { continue };
        if pl.walls.len() >= MAX_OBJECTS {
            break;
        }
        pl.walls.push(PlanWall {
            a: sg.a,
            b: sg.b,
            thickness: centre_thickness(i),
            top: top_of(&sg.layer),
            source: e.handle,
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: wall_type(g, &sg.layer).map(|t| t.name.clone()),
            fixed_top: fixed_of(&sg.layer),
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        });
    }
    // A pair of faces too short for a wall standing between an opening and a crossing wall is a
    // jamb: a wall however short (Q6614). The minimum length is for lone fragments.
    let mut jamb_count = 0usize;
    for i in jamb_pairs(&squat, &segs, &set_aside, &pl.walls, &jambs, k) {
        let Some(p) = squat.get(i) else { continue };
        let mid = p.c0.mid(p.c1);
        let w = PlanWall {
            a: p.c0,
            b: p.c1,
            thickness: p.thickness,
            top: top_of(&p.layer),
            source: centres.iter().min_by(|x, y| x.0.dist(mid).total_cmp(&y.0.dist(mid))).map_or(source, |c| c.1),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: wall_type(g, &p.layer).map(|t| t.name.clone()),
            fixed_top: fixed_of(&p.layer),
            head: None,
            basis: None,
            edit: None,
            faces: p.weights,
            fit: None,
        };
        if pl.walls.len() < MAX_OBJECTS && !pl.walls.iter().any(|x| same_wall(x, &w, k)) {
            pl.walls.push(w);
            jamb_count += 1;
        }
    }
    if jamb_count > 0 {
        notes.push(format!("{}: {jamb_count} short wall pieces between an opening and a crossing wall (jambs) built.", level.name));
    }
    // Openings: each cuts the wall it lies in (found here: their doors hold the walls they hang in).
    let mut ops = openings(d, &ents, &all_segs, k);
    // The plan's lines by place, for glazing across gaps wider than an opening; the wall ends
    // either side of such a storefront run hold their pieces as a door's jambs do (Q6904: the
    // piers beside a 28' storefront are no stubs with a free end).
    let glass = GlassIndex::new(&all_segs, WIDE_GLASS_CELL_FT * upf, storefront::rules().max_glazed_opening_ft * upf);
    let storefront_ends = wide_glazed_ends(&pl.walls, &glass, (oz.max_ft * upf, storefront::rules().max_glazed_opening_ft * upf), k);
    // Pieces standing free inside the building, no end meeting another wall, the outside or a
    // door, small: the equipment, shelving or casework drawn there, no walls (Q6637).
    let doors: Vec<Vec2> = ops
        .iter()
        .flat_map(|o| std::iter::once(o.at).chain(o.swing.iter().flat_map(|s| s.1)))
        .chain(jambs.iter().copied())
        .chain(storefront_ends)
        .collect();
    let wc = super::wallcheck::rules();
    let sizes = freestanding::Sizes {
        max_side: wc.free_standing_max_ft * upf,
        shell_clear: wc.free_standing_shell_clear_ft * upf,
        room_min: wc.free_standing_room_min_ft * upf,
        max_opening: oz.max_ft * upf,
        corner_post: CORNER_POST_IN * k,
        room_side: wc.min_room_side_ft * upf,
        free_end_clear: wc.hung_free_end_clear_ft * upf,
        k,
    };
    let (free, free_len) = freestanding::drop_free_standing(&mut pl.walls, pair_walls, &doors, &sizes);
    if free > 0 {
        notes.push(format!(
            "{}: {free} wall pieces ({:.0} ft) standing free inside the building (no end meeting another wall, the outside or a door) not taken for walls: equipment, shelving or casework drawn there.",
            level.name,
            free_len / upf
        ));
    }
    // Short pieces hung on one wall line, their other ends free in the room, and small outlines
    // against a wall: the equipment, shelving or casework standing against it (Q6670). A wall
    // type's thickness on the legend, a wall a type mark names, or one filled solid along its
    // body (the poché a drafter gives a cut wall), stays.
    let pair_walls = pair_walls.saturating_sub(free);
    let typed: Vec<f64> = g
        .spec
        .iter()
        .flat_map(|sp| sp.wall_types.iter())
        .filter(|t| t.assembly.is_some() && t.thickness_in.is_finite() && t.thickness_in > 0.0)
        .map(|t| t.thickness_in * k)
        .collect();
    let marks: Vec<&cadaddy_walk3d::WallMark> =
        g.spec.iter().flat_map(|sp| sp.walls.iter()).filter(|m| m.level.eq_ignore_ascii_case(&level.name)).take(MAX_OBJECTS).collect();
    let fills = fills(d, &ents);
    let stroke_grid = WallGrid::of(all_segs.iter().map(|sg| (sg.a, sg.b)), 12.0 * k);
    let keeps = |w: &PlanWall| {
        typed.iter().any(|t| (w.thickness - t).abs() <= TYPE_THICKNESS_SLACK_IN * k)
            || mark_of(&marks, w, upf).is_some()
            || w.a.dist(w.b) < sizes.room_side && poched(w, &fills, k)
            || hatched(w, &all_segs, &stroke_grid, k)
    };
    let kept: Vec<bool> = pl.walls.iter().map(keeps).collect();
    let (hung, hung_len) = freestanding::drop_hung_on_walls(&mut pl.walls, pair_walls, &kept, &doors, &room_names(&ents), &sizes);
    if hung > 0 {
        notes.push(format!(
            "{}: {hung} wall pieces ({:.0} ft) hung on one wall line inside a room (stubs with a free end, small outlines against a wall; no door, room name, wall type or poché) not taken for walls: equipment, shelving or casework standing against the wall.",
            level.name,
            hung_len / upf
        ));
    }
    // Short pieces drawn lighter than the plan's wall pen, which the walls don't need: what stands
    // below the cut (a cook line, counters, shelving), drawn light, not a cut wall (Q6857). A
    // print the import sorted by its pens too (Q6909): its leftover layers' light pairs (booths,
    // benches, a cook line) are no walls either, its cut lines on the wall layer are in the wall
    // pen; a drawing with no pens known (CAD's, by layer) is left as read.
    let kept: Vec<bool> = pl.walls.iter().map(keeps).collect();
    let (light, light_len, pen) = {
        // The pieces standing inside the building (walls beyond both their faces), or out
        // beyond it (walls beyond neither): a light one there is a counter, a shelf or a site
        // line unless a cut wall needs it (Q6909); one on the building's outside, open on one
        // side, is the shell's.
        let inside: Vec<bool> = pl
            .walls
            .iter()
            .map(|w| {
                let len = w.a.dist(w.b);
                if !(len > 1e-9 && len.is_finite()) {
                    return false;
                }
                let nrm = ((w.b - w.a) * (1.0 / len)).perp();
                let (ahead, behind) = open_sides(w.a.mid(w.b), nrm, w.thickness, k, &pl.walls, &[]);
                ahead == behind
            })
            .collect();
        // The doors that hold a light piece: a block's, a drawn swing a door wide (the swing
        // rule's narrowest door): a cabinet's or a reach-in's leaf holds no wall, nor does the
        // end of a run read as a storefront's (Q6909).
        let narrowest = swings::SwingRule::load()
            .map(|r| r.narrowest_in(g.spec.as_ref().map_or(&[], |sp| sp.schedule.rows.as_slice())) * k)
            .filter(|n| n.is_finite())
            .unwrap_or(0.0);
        let door_sized: Vec<Vec2> = ops
            .iter()
            .filter(|o| o.swing.is_none() || o.width >= narrowest)
            .flat_map(|o| std::iter::once(o.at).chain(o.swing.iter().flat_map(|s| s.1)))
            .chain(drawn_swings(&ents, k).iter().filter(|sw| sw.r >= narrowest).flat_map(|sw| [sw.c, sw.ends[0], sw.ends[1]]))
            .collect();
        cutpen::drop_light_pen(&mut pl.walls, pair_walls.saturating_sub(hung), &segs, &kept, &door_sized, &inside, wc.cut_pen_share, &sizes)
    };
    if light > 0 {
        notes.push(format!(
            "{}: {light} wall pieces ({:.0} ft) drawn lighter than the plan's walls (its wall pen {:.2} mm) and needed by no wall (no door, no wall ending on, crossing or in line with them, not between two walls) not taken for walls: equipment, counters or shelving below the cut.",
            level.name,
            light_len / upf,
            f64::from(pen) / 100.0
        ));
    }
    // Readings along a wall within its thickness, on a line lighter than the plan's wall pen (an
    // equipment front or a counter edge against its face, a sill strip outside it, a shelf line
    // in its body): one wall, on its paired heavy faces (Q6909).
    let pen = if pen > 0 {
        pen
    } else {
        let long: Vec<(f64, u16)> =
            pl.walls.iter().filter(|w| w.a.dist(w.b) >= sizes.room_side).map(|w| (w.a.dist(w.b), w.faces[0].max(w.faces[1]))).collect();
        cutpen::plan_wall_pen(&long, wc.cut_pen_share).unwrap_or(0)
    };
    let kept: Vec<bool> = pl.walls.iter().map(keeps).collect();
    let (dupes, dupes_len) = dupes::drop_duplicates(&mut pl.walls, pen, &kept, k);
    if dupes > 0 {
        notes.push(format!(
            "{}: walls dropped as duplicates: {dupes} ({:.0} ft): readings along another wall within its thickness with a face on a line lighter than the plan's wall pen ({:.2} mm: an equipment front or a counter edge against its face, a sill strip outside it, a shelf line in its body), the wall kept on its paired heavy faces.",
            level.name,
            dupes_len / upf,
            f64::from(pen) / 100.0
        ));
    }
    // What the plan's wall pen draws as pairs against what is built here (Q6909): the walls on
    // two heavy faces, and all walls read from face pairs.
    if pen > 0 {
        let (mut heavy_len, mut read_len) = (0.0f64, 0.0f64);
        for w in pl.walls.iter().filter(|w| w.faces.iter().all(|p| *p > 0)) {
            let len = w.a.dist(w.b);
            read_len += len;
            if w.faces.iter().all(|p| *p >= pen) {
                heavy_len += len;
            }
        }
        notes.push(format!(
            "{}: walls from face pairs {:.0} ft, of them on two faces in the plan's wall pen ({:.2} mm) {:.0} ft.",
            level.name,
            read_len / upf,
            f64::from(pen) / 100.0,
            heavy_len / upf
        ));
    }
    // Walls the plans tag: their type, and the height its rule gives there. First the walls
    // the spec's wall edits move, delete or add (Q6613).
    if let Some(sp) = &g.spec {
        edit_walls(sp, &level.name, &mut pl, upf, notes);
        mark_walls(sp, &level.name, z0, upf, &mut pl.walls);
        // Each typed wall's body as its legend gives it, checked against its drawn faces (Q6764).
        fit_type_thickness(sp, &level.name, k, &mut pl.walls, notes);
        // Then each typed wall's top by its type's head rule (to the ceiling beside it).
        heads::head_walls(sp, level, ceilings, z0, level_top, upf, &mut pl.walls, notes);
    }
    // Ends that meet another wall run on into it by its thickness (closing corners and tees).
    // Uses a spatial grid (cell = max wall thickness) so each endpoint only checks nearby walls.
    let snapshot = pl.walls.clone();
    let max_thick = snapshot.iter().map(|w| w.thickness).fold(0.0f64, f64::max).max(lim.max_thick);
    let ext_grid = WallGrid::build(&snapshot, 1.5 * max_thick);
    for w in &mut pl.walls {
        let len = w.a.dist(w.b);
        // A wall an edit placed stands to the ends it gives.
        if len <= 1e-9 || w.edit.is_some() {
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        // How far the end `p` runs on (along `out`) into a crossing wall it meets: to that wall's
        // far face, at most its thickness; not at all when the wall is behind the end (a jamb's
        // end at its opening, a few inches from the crossing wall its other end meets: Q6614).
        let meets = |p: Vec2, out: Vec2| {
            let mut best = 0.0f64;
            for &i in ext_grid.at(p) {
                let Some(o) = snapshot.get(i) else { continue };
                let lo = o.a.dist(o.b);
                if (o.b - o.a).cross(u).abs() <= 0.1 * lo || lo <= 1e-9 {
                    continue;
                }
                if seg_dist(p, o.a, o.b) > 1.5 * o.thickness.max(w.thickness) {
                    continue;
                }
                let n = (o.b - o.a).perp() * (1.0 / lo);
                let s = n.dot(out);
                let far = -n.dot(p - o.a) / s + 0.5 * o.thickness / s.abs();
                if far.is_finite() && far > 0.0 {
                    best = best.max(far.min(o.thickness));
                }
            }
            best
        };
        let (ta, tb) = (meets(w.a, u * -1.0), meets(w.b, u));
        w.a -= u * ta.min(len);
        w.b += u * tb.min(len);
    }
    // Two walls whose ends stop short of the corner they make (a storefront's corner post, a
    // column drawn between them) run on to it (Q6297).
    let corners = close_corners(&mut pl.walls, CORNER_POST_IN * k);
    if corners > 0 {
        notes.push(format!("{}: {corners} corners where two walls stopped short (a corner post between them) closed.", level.name));
    }

    // A family's size and heights for the blocks it covers (sheet units above the floor).
    let mut fitted: HashMap<Handle, (Option<f64>, Option<f64>)> = HashMap::new();
    if let Some(sp) = &g.spec {
        fit_families(d, sp, &ents, &mut ops, &mut fitted, upf);
    }
    // A door block hangs from its hinge, the centre of the swing it draws (most door blocks are
    // inserted at the hinge): cut and placed as that swing, not centred on the insertion point.
    for o in ops.iter_mut().filter(|o| o.kind == "door" && o.swing.is_none() && o.block.is_some()) {
        let Some(e) = ents.iter().find(|e| e.handle == o.handle) else { continue };
        if let Some((hinge, deg, ends, radius)) = block_swing(d, e, k) {
            o.at = hinge;
            o.swing = Some((deg, ends));
            o.width = radius;
        }
    }
    // Tagged openings take their schedule row's size and heights — AFTER the swing pass so a
    // scheduled width is not overwritten by the drawn swing radius.
    let mut op_marks: HashMap<Handle, String> = HashMap::new();
    // The drawn doors a door row no plan tags went to by their size (Q6874): they carry its mark.
    let mut by_size: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    if let Some(sp) = &g.spec {
        // A window row's tag is the window's only in the set's window tag symbol, when its
        // schedule draws its marks in one (Q6910: a wall type's diamond printing the same letter
        // by a door's opening made that opening a window).
        let shapes = sp.schedule.window_tag.as_ref().map(|_| super::windowtypes::TagShapes::of(d, &ents));
        let keep = |t: &cadaddy_walk3d::OpeningTag, r: &cadaddy_walk3d::ScheduleRow| {
            r.kind != cadaddy_walk3d::FamilyKind::Window
                || window_mark_by_prefix(&r.mark)
                || sp.schedule.window_tag.as_deref().is_none_or(|sym| {
                    shapes.as_ref().is_some_and(|s| s.in_symbol(Vec2::new(t.at[0], t.at[1]), 0.0, &t.mark, sym, MAX_TAG_RADIUS_IN * k))
                })
        };
        super::schedules::size_openings(sp, &mut ops, &mut fitted, &mut op_marks, &mut by_size, upf, &keep);
    }
    let (mut doors, mut windows) = (0, 0);
    let mut not_doors = 0usize;
    // The wall each opening is in (the hinge, or the block, on its centreline within its
    // thickness); a swing read off the lines (an arc, not a door block) only in a wall it shuts
    // along (Q5273). For a drawn swing, whether that wall runs solid through where it shuts.
    // Uses a spatial grid so each opening only checks nearby walls.
    let open_grid = WallGrid::build(&pl.walls, max_thick.max(2.0 * k));
    // Each opening's wall (and whether it runs solid through a drawn swing), and whether any wall
    // lies under it within its frame depth at all (however it would shut).
    let placed: Vec<(Option<(usize, bool)>, bool)> = ops
        .iter()
        .take(MAX_OBJECTS)
        .map(|o| {
            let drawn_swing = if o.kind == "door" && o.block.is_none() { o.swing.map(|(_, ends)| ends) } else { None };
            // The wall it opens in: the hinge (or the block) on its centreline within its
            // thickness, a swing shutting along it (`ends`: the arc ends it may shut at).
            let pick = |ends: Option<[Vec2; 2]>| -> Option<(usize, f64)> {
                // The walls by the hinge, and by the ends it may shut at (the opening's other
                // jamb).
                let mut near: Vec<usize> = open_grid.at(o.at).to_vec();
                for e in ends.into_iter().flatten() {
                    for &i in open_grid.at(e) {
                        if !near.contains(&i) {
                            near.push(i);
                        }
                    }
                }
                near.iter()
                    .filter_map(|&i| {
                        let w = pl.walls.get(i)?;
                        let len = w.a.dist(w.b);
                        if len <= 1e-9 {
                            return None;
                        }
                        let u = (w.b - w.a) * (1.0 / len);
                        let off = u.perp().dot(o.at - w.a).abs();
                        let s = u.dot(o.at - w.a);
                        let fits = ends.is_none_or(|ends| swing_shuts_along(w, o.at, ends, o.width, k));
                        // A hinge up to a leaf (and a frame: the wall's thickness) past the wall's
                        // end: the door shuts onto that end (its other jamb too short to be a wall
                        // piece).
                        let reach = o.width + w.thickness.max(2.0 * k);
                        if !(fits && off <= w.thickness.max(2.0 * k) && s >= -reach && s <= len + reach) {
                            return None;
                        }
                        // A window is the outside wall's (a line pair against its inside face,
                        // a unit's sleeve or a sill, is no host): outside walls first.
                        let inside = o.kind == "window" && !faces_outside(w.a + u * s.clamp(0.0, len), u.perp(), w.thickness, k, &pl.walls, &[]);
                        Some((i, (inside, off)))
                    })
                    .min_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1)))
                    .map(|(i, (_, off))| (i, off))
            };
            // A leaf drawn to one end most often stands open there (against the wall beside the
            // door), so the wall at the other end comes first; a plan drawing the leaf shut in
            // its wall still finds it by either end.
            let shut_end = drawn_swing.zip(o.open_end).map(|(ends, open)| {
                let closed = if ends[0].dist(open) <= ends[1].dist(open) { ends[1] } else { ends[0] };
                [closed, closed]
            });
            let Some((wi, _)) = shut_end.and_then(|e| pick(Some(e))).or_else(|| pick(drawn_swing)) else {
                return (None, drawn_swing.is_some() && pick(None).is_some());
            };
            (Some((wi, drawn_swing.is_some_and(|ends| solid_through_grid(&pl.walls, Some(&open_grid), wi, o.at, ends, k)))), true)
        })
        .collect();
    // A plan that breaks its walls for its doors (most drawn swings hang in an opening) draws
    // no door on a solid wall: a swing there, leaf or not, is a cabinet's, a shower's or a
    // fixture's. Drawings with unbroken walls keep the swings drawn with their leaf.
    let drawn = |o: &&super::perceive::geometry::Opening| o.kind == "door" && o.block.is_none() && o.swing.is_some();
    let (open_swings, solid_swings) = ops.iter().zip(&placed).filter(|(o, _)| drawn(o)).fold((0usize, 0usize), |(a, b), (_, (p, _))| match p {
        Some((_, false)) => (a + 1, b),
        Some((_, true)) => (a, b + 1),
        None => (a, b),
    });
    let walls_broken_for_doors = open_swings >= BROKEN_WALL_SHARE * solid_swings && open_swings > 0;
    // Which drawn swings the door schedule doesn't tag are no doors (Q6699): one narrower than a
    // door (a cabinet's, an access panel's leaf), and a row of them on a line too thin to frame a
    // door in (toilet stalls).
    let swing_rule = swings::SwingRule::load();
    let scheduled_rows: &[cadaddy_walk3d::ScheduleRow] = g.spec.as_ref().map_or(&[], |sp| sp.schedule.rows.as_slice());
    let narrowest = swing_rule.map(|r| r.narrowest_in(scheduled_rows) * k);
    // A set with a door schedule (Q6903): a swing it lists nowhere is a door only in a wall a
    // door frame is set in.
    let listed = swings::lists_doors(scheduled_rows);
    let untagged_swing = |o: &super::perceive::geometry::Opening| drawn(&o) && !op_marks.contains_key(&o.handle);
    // The untagged swings whose hinge is on a line too thin to frame a door in (by their index in
    // `ops`), and which of them stand in a row: toilet stalls.
    let thin: Vec<(usize, swings::ThinSwing)> = swing_rule
        .map(|r| {
            ops.iter()
                .zip(&placed)
                .enumerate()
                .filter(|(_, (o, _))| untagged_swing(o))
                .filter_map(|(i, (o, (at, _)))| {
                    // The wall it opens in, else the line nearest its hinge.
                    let w = at.as_ref().and_then(|p| pl.walls.get(p.0)).or_else(|| {
                        open_grid
                            .at(o.at)
                            .iter()
                            .filter_map(|&wi| pl.walls.get(wi))
                            .filter(|w| w.a.dist(w.b) > 1e-9 && seg_dist(o.at, w.a, w.b) <= w.thickness.max(2.0 * k))
                            .min_by(|a, b| seg_dist(o.at, a.a, a.b).total_cmp(&seg_dist(o.at, b.a, b.b)))
                    })?;
                    let ends = o.swing.map(|(_, e)| e)?;
                    (w.thickness < r.min_framed_wall_in * k)
                        .then_some((i, swings::ThinSwing { hinge: o.at, ends, a: w.a, b: w.b, thickness: w.thickness }))
                })
                .take(MAX_OBJECTS)
                .collect()
        })
        .unwrap_or_default();
    let rows = swing_rule
        .map(|r| swings::in_rows(&thin.iter().map(|t| t.1).collect::<Vec<_>>(), r.stall_row_ft * upf, r.pair_meet_in * k, r.stall_row_min))
        .unwrap_or_default();
    let stalls: std::collections::HashSet<usize> = thin.iter().zip(&rows).filter(|(_, row)| **row).map(|(t, _)| t.0).collect();
    // A lone swing on such a line, the set's door schedule listing it nowhere: a toilet
    // partition's door (an accessible stall's, hung off a panel's end), not the building's.
    let partition_doors: std::collections::HashSet<usize> =
        if listed { thin.iter().map(|t| t.0).filter(|i| !stalls.contains(i)).collect() } else { std::collections::HashSet::new() };
    let (mut narrow_swings, mut stall_swings, mut partition_swings) = (0usize, 0usize, 0usize);
    // The swings those are: the gaps hang no door from them either.
    let mut not_door_swings: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    let mut skipped: Vec<Skipped> = Vec::new();
    let mut skip = |o: &super::perceive::geometry::Opening, why: Skip| {
        if skipped.len() < MAX_OBJECTS {
            skipped.push(Skipped { source: o.handle, kind: o.kind, at: o.at, why });
        }
    };
    for (oi, (o, (at, walled))) in ops.iter().zip(&placed).enumerate() {
        let drawn_swing = if drawn(&o) { o.swing.map(|(_, ends)| ends) } else { None };
        if stalls.contains(&oi) {
            stall_swings += 1;
            not_door_swings.insert(o.handle);
            skip(o, Skip::NotADoor);
            continue;
        }
        if partition_doors.contains(&oi) {
            partition_swings += 1;
            not_door_swings.insert(o.handle);
            skip(o, Skip::NotADoor);
            continue;
        }
        let Some((wi, solid)) = *at else {
            // A swing that shuts along no wall is a fixture's or furniture's arc, unless its leaf
            // is drawn and no wall at all lies under its hinge: a door whose wall is missing. A
            // door or window block with no wall under it is drawn in a missing wall.
            let why = if drawn_swing.is_some() && (*walled || !o.leaf) { Skip::NotADoor } else { Skip::NoWall };
            not_doors += usize::from(why == Skip::NotADoor);
            skip(o, why);
            continue;
        };
        // A bare arc on a solid wall is no door; one with its leaf drawn is a door symbol on a
        // wall drawn unbroken (as some drawings do), cut as before.
        if drawn_swing.is_some() && solid && (!o.leaf || walls_broken_for_doors) {
            not_doors += 1;
            skip(o, Skip::NotADoor);
            continue;
        }
        if untagged_swing(o) && narrowest.is_some_and(|n| o.width < n) {
            narrow_swings += 1;
            not_door_swings.insert(o.handle);
            skip(o, Skip::NotADoor);
            continue;
        }
        let Some(w) = pl.walls.get_mut(wi) else { continue };
        let len = w.a.dist(w.b);
        let u = (w.b - w.a) * (1.0 / len);
        let s_at = u.dot(o.at - w.a);
        match (o.kind, o.swing) {
            ("door", Some((_, ends))) => {
                // The closed leaf lies along the wall: the arc end most in its direction.
                let along = |e: Vec2| u.dot(e - o.at).abs();
                let (closed, open) = if along(ends[0]) >= along(ends[1]) { (ends[0], ends[1]) } else { (ends[1], ends[0]) };
                let mut s_end = u.dot(closed - w.a);
                // A door the schedule sizes as a pair of its drawn leaf (Q6729): the other leaf
                // hangs at the far jamb, mirrored, and the opening is the schedule's width.
                let drawn_leaf = o.at.dist(closed);
                let pair_leaf = (op_marks.contains_key(&o.handle) && pair_of_leaf(o.width, drawn_leaf)).then(|| {
                    let s_far = s_at + (s_end - s_at) * (o.width / drawn_leaf);
                    let hinge = o.at + u * (s_far - s_at);
                    let inset = u * (LEAF_IN * k / 2.0 * (s_at - s_far).signum());
                    s_end = s_far;
                    (hinge + inset, hinge + (open - o.at) + inset)
                });
                let (head, _) = fitted.get(&o.handle).copied().unwrap_or((None, None));
                w.cuts.push(Cut { s0: s_at.min(s_end), s1: s_at.max(s_end), window: false, head, sill: None, lift: 0.0 });
                // The leaf stands open at the jamb, its face on the opening's edge (not in the wall).
                let inset = u * (LEAF_IN * k / 2.0 * (s_end - s_at).signum());
                let along = Some(u * (s_end - s_at).signum());
                let frame = Some((w.a + u * s_at.min(s_end), w.a + u * s_at.max(s_end)));
                pl.leaves.push(Leaf {
                    a: o.at + inset,
                    b: open + inset,
                    window: false,
                    thickness: w.thickness,
                    source: o.handle,
                    head,
                    sill: None,
                    along,
                    pair: pair_leaf,
                    frame,
                    mark: op_marks.get(&o.handle).filter(|_| by_size.contains(&o.handle)).cloned(),
                    basis: None,
                    at_tag: None,
                    lift: 0.0,
                    storefront: None,
                });
                doors += 1;
            }
            (kind, _) => {
                let window = kind == "window";
                let half = o.width / 2.0;
                let (head, sill) = fitted.get(&o.handle).copied().unwrap_or((None, None));
                w.cuts.push(Cut { s0: s_at - half, s1: s_at + half, window, head, sill, lift: 0.0 });
                let on = w.a + u * s_at;
                let leaf = if window {
                    windows += 1;
                    (on - u * half, on + u * half)
                } else {
                    doors += 1;
                    (on - u * half, on + u * half)
                };
                let mark = op_marks.get(&o.handle).cloned();
                pl.leaves.push(Leaf {
                    a: leaf.0,
                    b: leaf.1,
                    window,
                    thickness: w.thickness,
                    source: o.handle,
                    head,
                    sill,
                    along: None,
                    pair: None,
                    frame: Some(leaf),
                    basis: window.then_some(if mark.is_some() { WindowBasis::Tag } else { WindowBasis::Symbol }),
                    mark: mark.filter(|_| window),
                    at_tag: None,
                    lift: 0.0,
                    storefront: None,
                });
            }
        }
    }
    if narrow_swings > 0 {
        notes.push(format!(
            "{}: {narrow_swings} swings narrower than a door ({:.0}\", the door schedule tagging none of them) not taken for doors: cabinet, access panel or equipment leaves ({}).",
            level.name,
            narrowest.unwrap_or(0.0) / k.max(1e-9),
            swings::RULE_ID
        ));
    }
    if stall_swings > 0 {
        notes.push(format!(
            "{}: {stall_swings} swings in a row on lines too thin to frame a door in (no door schedule tag) not taken for doors: toilet stall doors, part of the toilet partitions ({}).",
            level.name,
            swings::RULE_ID
        ));
    }
    if partition_swings > 0 {
        notes.push(format!(
            "{}: {partition_swings} swings on lines too thin to frame a door in, the door schedule listing them nowhere, not taken for doors: toilet partition doors, part of the partitions ({}).",
            level.name,
            swings::RULE_ID
        ));
    }
    let no_wall = skipped.iter().filter(|x| x.why == Skip::NoWall).count();
    if no_wall > 0 {
        notes.push(format!(
            "{}: {no_wall} doors or windows drawn where no wall was found under them (the wall they are drawn in is missing): not built.",
            level.name
        ));
    }
    pl.skipped = skipped;
    // Gaps between two pieces of one wall line: a door where a swing hangs from a jamb (or a
    // door swing's opening covers it), a window in an outside wall, else a cased opening.
    // Uses a spatial grid so each wall only checks nearby collinear neighbors for gaps.
    let (min_gap, max_gap) = (oz.min_ft * upf, oz.max_ft * upf);
    // The level's corridors (traced before the walls are built): a gap in their air is no
    // opening (Q6160).
    let corridors: Vec<&cadaddy_walk3d::Circulation> = g
        .spec
        .iter()
        .flat_map(|sp| sp.circulation.iter())
        .filter(|c| c.kind == cadaddy_walk3d::CirculationKind::Corridor && c.level.eq_ignore_ascii_case(&level.name))
        .collect();
    let mut corridor_gaps = 0usize;
    // Stretches of a door's gap past a wall parting it, with no door of their own, left open (Q6616).
    let mut parted_open = 0usize;
    // Stretches of door gaps beside their doors built solid, and their length (Q6728).
    let mut door_gap_fills = (0usize, 0.0f64);
    let mut crossing_gaps: Vec<(Vec2, Vec2)> = Vec::new();
    let n = pl.walls.len().min(10_000);
    let mut gaps = Vec::new();
    let gap_cell = max_gap.max(max_thick);
    let gap_grid = WallGrid::build(&pl.walls[..n], gap_cell);
    // Slots between two pieces of one wall line narrower than any opening (a storefront's
    // mullion, a post, a joint wider than a mortar joint): nobody passes, so the run is solid
    // there, full height (Q6297). Not in a corridor's air.
    let slots: Vec<(usize, Vec2, Vec2)> = narrow_slots(&pl.walls[..n], &gap_grid, min_gap, k)
        .into_iter()
        .filter(|(i, g0, g1)| {
            let t = pl.walls.get(*i).map_or(0.0, |w| w.thickness);
            let u = (*g1 - *g0) * (1.0 / g0.dist(*g1).max(1e-12));
            !in_corridor_air(&corridors, (*g0 + *g1) * 0.5, u.perp(), t)
        })
        .collect();
    // Openings wider than the widest door or window opening (`openings.max_ft`) up to a
    // storefront run's (Q6904): gaps too when glazing broken at a mullion is drawn across them
    // (a 28' storefront between two wall ends is a storefront, never a gap left out).
    let wide_max = storefront::rules().max_glazed_opening_ft * upf;
    let wide_grid = (wide_max > max_gap).then(|| WallGrid::build(&pl.walls[..n], wide_max.max(max_thick)));
    let passes: Vec<(&WallGrid, bool)> = std::iter::once((&gap_grid, false)).chain(wide_grid.as_ref().map(|g| (g, true))).collect();
    let mut wide_glazed = 0usize;
    for (grid, wide) in passes {
        for i in 0..n {
            let a = &pl.walls[i];
            let la = a.a.dist(a.b);
            if la <= 1e-9 {
                continue;
            }
            // From either end of the piece: which end a face pair starts at is the pair's, not the
            // line's, so the two pieces either side of an opening may both start at it, or both end
            // there (Q6311: half a level's window openings were never looked at).
            for (start, end) in [(a.a, a.b), (a.b, a.a)] {
                let u = (end - start) * (1.0 / la);
                for &j in grid.at(end) {
                    if j >= n || i == j {
                        continue;
                    }
                    let b = &pl.walls[j];
                    let lb = b.a.dist(b.b);
                    if lb <= 1e-9
                        || u.cross((b.b - b.a) * (1.0 / lb)).abs() > 0.01
                        || u.perp().dot(b.a - start).abs() > a.thickness.max(b.thickness) / 2.0
                    {
                        continue;
                    }
                    // `b` starts past `a`'s end, with nothing of the line between.
                    let (b0, b1) = (u.dot(b.a - start).min(u.dot(b.b - start)), u.dot(b.a - start).max(u.dot(b.b - start)));
                    let gap = b0 - la;
                    if b1 <= la || if wide { gap <= max_gap || gap > wide_max } else { gap < min_gap || gap > max_gap } {
                        continue;
                    }
                    let (g0, g1) = (end, end + u * gap);
                    // Each gap once (found from both its pieces when both point at it), on its own
                    // wall line: a wall lying face to face with this one has its own (Q6452).
                    let t = a.thickness.max(b.thickness);
                    if gaps.iter().any(|(_, x0, x1, xt, ..): &(usize, Vec2, Vec2, f64, bool, bool)| gap_found_again((*x0, *x1, *xt), (g0, g1), t, k))
                    {
                        continue;
                    }
                    let gap_mid = end + u * (gap * 0.5);
                    let between = grid.at(gap_mid).iter().any(|&kk| {
                        kk < n && kk != i && kk != j && {
                            let c = &pl.walls[kk];
                            u.cross(c.b - c.a).abs() <= 0.01 * c.a.dist(c.b) && u.perp().dot(c.a - start).abs() <= a.thickness / 2.0 && {
                                let (c0, c1) = (u.dot(c.a - start).min(u.dot(c.b - start)), u.dot(c.a - start).max(u.dot(c.b - start)));
                                c1 > la + 1e-6 && c0 < b0 - 1e-6
                            }
                        }
                    });
                    if between {
                        continue;
                    }
                    // A wide one only with glazing drawn across it, parted at a mullion at least (no
                    // pane spans a storefront run).
                    if wide {
                        if glazing(&glass.near(g0, g1, t, k), g0, g1, t, k).is_none_or(|m| m == 0) {
                            continue;
                        }
                        wide_glazed += 1;
                    }
                    // Another wall running across the gap (a corridor's walls between two rooms'
                    // walls that happen to line up, a demising wall between two units' bath walls),
                    // or the gap in a corridor's air (two units' entry or bath walls lined up across
                    // it): no header spans it. A door swing hung there or the outside beyond it still
                    // make it a door or a window (Q6160). Between two walls crossing its line at its
                    // ends (a corridor between lined-up walls when the corridor wasn't traced): as in
                    // the corridor's air.
                    let corridor_air = in_corridor_air(&corridors, gap_mid, u.perp(), a.thickness);
                    let crossing = !corridor_air && gap_between_crossing_walls(&pl.walls[..n], i, j, g0, g1, a.thickness.max(b.thickness));
                    if crossing && crossing_gaps.len() < MAX_OBJECTS && !crossing_gaps.iter().any(|o| same_gap(*o, (g0, g1), k)) {
                        crossing_gaps.push((g0, g1));
                    }
                    let in_air = corridor_air || crossing;
                    let no_header = in_air || gap_crossed(&pl.walls[..n], i, j, g0, g1);
                    if gaps.len() < MAX_OBJECTS {
                        gaps.push((i, g0, g1, a.thickness, no_header, in_air));
                    }
                }
            }
        }
    }
    if wide_glazed > 0 {
        notes.push(format!(
            "{}: {wide_glazed} gaps in a wall line wider than an opening ({:.0}') with glazing drawn across them, parted at mullions, taken as openings (a storefront run, Q6904).",
            level.name,
            oz.max_ft
        ));
    }
    // Each slot filled full height (found from either piece: filled once).
    let mut filled: Vec<(Vec2, Vec2)> = Vec::new();
    for (i, g0, g1) in slots {
        if filled.len() >= MAX_OBJECTS || filled.iter().any(|f| same_gap(*f, (g0, g1), k)) {
            continue;
        }
        if let Some(w) = pl.walls.get_mut(i) {
            let top = w.top;
            w.extra.push((g0, g1, pl.z0, top));
            filled.push((g0, g1));
        }
    }
    if !filled.is_empty() {
        notes.push(format!(
            "{}: {} slots between pieces of a wall line narrower than an opening (a mullion, a post, a joint) built solid.",
            level.name,
            filled.len()
        ));
    }
    // Outside: no other wall, and no other wall's opening, across one side of it past its face.
    let openings_of_walls: Vec<(Vec2, Vec2, f64)> = gaps.iter().take(MAX_OBJECTS).map(|(_, g0, g1, t, ..)| (*g0, *g1, *t)).collect();
    let outside = |p: Vec2, nrm: Vec2, t: f64, walls: &[PlanWall]| faces_outside(p, nrm, t, k, walls, &openings_of_walls);
    // The swings drawn on the level (arcs and flattened arcs of a door's sweep and radius), for
    // the gaps to hang doors from.
    // Not a swing the openings pass found no door (Q6699): narrower than a door, or a stall's,
    // and the door schedule tags none of them.
    let (swings, circle_pieces) = drawn_swings_counted(&ents, k);
    if circle_pieces > 0 {
        notes.push(format!(
            "{}: {circle_pieces} arcs that are pieces of one circle (one centre and radius, apart from each other: a round outline drawn around equipment, a fixture or a turning space) not taken for door swings.",
            level.name
        ));
    }
    let swings: Vec<_> = swings
        .into_iter()
        .filter(|sw| !not_door_swings.contains(&sw.handle) && (op_marks.contains_key(&sw.handle) || narrowest.is_none_or(|n| sw.r >= n)))
        .collect();
    // The window tags on the level: the schedule's tags of window rows and the texts that read
    // as window marks, each with its mark and the row's width when the schedule gives one.
    let row_width = |mark: &str| g.spec.as_ref().and_then(|sp| window_row(sp, mark)).and_then(|r| r.width_in).map(|w| w * k);
    // A tag printed on another sheet registered onto the level's plan (an enlarged plan) is put
    // onto the plan (Q6730), as a door's is.
    // A tag the schedules read is a window's only in the set's window tag symbol, when the
    // schedule draws its marks in one (Q6910).
    // A tag another plan of the level prints (Q6930) types the opening the plan draws by it; its
    // symbol is looked for where it is printed, on its own sheet.
    let tag_symbol = g.spec.as_ref().and_then(|sp| sp.schedule.window_tag.clone());
    // A build before the sheets are registered (the job's first): registered by their tags here,
    // as the identity pass registers them after it.
    let registered_now = g
        .spec
        .as_ref()
        .filter(|sp| {
            sp.sheets.iter().all(|l| l.registration.is_none())
                && sp.schedule.rows.iter().any(|r| r.kind == cadaddy_walk3d::FamilyKind::Window)
                && !sp.schedule.tags.is_empty()
        })
        .and_then(|sp| super::identity::registered_now(d, sp, upf));
    // The marks of tags that only type here but are the plan's own once the registration is
    // stored (Q6955): `promote`d ones are the plan's own now.
    let mut full_once_stored: Vec<String> = Vec::new();
    let level_tags: Vec<doortags::TagPoint> = match &registered_now {
        Some(sp) => {
            let mut tags = doortags::level_tag_points_by(sp, level, cadaddy_walk3d::FamilyKind::Window, true);
            let stored = doortags::level_tag_points_by(sp, level, cadaddy_walk3d::FamilyKind::Window, false);
            for t in tags.iter_mut().filter(|t| t.types_only) {
                if !stored.iter().any(|o| std::ptr::eq(o.tag, t.tag) && !o.types_only) {
                    continue;
                }
                let mark = t.tag.mark.trim().to_ascii_uppercase();
                if promote.contains(&mark) {
                    t.types_only = false;
                } else if !full_once_stored.contains(&mark) {
                    full_once_stored.push(mark);
                }
            }
            tags
        }
        None => g.spec.iter().flat_map(|sp| doortags::level_tag_points(sp, level, cadaddy_walk3d::FamilyKind::Window)).collect(),
    };
    let symbol_shapes = tag_symbol.as_ref().map(|_| super::windowtypes::TagShapes::of(d, &ents));
    // Each other plan's tag outlines and the symbol it draws window marks in: the schedule's,
    // else the one the plan itself draws only window marks in (Q6930: its keynotes, section
    // bubbles and door numbers stand in others).
    let window_marks: Vec<String> = g
        .spec
        .iter()
        .flat_map(|sp| sp.schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window).map(|r| r.mark.trim().to_ascii_uppercase()))
        .collect();
    let mut other_sheets: Vec<([f64; 4], super::windowtypes::TagShapes, Option<String>)> = Vec::new();
    for rect in level_tags.iter().filter(|t| t.types_only).filter_map(|t| t.printed_on) {
        if other_sheets.iter().any(|(r, ..)| *r == rect) || other_sheets.len() >= MAX_OTHER_PLANS {
            continue;
        }
        let on: Vec<&Arc<Entity>> = d
            .model
            .iter()
            .filter(|e| {
                let c = cadaddy_doc::entity_bounds(d, e, 0).center();
                c.x >= rect[0].min(rect[2]) && c.x <= rect[0].max(rect[2]) && c.y >= rect[1].min(rect[3]) && c.y <= rect[1].max(rect[3])
            })
            .take(MAX_OBJECTS)
            .collect();
        let symbol = tag_symbol.clone().or_else(|| super::windowtypes::plan_window_symbol(d, &on, &|t| window_marks.iter().any(|m| m == t)));
        other_sheets.push((rect, super::windowtypes::TagShapes::of(d, &on), symbol));
    }
    let window_tags: Vec<WindowTag> = level_tags
        .iter()
        .filter(|t| {
            // Another plan's mark is a window's only in the symbol it draws window marks in: a
            // finish plan's wall code (W-1) or a keynote is another of its marks.
            if t.types_only {
                let printed = Vec2::new(t.tag.at[0], t.tag.at[1]);
                return other_sheets.iter().find(|(r, ..)| Some(*r) == t.printed_on).is_some_and(|(_, shapes, symbol)| {
                    symbol.as_deref().is_some_and(|sym| shapes.in_symbol(printed, 0.0, &t.tag.mark, sym, MAX_TAG_RADIUS_IN * k))
                });
            }
            window_mark_by_prefix(&t.tag.mark)
                || tag_symbol
                    .as_deref()
                    .is_none_or(|sym| symbol_shapes.as_ref().is_some_and(|s| s.in_symbol(t.at, 0.0, &t.tag.mark, sym, MAX_TAG_RADIUS_IN * k)))
        })
        .map(|t| (t.at, t.tag.mark.clone(), t.types_only))
        .chain(window_marks_drawn(d, g.spec.as_ref(), &ents).into_iter().map(|(at, mark)| (at, mark, false)))
        .filter(|(p, ..)| p.is_finite())
        .take(MAX_WINDOW_TAGS)
        .map(|(at, mark, types_only)| WindowTag { at, width: row_width(&mark), mark: mark.to_ascii_uppercase(), types_only })
        .fold(Vec::new(), |mut acc: Vec<WindowTag>, t| {
            // One tag read twice (its text and its symbol block's attribute, Q6910) is one tag.
            if !acc.iter().any(|o| o.mark == t.mark && o.at.dist(t.at) <= SAME_TAG_IN * k) {
                acc.push(t);
            }
            acc
        });
    // Gaps between two walls crossing their line at both ends that face the outside: a window
    // there when the plan draws one in them (Q6510), whatever crosses their ends.
    let crossing_out: Vec<usize> = gaps
        .iter()
        .enumerate()
        .filter(|(_, (_, g0, g1, t, _, in_air))| {
            *in_air
                && crossing_gaps.iter().any(|c| same_gap(*c, (*g0, *g1), k))
                && outside((*g0 + *g1) * 0.5, ((*g1 - *g0) * (1.0 / g0.dist(*g1).max(1e-12))).perp(), *t, &pl.walls)
        })
        .map(|(n, _)| n)
        .take(MAX_OBJECTS)
        .collect();
    // The level's gaps in outside walls, and those a window tag marks.
    let mut outside_gaps: Vec<(Vec2, Vec2, f64)> = gaps
        .iter()
        .filter(|(_, g0, g1, t, _, in_air)| {
            !*in_air && outside((*g0 + *g1) * 0.5, ((*g1 - *g0) * (1.0 / g0.dist(*g1).max(1e-12))).perp(), *t, &pl.walls)
        })
        .map(|(_, g0, g1, t, ..)| (*g0, *g1, *t))
        .take(MAX_OBJECTS)
        .collect();
    // The lines glazing may be drawn with: the level's, and those inside the window-sized blocks
    // it inserts in its outside walls' gaps (a print's repeated window symbol arrives as a block,
    // Q6369).
    let glaze_segs = {
        let mut looked: Vec<(Vec2, Vec2, f64)> = outside_gaps.clone();
        looked.extend(crossing_out.iter().filter_map(|n| gaps.get(*n)).map(|(_, g0, g1, t, ..)| (*g0, *g1, *t)));
        glazing_segments(d, &ents, &all_segs, &looked, k)
    };
    // Glazing lines across one, or a window tag in it, win over the walls crossing its ends: an
    // outside wall's window opening (a corridor's end window between its two walls, Q6510).
    let mut crossing_windows = 0usize;
    for n in &crossing_out {
        let Some(gap) = gaps.get_mut(*n) else { continue };
        let (_, g0, g1, t, _, in_air) = gap;
        let tagged = window_tags.iter().any(|tag| !tag.types_only && tag_in_gap(tag.at, *g0, *g1, TAG_REACH_IN * k));
        if tagged || glazed(&glaze_segs, *g0, *g1, *t, k) {
            *in_air = false;
            crossing_gaps.retain(|c| !same_gap(*c, (*g0, *g1), k));
            outside_gaps.push((*g0, *g1, *t));
            crossing_windows += 1;
        }
    }
    if crossing_windows > 0 {
        notes.push(format!(
            "{}: {crossing_windows} gaps in outside walls between two walls that cross their line at both ends have glazing or a window tag drawn in them: window openings (the window drawn wins over the walls crossing its ends).",
            level.name
        ));
    }
    // What each tag marks: the outside gap it is by (filling it, or its type's width centred in a
    // wider one), else nothing yet (the tags left over are placed after the gaps).
    let fits = window_tag_fits(&window_tags, &outside_gaps, k);
    // The window a gap holds by its tag: the tag's mark and the window's width.
    let gap_fit = |g0: Vec2, g1: Vec2| -> Option<(String, f64)> {
        window_tags.iter().zip(&fits.per_tag).find_map(|(tag, f)| {
            let f = f.as_ref()?;
            let (a, b, _) = outside_gaps.get(f.gap)?;
            same_gap((*a, *b), (g0, g1), k).then(|| (tag.mark.clone(), f.width))
        })
    };
    // A gap is a window by a tag the plan prints by it; another plan's tag only types it.
    let gap_tagged = |g0: Vec2, g1: Vec2| {
        window_tags.iter().zip(&fits.per_tag).any(|(tag, f)| {
            !tag.types_only && f.as_ref().and_then(|f| outside_gaps.get(f.gap)).is_some_and(|(a, b, _)| same_gap((*a, *b), (g0, g1), k))
        })
    };
    // The outside openings the plan draws or tags a window in: a window drawn or tagged once
    // stands for the openings of its width in the level's outside walls (a typical window), of
    // its type and width (the opening's width, glazing; gap width, mark, window width).
    let typicals: Vec<(f64, Option<String>, f64)> = outside_gaps
        .iter()
        .filter_map(|(g0, g1, t)| {
            let gw = g0.dist(*g1);
            let glazing = || glazed(&glaze_segs, *g0, *g1, *t, k);
            match gap_fit(*g0, *g1) {
                Some((mark, w)) if gap_tagged(*g0, *g1) || glazing() => Some((gw, Some(mark), w)),
                _ => glazing().then_some((gw, None, gw)),
            }
        })
        .take(64)
        .collect();
    let tagged_widths: Vec<f64> = typicals.iter().map(|t| t.0).collect();
    // The typical window an opening `w` wide is: the first drawn one of its width.
    let typical_of = |w: f64| typicals.iter().find(|t| (t.0 - w).abs() <= TYPICAL_WIDTH_IN * k);
    // A mark's head and sill above the floor (drawing units), from its schedule row (and the
    // family its type names); a storefront's sill at the floor when the row gives none.
    let mark_heights = |mark: &str| -> (Option<f64>, Option<f64>) { window_heights(g.spec.as_ref(), mark, upf) };
    // The set's window types (Q6711): a window drawn with no tag is the type of its width, else
    // takes the head and sill most types share (never the default 5'-0" opening when the set
    // types its windows).
    let types = window_types(g.spec.as_ref(), k);
    let usual_heights = usual_type_heights(g.spec.as_ref(), &types, upf);
    // The window unit drawn in a stretch `a`–`b` of a wall `t` deep (Q6911): where along it (from
    // `a`) the unit starts and stops.
    let unit_in = |a: Vec2, b: Vec2, t: f64| -> Option<(f64, f64)> {
        let len = a.dist(b);
        if !(len.is_finite() && len > 1e-9) {
            return None;
        }
        let u = (b - a) * (1.0 / len);
        units.iter().find_map(|(p, q, ut)| {
            let ul = p.dist(*q);
            let (s0, s1) = (u.dot(*p - a).min(u.dot(*q - a)), u.dot(*p - a).max(u.dot(*q - a)));
            let m = (s0 + s1) / 2.0;
            let in_line = ul > 1e-9 && u.cross((*q - *p) * (1.0 / ul)).abs() <= 0.02 && u.perp().dot(p.mid(*q) - a).abs() <= (t + ut) / 2.0;
            (in_line && m > 0.0 && m < len).then(|| (s0.max(0.0), s1.min(len)))
        })
    };
    // (Each gap is found from both its pieces: counted once.)
    let mut bare_outside_gaps: Vec<(Vec2, Vec2)> = Vec::new();
    // Gaps with no door or window built as a cased opening (a header at the door head), listed
    // with their reason so each can be checked against the plan (Q6726).
    let mut cased: Vec<(Vec2, Vec2)> = Vec::new();
    let (mut drawn_windows, mut typical_windows): (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) = (Vec::new(), Vec::new());
    let count_once = |v: &mut Vec<(Vec2, Vec2)>, g: (Vec2, Vec2)| {
        if v.len() < MAX_OBJECTS && !v.iter().any(|o| same_gap(*o, g, k)) {
            v.push(g);
        }
    };
    for (wi, g0, g1, t, no_header, in_air) in gaps {
        let width = g0.dist(g1);
        let u = (g1 - g0) * (1.0 / width.max(1e-12));
        // A wall meeting the gap end-on (a demising wall between two rooms' windows) parts it: a
        // pier the wall's width, full height, and an opening each side of it. Inside, a wall
        // running across the gap parts it too (a demising wall between two units' entry doors);
        // across an outside wall's gap it is a mullion's or the frame's.
        let is_outside = !in_air && outside((g0 + g1) * 0.5, u.perp(), t, &pl.walls);
        let crossing_parts = !is_outside;
        let mut piers: Vec<(f64, f64)> = pl
            .walls
            .iter()
            .enumerate()
            .filter(|(ci, c)| *ci != wi && u.cross(c.b - c.a).abs() > 0.5 * c.a.dist(c.b))
            .filter_map(|(_, c)| {
                // Where its centreline crosses the gap's line, else the end that meets it.
                let n = u.perp();
                let (da, db) = (n.dot(c.a - g0), n.dot(c.b - g0));
                let hit = if da * db < 0.0 && crossing_parts {
                    Some(c.a + (c.b - c.a) * (da / (da - db)))
                } else {
                    [c.a, c.b].into_iter().find(|e| seg_dist(*e, g0, g1) <= c.thickness / 2.0 + t)
                };
                hit.and_then(|e| {
                    let s = u.dot(e - g0);
                    (s > 0.1 * width && s < 0.9 * width).then(|| ((s - c.thickness / 2.0).max(0.0), (s + c.thickness / 2.0).min(width)))
                })
            })
            .take(16)
            .collect();
        piers.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spans: Vec<(f64, f64)> = Vec::new();
        let mut from = 0.0;
        for (p0, p1) in &piers {
            if *p0 > from {
                spans.push((from, *p0));
            }
            from = from.max(*p1);
        }
        spans.push((from, width));
        // Covered by a door found from its swing already: hung at the gap, its frame along the
        // gap's line. A door in a wall meeting the gap's end (its jamb by the gap) is that wall's,
        // and makes no door opening of this gap (Q6728: a header was built over it, a hole below).
        let hinged = |l: &&Leaf| !l.window && (seg_dist(l.a, g0, g1) <= t || l.a.dist(g0) <= t || l.a.dist(g1) <= t);
        let covered = pl.leaves.iter().filter(hinged).any(|l| door_along(l, g0, u, t));
        // A door hung at the gap's end in the wall meeting it still says the gap is a passage by
        // a door, no window opening (as before Q6728: Q6756).
        let by_a_door = pl.leaves.iter().any(|l| hinged(&l));
        // A door swing (an arc, or a polyline of chords) hung from a jamb of the gap or of an
        // opening a pier parts off: its hinge there, its leaf that opening wide (or half of it, a
        // pair's). Not any curve about that far from it (furniture, text, a fixture by a wide
        // opening) (Q5273). A swing that hangs a door already hangs no second one: a gap its own
        // door doesn't cover takes no door from the swing of a door in another wall (Q6756).
        let mut leaves = Vec::new();
        for &(s0, s1) in &spans {
            let (j0, j1) = (g0 + u * s0, g0 + u * s1);
            let span = s1 - s0;
            let mut leaf = None;
            for sw in swings.iter().filter(|sw| covered || !swing_hangs_a_door(sw, &pl.leaves, k)) {
                for (jamb, along) in [(j0, u), (j1, -u)] {
                    let leaf_fits = (sw.r - span).abs() <= 0.2 * span + t || (sw.r - span / 2.0).abs() <= 0.1 * span + t;
                    // It shuts across this opening: an end of its arc on the gap's line, a leaf
                    // from the hinge into the opening (not a swing hinged by the jamb that shuts
                    // along another wall, or whose open leaf rests along this line's other way).
                    let shuts = sw.ends.iter().any(|e| u.perp().dot(*e - jamb).abs() <= t + 2.0 * k && along.dot(*e - sw.c) >= 0.7 * sw.r);
                    if sw.c.dist(jamb) <= t + 2.0 * k && leaf_fits && shuts {
                        // The open end: the end farthest from the wall line.
                        let open =
                            if u.perp().dot(sw.ends[0] - jamb).abs() >= u.perp().dot(sw.ends[1] - jamb).abs() { sw.ends[0] } else { sw.ends[1] };
                        let out = (open - jamb) * (1.0 / open.dist(jamb).max(1e-12));
                        let inset = along * (LEAF_IN * k / 2.0);
                        // A leaf half the opening is one of a pair (Q6729): both leaves, the other
                        // hung at the far jamb (drawn there or not), not one leaf the opening wide.
                        let half = (sw.r - span / 2.0).abs() < (sw.r - span).abs();
                        let pair = half.then(|| {
                            let far = if jamb.dist(j0) <= jamb.dist(j1) { j1 } else { j0 };
                            let hinge = far - inset;
                            (hinge, hinge + out * (span / 2.0))
                        });
                        let reach = if half { span / 2.0 } else { span };
                        leaf = Some((jamb + inset, jamb + inset + out * reach, sw.handle, along, (j0, j1), pair));
                    }
                }
            }
            leaves.extend(leaf);
        }
        let Some(w) = pl.walls.get(wi) else { continue };
        let source = w.source;
        let (z0, top) = (pl.z0, w.top);
        // A window only where the plan draws one (Q6293): glazing lines across the opening, or a
        // window tag by it. An outside wall's gap with neither is an opening, as inside.
        let window_spans: Vec<Option<WindowBy>> = if is_outside && !in_air && leaves.is_empty() && !by_a_door {
            spans
                .iter()
                .map(|&(s0, s1)| {
                    if gap_tagged(g0, g1) || glazed(&glaze_segs, g0 + u * s0, g0 + u * s1, t, k) || unit_in(g0 + u * s0, g0 + u * s1, t).is_some() {
                        Some(WindowBy::Drawn)
                    } else if s1 - s0 >= MIN_WINDOW_IN * k && tagged_widths.iter().any(|w| (w - (s1 - s0)).abs() <= TYPICAL_WIDTH_IN * k) {
                        Some(WindowBy::Typical)
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut extra = Vec::new();
        if !leaves.is_empty() || covered {
            // The door's header over the spans that hold a door, up to the wall parting the gap
            // (Q6616). A span past that wall with no door of its own is a gap of its own: a
            // cased opening's header when nothing crosses the gap and it is an opening's width,
            // else open (the room beyond the crossing wall).
            let door_in = |s0: f64, s1: f64| {
                spans.len() == 1
                    || leaves.iter().any(|(.., (j0, j1), _)| {
                        let m = u.dot((*j0 + *j1) * 0.5 - g0);
                        m > s0 && m < s1
                    })
                    || pl.leaves.iter().any(|l| {
                        let (f0, f1) = l.frame.unwrap_or((l.a, l.b));
                        let m = (f0 + f1) * 0.5;
                        !l.window && seg_dist(m, g0, g1) <= t + l.a.dist(l.b) && {
                            let s = u.dot(m - g0);
                            s > s0 && s < s1
                        }
                    })
            };
            // The doors' frames along the gap (from its start): the new leaves', and those of the
            // doors found from their swings whose frames lie on its line.
            let frames: Vec<(f64, f64)> = leaves
                .iter()
                .filter(|_| !covered)
                .map(|(.., (j0, j1), _)| (*j0, *j1))
                .chain(pl.leaves.iter().filter(|l| !l.window).filter_map(|l| l.frame))
                .filter(|(f0, f1)| u.perp().dot(*f0 - g0).abs() <= t && u.perp().dot(*f1 - g0).abs() <= t)
                .map(|(f0, f1)| (u.dot(f0 - g0).min(u.dot(f1 - g0)), u.dot(f0 - g0).max(u.dot(f1 - g0))))
                .filter(|(f0, f1)| *f1 > 0.0 && *f0 < width)
                .take(64)
                .collect();
            for &(s0, s1) in &spans {
                let (a, b) = (g0 + u * s0, g0 + u * s1);
                let with_door = door_in(s0, s1);
                if with_door || (!no_header && s1 - s0 <= 8.0 * upf) {
                    extra.push((a, b, z0 + pl.door_head, top));
                } else {
                    parted_open += 1;
                }
                // A door's opening is its frame, not the plan's gap (Q6728): the span's stretches
                // beside the doors in it (the gap drawn wider than the door, two doors in one gap)
                // are wall, solid up to the header.
                if with_door {
                    for (f0, f1) in beside_frames(s0, s1, &frames, DOOR_GAP_FILL_MIN_IN * k) {
                        extra.push((g0 + u * f0, g0 + u * f1, z0, z0 + pl.door_head));
                        door_gap_fills.0 += 1;
                        door_gap_fills.1 += f1 - f0;
                    }
                }
            }
            if !leaves.is_empty() {
                extra.extend(piers.iter().map(|(p0, p1)| (g0 + u * *p0, g0 + u * *p1, z0, top)));
            }
            for (a, b, h, along, frame, pair) in leaves.into_iter().filter(|_| !covered) {
                pl.leaves.push(Leaf {
                    a,
                    b,
                    window: false,
                    thickness: t,
                    source: h,
                    head: None,
                    sill: None,
                    along: Some(along),
                    pair,
                    frame: Some(frame),
                    mark: None,
                    basis: None,
                    at_tag: None,
                    lift: 0.0,
                    storefront: None,
                });
                doors += 1;
            }
        } else if window_spans.iter().any(Option::is_some) {
            // (A gap in a corridor's air is inside the building, whatever a ray finds.)
            extra.extend(piers.iter().map(|(p0, p1)| (g0 + u * *p0, g0 + u * *p1, z0, top)));
            let single = spans.len() == 1;
            for ((s0, s1), by) in spans.into_iter().zip(window_spans) {
                let (a, b) = (g0 + u * s0, g0 + u * s1);
                if s1 - s0 < MIN_WINDOW_IN * k {
                    extra.push((a, b, z0, top));
                    continue;
                }
                let Some(by) = by else {
                    // Beside a window, a span with no glazing is a cased opening.
                    extra.push((a, b, z0 + pl.door_head, top));
                    continue;
                };
                // Its type: the tag's mark and width, else the typical window's of the opening's
                // width, else the scheduled type of its width (Q6711); glazing alone gives none.
                // A window unit drawn in the span (Q6911) is the window: its own width, where it
                // stands in the opening.
                // (Tagged on another plan of the level only, Q6930: the unit is where it stands.)
                let unit = if matches!(by, WindowBy::Drawn) && (gap_fit(g0, g1).is_none() || !gap_tagged(g0, g1)) { unit_in(a, b, t) } else { None };
                // Of the types scheduled at one width, one no window of the level has yet before
                // any repeats (Q6911): each scheduled type is a window at least once.
                let built = |m: &str| pl.leaves.iter().filter(|l| l.window && l.mark.as_deref() == Some(m)).count();
                let (mark, width, basis) = match by {
                    WindowBy::Drawn => match (gap_fit(g0, g1), unit) {
                        (Some((m, _)), Some((u0, u1))) => (Some(m), u1 - u0, WindowBasis::Tag),
                        (Some((m, w)), None) => (Some(m), w, WindowBasis::Tag),
                        (None, unit) => {
                            let w = unit.map_or(s1 - s0, |(u0, u1)| u1 - u0);
                            match type_of_width_spread(&types, w, k, &built) {
                                Some(m) => (Some(m), w, WindowBasis::GlazingType),
                                None => (None, w, WindowBasis::Glazing),
                            }
                        }
                    },
                    WindowBy::Typical => {
                        let ty = typical_of(s1 - s0);
                        let mark = ty.and_then(|t| t.1.clone()).or_else(|| type_of_width_spread(&types, s1 - s0, k, &built));
                        (mark, ty.map_or(s1 - s0, |t| t.2), WindowBasis::Typical)
                    }
                };
                match by {
                    WindowBy::Drawn => count_once(&mut drawn_windows, (a, b)),
                    WindowBy::Typical => count_once(&mut typical_windows, (a, b)),
                }
                // A window narrower than the opening it is in (its type's width, the plan's
                // opening wider: Q6311) stands in its middle, wall either side; a unit drawn in
                // it stands where it is drawn (Q6911).
                let (a, b) = if let Some((u0, u1)) = unit {
                    let (a2, b2) = (a + u * u0, a + u * u1);
                    if u0 > 0.0 {
                        extra.push((a, a2, z0, top));
                    }
                    if u1 < s1 - s0 {
                        extra.push((b2, b, z0, top));
                    }
                    (a2, b2)
                } else if single && width >= MIN_WINDOW_IN * k && width < (s1 - s0) - TYPICAL_WIDTH_IN * k {
                    let mid = (s0 + s1) / 2.0;
                    let (a2, b2) = (g0 + u * (mid - width / 2.0), g0 + u * (mid + width / 2.0));
                    extra.push((a, a2, z0, top));
                    extra.push((b2, b, z0, top));
                    (a2, b2)
                } else {
                    (a, b)
                };
                let (head, sill) = mark.as_deref().map_or((None, None), mark_heights);
                // A window of no type takes the types' usual head and sill (Q6711).
                let (head, sill, basis) = match (mark.is_none(), usual_heights) {
                    (true, Some((h, sl))) => (h, sl, if basis == WindowBasis::Glazing { WindowBasis::GlazingTypeHeights } else { basis }),
                    _ => (head, sill, basis),
                };
                // A glazed opening wider than a window unit is a storefront assembly (Q6904): the
                // mullions the plan draws in it; one of no type stands on the floor.
                let storefront = storefront::wide_enough(a.dist(b) / k).then(|| glazing(&glaze_segs, a, b, t, k).unwrap_or(0));
                let sill = if storefront.is_some() && mark.is_none() && sill.is_none() { Some(0.0) } else { sill };
                extra.push((a, b, z0, z0 + sill.unwrap_or(pl.sill)));
                extra.push((a, b, z0 + head.unwrap_or(pl.head), top));
                pl.leaves.push(Leaf {
                    a,
                    b,
                    window: true,
                    thickness: t,
                    source,
                    head,
                    sill,
                    along: None,
                    pair: None,
                    frame: Some((a, b)),
                    mark,
                    basis: Some(basis),
                    at_tag: None,
                    lift: 0.0,
                    storefront,
                });
                windows += 1;
            }
        } else {
            if !window_spans.is_empty() {
                count_once(&mut bare_outside_gaps, (g0, g1));
            }
            if no_header {
                corridor_gaps += 1;
            } else if width <= 8.0 * upf {
                extra.push((g0, g1, z0 + pl.door_head, top));
                count_once(&mut cased, (g0, g1));
            }
        }
        if let Some(w) = pl.walls.get_mut(wi) {
            w.extra.extend(extra.into_iter().filter(|(_, _, lo, hi)| hi > lo));
        }
    }
    // A window unit no gap took (Q6911: the short wall beyond it not read, a face of it drawn on
    // another layer): its wall built in line with the wall it stands proud of, from that wall's
    // end on to the wall crossing its other end (within a jamb's length), the unit's window cut
    // in it where the unit is drawn.
    let mut unit_walls = 0usize;
    for (p, q, _) in units.iter().take(MAX_UNITS) {
        if pl.leaves.iter().any(|l| l.window && seg_dist(p.mid(*q), l.a, l.b) <= l.thickness.max(k)) || pl.walls.len() >= MAX_OBJECTS {
            continue;
        }
        let Some((like, from, to)) = unit_wall(&pl.walls, *p, *q, k) else { continue };
        let Some(lw) = pl.walls.get(like) else { continue };
        let len = from.dist(to);
        if !(len.is_finite() && len > 1e-9) {
            continue;
        }
        let u = (to - from) * (1.0 / len);
        let (s0, s1) = (u.dot(*p - from).min(u.dot(*q - from)).max(0.0), u.dot(*p - from).max(u.dot(*q - from)).min(len));
        if s1 - s0 < MIN_WINDOW_IN * k {
            continue;
        }
        let built = |m: &str| pl.leaves.iter().filter(|l| l.window && l.mark.as_deref() == Some(m)).count();
        let mark = type_of_width_spread(&types, s1 - s0, k, &built);
        let basis = if mark.is_some() { WindowBasis::GlazingType } else { WindowBasis::GlazingTypeHeights };
        let (head, sill) = match mark.as_deref() {
            Some(m) => mark_heights(m),
            None => usual_heights.unwrap_or((None, None)),
        };
        let (a, b) = (from + u * s0, from + u * s1);
        let wall = PlanWall {
            a: from,
            b: to,
            thickness: lw.thickness,
            top: lw.top,
            source: lw.source,
            cuts: vec![Cut { s0, s1, window: true, head, sill, lift: 0.0 }],
            extra: Vec::new(),
            wall_type: lw.wall_type.clone(),
            fixed_top: lw.fixed_top,
            head: lw.head.clone(),
            basis: Some(UNIT_WALL_WHY),
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        let (thickness, source) = (wall.thickness, wall.source);
        pl.walls.push(wall);
        pl.leaves.push(Leaf {
            a,
            b,
            window: true,
            thickness,
            source,
            head,
            sill,
            along: None,
            pair: None,
            frame: Some((a, b)),
            mark,
            basis: Some(basis),
            at_tag: None,
            lift: 0.0,
            storefront: None,
        });
        count_once(&mut drawn_windows, (a, b));
        windows += 1;
        unit_walls += 1;
    }
    if unit_walls > 0 {
        notes.push(format!(
            "{}: {unit_walls} window units with no gap read round them (the wall beyond them not read): their wall built in line with the wall they stand proud of, the unit's window cut in it where drawn.",
            level.name
        ));
    }
    if !cased.is_empty() {
        let listed: Vec<String> = cased
            .iter()
            .take(MAX_CASED_LISTED)
            .map(|(a, b)| format!("({:.0},{:.0})-({:.0},{:.0}) {:.0} in", a.x, a.y, b.x, b.y, a.dist(*b) / k))
            .collect();
        notes.push(format!(
            "{}: {} gaps in a wall with no door or window drawn in them, nothing crossing them and no wider than 8', built as cased openings (inferred: a header at the door head): {}{}.",
            level.name,
            cased.len(),
            listed.join(", "),
            if cased.len() > listed.len() { ", …" } else { "" }
        ));
    }
    if corridor_gaps > 0 {
        notes.push(format!(
            "{}: {corridor_gaps} gaps between lined-up walls (across a corridor, or another wall across them) left open (no header).",
            level.name
        ));
    }
    if parted_open > 0 {
        notes.push(format!(
            "{}: {parted_open} stretches of a door's gap past a wall crossing it (no door of their own) left open: the door's header stops at that wall.",
            level.name
        ));
    }
    if door_gap_fills.0 > 0 {
        notes.push(format!(
            "{}: {} stretches ({:.1} ft) of door gaps beside their doors (the plan's gap wider than the door or doors in it) built solid up to the header: a wall's door opening is its door's frame (Q6728).",
            level.name,
            door_gap_fills.0,
            door_gap_fills.1 / upf
        ));
    }
    if !crossing_gaps.is_empty() {
        notes.push(format!(
            "{}: {} gaps between two walls that cross their line at both ends (a corridor between lined-up walls) taken as no opening: no window, no header.",
            level.name,
            crossing_gaps.len()
        ));
    }
    let (bare_gaps, drawn_windows, typical_windows) = (bare_outside_gaps.len(), drawn_windows.len(), typical_windows.len());
    if drawn_windows + typical_windows > 0 {
        notes.push(format!(
            "{}: windows in outside walls' gaps: {drawn_windows} drawn (glazing lines or a window tag by the gap), {typical_windows} inferred (no glazing or tag of their own, the width of a drawn one on the level: a typical window).",
            level.name
        ));
    }
    if bare_gaps > 0 {
        notes.push(format!(
            "{}: {bare_gaps} gaps in outside walls with no door or window drawn (no swing, no glazing lines, no window tag) left as open holes, listed for review.",
            level.name
        ));
    }
    // The tags no opening took (Q6311): a window built within the tag's reach with no tag of its
    // own (glazing, a typical one) is the tag's type; a window of the same mark there already is
    // the same window tagged twice; else, by an outside wall the plan draws through, the tag's
    // window is cut there at its type's width (an inferred position); else the tag has no wall to
    // host it (a finding).
    let reach = TAG_REACH_IN * k;
    // The level's typical window: the width most of the windows built in its openings have.
    let typical_width = {
        let ws: Vec<f64> = pl
            .leaves
            .iter()
            .filter(|l| l.window)
            .map(|l| l.a.dist(l.b))
            .filter(|w| w.is_finite() && *w >= MIN_WINDOW_IN * k)
            .take(MAX_WINDOW_TAGS)
            .collect();
        most_common_width(&ws, MARK_WIDTH_TOL_IN * k)
    };
    let mut no_host: Vec<(String, Vec2, &'static str)> = Vec::new();
    let mut other_plan_unused = 0usize;
    let mut open_ends = 0usize;
    let (mut in_drawn_openings, mut inside_windows) = (0usize, 0usize);
    for (tag, f) in window_tags.iter().zip(&fits.per_tag) {
        if f.is_some() {
            continue;
        }
        let near = |l: &Leaf| l.window && seg_dist(tag.at, l.a, l.b) <= reach;
        // A window of its mark by it: the tag is its basis, over the type its width gave (Q6930).
        if let Some(l) = pl.leaves.iter_mut().find(|l| near(l) && l.mark.as_deref() == Some(tag.mark.as_str())) {
            if l.basis == Some(WindowBasis::GlazingType) {
                l.basis = Some(WindowBasis::Tag);
            }
            continue;
        }
        let untyped = pl
            .leaves
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                near(l)
                    && l.basis.is_none_or(|b| {
                        !matches!(
                            b,
                            WindowBasis::Tag
                                | WindowBasis::TagOnWall
                                | WindowBasis::TagJambs
                                | WindowBasis::TagTypicalWidth
                                | WindowBasis::TagOpening
                        )
                    })
            })
            .min_by(|x, y| seg_dist(tag.at, x.1.a, x.1.b).total_cmp(&seg_dist(tag.at, y.1.a, y.1.b)))
            .map(|(i, _)| i);
        if let Some(l) = untyped.and_then(|i| pl.leaves.get_mut(i)) {
            l.mark = Some(tag.mark.clone());
            l.basis = Some(WindowBasis::Tag);
            continue;
        }
        // Printed on another plan of the level (Q6930): no window the plan draws by it to type.
        if tag.types_only {
            other_plan_unused += 1;
            continue;
        }
        let on_outside = |p: Vec2, nrm: Vec2, t: f64| outside(p, nrm, t, &pl.walls);
        let any_wall = |_: Vec2, _: Vec2, _: f64| true;
        // Its width: its type's (the schedule row, its tags' openings); else, for a mark with
        // neither (Q6369), the jambs the plan draws across the wall at the tag, else the level's
        // typical window. A tag with no width is still a window the plan draws.
        let known = fits.width_of(&tag.mark);
        // The openings the plan draws (jambs across the wall) in the wall the tag is printed by,
        // the best first for its window ([`drawn_openings`]).
        let openings_by = |holds: &dyn Fn(Vec2, Vec2, f64) -> bool| -> Vec<(DrawnOpening, f64)> {
            host_wall(&pl.walls, tag.at, MIN_WINDOW_IN * k, reach, k, min_gap, holds)
                .and_then(|h| pl.walls.get(h.wall).map(|w| drawn_openings(&all_segs, w, h.at, k, reach, known)))
                .unwrap_or_default()
                .into_iter()
                .map(|o| (o, known.unwrap_or(o.width())))
                .collect()
        };
        // The window stands in the opening drawn for it nearest its tag, centred in it, never at
        // the tag (Q6730; Q6450 for a mark sized by its jambs): its type's width there, else the
        // opening's.
        let basis_in_opening = if known.is_some() { WindowBasis::TagOpening } else { WindowBasis::TagJambs };
        let mut placed: Option<(WindowHost, f64, WindowBasis)> = openings_by(&on_outside)
            .into_iter()
            .find_map(|(o, width)| host_wall(&pl.walls, o.mid, width, reach, k, min_gap, &on_outside).map(|h| (h, width, basis_in_opening)));
        // No opening drawn for it: at its tag's foot, its type's width, else the level's typical
        // window's.
        let at_tag = match known {
            Some(w) => Some((w, WindowBasis::TagOnWall)),
            None => typical_width.map(|w| (w, WindowBasis::TagTypicalWidth)),
        };
        if placed.is_none() {
            let Some((width, basis)) = at_tag else {
                no_host.push((
                    tag.mark.clone(),
                    tag.at,
                    "no width: no schedule row, no opening of its own, no jambs drawn and no other window on the level",
                ));
                continue;
            };
            placed = host_wall(&pl.walls, tag.at, width, reach, k, min_gap, &on_outside).map(|h| (h, width, basis));
        }
        if placed.is_none() {
            let width = at_tag.map_or(0.0, |(w, _)| w);
            // No wall drawn to hold it: at an open end of the plan, the end wall the plan leaves
            // out is built, the tag's window in it (Q6510).
            if let Some(end) = open_end(&pl.walls, tag.at, width, reach, k, &on_outside)
                && let Some(like) = pl.walls.get(end.like)
                && pl.walls.len() < MAX_OBJECTS
            {
                let (head, sill) = mark_heights(&tag.mark);
                let len = end.a.dist(end.b).max(1e-12);
                let u = (end.b - end.a) * (1.0 / len);
                let (a, b) = (end.a + u * end.w0, end.a + u * end.w1);
                let wall = PlanWall {
                    a: end.a,
                    b: end.b,
                    thickness: end.thickness,
                    top: like.top,
                    source: like.source,
                    cuts: vec![Cut { s0: end.w0, s1: end.w1, window: true, head, sill, lift: 0.0 }],
                    extra: Vec::new(),
                    wall_type: like.wall_type.clone(),
                    fixed_top: like.fixed_top,
                    head: like.head.clone(),
                    basis: Some(OPEN_END_WALL_WHY),
                    edit: None,
                    faces: [0, 0],
                    fit: None,
                };
                let source = wall.source;
                pl.walls.push(wall);
                pl.leaves.push(Leaf {
                    a,
                    b,
                    window: true,
                    thickness: end.thickness,
                    source,
                    head,
                    sill,
                    along: None,
                    pair: None,
                    frame: Some((a, b)),
                    mark: Some(tag.mark.clone()),
                    basis: Some(WindowBasis::TagOpenEnd),
                    at_tag: None,
                    lift: 0.0,
                    storefront: None,
                });
                windows += 1;
                open_ends += 1;
                continue;
            }
            // Not by an outside wall: an inside wall the tag is printed by with an opening of the
            // window's own width drawn in it (an inside window, often tagged only on an enlarged
            // plan, Q6730).
            if let Some(want) = known {
                let tol = MARK_WIDTH_TOL_IN * k;
                placed = openings_by(&any_wall).into_iter().filter(|(o, _)| (o.width() - want).abs() <= tol).find_map(|(o, width)| {
                    host_wall(&pl.walls, o.mid, width, reach, k, min_gap, &any_wall).map(|h| (h, width, WindowBasis::TagOpening))
                });
                if placed.is_some() {
                    inside_windows += 1;
                }
            }
        }
        let Some((host, width, basis)) = placed else {
            no_host.push((tag.mark.clone(), tag.at, "no outside wall within its reach to hold it"));
            continue;
        };
        if set_window(&mut pl, &host, width, Some(tag.mark.clone()), basis, mark_heights(&tag.mark)) {
            windows += 1;
            if basis == WindowBasis::TagOpening {
                in_drawn_openings += 1;
            }
        }
    }
    if in_drawn_openings > 0 {
        notes.push(format!(
            "{}: {in_drawn_openings} window tags by walls the plan draws through set their windows in the openings drawn for them (jambs across the wall, the nearest to the tag), centred there, not at the tags ({inside_windows} in inside walls).",
            level.name
        ));
    }
    if open_ends > 0 {
        notes.push(format!(
            "{}: {open_ends} open ends of the plan (two walls ending at the outside, no wall drawn across them) with a window tag at them: the end wall built (inferred) with the tag's window in it.",
            level.name
        ));
    }
    // The doors the door schedule tags where the plan draws no opening (Q6609): built at their
    // tags, in the wall there, else on the line drawn there.
    if let (Some(sp), Some(rule)) = (g.spec.as_ref(), doortags::DoorRule::load()) {
        let tags = doortags::level_tags(sp, level, rule.connect_ft * upf);
        if !tags.is_empty() {
            // The plan's lines and their extents, worked out once (only a tag no door answers
            // asks).
            let boxes: std::cell::OnceCell<Vec<(cadaddy_geom::Bounds2, &Arc<Entity>)>> = std::cell::OnceCell::new();
            let lines = |at: Vec2, r: f64| -> Vec<(super::perceive::geometry::Seg, Handle)> {
                let boxes = boxes.get_or_init(|| {
                    ents.iter()
                        .filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_)))
                        .map(|e| (cadaddy_doc::entity_bounds(d, e, 0), *e))
                        .filter(|(b, _)| !b.is_empty())
                        .collect()
                });
                boxes
                    .iter()
                    .filter(|(b, _)| at.x >= b.min.x - r && at.x <= b.max.x + r && at.y >= b.min.y - r && at.y <= b.max.y + r)
                    .take(MAX_OBJECTS)
                    .flat_map(|(_, e)| segments(&[*e]).into_iter().map(move |sg| (sg, e.handle)))
                    .collect()
            };
            let report = doortags::build(&mut pl, &tags, sp, &lines, &rule, k, min_gap);
            doors += report.built.len();
            if !report.built.is_empty() {
                let on = |p: doortags::Placed| report.built.iter().filter(|b| b.2 == p).count();
                notes.push(format!(
                    "{}: {} doors the door schedule tags where the plan draws no opening built at their tags ({} cut into the wall there, {} set on the line drawn there, {} at the tag alone): the schedule's size, inferred position ({}).",
                    level.name,
                    report.built.len(),
                    on(doortags::Placed::OnWall),
                    on(doortags::Placed::OnLine),
                    on(doortags::Placed::AtTag),
                    doortags::RULE_ID
                ));
            }
            pl.door_tags = report;
        }
    }
    // The openings the plan draws in outside walls it draws through (jambs across the wall) with
    // no tag of their own (Q6730): the width of the tagged windows on the same facade (that wall
    // line), that window (inferred: a typical window, its type the facade's identical openings').
    let mut untagged = 0usize;
    for (host, width, mark) in untagged_openings(&pl, &all_segs, k, min_gap, &|p, nrm, t, walls| outside(p, nrm, t, walls)) {
        if set_window(&mut pl, &host, width, Some(mark.clone()), WindowBasis::Typical, mark_heights(&mark)) {
            windows += 1;
            untagged += 1;
        }
    }
    if untagged > 0 {
        notes.push(format!(
            "{}: {untagged} untagged openings drawn in outside walls (jambs across a wall drawn through) the width of the tagged windows on the same facade built as that window (inferred, a typical window; the elevations' glazing confirms them).",
            level.name
        ));
    }
    // The scheduled storefront types no plan tags anywhere (Q6955): each set in the outside wall
    // run as long as it is wide, with no other opening in it (inferred, its basis the schedule).
    let plan_lines: Vec<(Vec2, Vec2)> = all_segs.iter().map(|sg| (sg.a, sg.b)).collect();
    let by_width =
        schedule_types_by_width(&mut pl, g.spec.as_ref(), &plan_lines, k, min_gap, &|p, nrm, t, walls| outside(p, nrm, t, walls), &mark_heights);
    windows += by_width.len();
    if !by_width.is_empty() {
        notes.push(format!(
            "{}: {} scheduled storefront types no plan tags set in the outside wall run as long as each is wide, no other opening in it ({}; inferred from the schedule by width, review against the elevations).",
            level.name,
            by_width.len(),
            by_width.iter().map(|(m, len)| format!("{m} in a {:.1} ft run", len / (12.0 * k))).collect::<Vec<_>>().join(", ")
        ));
    }
    // Dashed outlines the plan notes as wall or soffit above an opening: the wall over the
    // opening, from its head up (Q6823).
    let above = above::walls_above(d, &ents, &all_segs, level.region, g.spec.as_ref(), &mut pl, (lim.min_thick, lim.max_thick), upf);
    notes.extend(above::notes(&level.name, &above, k, upf));
    let mut same = Vec::new();
    let (doors, windows) = one_per_swing(&mut pl.leaves, 6.0 * k, &mut same).unwrap_or((doors, windows));
    pl.window_tally = WindowTally::of(&window_tags, &pl.leaves, no_host, g.spec.as_ref());
    // The outside walls' gaps no door or window fills, even after the leftover tags were placed:
    // open holes in the shell, each listed for review (never built silently, Q6435).
    pl.window_tally.open_holes = bare_outside_gaps
        .into_iter()
        .filter(|&(g0, g1)| !pl.leaves.iter().any(|l| seg_dist((l.a + l.b) * 0.5, g0, g1) <= l.thickness.max(k)))
        .collect();
    if !pl.window_tally.no_host.is_empty() {
        notes.push(format!(
            "{}: {} window tags with no window built (no opening, no outside wall to hold them).",
            level.name,
            pl.window_tally.no_host.len()
        ));
    }
    if other_plan_unused > 0 {
        notes.push(format!(
            "{}: {other_plan_unused} window marks printed on another plan of the level by no window this plan draws: nothing built at them (another plan's mark only types the window drawn by it).",
            level.name
        ));
    }
    let doors = doors.saturating_sub(one_door_per_opening(&mut pl.leaves, 6.0 * k, &mut same));
    // No wall stands across a door (Q6729).
    let cleared = open_walls_across_doors(&mut pl.walls, &pl.leaves, k);
    if cleared.opened > 0 {
        notes.push(format!(
            "{}: {} walls running across a door's opening (a second reading of its wall, a wall back to back with it) opened there too: a door opens through every wall its opening crosses (corrected for the field).",
            level.name, cleared.opened
        ));
    }
    if cleared.opening_lines + cleared.under_swings > 0 {
        notes.push(format!(
            "{}: {} line pairs lying inside a door's opening (the line drawn across it where the leaf shuts, a threshold, a header) and {} walls shorter than {SWING_STUB_IN}\" under a door's swing (its leaf or lines drawn about it) are no walls: not built.",
            level.name, cleared.opening_lines, cleared.under_swings
        ));
    }
    for (source, window, at) in same.into_iter().take(MAX_OBJECTS) {
        let kind = if window { "window" } else { "door" };
        pl.skipped.push(Skipped { source, kind, at, why: Skip::Same });
    }
    // Types whose tags only typed here and got no window: planned again (Q6955).
    pl.promotable = full_once_stored
        .into_iter()
        .filter(|m| !pl.leaves.iter().any(|l| l.window && l.mark.as_deref().is_some_and(|x| x.trim().eq_ignore_ascii_case(m))))
        .collect();
    notes.push(format!("{}: {} walls from {} face pairs, {} doors, {} windows.", level.name, pl.walls.len(), found.len(), doors, windows));
    if not_doors > 0 {
        notes.push(format!("{}: {not_doors} arcs not taken for doors (no open wall where they shut: fixtures, equipment, furniture).", level.name));
    }
    pl
}

/// Two walls' ends this far (inches) or less short of the corner they make are one corner: a
/// corner post or a column drawn between them, not an opening (an opening is wider).
const CORNER_POST_IN: f64 = 12.0;

/// Runs on the ends of two walls that make a corner but stop short of it: walls at least 30°
/// apart, an end of each up to `reach` (drawing units) short of where their centrelines cross,
/// neither running past it. Each end runs on to the crossing and on by half the other's
/// thickness, as the run-on step closes a corner. An end takes its nearest such corner. Returns
/// how many corners were closed.
fn close_corners(walls: &mut [PlanWall], reach: f64) -> usize {
    if !(reach.is_finite() && reach > 0.0) {
        return 0;
    }
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    let grid = WallGrid::build(walls, reach + max_thick);
    // Each end (wall, which end): how far short of a corner, the point it runs on to.
    let mut ends: HashMap<(usize, bool), (f64, Vec2)> = HashMap::new();
    let mut corners: Vec<((usize, bool), (usize, bool), f64, Vec2, Vec2)> = Vec::new();
    for (i, w) in walls.iter().enumerate() {
        let lw = w.a.dist(w.b);
        if !(lw > 1e-9 && w.thickness.is_finite()) {
            continue;
        }
        for (at_b, p, u) in [(true, w.b, (w.b - w.a) * (1.0 / lw)), (false, w.a, (w.a - w.b) * (1.0 / lw))] {
            for &j in grid.at(p) {
                let Some(o) = walls.get(j).filter(|_| j > i) else { continue };
                let lo = o.a.dist(o.b);
                if !(lo > 1e-9 && o.thickness.is_finite()) {
                    continue;
                }
                let v_ab = (o.b - o.a) * (1.0 / lo);
                let den = u.cross(v_ab);
                if den.abs() < 0.5 {
                    continue;
                }
                for (o_at_b, q, v) in [(true, o.b, v_ab), (false, o.a, -v_ab)] {
                    // The crossing: p + u·t1 = q + v·t2.
                    let den = u.cross(v);
                    let t1 = (q - p).cross(v) / den;
                    let t2 = (q - p).cross(u) / den;
                    if !(t1 > 1e-9 && t1 <= reach && t2 > 1e-9 && t2 <= reach) {
                        continue;
                    }
                    let x = p + u * t1;
                    corners.push(((i, at_b), (j, o_at_b), t1.max(t2), x + u * (o.thickness / 2.0), x + v * (w.thickness / 2.0)));
                }
            }
        }
    }
    // Nearest first: an end takes the nearest corner both its walls agree on.
    corners.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut closed = 0usize;
    for (e1, e2, d, p1, p2) in corners.into_iter().take(MAX_OBJECTS) {
        if ends.contains_key(&e1) || ends.contains_key(&e2) {
            continue;
        }
        ends.insert(e1, (d, p1));
        ends.insert(e2, (d, p2));
        closed += 1;
    }
    for ((i, at_b), (_, to)) in ends {
        if let Some(w) = walls.get_mut(i) {
            if at_b {
                w.b = to;
            } else {
                w.a = to;
            }
        }
    }
    closed
}

/// The slots between pieces of one wall line narrower than an opening (`min_gap`, drawing units),
/// wider than a hair (`k` units per inch): for each, a piece beside it and the slot's ends. A
/// piece of the line runs on past the slot (in line within the walls' half thickness, nothing of
/// the line between), whichever way either piece was drawn; each slot is listed once.
fn narrow_slots(walls: &[PlanWall], grid: &WallGrid, min_gap: f64, k: f64) -> Vec<(usize, Vec2, Vec2)> {
    let mut out: Vec<(usize, Vec2, Vec2)> = Vec::new();
    if !(min_gap.is_finite() && min_gap > 0.0 && k.is_finite() && k > 0.0) {
        return out;
    }
    let hair = 0.01 * k;
    for (i, a) in walls.iter().enumerate() {
        let la = a.a.dist(a.b);
        if la.is_nan() || la <= 1e-9 {
            continue;
        }
        // From each end, looking on along the line.
        for (end, u) in [(a.b, (a.b - a.a) * (1.0 / la)), (a.a, (a.a - a.b) * (1.0 / la))] {
            // The nearest piece of the line past this end, and how far past.
            let mut next: Option<(f64, f64)> = None;
            for &j in grid.at(end) {
                let Some(b) = walls.get(j).filter(|_| j != i) else { continue };
                let lb = b.a.dist(b.b);
                if lb.is_nan()
                    || lb <= 1e-9
                    || u.cross((b.b - b.a) * (1.0 / lb)).abs() > 0.01
                    || u.perp().dot(b.a - end).abs() > a.thickness.max(b.thickness) / 2.0
                {
                    continue;
                }
                let (s0, s1) = (u.dot(b.a - end).min(u.dot(b.b - end)), u.dot(b.a - end).max(u.dot(b.b - end)));
                if s1 <= hair {
                    continue;
                }
                // A piece overlapping the end closes it already.
                let gap = s0.max(0.0);
                if next.is_none_or(|(g, _)| gap < g) {
                    next = Some((gap, s1));
                }
            }
            let Some((gap, _)) = next else { continue };
            if gap <= hair || gap >= min_gap {
                continue;
            }
            let slot = (end, end + u * gap);
            if out.len() < MAX_OBJECTS && !out.iter().any(|(_, g0, g1)| same_gap((*g0, *g1), slot, k)) {
                out.push((i, slot.0, slot.1));
            }
        }
    }
    out
}

/// Whether a wall other than `i` and `j` (the two pieces either side of the gap `g0`–`g1`) runs
/// across the gap: its centreline crosses the gap's line between the gap's ends, away from them by
/// more than half its thickness (a wall meeting a jamb end-on is the jamb's return, not across),
/// and goes on past the line on both sides.
fn gap_crossed(walls: &[PlanWall], i: usize, j: usize, g0: Vec2, g1: Vec2) -> bool {
    let width = g0.dist(g1);
    if !(width.is_finite() && width > 1e-9) {
        return false;
    }
    let u = (g1 - g0) * (1.0 / width);
    walls.iter().enumerate().take(MAX_OBJECTS).any(|(k, c)| {
        if k == i || k == j {
            return false;
        }
        let d = c.b - c.a;
        let den = u.cross(d);
        // Parallel to the gap: along it, not across it.
        if den.abs() <= 0.5 * d.len() {
            return false;
        }
        // Where the wall's line meets the gap's (s along the gap, t along the wall).
        let s = (c.a - g0).cross(d) / den;
        let t = (c.a - g0).cross(u) / den;
        let margin = c.thickness / 2.0;
        // Through the gap's line, past it both sides by half its thickness: a wall that only
        // ends on the line (a partition meeting an outside wall in a window's gap) runs up to the
        // opening, not across it.
        let past = margin / d.len().max(1e-9);
        s > margin && s < width - margin && t > past && t < 1.0 - past
    })
}

/// Which of a wall's sides face the outside at `p` (on its centreline, the wall `own_t` thick, `k`
/// drawing units per inch), (along `nrm`, along `-nrm`): the ray meets no other wall standing
/// clear past its face, and no other wall's opening (`openings`: gaps between the pieces of one
/// wall line, their ends and thickness). A room's window or door is still the building's wall: a
/// ray out through it is inside. A wall just past this one's face (a line pair against an outside
/// wall's inside face: a unit's sleeve, a sill) is a wall beyond it: this one is inside. A wall
/// overlapping this one's thickness (the same wall read twice, one pair inside the other) is not.
fn open_sides(p: Vec2, nrm: Vec2, own_t: f64, k: f64, walls: &[PlanWall], openings: &[(Vec2, Vec2, f64)]) -> (bool, bool) {
    let face = (own_t / 2.0).max(0.0) - TOUCH_IN * k;
    let meets = |dir: Vec2, q: Vec2, r: Vec2, t_other: f64| {
        let den = dir.cross(r);
        if den.abs() < 1e-12 {
            return false;
        }
        let t = (q - p).cross(r) / den;
        let v = (q - p).cross(dir) / den;
        t - t_other.max(0.0) / 2.0 > face && (0.0..=1.0).contains(&v)
    };
    let hits = |dir: Vec2| {
        walls.iter().take(MAX_OBJECTS).any(|w| meets(dir, w.a, w.b - w.a, w.thickness))
            || openings.iter().take(MAX_OBJECTS).any(|(a, b, t)| meets(dir, *a, *b - *a, *t))
    };
    (!hits(nrm), !hits(-nrm))
}

/// Whether the wall at `p` (its normal `nrm`, `own_t` thick) has an open side: no wall (nor
/// opening of `openings`) stands beyond one of its faces.
fn faces_outside(p: Vec2, nrm: Vec2, own_t: f64, k: f64, walls: &[PlanWall], openings: &[(Vec2, Vec2, f64)]) -> bool {
    let (ahead, behind) = open_sides(p, nrm, own_t, k, walls, openings);
    ahead || behind
}

/// The outside of the wall at `p` (its normal `nrm`, `own_t` thick): the normal of the one face
/// no other wall stands beyond; none when walls stand beyond both faces, or neither (Q6828).
fn outside_of(p: Vec2, nrm: Vec2, own_t: f64, k: f64, walls: &[PlanWall]) -> Option<Vec2> {
    match open_sides(p, nrm, own_t, k, walls, &[]) {
        (true, false) => Some(nrm),
        (false, true) => Some(-nrm),
        _ => None,
    }
}

/// Two parallel walls whose faces are this close (inches) or overlap less touch: the far one
/// stands past the near one's face.
const TOUCH_IN: f64 = 0.5;

/// Whether walls other than `i` and `j` (the pieces either side of the gap `g0`–`g1`, `t` thick)
/// run across the gap's line at each of its ends, on through it past both sides by more than `t`:
/// the gap is the space between two walls that cross the line (a corridor between two units'
/// lined-up demising walls, each ending at a corridor wall), not an opening in one wall. The wall
/// across may be one piece or two, one each side (Q6726: a corridor wall whose room-side face is
/// broken where a demising wall tees into it is read as pieces parted at the tee, none of them
/// past the line both ways). A wall meeting a jamb end-on from one side only (a partition at an
/// outside wall's window) doesn't count.
fn gap_between_crossing_walls(walls: &[PlanWall], i: usize, j: usize, g0: Vec2, g1: Vec2, t: f64) -> bool {
    let width = g0.dist(g1);
    if !(width.is_finite() && width > 1e-9) {
        return false;
    }
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
    let u = (g1 - g0) * (1.0 / width);
    // Across the gap's line: the side a point is on, and how far.
    let n = u.perp();
    let crossed_at = |end: f64| {
        // How far the walls at this end reach past the gap's line, each side.
        let (mut neg, mut pos) = (0.0f64, 0.0f64);
        for (kk, c) in walls.iter().enumerate().take(MAX_OBJECTS) {
            if kk == i || kk == j {
                continue;
            }
            let d = c.b - c.a;
            let len = d.len();
            let den = u.cross(d);
            // (A zero-length or NaN wall: none.)
            if len.is_nan() || len <= 1e-9 || den.abs() <= 0.5 * len {
                continue;
            }
            // Where its line meets the gap's (s along the gap from g0).
            let s = (c.a - g0).cross(d) / den;
            let reach = c.thickness / 2.0 + t / 2.0;
            let off = (s - end).abs();
            if off.is_nan() || off > reach {
                continue;
            }
            // Its ends either side of the gap's line; it has to come up to the line (a piece
            // stopping at the jamb's face, a joint short of it, counts).
            let (na, nb) = (n.dot(c.a - g0), n.dot(c.b - g0));
            let (lo, hi) = (na.min(nb), na.max(nb));
            if lo > reach || hi < -reach {
                continue;
            }
            neg = neg.max(-lo);
            pos = pos.max(hi);
        }
        neg > t && pos > t
    };
    crossed_at(0.0) && crossed_at(width)
}

/// Whether a gap's middle `mid` is in a corridor's air: the corridor's floor on both sides of the
/// gap's line (`nrm` across it), a wall's thickness `t` off it. A gap in a wall along a corridor
/// (a cased opening into a lobby) has the corridor on one side only.
fn in_corridor_air(corridors: &[&cadaddy_walk3d::Circulation], mid: Vec2, nrm: Vec2, t: f64) -> bool {
    let off = nrm * t.max(1e-6);
    let on_floor = |p: Vec2| corridors.iter().any(|c| c.holds([p.x, p.y]));
    on_floor(mid) && on_floor(mid + off) && on_floor(mid - off)
}

/// Most cased openings a level's note lists by place.
const MAX_CASED_LISTED: usize = 20;

/// A window narrower than this (inches) beside a pier is no window: the pier's slot, filled.
const MIN_WINDOW_IN: f64 = 12.0;

/// Glazing covers at least this share of the opening it spans.
const GLAZING_COVER: f64 = 0.75;

/// An opening this close in width (inches) to a drawn window is that window again (typical).
const TYPICAL_WIDTH_IN: f64 = 1.0;

/// Why an outside wall's gap is a window: drawn there (glazing, a tag), or the width of one drawn
/// elsewhere on the level (inferred, typical).
#[derive(Clone, Copy)]
enum WindowBy {
    Drawn,
    Typical,
}

/// A window tag's outline is at most this many inches across its middle on the plan's scale
/// (a tag read with no lettering height of its own, Q6910).
const MAX_TAG_RADIUS_IN: f64 = 36.0;
/// Other plans of a level whose window tags are looked at, at most (hostile specs).
const MAX_OTHER_PLANS: usize = 16;

/// A window mark read again within this many inches of the plan of itself is the same tag.
const SAME_TAG_IN: f64 = 6.0;

/// Longest text read as a window mark.
const MAX_MARK_LEN: usize = 8;

/// Whether `text` is a window's mark: a window row's mark in the spec's schedule, or a window
/// prefix (rule data, `openings.window_mark_prefixes`) and a number (`W5`, `W-2`, `W3A`).
fn is_window_mark(text: &str, schedule_marks: &[String]) -> bool {
    let t = text.trim();
    if t.is_empty() || t.len() > MAX_MARK_LEN {
        return false;
    }
    if schedule_marks.iter().any(|m| m.eq_ignore_ascii_case(t)) {
        return true;
    }
    mark_with_prefix(t, cadaddy_mepfix::wordrules::words("openings.window_mark_prefixes"))
        || mark_with_prefix(t, cadaddy_mepfix::wordrules::words("openings.storefront_mark_prefixes"))
}

/// Where the level's texts mark a window, and the mark (see [`is_window_mark`]): its texts, and
/// the visible attributes of its tag blocks (a print's tag symbols come in as blocks whose
/// attribute holds the mark, Q6311). A one-letter text is a window tag only in a tag's outline
/// (Q6910: a letter read off a hatch or a word is no tag). When the set's window schedule draws
/// its marks in a symbol (`schedule.window_tag`, a hexagon), a schedule mark is a window's tag
/// only drawn in that symbol: the same letters in another trade's tag (a wall type's diamond, a
/// centreline mark) are no window's.
fn window_marks_drawn(d: &Drawing, spec: Option<&cadaddy_walk3d::BuildingSpec>, ents: &[&Arc<Entity>]) -> Vec<(Vec2, String)> {
    let schedule_marks: Vec<String> =
        spec.iter().flat_map(|sp| sp.schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window).map(|r| r.mark.clone())).collect();
    let symbol = spec.and_then(|sp| sp.schedule.window_tag.as_deref());
    // Each tag's place, mark and lettering height, and the symbol its block draws (attributes).
    let attributes = ents.iter().filter_map(|e| match &e.kind {
        EntityKind::Insert(i) => {
            let sym = symbol.map(|_| super::windowtypes::insert_symbol(d, i));
            Some(i.attribs.iter().filter(|a| !a.invisible).map(move |a| (a.text.justify_point(), a.text.value.trim().to_string(), sym.clone())))
        }
        _ => None,
    });
    let one_letter = |t: &str| t.chars().count() == 1;
    // (not the OCR's readings kept for review: a lone `1` misread off a hatch is no window's
    // mark, Q6881)
    let drawn: Vec<&Arc<Entity>> =
        ents.iter().filter(|e| !e.common.layer.eq_ignore_ascii_case(cadaddy_io::pdf_read::OCR_REVIEW_LAYER)).copied().collect();
    let texts: Vec<(Vec2, String, f64)> = super::perceive::texts(&drawn)
        .into_iter()
        .map(|(_, text, at, h)| (at, text.trim().to_string(), h))
        .filter(|(_, text, _)| is_window_mark(text, &schedule_marks))
        .take(MAX_WINDOW_TAGS)
        .collect();
    let shapes = texts.iter().any(|(_, t, _)| one_letter(t) || symbol.is_some()).then(|| super::windowtypes::TagShapes::of(d, ents));
    // A mark the schedule gives (no window prefix of its own) in the set's window tag symbol.
    let in_symbol = |text: &str| symbol.is_none() || window_mark_by_prefix(text);
    texts
        .into_iter()
        .filter(|(at, text, h)| {
            let tagged = !one_letter(text) || shapes.as_ref().is_some_and(|s| s.holds(*at, *h, text));
            let symbol_ok = in_symbol(text) || symbol.is_some_and(|sym| shapes.as_ref().is_some_and(|s| s.in_symbol(*at, *h, text, sym, 0.0)));
            tagged && symbol_ok
        })
        .map(|(at, text, _)| (at, text))
        .chain(
            attributes
                .flatten()
                .filter(|(_, text, sym)| {
                    is_window_mark(text, &schedule_marks) && (in_symbol(text) || sym.as_ref().is_some_and(|s| s.as_deref() == symbol))
                })
                .map(|(at, text, _)| (at, text)),
        )
        .take(MAX_WINDOW_TAGS)
        .collect()
}

/// A window tag's window in an outside wall's gap: the gap (index) and the window's width
/// (drawing units; the gap's, or its type's when the gap is wider).
#[derive(Clone, Debug, PartialEq)]
struct TagFit {
    gap: usize,
    width: f64,
}

/// What the level's window tags mark ([`window_tag_fits`]): each tag's fit, and each mark's window
/// width (its schedule row's, else the width its tags' openings mostly are).
struct TagFits {
    per_tag: Vec<Option<TagFit>>,
    widths: Vec<(String, f64)>,
}

impl TagFits {
    fn width_of(&self, mark: &str) -> Option<f64> {
        self.widths.iter().find(|(m, _)| m == mark).map(|(_, w)| *w)
    }
}

/// The windows the tags mark (`k` units per inch). A tag marks the outside gap nearest it, within
/// its reach. A gap its mark's width (the schedule row's, else the width most of the mark's tags
/// sit by) is that window. A gap wider than the mark's width that no tag fits is the tag's window
/// at its type's width, centred in it (the plan's opening is wider than the window: piers and
/// framing drawn as one gap). A gap narrower than the mark is no window of that mark (a `W5` by
/// the neighbouring, narrower opening is that one's tag).
fn window_tag_fits(tags: &[WindowTag], gaps: &[(Vec2, Vec2, f64)], k: f64) -> TagFits {
    // Each tag's gap: the nearest within reach.
    let nearest: Vec<Option<usize>> = tags
        .iter()
        .map(|tag| {
            gaps.iter()
                .enumerate()
                .map(|(i, (g0, g1, _))| (i, seg_dist(tag.at, *g0, *g1)))
                .filter(|(_, d)| d.is_finite())
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .and_then(|(i, _)| {
                    let (g0, g1, _) = gaps.get(i)?;
                    (tag.at.dist((*g0 + *g1) * 0.5) <= g0.dist(*g1) / 2.0 + TAG_REACH_IN * k).then_some(i)
                })
        })
        .collect();
    let width_of = |i: usize| gaps.get(i).map_or(0.0, |(g0, g1, _)| g0.dist(*g1));
    let tol = MARK_WIDTH_TOL_IN * k;
    // Each mark's width: the row's, else the width most of its tags' gaps have (the narrower on
    // a tie).
    let mut widths: Vec<(String, f64)> = Vec::new();
    for tag in tags {
        if widths.iter().any(|(m, _)| *m == tag.mark) || widths.len() >= MAX_WINDOW_TAGS {
            continue;
        }
        let w = tag.width.or_else(|| {
            let ws: Vec<f64> = tags.iter().zip(&nearest).filter(|(o, _)| o.mark == tag.mark).filter_map(|(_, g)| g.map(width_of)).collect();
            let count = |x: f64| ws.iter().filter(|y| (*y - x).abs() <= tol).count();
            ws.iter().copied().max_by(|a, b| count(*a).cmp(&count(*b)).then(b.total_cmp(a)))
        });
        if let Some(w) = w.filter(|w| w.is_finite() && *w > 0.0) {
            widths.push((tag.mark.clone(), w));
        }
    }
    let mark_width = |m: &str| widths.iter().find(|(x, _)| x == m).map(|(_, w)| *w);
    let mut per_tag: Vec<Option<TagFit>> = vec![None; tags.len()];
    // Its mark's width: the gap is the window.
    for (n, (tag, gap)) in tags.iter().zip(&nearest).enumerate() {
        let (Some(i), Some(mw)) = (*gap, mark_width(&tag.mark)) else { continue };
        let w = width_of(i);
        if (mw - w).abs() <= tol
            && let Some(slot) = per_tag.get_mut(n)
        {
            *slot = Some(TagFit { gap: i, width: w });
        }
    }
    // A gap two marks' tags fit is the nearer tag's: the other mark's tag is another window's.
    let dist_to = |n: usize, i: usize| tags.get(n).zip(gaps.get(i)).map_or(f64::INFINITY, |(t, (g0, g1, _))| seg_dist(t.at, *g0, *g1));
    let fitted: Vec<(usize, usize)> = per_tag.iter().enumerate().filter_map(|(n, f)| f.as_ref().map(|f| (n, f.gap))).collect();
    for &(n, i) in &fitted {
        let nearer_other = fitted.iter().any(|&(m, j)| {
            j == i && m != n && tags.get(m).map(|t| &t.mark) != tags.get(n).map(|t| &t.mark) && (dist_to(m, i), m) < (dist_to(n, i), n)
        });
        if nearer_other && let Some(slot) = per_tag.get_mut(n) {
            *slot = None;
        }
    }
    // Wider than its mark, and no tag's own: the window at its type's width in the middle.
    let taken: Vec<usize> = per_tag.iter().flatten().map(|f| f.gap).collect();
    for (n, (tag, gap)) in tags.iter().zip(&nearest).enumerate() {
        let (Some(i), Some(mw)) = (*gap, mark_width(&tag.mark)) else { continue };
        if per_tag.get(n).is_some_and(Option::is_some) || taken.contains(&i) || mw < MIN_WINDOW_IN * k || width_of(i) <= mw + tol {
            continue;
        }
        if let Some(slot) = per_tag.get_mut(n) {
            *slot = Some(TagFit { gap: i, width: mw });
        }
    }
    TagFits { per_tag, widths }
}

/// Where a window tag's window goes in an outside wall ([`host_wall`]): the wall piece under the
/// tag's foot (the window's leaf takes its thickness and source), where along it the window's
/// middle is, and every piece of that wall line the window crosses with the window's span along
/// each (in the piece's own direction), and the window's middle and the line's direction. A
/// plan's wall line often comes in pieces, joined end to end, overlapping where two drawings of
/// it meet, or a slot apart narrower than any opening (a joint, a post: built solid, Q6297): the
/// window spans the joints and is cut out of every piece it crosses (Q6311).
struct WindowHost {
    wall: usize,
    at: f64,
    spans: Vec<(usize, f64, f64)>,
    mid: Vec2,
    u: Vec2,
}

/// A window's ends stand on its wall's pieces within this (inches).
const JOINT_GAP_IN: f64 = 1.0;

/// The outside wall holding a window tag's window `width` wide (drawing units, `k` per inch):
/// the nearest wall piece within `reach` past its face whose foot point under the tag is on it
/// (or in a slot at its end),
/// its line (the piece and the pieces in line with it, end to end, overlapping or a slot narrower
/// than `slot` apart) holding the window centred at the tag's foot (else as near it as the run
/// allows, clear of the walls meeting its ends), its ends on pieces, with no opening cut there
/// yet, outside there (`outside(point, normal, the wall's thickness)`).
#[allow(clippy::too_many_arguments)]
fn host_wall(
    walls: &[PlanWall],
    at: Vec2,
    width: f64,
    reach: f64,
    k: f64,
    slot: f64,
    outside: &dyn Fn(Vec2, Vec2, f64) -> bool,
) -> Option<WindowHost> {
    if !(width.is_finite() && width > 0.0 && at.is_finite()) {
        return None;
    }
    let half = width / 2.0;
    let joint = JOINT_GAP_IN * k;
    let slot = if slot.is_finite() { slot.max(joint) } else { joint };
    let unit = |w: &PlanWall| {
        let len = w.a.dist(w.b);
        (len.is_finite() && len > 1e-9).then(|| (len, (w.b - w.a) * (1.0 / len)))
    };
    walls
        .iter()
        .enumerate()
        .take(MAX_OBJECTS)
        .filter_map(|(i, w)| {
            let (len, u) = unit(w)?;
            let s = u.dot(at - w.a);
            let off = u.perp().dot(at - w.a).abs();
            if off > w.thickness / 2.0 + reach || s < -slot || s > len + slot {
                return None;
            }
            // The line's pieces: parallel, their centrelines within half the thinner wall of
            // this one's, each with its stretch along this one.
            let line: Vec<(usize, &PlanWall, f64, f64)> = walls
                .iter()
                .enumerate()
                .take(MAX_OBJECTS)
                .filter_map(|(j, o)| {
                    let (_, ou) = unit(o)?;
                    let side = |p: Vec2| u.perp().dot(p - w.a).abs();
                    if u.perp().dot(ou).abs() > 0.01 || side(o.a).max(side(o.b)) > w.thickness.min(o.thickness) / 2.0 {
                        return None;
                    }
                    let (p0, p1) = (u.dot(o.a - w.a), u.dot(o.b - w.a));
                    Some((j, o, p0.min(p1), p0.max(p1)))
                })
                .collect();
            // A window centred at the tag that runs past an end of the wall's run (a corridor's end
            // wall, its tag printed off-centre beside it, Q6510) slides along the run to stand
            // in it, clear of the walls meeting its ends; a run narrower than the window holds none.
            // The tag's foot stays over the window (it slides half its width at most), so a tag
            // by a corner marks the wall it faces, not the one round the corner.
            let at_tag = s;
            let s = match wall_run(&line, s, slot) {
                Some((r0, r1)) if s - half < r0 - joint || s + half > r1 + joint => {
                    let (r0, r1) = (r0 + end_wall_in(walls, i, w.a, u, r0, 1.0), r1 - end_wall_in(walls, i, w.a, u, r1, -1.0));
                    if r1 - r0 < width - joint {
                        return None;
                    }
                    let s = s.clamp(r0 + half, (r1 - half).max(r0 + half));
                    if (s - at_tag).abs() > half {
                        return None;
                    }
                    s
                }
                _ => s,
            };
            let slid = (s - at_tag).abs();
            let mid = w.a + u * s;
            // Each piece's stretch along this one and the window's span along it.
            let mut along: Vec<(f64, f64)> = Vec::new();
            let mut spans: Vec<(usize, f64, f64)> = Vec::new();
            for &(j, o, p0, p1) in &line {
                let Some((_, ou)) = unit(o) else { continue };
                if p1 < s - half - slot || p0 > s + half + slot {
                    continue;
                }
                along.push((p0, p1));
                let c = ou.dot(mid - o.a);
                if o.cuts.iter().any(|cut| cut.s0 < c + half && cut.s1 > c - half) {
                    return None;
                }
                if p1.min(s + half) - p0.max(s - half) > joint {
                    spans.push((j, c - half, c + half));
                }
            }
            // The pieces cover the window's span, joint to joint, its ends on pieces.
            along.sort_by(|a, b| a.0.total_cmp(&b.0));
            if !along.iter().any(|(p0, p1)| *p0 <= s - half + joint && *p1 > s - half) {
                return None;
            }
            let mut reached = s - half;
            for (p0, p1) in &along {
                if *p0 <= reached + slot {
                    reached = reached.max(*p1);
                }
            }
            (reached >= s + half - joint && !spans.is_empty() && outside(mid, u.perp(), w.thickness))
                .then_some(((slid, off), WindowHost { wall: i, at: s, spans, mid, u }))
        })
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))
        .map(|(_, h)| h)
}

/// The basis of the wall built round a window unit no gap took ([`unit_wall`], Q6911).
const UNIT_WALL_WHY: &str = "a window unit drawn in plan in line with an outside wall, the wall beyond it not read: the wall built from that wall's end through the unit to the wall crossing its other end, the unit's window cut in it where drawn";

/// Longest stretch (inches) from a window unit's free end to the wall crossing there that its
/// wall is carried to ([`unit_wall`]): a jamb's.
const UNIT_JAMB_MAX_IN: f64 = 24.0;

/// The wall a window unit `p`–`q` no gap took stands in (Q6911): the wall of `walls` in line with
/// it (its centreline within the unit's half-depth of the unit's line, an end at one of the
/// unit's ends), and the stretch of that wall's line from that end through the unit to the wall
/// crossing its line within [`UNIT_JAMB_MAX_IN`] past the unit's other end (its centreline), else
/// the unit's end: (the wall in line, from, to). `k`: units per inch.
fn unit_wall(walls: &[PlanWall], p: Vec2, q: Vec2, k: f64) -> Option<(usize, Vec2, Vec2)> {
    let len = p.dist(q);
    if !(len.is_finite() && len > 1e-9) {
        return None;
    }
    let reach = FRAME_REACH_IN * k + k;
    for (start, end) in [(p, q), (q, p)] {
        let u = (end - start) * (1.0 / len);
        let found = walls.iter().enumerate().take(MAX_OBJECTS).find_map(|(i, w)| {
            let wl = w.a.dist(w.b);
            if !(wl.is_finite() && wl > 1e-9) || u.cross((w.b - w.a) * (1.0 / wl)).abs() > 0.02 {
                return None;
            }
            let near_end = [w.a, w.b].into_iter().find(|e| e.dist(start) <= reach + w.thickness / 2.0)?;
            let far = if near_end == w.a { w.b } else { w.a };
            (u.dot(far - start) < -reach && u.perp().dot(near_end - start).abs() <= w.thickness / 2.0 + reach).then_some((i, near_end))
        });
        let Some((i, from)) = found else { continue };
        let line_end = from + u * (u.dot(end - from));
        // The wall crossing the line past the unit's other end, within a jamb's length.
        let to = walls
            .iter()
            .take(MAX_OBJECTS)
            .filter_map(|c| {
                let cl = c.a.dist(c.b);
                if !(cl.is_finite() && cl > 1e-9) || u.cross((c.b - c.a) * (1.0 / cl)).abs() < 0.9 {
                    return None;
                }
                // Where its centreline crosses the unit's line, if within its length.
                let n = u.perp();
                let (da, db) = (n.dot(c.a - from), n.dot(c.b - from));
                if da * db > 0.0 && da.abs().min(db.abs()) > c.thickness {
                    return None;
                }
                let x = if (da - db).abs() > 1e-12 { c.a + (c.b - c.a) * (da / (da - db)) } else { c.a };
                let s = u.dot(x - line_end);
                (s >= -reach && s <= UNIT_JAMB_MAX_IN * k).then_some(s)
            })
            .min_by(f64::total_cmp)
            .map_or(line_end, |s| line_end + u * s.max(0.0));
        return Some((i, from, to));
    }
    None
}

/// The basis of an end wall built at an open end of the plan ([`open_end`]).
const OPEN_END_WALL_WHY: &str = "an open end of the plan with a window tag at it (two walls ending at the outside, no wall drawn across them): the end wall built across where the first of them ends, in line with the outside wall there, to hold the tag's window";

/// The window's width may be this much wider (inches) than the open end it is tagged in (the
/// window then fills the opening), or the opening this much wider than the window.
const OPEN_END_FIT_IN: f64 = 24.0;

/// The wall a window tag's window needs at an open end of the plan ([`open_end`]): its centreline
/// `a`–`b` (from the end of the wall that stops first across to the other's line), thickness,
/// the wall it is like (its height, type and source), and the window's span along it.
struct OpenEnd {
    a: Vec2,
    b: Vec2,
    thickness: f64,
    like: usize,
    w0: f64,
    w1: f64,
}

/// An open end of the plan by a window tag at `at` whose window (`width`, drawing units, `k` per
/// inch) no wall holds: two parallel walls (a corridor's), one ending where the other runs on
/// (or ends too), nothing drawn across from that end to the other wall's line, the outside
/// beyond it (`outside(point, normal, thickness)`), the tag within `reach` of that line, the
/// opening between the two walls' faces about the window's width ([`OPEN_END_FIT_IN`]). The end
/// wall is in line with the wall turning off the first wall's end away from the other (the
/// outside wall it meets), its thickness; else across the end itself, the first wall's. The
/// nearest such end to the tag. None when there is none.
fn open_end(walls: &[PlanWall], at: Vec2, width: f64, reach: f64, k: f64, outside: &dyn Fn(Vec2, Vec2, f64) -> bool) -> Option<OpenEnd> {
    if !(width.is_finite() && width > 0.0 && at.is_finite() && reach.is_finite() && k.is_finite() && k > 0.0) {
        return None;
    }
    let unit = |w: &PlanWall| {
        let len = w.a.dist(w.b);
        (len.is_finite() && len > 1e-9 && w.thickness.is_finite()).then(|| (len, (w.b - w.a) * (1.0 / len)))
    };
    let fit = OPEN_END_FIT_IN * k;
    let far = reach + width + fit;
    let mut best: Option<((bool, f64), OpenEnd)> = None;
    for (i, w) in walls.iter().enumerate().take(MAX_OBJECTS) {
        let Some((len, u)) = unit(w) else { continue };
        if len < MIN_WINDOW_IN * k {
            continue;
        }
        for (p, d) in [(w.a, -u), (w.b, u)] {
            if p.dist(at) > far {
                continue;
            }
            for (j, o) in walls.iter().enumerate().take(MAX_OBJECTS) {
                let Some((_, ou)) = unit(o) else { continue };
                if j == i || u.cross(ou).abs() > 0.01 {
                    continue;
                }
                // Across: the other wall's line, `gap` off this one's (signed along `n`).
                let gap = d.perp().dot(o.a - p);
                let n = if gap >= 0.0 { d.perp() } else { -d.perp() };
                let gap = gap.abs();
                let clear = gap - (w.thickness + o.thickness) / 2.0;
                if clear < MIN_WINDOW_IN * k || clear > width + fit || width > clear + fit {
                    continue;
                }
                // The end wall's line: the wall turning off this end away from the other wall.
                let turn = walls
                    .iter()
                    .enumerate()
                    .take(MAX_OBJECTS)
                    .filter(|(c, _)| *c != i && *c != j)
                    .filter_map(|(c, t)| {
                        let (_, tu) = unit(t)?;
                        if tu.dot(u).abs() > 0.1 {
                            return None;
                        }
                        let (near, other) = if t.a.dist(p) <= t.b.dist(p) { (t.a, t.b) } else { (t.b, t.a) };
                        let off = near.dist(p);
                        (off <= w.thickness + t.thickness && n.dot(other - p) < 0.0).then_some((off, c, d.dot(near - p), t.thickness))
                    })
                    .min_by(|x, y| x.0.total_cmp(&y.0));
                let (like, station, thickness) = match turn {
                    Some((_, c, st, t)) => (c, st, t),
                    None => (i, -w.thickness / 2.0, w.thickness),
                };
                let a = p + d * station;
                let b = a + n * gap;
                // The other wall's line runs on to the end wall (it, or a piece in line with it).
                let reaches = walls.iter().take(MAX_OBJECTS).any(|x| {
                    unit(x).is_some_and(|(_, xu)| u.cross(xu).abs() <= 0.01)
                        && (n.dot(x.a - a) - gap).abs() <= o.thickness / 2.0
                        && (n.dot(x.b - a) - gap).abs() <= o.thickness / 2.0
                        && {
                            let (s0, s1) = (d.dot(x.a - a), d.dot(x.b - a));
                            s0.min(s1) <= thickness && s0.max(s1) >= -thickness
                        }
                });
                if !reaches {
                    continue;
                }
                // The tag by the end, between the two walls.
                let across = n.dot(at - a);
                if seg_dist(at, a, b) > reach + thickness / 2.0 || across < 0.0 || across > gap {
                    continue;
                }
                // Nothing drawn across the opening (no wall in it but the pieces of the two walls'
                // lines), the outside beyond it, and the walls' space behind it (a wall back along
                // it, or the tag printed outside: a corridor open at both ends).
                let (c0, c1) = (a + n * (w.thickness / 2.0), b - n * (o.thickness / 2.0));
                let on_lines = |c: &PlanWall| {
                    unit(c).is_some_and(|(_, cu)| u.cross(cu).abs() <= 0.01) && {
                        let off = n.dot((c.a + c.b) * 0.5 - a);
                        off.abs() <= w.thickness.max(c.thickness) / 2.0 || (off - gap).abs() <= o.thickness.max(c.thickness) / 2.0
                    }
                };
                let blocked = walls.iter().enumerate().take(MAX_OBJECTS).any(|(x, c)| {
                    x != i
                        && x != j
                        && x != like
                        && !on_lines(c)
                        && unit(c).is_some()
                        && segs_apart(c.a, c.b, c0, c1) < (c.thickness + thickness) / 2.0
                });
                let m = (c0 + c1) * 0.5;
                let behind = ray_meets_wall(walls, m, -d, thickness / 2.0) || d.dot(at - a) > thickness / 2.0;
                if blocked || ray_meets_wall(walls, m, d, thickness / 2.0) || !behind || !outside(m, d, thickness) {
                    continue;
                }
                let ww = width.min(clear);
                let mid = (w.thickness / 2.0 + gap - o.thickness / 2.0) / 2.0;
                // The nearest end to the tag, one in line with an outside wall before one without.
                let rank = (turn.is_none(), seg_dist(at, a, b));
                if best.as_ref().is_none_or(|(br, _)| rank.0.cmp(&br.0).then(rank.1.total_cmp(&br.1)).is_lt()) {
                    best = Some((rank, OpenEnd { a, b, thickness, like, w0: mid - ww / 2.0, w1: mid + ww / 2.0 }));
                }
            }
        }
    }
    best.map(|(_, e)| e)
}

/// Whether a ray from `p` along `dir` meets a wall's centreline farther than `face` from `p`.
fn ray_meets_wall(walls: &[PlanWall], p: Vec2, dir: Vec2, face: f64) -> bool {
    walls.iter().take(MAX_OBJECTS).any(|w| {
        let r = w.b - w.a;
        let den = dir.cross(r);
        if den.abs() < 1e-12 {
            return false;
        }
        let t = (w.a - p).cross(r) / den;
        let v = (w.a - p).cross(dir) / den;
        t > face && (0.0..=1.0).contains(&v)
    })
}

/// The least distance between the segments `a`–`b` and `c`–`d` (0 where they cross).
fn segs_apart(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let (r, s) = (b - a, d - c);
    let den = r.cross(s);
    if den.abs() > 1e-12 {
        let t = (c - a).cross(s) / den;
        let v = (c - a).cross(r) / den;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&v) {
            return 0.0;
        }
    }
    seg_dist(a, c, d).min(seg_dist(b, c, d)).min(seg_dist(c, a, b)).min(seg_dist(d, a, b))
}

/// The run of a wall line's pieces (`line`: each piece's stretch along the line) holding the
/// point `s` along it: the pieces end to end, overlapping or at most `slot` apart.
fn wall_run(line: &[(usize, &PlanWall, f64, f64)], s: f64, slot: f64) -> Option<(f64, f64)> {
    let mut pieces: Vec<(f64, f64)> = line.iter().map(|(_, _, p0, p1)| (*p0, *p1)).filter(|(p0, p1)| p0.is_finite() && p1.is_finite()).collect();
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut runs: Vec<(f64, f64)> = Vec::new();
    for (p0, p1) in pieces {
        match runs.last_mut() {
            Some(r) if p0 <= r.1 + slot => r.1 = r.1.max(p1),
            _ => runs.push((p0, p1)),
        }
    }
    runs.into_iter().find(|(r0, r1)| s >= r0 - slot && s <= r1 + slot)
}

/// How far into a wall line's run (its end `r` along the line from `origin` in direction `u`, the
/// run going on `into` it: 1 from its start, -1 from its end) the walls across the line at that
/// end reach: a wall crossing the line (or ending on it) within its own thickness and the line's
/// of the end, to its far face. The stretch of the run inside them holds no window.
fn end_wall_in(walls: &[PlanWall], own: usize, origin: Vec2, u: Vec2, r: f64, into: f64) -> f64 {
    let t_own = walls.get(own).map_or(0.0, |w| w.thickness);
    let line_off = walls.get(own).map_or(0.0, |w| u.perp().dot(w.a - origin));
    walls
        .iter()
        .enumerate()
        .take(MAX_OBJECTS)
        .filter(|(j, _)| *j != own)
        .filter_map(|(_, c)| {
            let d = c.b - c.a;
            let len = d.len();
            if !(len > 1e-9 && c.thickness.is_finite()) || u.cross(d * (1.0 / len)).abs() <= 0.5 {
                return None;
            }
            // Where its centreline meets the line (along it), and whether it reaches the line.
            let den = d.cross(u);
            let p = origin + u.perp() * line_off;
            let v = (p - c.a).cross(u) / den;
            let along = u.dot(c.a + d * v - origin);
            let reach = (c.thickness + t_own) / 2.0 / len;
            if !(-reach..=1.0 + reach).contains(&v) {
                return None;
            }
            let into_run = (along - r) * into;
            (into_run >= -(c.thickness / 2.0 + t_own) && into_run <= c.thickness / 2.0 + t_own).then_some(into_run + c.thickness / 2.0)
        })
        .filter(|x| x.is_finite())
        .fold(0.0, f64::max)
}

/// Where a plan draws jambs across a wall drawn through at its openings (Q6369): short lines
/// across the wall from face to face (as long as the wall is thick, give or take a quarter of it,
/// their middles on its centreline), their stations along it from its end `a` (drawing units, `k`
/// per inch), in order along the piece (to a wall's thickness past its ends), a jamb drawn twice
/// (within an inch) once.
fn jamb_stations(segs: &[super::perceive::geometry::Seg], w: &PlanWall, k: f64) -> Vec<f64> {
    let len = w.a.dist(w.b);
    let t = w.thickness;
    if !(len.is_finite() && len > 1e-9 && t.is_finite() && t > 0.0 && k.is_finite() && k > 0.0) {
        return Vec::new();
    }
    let u = (w.b - w.a) * (1.0 / len);
    let n = u.perp();
    let mut at: Vec<f64> = Vec::new();
    for sg in segs.iter().take(MAX_OBJECTS) {
        let d = sg.b - sg.a;
        let l = d.len();
        // Across the wall, face to face.
        if !(l.is_finite() && (l - t).abs() <= 0.25 * t) || u.dot(d).abs() > 0.05 * l {
            continue;
        }
        let mid = (sg.a + sg.b) * 0.5;
        if n.dot(mid - w.a).abs() > 0.25 * t {
            continue;
        }
        let s = u.dot(mid - w.a);
        if s.is_finite() && s >= -t && s <= len + t && at.len() < MAX_JAMBS {
            at.push(s);
        }
    }
    at.sort_by(f64::total_cmp);
    at.dedup_by(|b, a| *b - *a <= JAMB_SAME_IN * k);
    at
}

/// Most jambs read along one wall piece.
const MAX_JAMBS: usize = 4_096;

/// Two jambs drawn this close (inches) along a wall are one jamb drawn twice.
const JAMB_SAME_IN: f64 = 1.0;

/// An opening a plan draws in a wall drawn through: two jambs next to each other along it
/// ([`jamb_stations`]), their stations (from the wall's end `a`) and the point midway between
/// them on its centreline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DrawnOpening {
    s0: f64,
    s1: f64,
    mid: Vec2,
}

impl DrawnOpening {
    fn width(&self) -> f64 {
        self.s1 - self.s0
    }
}

/// The openings drawn in wall `w` ([`jamb_stations`]) near the station `at` along it (the
/// opening within `reach` of it, drawing units, `k` per inch), a window's width wide
/// ([`MIN_WINDOW_IN`] to [`MAX_JAMB_SPAN_IN`]; for a window `want` wide, none narrower than it),
/// best first for the window a tag by `at` marks (Q6730): glazing drawn between its jambs, then
/// the window's own width (within [`MARK_WIDTH_TOL_IN`]), then an opening by the jambs' order
/// along the wall (they come in pairs from its end, an opening's two jambs; the stretch between
/// two openings is a pier), then the nearest to `at`. A tag printed beside its window, over the
/// pier, still marks the window.
fn drawn_openings(segs: &[super::perceive::geometry::Seg], w: &PlanWall, at: f64, k: f64, reach: f64, want: Option<f64>) -> Vec<DrawnOpening> {
    let len = w.a.dist(w.b);
    if !(len.is_finite() && len > 1e-9 && at.is_finite() && reach.is_finite()) {
        return Vec::new();
    }
    let u = (w.b - w.a) * (1.0 / len);
    let tol = MARK_WIDTH_TOL_IN * k;
    let stations = jamb_stations(segs, w, k);
    let mut found: Vec<((bool, bool, bool, f64, f64), DrawnOpening)> = Vec::new();
    for (i, pair) in stations.windows(2).enumerate() {
        let [s0, s1] = pair else { continue };
        let (s0, s1) = (*s0, *s1);
        let width = s1 - s0;
        let off = (s0 - at).max(at - s1).max(0.0);
        if width < MIN_WINDOW_IN * k || width > MAX_JAMB_SPAN_IN * k || off > reach || want.is_some_and(|x| width < x - tol) {
            continue;
        }
        let glass = glazed(segs, w.a + u * s0, w.a + u * s1, w.thickness, k);
        let fits = want.is_none_or(|x| (width - x).abs() <= tol);
        let misfit = want.map_or(0.0, |x| (width - x).abs());
        found.push(((!glass, !fits, i % 2 == 1, off, misfit), DrawnOpening { s0, s1, mid: w.a + u * ((s0 + s1) / 2.0) }));
    }
    found.sort_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)).then(a.4.total_cmp(&b.4)));
    found.into_iter().map(|(_, o)| o).collect()
}

/// The openings drawn in a level's outside walls the plan draws through with no window, door or
/// cut in them (Q6730), each a window of the type the tagged windows on the same facade of its
/// width (within [`TYPICAL_WIDTH_IN`]) are: where the window goes ([`host_wall`]), its width
/// (that window's) and its mark. A
/// wall piece's jambs, those of the openings cut in it already set aside, pair up in order from
/// its end (an opening's two jambs; between two openings a pier). An opening of a width no tagged
/// window on its wall line has stays wall (no type to give it).
fn untagged_openings(
    pl: &PlanLevel,
    segs: &[super::perceive::geometry::Seg],
    k: f64,
    slot: f64,
    outside: &dyn Fn(Vec2, Vec2, f64, &[PlanWall]) -> bool,
) -> Vec<(WindowHost, f64, String)> {
    // The same width as a drawn window (an identical opening, as a gap's typical window).
    let tol = TYPICAL_WIDTH_IN * k;
    let reach = TAG_REACH_IN * k;
    let mut out: Vec<(WindowHost, f64, String)> = Vec::new();
    // The windows a tag (or a window symbol) types: their marks, widths and ends.
    let typed: Vec<(&str, f64, Vec2, Vec2)> = pl
        .leaves
        .iter()
        .filter(|l| l.window && l.basis.is_some_and(|b| b != WindowBasis::Typical))
        .filter_map(|l| Some((l.mark.as_deref()?, l.a.dist(l.b), l.a, l.b)))
        .take(MAX_WINDOW_TAGS)
        .collect();
    if typed.is_empty() {
        return out;
    }
    for w in pl.walls.iter().take(MAX_OBJECTS) {
        let len = w.a.dist(w.b);
        let t = w.thickness;
        if !(len.is_finite() && len > 1e-9 && t.is_finite() && t > 0.0) {
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        let n = u.perp();
        let near_cut = |s: f64| w.cuts.iter().any(|c| s > c.s0 - JAMB_SAME_IN * k && s < c.s1 + JAMB_SAME_IN * k);
        let jambs: Vec<f64> = jamb_stations(segs, w, k).into_iter().filter(|s| *s > 0.0 && *s < len && !near_cut(*s)).collect();
        for pair in jambs.chunks_exact(2) {
            let [s0, s1] = pair else { continue };
            let width = s1 - s0;
            if width < MIN_WINDOW_IN * k || width > MAX_JAMB_SPAN_IN * k {
                continue;
            }
            let mid = w.a + u * ((s0 + s1) / 2.0);
            if !outside(mid, n, t, &pl.walls) || pl.leaves.iter().any(|l| seg_dist(mid, l.a, l.b) <= width / 2.0 + t) {
                continue;
            }
            // The tagged windows on this facade (this wall line) of this opening's width: the
            // mark most of them are (the first in order on a tie).
            let on_line = |p: Vec2| n.dot(p - w.a).abs() <= t / 2.0 + k;
            let same: Vec<(&str, f64)> =
                typed.iter().filter(|(_, tw, a, b)| on_line(*a) && on_line(*b) && (tw - width).abs() <= tol).map(|(m, tw, ..)| (*m, *tw)).collect();
            let count = |m: &str| same.iter().filter(|(x, _)| *x == m).count();
            let Some((mark, tw)) = same.iter().copied().max_by(|a, b| count(a.0).cmp(&count(b.0)).then(b.0.cmp(a.0))) else { continue };
            let holds = |p: Vec2, nrm: Vec2, th: f64| outside(p, nrm, th, &pl.walls);
            if let Some(h) = host_wall(&pl.walls, mid, tw, reach, k, slot, &holds)
                && !out.iter().any(|(o, ow, _)| o.mid.dist(h.mid) < (ow + tw) / 2.0)
            {
                out.push((h, tw, mark.to_string()));
            }
        }
    }
    out
}

/// A window cut into the wall line `host` holds ([`host_wall`]), `width` wide: the wall's pieces
/// cut there, the solid slots built across its span taken out, its leaf added.
fn set_window(
    pl: &mut PlanLevel,
    host: &WindowHost,
    width: f64,
    mark: Option<String>,
    basis: WindowBasis,
    heights: (Option<f64>, Option<f64>),
) -> bool {
    let (head, sill) = heights;
    let Some(w) = pl.walls.get(host.wall) else { return false };
    let len = w.a.dist(w.b);
    let u = (w.b - w.a) * (1.0 / len.max(1e-12));
    let half = width / 2.0;
    let on = w.a + u * host.at;
    let (a, b) = (on - u * half, on + u * half);
    let (thickness, source) = (w.thickness, w.source);
    for (j, s0, s1) in &host.spans {
        if let Some(o) = pl.walls.get_mut(*j) {
            o.cuts.push(Cut { s0: *s0, s1: *s1, window: true, head, sill, lift: 0.0 });
        }
    }
    // The slots it spans were built solid: the window stands there instead. Only on its own
    // line: a wall meeting it at a corner keeps what was built in it (Q6728).
    for o in pl.walls.iter_mut().take(MAX_OBJECTS) {
        let t = o.thickness;
        o.extra.retain(|(e0, e1, ..)| !in_window_span(*e0, *e1, host.mid, host.u, half, t));
    }
    pl.leaves.push(Leaf {
        a,
        b,
        window: true,
        thickness,
        source,
        head,
        sill,
        along: None,
        pair: None,
        frame: Some((a, b)),
        mark,
        basis: Some(basis),
        at_tag: None,
        lift: 0.0,
        storefront: None,
    });
    true
}

/// The scheduled storefront types no plan tags anywhere, set by their width (Q6955,
/// [`bywidth`]): each still short on the level (its quantity, else one, less the level's windows
/// of its mark) goes into the outside wall run with no other opening whose length is its width
/// within `storefront.json` `untagged_type_run_tol_in`: a run the plan draws panes in
/// (`lines`) first, then the nearest, each run once. Its window is the run's length when narrower
/// than the type. A type an exterior elevation draws is left to [`place_from_elevations`], which
/// places it where it is drawn. Each one placed: (mark, run length).
fn schedule_types_by_width(
    pl: &mut PlanLevel,
    spec: Option<&cadaddy_walk3d::BuildingSpec>,
    lines: &[(Vec2, Vec2)],
    k: f64,
    min_gap: f64,
    outside: &dyn Fn(Vec2, Vec2, f64, &[PlanWall]) -> bool,
    heights: &dyn Fn(&str) -> (Option<f64>, Option<f64>),
) -> Vec<(String, f64)> {
    let Some(sp) = spec else { return Vec::new() };
    let mut tagged: std::collections::HashSet<String> = sp.schedule.tags.iter().map(|t| t.mark.trim().to_ascii_uppercase()).collect();
    // A type an exterior elevation draws is placed where the elevation draws it (Q6929,
    // [`place_from_elevations`]), never by its width alone.
    let drawn: Vec<super::elevwindows::ElevWindow> =
        sp.trades.get(super::elevwindows::KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    tagged.extend(drawn.iter().take(MAX_ELEVATION_WINDOWS).filter(|w| w.facade.is_some()).map(|w| w.mark.trim().to_ascii_uppercase()));
    // Each untagged type still short here: its mark, width (drawing units) and how many.
    let mut types: Vec<(String, f64, usize)> = Vec::new();
    for r in sp.schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window).take(MAX_WINDOW_TAGS) {
        let mark = r.mark.trim().to_ascii_uppercase();
        let Some(w) = r.width_in.filter(|w| w.is_finite() && *w >= MIN_WINDOW_IN) else { continue };
        // A storefront type only (its type or frame says so, a storefront mark, wider than a
        // window unit): a window type no tag was read for stays unbuilt and listed short, never
        // set in a wall of its width.
        let storefront_type = storefront_mark(&mark, Some(r)) || storefront::wide_enough(w);
        if mark.is_empty() || tagged.contains(&mark) || !storefront_type {
            continue;
        }
        match types.iter_mut().find(|t| t.0 == mark) {
            Some(t) => t.2 = t.2.saturating_add(r.count()),
            None => types.push((mark, w * k, r.count())),
        }
    }
    for t in &mut types {
        let built = pl.leaves.iter().filter(|l| l.window && l.mark.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(&t.0))).count();
        t.2 = t.2.saturating_sub(built);
    }
    types.retain(|t| t.2 > 0);
    if types.is_empty() {
        return Vec::new();
    }
    let mut runs = {
        let walls = &pl.walls;
        bywidth::open_runs(walls, &pl.leaves, JOINT_GAP_IN * k, &|p, nrm, t| outside(p, nrm, t, walls))
    };
    let tol = storefront::rules().untagged_type_run_tol_in * k;
    let wanted: Vec<(f64, usize)> = types.iter().map(|t| (t.1, t.2)).collect();
    // The panes the plan draws in each run a type's width matches (the lines a pane's length or
    // longer only).
    let long_lines: Vec<(Vec2, Vec2)> = lines.iter().filter(|(p, q)| p.dist(*q) >= bywidth::PANE_MIN_IN * k).copied().collect();
    for r in runs.iter_mut().filter(|r| wanted.iter().any(|(w, _)| (r.len() - w).abs() <= tol)) {
        r.panes = bywidth::pane_lines(&long_lines, r.a, r.b, r.thickness, JOINT_GAP_IN * k);
    }
    let mut out = Vec::new();
    for (ti, ri) in bywidth::assign(&wanted, &runs, tol) {
        let (Some(t), Some(run)) = (types.get(ti), runs.get(ri)) else { continue };
        let width = t.1.min(run.len());
        let host = {
            let walls = &pl.walls;
            host_wall(walls, run.mid(), width, run.thickness, k, min_gap, &|p, nrm, th| outside(p, nrm, th, walls))
        };
        let Some(host) = host else { continue };
        if set_window(pl, &host, width, Some(t.0.clone()), WindowBasis::ScheduleWidth, heights(&t.0)) {
            if let Some(l) = pl.leaves.last_mut().filter(|_| storefront::wide_enough(width / k)) {
                l.storefront = Some(0);
            }
            out.push((t.0.clone(), run.len()));
        }
    }
    out
}

/// The widest a window between two jambs drawn across a wall is taken to be (inches).
const MAX_JAMB_SPAN_IN: f64 = 192.0;

/// The width most of `widths` are (within `tol`; the narrower on a tie). None when there are none.
fn most_common_width(widths: &[f64], tol: f64) -> Option<f64> {
    let count = |x: f64| widths.iter().filter(|y| (*y - x).abs() <= tol).count();
    widths.iter().copied().filter(|w| w.is_finite()).max_by(|a, b| count(*a).cmp(&count(*b)).then(b.total_cmp(a)))
}

/// A window mark's head and sill above its floor (drawing units, `upf` per foot): its schedule
/// row's (and the family its type names), a storefront's sill at the floor when none is given.
fn window_heights(spec: Option<&cadaddy_walk3d::BuildingSpec>, mark: &str, upf: f64) -> (Option<f64>, Option<f64>) {
    let Some(sp) = spec else { return (None, storefront_mark(mark, None).then_some(0.0)) };
    let row = window_row(sp, mark);
    let family = row.and_then(|r| r.kind_type.as_deref()).and_then(|ty| sp.family_by_type(cadaddy_walk3d::FamilyKind::Window, ty));
    // Its sill: the family's, the row's, a storefront's at the floor; then its head: the
    // family's, the row's, else the sill plus the row's height (on the storefront's floor sill,
    // never on the default sill it doesn't have, Q6711).
    let mut sill = family.and_then(|f| f.sill_ft).or(row.and_then(|r| r.sill_ft));
    if sill.is_none() && storefront_mark(mark, row) {
        sill = Some(0.0);
    }
    let head = family.and_then(|f| f.head_ft).or_else(|| {
        let r = row?;
        r.head_ft.or_else(|| r.height_in.map(|h| sill.unwrap_or(sp.openings.window_sill_ft) + h / 12.0))
    });
    let ok = |v: f64| (v.is_finite() && (0.0..=MAX_OPENING_FT).contains(&v)).then_some(v * upf);
    (head.and_then(ok), sill.and_then(ok))
}

/// The window schedule's row of `mark` (a door row of the same mark is another opening's).
fn window_row<'a>(sp: &'a cadaddy_walk3d::BuildingSpec, mark: &str) -> Option<&'a cadaddy_walk3d::ScheduleRow> {
    sp.schedule.rows.iter().find(|r| r.kind == cadaddy_walk3d::FamilyKind::Window && r.mark.trim().eq_ignore_ascii_case(mark.trim()))
}

/// The window types the set schedules with fewer windows built than it gives (Q6911): each
/// schedule row its quantity of windows (`QTY`, Q6955), one when it gives none (two rows of one
/// mark, both counts); (mark, built, scheduled), in the schedule's order.
fn window_types_short(spec: Option<&cadaddy_walk3d::BuildingSpec>, planned: &[(usize, PlanLevel)]) -> Vec<(String, usize, usize)> {
    let mut scheduled: Vec<(String, usize)> = Vec::new();
    for r in spec.iter().flat_map(|sp| sp.schedule.rows.iter()).filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window).take(MAX_WINDOW_TAGS) {
        let mark = r.mark.trim().to_ascii_uppercase();
        match scheduled.iter_mut().find(|(m, _)| *m == mark) {
            Some(x) => x.1 = x.1.saturating_add(r.count()),
            None => scheduled.push((mark, r.count())),
        }
    }
    scheduled
        .into_iter()
        .filter_map(|(mark, n)| {
            let built = planned
                .iter()
                .flat_map(|(_, pl)| pl.leaves.iter())
                .filter(|l| l.window && l.mark.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(&mark)))
                .count();
            (built < n).then_some((mark, built, n))
        })
        .collect()
}

/// A facade's length on an elevation and on the plan agree within this many feet, or this share
/// of it (the larger): else the elevation is not the plan's facade (another wing, a canopy
/// drawn to its ends), and none of its windows is placed.
const FACADE_TOL_FT: f64 = 2.0;
const FACADE_TOL_SHARE: f64 = 0.08;
/// A wall runs along a facade when its direction is the facade's within this (cosine).
const FACADE_PARALLEL: f64 = 0.98;
/// Openings overlap when they share more than this many inches along the wall and up it.
const OVERLAP_IN: f64 = 1.0;
/// Pieces of a facade's wall line hold a window across them when they leave no gap wider than
/// this many inches (they meet, or a joint between them).
const GAP_IN_LINE_IN: f64 = 6.0;
/// Most windows read off the elevations looked at.
const MAX_ELEVATION_WINDOWS: usize = super::elevwindows::MAX_WINDOWS;

/// The scheduled window types the plans built fewer windows of than the schedule gives, placed
/// from the exterior elevations (Q6929): each window an elevation draws by its tag
/// (`trades.elevation_windows`, [`super::elevwindows`]) of a type still short is cut into its
/// facade's wall on the level its sill stands on ([`place_one`]), until the type has as many as
/// the schedule gives. Each window placed (mark, level, facade, sheet), and a note for each the
/// plan's facade refused.
fn place_from_elevations(
    spec: Option<&cadaddy_walk3d::BuildingSpec>,
    planned: &mut [(usize, PlanLevel)],
    level_names: &[String],
    upf: f64,
    notes: &mut Vec<String>,
) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(sp) = spec else { return out };
    let wins: Vec<super::elevwindows::ElevWindow> =
        sp.trades.get(super::elevwindows::KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    if wins.is_empty() {
        return out;
    }
    let short = window_types_short(spec, planned);
    let ground = planned.iter().map(|(_, pl)| pl.z0).fold(f64::INFINITY, f64::min);
    if short.is_empty() || !ground.is_finite() {
        return out;
    }
    // Each level's turn from the elevations' compass to its plan's sides, found once.
    let mut turns: HashMap<usize, usize> = HashMap::new();
    for (mark, built, scheduled) in short {
        let mut need = scheduled.saturating_sub(built);
        let row = window_row(sp, &mark);
        for w in wins.iter().take(MAX_ELEVATION_WINDOWS).filter(|w| w.mark.trim().eq_ignore_ascii_case(&mark)) {
            if need == 0 {
                break;
            }
            let Some(side) = w.facade else { continue };
            // Its level: the highest floor at or under its sill.
            let sill_z = ground + w.sill_ft * upf;
            let Some(li) = (0..planned.len())
                .filter(|i| planned.get(*i).is_some_and(|(_, pl)| pl.z0 <= sill_z + 1e-6 && !pl.walls.is_empty()))
                .max_by(|a, b| {
                    let z = |i: &usize| planned.get(*i).map_or(f64::NEG_INFINITY, |(_, pl)| pl.z0);
                    z(a).total_cmp(&z(b))
                })
            else {
                continue;
            };
            let level = level_names.get(li).cloned().unwrap_or_default();
            let Some((_, pl)) = planned.get_mut(li) else { continue };
            let t = *turns.entry(li).or_insert_with(|| {
                let (t, why) = plan_turn(pl, &wins, upf);
                if !why.is_empty() {
                    notes.push(format!("{level}: {why}."));
                }
                t
            });
            let facade = side.name().to_ascii_lowercase();
            let plan_side = turned(side, t).name().to_ascii_lowercase();
            let mut over_top: Vec<String> = Vec::new();
            let placed = place_one(pl, w, turned(side, t), row, &mark, ground, upf, &mut over_top);
            if placed.is_ok() {
                notes.extend(over_top.iter().map(|n| format!("{level}: window type {mark} the {facade} elevation draws: {n}.")));
            }
            match placed {
                Ok(Placed::Cut) => {
                    need -= 1;
                    out.push(json!({"mark": mark, "level": level, "facade": facade, "plan_side": plan_side, "sheet": w.sheet, "view": w.view, "from_ft": w.from_ft, "to_ft": w.to_ft, "sill_ft": w.sill_ft, "head_ft": w.head_ft, "placed": "cut"}));
                }
                Ok(Placed::Typed) => {
                    need -= 1;
                    out.push(json!({"mark": mark, "level": level, "facade": facade, "plan_side": plan_side, "sheet": w.sheet, "view": w.view, "from_ft": w.from_ft, "to_ft": w.to_ft, "sill_ft": w.sill_ft, "head_ft": w.head_ft, "placed": "typed"}));
                }
                Ok(Placed::Already) => {}
                Err(why) => notes.push(format!(
                    "{level}: window type {mark} the {facade} elevation ({} {}) draws {:.1}-{:.1} ft along the facade is not placed: {why}.",
                    w.sheet, w.view, w.from_ft, w.to_ft
                )),
            }
        }
    }
    if !out.is_empty() {
        let marks: Vec<String> = out.iter().filter_map(|v| v["mark"].as_str().map(str::to_string)).collect();
        notes.push(format!(
            "{} window(s) of scheduled types no plan places built from the exterior elevations (above the plans' cut): {} (derived, from the elevation).",
            out.len(),
            marks.join(", ")
        ));
    }
    out
}

/// The plan's facades' box: its walls' outer extent (`None`: no walls).
fn facade_box(pl: &PlanLevel) -> Option<cadaddy_geom::Bounds2> {
    let mut bb = cadaddy_geom::Bounds2::EMPTY;
    for wall in &pl.walls {
        let len = wall.a.dist(wall.b);
        if len <= 1e-9 {
            continue;
        }
        let n = ((wall.b - wall.a) * (1.0 / len)).perp() * (wall.thickness / 2.0);
        bb = bb.union(&cadaddy_geom::Bounds2::from_points([wall.a + n, wall.a - n, wall.b + n, wall.b - n]));
    }
    (!bb.is_empty()).then_some(bb)
}

/// The plan's facade `side` on its box `bb`: the direction along it (left to right as seen from
/// outside), outward, its left end, its length (the plan's units).
fn facade_frame(bb: &cadaddy_geom::Bounds2, side: cadaddy_walk3d::Side) -> (Vec2, Vec2, Vec2, f64) {
    use cadaddy_walk3d::Side;
    match side {
        Side::South => (Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0), Vec2::new(bb.min.x, bb.min.y), bb.width()),
        Side::North => (Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(bb.max.x, bb.max.y), bb.width()),
        Side::East => (Vec2::new(0.0, 1.0), Vec2::new(1.0, 0.0), Vec2::new(bb.max.x, bb.min.y), bb.height()),
        Side::West => (Vec2::new(0.0, -1.0), Vec2::new(-1.0, 0.0), Vec2::new(bb.min.x, bb.max.y), bb.height()),
    }
}

/// An elevation's window stands at its type's scheduled sill when within this many feet of it.
const SCHEDULED_SILL_FT: f64 = 1.0;

/// The compass round, a quarter turn at a time.
const COMPASS: [cadaddy_walk3d::Side; 4] =
    [cadaddy_walk3d::Side::North, cadaddy_walk3d::Side::East, cadaddy_walk3d::Side::South, cadaddy_walk3d::Side::West];

/// `side` turned `t` quarter turns clockwise.
fn turned(side: cadaddy_walk3d::Side, t: usize) -> cadaddy_walk3d::Side {
    let i = COMPASS.iter().position(|s| *s == side).unwrap_or(0);
    COMPASS.get((i + t) % 4).copied().unwrap_or(side)
}

/// A window the plan places stands where an elevation draws one (over its span or within this
/// many feet of it along the facade, or this share of the facade), and this deep in from the
/// facade's face.
const ANCHOR_FT: f64 = 3.0;
const ANCHOR_SHARE: f64 = 0.1;
const ANCHOR_DEPTH_FT: f64 = 3.0;

/// Which side of the plan `pl` each elevation draws (Q6929): the elevations name their facades
/// by the compass, and a plan drawn turned (its north arrow not up the sheet) has its north
/// facade along another side. The quarter turns `t` from an elevation's facade to the plan's
/// side ([`turned`]) under which the most elevations' facades (`wins`' sides and lengths) are as
/// long as the plan's side, then the most windows the elevations draw stand where the plan places
/// a window (of any type: a plan's types may be guesses); no turn on a tie with none, and none
/// when turns tie without it (the plan's north not settled, noted). With what shows it.
fn plan_turn(pl: &PlanLevel, wins: &[super::elevwindows::ElevWindow], upf: f64) -> (usize, String) {
    let Some(bb) = facade_box(pl) else { return (0, String::new()) };
    let mut sides: Vec<(cadaddy_walk3d::Side, f64)> = Vec::new();
    for w in wins {
        if let Some(sd) = w.facade
            && w.facade_ft > 0.0
            && !sides.iter().any(|(s, _)| *s == sd)
        {
            sides.push((sd, w.facade_ft));
        }
    }
    let fits = |elev_ft: f64, plan_ft: f64| (elev_ft - plan_ft).abs() <= FACADE_TOL_FT.max(FACADE_TOL_SHARE * plan_ft);
    let score = |t: usize| {
        let lengths = sides.iter().filter(|(sd, ft)| fits(*ft, facade_frame(&bb, turned(*sd, t)).3 / upf)).count();
        let mut anchors = 0usize;
        for w in wins.iter().take(MAX_ELEVATION_WINDOWS) {
            let Some(sd) = w.facade else { continue };
            let (axis, out_dir, start, len) = facade_frame(&bb, turned(sd, t));
            let plan_ft = len / upf;
            if !(w.facade_ft > 0.0 && plan_ft > 0.0) {
                continue;
            }
            // (any window of the plan's: a plan's types may be guessed by their widths)
            let (lo, hi) = (w.from_ft * plan_ft / w.facade_ft, w.to_ft * plan_ft / w.facade_ft);
            let reach = ANCHOR_FT.max(ANCHOR_SHARE * plan_ft);
            let near = pl.leaves.iter().filter(|l| l.window).any(|l| {
                let c = (l.a + l.b) * 0.5;
                let along = (c - start).dot(axis) / upf;
                let depth = (start - c).dot(out_dir) / upf;
                along >= lo.min(hi) - reach && along <= lo.max(hi) + reach && (-0.5..=ANCHOR_DEPTH_FT).contains(&depth)
            });
            anchors += usize::from(near);
        }
        (lengths, anchors)
    };
    let scores: Vec<(usize, (usize, usize))> = (0..4).map(|t| (t, score(t))).collect();
    let best = scores.iter().map(|(_, s)| *s).max().unwrap_or((0, 0));
    let tops: Vec<usize> = scores.iter().filter(|(_, s)| *s == best).map(|(t, _)| *t).collect();
    let north = |t: usize| turned(cadaddy_walk3d::Side::North, t).name().to_ascii_lowercase();
    match tops.as_slice() {
        [t] if *t != 0 => (
            *t,
            format!(
                "the elevations' north facade is the plan's {} side ({} of {} facades as long as the plan's sides that way, {} window(s) the elevations draw where the plan places one)",
                north(*t),
                best.0,
                sides.len(),
                best.1
            ),
        ),
        many if many.len() > 1 && !many.contains(&0) => (
            0,
            format!(
                "the plan's north is not settled: the elevations' facades fit it turned to {} alike (no window the plan places tells them apart)",
                many.iter().map(|t| north(*t)).collect::<Vec<_>>().join(" or ")
            ),
        ),
        _ => (0, String::new()),
    }
}

/// What [`place_one`] did with an elevation's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    /// Cut into its wall: a window of its own.
    Cut,
    /// The plan's untyped window there (the same place, the same heights) given its type.
    Typed,
    /// A window of its type is there already (an elevation drawn on two sheets).
    Already,
}

/// The window `w` an elevation draws on facade `side`, of type `mark` (its schedule row `row`),
/// on the level plan `pl` (`ground`: the lowest floor, the elevation's floor line): the plan's
/// facade is its walls' outer extent across the facade; the elevation's must be as long
/// ([`FACADE_TOL_FT`]). Its centre goes as far along the plan's facade from its left end (as seen
/// from outside) as the elevation draws it (in proportion to the two lengths), into the outermost
/// wall running along that facade there, at the schedule's width (else the elevation's) and the
/// sill the elevation draws, its head the schedule's height above it (else the elevation's).
/// Never over the wall's top, past its ends or into another opening it would overlap.
fn place_one(
    pl: &mut PlanLevel,
    w: &super::elevwindows::ElevWindow,
    side: cadaddy_walk3d::Side,
    row: Option<&cadaddy_walk3d::ScheduleRow>,
    mark: &str,
    ground: f64,
    upf: f64,
    over_top: &mut Vec<String>,
) -> std::result::Result<Placed, String> {
    let k = pl.k;
    // The plan's facade: its walls' outer extent.
    let bb = facade_box(pl).ok_or_else(|| "the level has no walls".to_string())?;
    // The facade's direction, its left end as seen from outside, and its length (feet).
    let (axis, out_dir, start, len) = facade_frame(&bb, side);
    let plan_ft = len / upf;
    if !(w.facade_ft > 0.0 && (w.facade_ft - plan_ft).abs() <= FACADE_TOL_FT.max(FACADE_TOL_SHARE * plan_ft)) {
        return Err(format!("the elevation's facade is {:.1} ft long, the plan's {:.1} ft (not the same facade)", w.facade_ft, plan_ft));
    }
    let stretch = plan_ft / w.facade_ft;
    let centre = 0.5 * (w.from_ft + w.to_ft) * stretch * upf;
    let width = row.and_then(|r| r.width_in).filter(|v| *v > 0.0).map_or((w.to_ft - w.from_ft) * stretch * upf, |v| v * k);
    let at = start.dot(axis) + centre;
    // The outermost wall line along the facade over its span: the walls running along it that
    // overlap the span, the outermost, and the pieces in line with it (a wall parted at an
    // opening under the window, a clerestory over a service window).
    let tol = OVERLAP_IN * k;
    let span_of = |x: &PlanWall| {
        let len = x.a.dist(x.b);
        let (p, q) = (x.a.dot(axis), x.b.dot(axis));
        (len > 1e-9 && ((x.b - x.a) * (1.0 / len)).dot(axis).abs() >= FACADE_PARALLEL).then_some((p.min(q), p.max(q)))
    };
    let offset = |x: &PlanWall| ((x.a + x.b) * 0.5).dot(out_dir);
    let (lo, hi) = (at - width / 2.0, at + width / 2.0);
    let outer = pl
        .walls
        .iter()
        .filter(|x| span_of(x).is_some_and(|(p, q)| q.min(hi) - p.max(lo) > tol))
        .max_by(|a, b| offset(a).total_cmp(&offset(b)))
        .ok_or_else(|| "no wall runs along the plan's facade there".to_string())?;
    let (o, t) = (offset(outer), outer.thickness);
    let line: Vec<(usize, f64, f64)> = pl
        .walls
        .iter()
        .enumerate()
        .filter(|(_, x)| (offset(x) - o).abs() <= 0.5 * t.max(x.thickness))
        .filter_map(|(i, x)| span_of(x).map(|(p, q)| (i, p, q)))
        .collect();
    // Slid along the line to stand on it, then the line drawn under all of it.
    let (line_lo, line_hi) = line.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, (_, p, q)| (a.0.min(*p), a.1.max(*q)));
    if width > line_hi - line_lo + tol {
        return Err(format!("it is wider ({:.1} ft) than its wall ({:.1} ft)", width / upf, (line_hi - line_lo) / upf));
    }
    let shift = (line_lo - lo).max(0.0) - (hi - line_hi).max(0.0);
    let (lo, hi) = (lo + shift, hi + shift);
    // The boxes across the line's gaps (a gap window's sill and header, a cased opening's header)
    // hold it there too.
    let on_line = |a: Vec2, b: Vec2| ((a + b) * 0.5).dot(out_dir) - o;
    let boxes: Vec<(f64, f64)> = line
        .iter()
        .filter_map(|(i, ..)| pl.walls.get(*i))
        .flat_map(|x| x.extra.iter())
        .filter(|(a, b, ..)| on_line(*a, *b).abs() <= 0.5 * t)
        .map(|(a, b, ..)| (a.dot(axis).min(b.dot(axis)), a.dot(axis).max(b.dot(axis))))
        .collect();
    let mut spans: Vec<(f64, f64)> =
        line.iter().map(|(_, p, q)| (*p, *q)).chain(boxes).map(|(p, q)| (p.max(lo), q.min(hi))).filter(|(a, b)| b > a).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut reach = lo;
    for (a, b) in &spans {
        if *a > reach + GAP_IN_LINE_IN * k {
            return Err("its wall is not drawn across all of it".into());
        }
        reach = reach.max(*b);
    }
    if reach < hi - GAP_IN_LINE_IN * k {
        return Err("its wall is not drawn across all of it".into());
    }
    // Its sill: the schedule's where it gives one the elevation agrees with (a foot; a drawing
    // read off a picture stands an inch or so off), else the elevation's.
    let sill_ft = row.and_then(|r| r.sill_ft).filter(|v| v.is_finite() && (v - w.sill_ft).abs() <= SCHEDULED_SILL_FT).unwrap_or(w.sill_ft);
    let sill = ground + sill_ft * upf - pl.z0;
    let height = row.and_then(|r| r.height_in).filter(|v| *v > 0.0).map_or((w.head_ft - w.sill_ft) * upf, |v| v * k);
    let head = sill + height;
    if !(sill >= -tol && height > 0.0) {
        return Err("its sill is under the level's floor".into());
    }
    // Each piece's share of it (along the piece).
    let mut shares: Vec<(usize, f64, f64)> = Vec::new();
    for (i, p, q) in &line {
        let (a, b) = (p.max(lo), q.min(hi));
        if b - a <= tol {
            continue;
        }
        let Some(x) = pl.walls.get(*i) else { continue };
        if pl.z0 + head > x.top + tol {
            // (the facade the elevation draws stands over it: the outside wall carried up over
            // the wall's top, round the roof's framing, takes it)
            if w.top_ft > 0.0 && ground + w.top_ft * upf >= pl.z0 + head - tol {
                if !over_top.iter().any(|n| n.contains("over the wall's top")) {
                    over_top.push(format!(
                        "its head ({:.2} ft) stands over the wall's top ({:.2} ft), under the facade's ({:.2} ft) the elevation draws: the outside wall over the wall's top is left open for it",
                        head / upf,
                        (x.top - pl.z0) / upf,
                        w.top_ft
                    ));
                }
            } else {
                return Err(format!("its head ({:.2} ft) stands over the wall's top ({:.2} ft)", head / upf, (x.top - pl.z0) / upf));
            }
        }
        let len = x.a.dist(x.b);
        let ua = ((x.b - x.a) * (1.0 / len)).dot(axis);
        let s_of = |c: f64| ((c - x.a.dot(axis)) / ua).clamp(0.0, len);
        shares.push((*i, s_of(a).min(s_of(b)), s_of(a).max(s_of(b))));
    }
    // The plan's door or window it would overlap there: along the line and up it.
    let (def_sill, def_head, door_head) = (pl.sill, pl.head, pl.door_head);
    let overlaps = |l: &Leaf| {
        let (f0, f1) = l.frame.unwrap_or((l.a, l.b));
        let (lo_l, hi_l) = if l.window {
            (l.lift + l.sill.unwrap_or(def_sill), l.lift + l.head.unwrap_or(def_head))
        } else {
            (l.lift + l.sill.unwrap_or(0.0), l.lift + l.head.unwrap_or(door_head))
        };
        let along = hi.min(f0.dot(axis).max(f1.dot(axis))) - lo.max(f0.dot(axis).min(f1.dot(axis)));
        on_line(f0, f1).abs() <= 0.5 * t.max(l.thickness) && along > tol && head.min(hi_l) - sill.max(lo_l) > tol
    };
    if let Some(l) = pl.leaves.iter_mut().find(|l| overlaps(l)) {
        if !l.window {
            return Err("it would overlap the door the plan draws there".into());
        }
        return match l.mark.as_deref() {
            Some(m) if m.trim().eq_ignore_ascii_case(mark) => Ok(Placed::Already),
            None => {
                l.mark = Some(mark.to_string());
                *pl.window_tally.built.entry(mark.to_string()).or_default() += 1;
                pl.window_tally.untyped = pl.window_tally.untyped.saturating_sub(1);
                Ok(Placed::Typed)
            }
            Some(_) => Err("it would overlap another window the plan draws there".into()),
        };
    }
    // The window's body on the outermost piece's line, its whole width.
    let host = shares.iter().max_by(|a, b| (a.2 - a.1).total_cmp(&(b.2 - b.1))).map(|s| s.0);
    let Some(x) = host.and_then(|i| pl.walls.get(i)) else { return Err("no wall".into()) };
    let u = (x.b - x.a) * (1.0 / x.a.dist(x.b));
    let ua = u.dot(axis);
    let at_line = |c: f64| x.a + u * ((c - x.a.dot(axis)) / ua);
    let (e0, e1) = (at_line(lo), at_line(hi));
    let (thickness, source) = (x.thickness, x.source);
    for (i, s0, s1) in shares {
        if let Some(x) = pl.walls.get_mut(i) {
            x.cuts.push(Cut { s0, s1, window: true, head: Some(head), sill: Some(sill), lift: 0.0 });
        }
    }
    // The boxes across the line's gaps it stands in: open from its sill to its head over it.
    let (z_sill, z_head) = (pl.z0 + sill, pl.z0 + head);
    for (i, ..) in &line {
        let Some(x) = pl.walls.get_mut(*i) else { continue };
        let mut kept: Vec<(Vec2, Vec2, f64, f64)> = Vec::with_capacity(x.extra.len());
        for &(a, b, b_lo, b_hi) in &x.extra {
            let (pa, pb) = (a.dot(axis), b.dot(axis));
            let (m0, m1) = (pa.min(pb).max(lo), pa.max(pb).min(hi));
            if on_line(a, b).abs() > 0.5 * t || m1 - m0 <= tol || z_head.min(b_hi) - z_sill.max(b_lo) <= tol || (pb - pa).abs() <= 1e-9 {
                kept.push((a, b, b_lo, b_hi));
                continue;
            }
            let at_c = |c: f64| a + (b - a) * ((c - pa) / (pb - pa));
            let (c_lo, c_hi) = (pa.min(pb), pa.max(pb));
            if m0 > c_lo + tol {
                kept.push((at_c(c_lo), at_c(m0), b_lo, b_hi));
            }
            if m1 < c_hi - tol {
                kept.push((at_c(m1), at_c(c_hi), b_lo, b_hi));
            }
            if z_sill > b_lo + tol {
                kept.push((at_c(m0), at_c(m1), b_lo, z_sill));
            }
            if z_head < b_hi - tol {
                kept.push((at_c(m0), at_c(m1), z_head, b_hi));
            }
        }
        x.extra = kept;
    }
    pl.leaves.push(Leaf {
        a: e0,
        b: e1,
        window: true,
        thickness,
        source,
        head: Some(head),
        sill: Some(sill),
        along: None,
        pair: None,
        frame: Some((e0, e1)),
        mark: Some(mark.to_string()),
        basis: Some(WindowBasis::Elevation),
        at_tag: None,
        lift: 0.0,
        storefront: None,
    });
    *pl.window_tally.built.entry(mark.to_string()).or_default() += 1;
    *pl.window_tally.by_basis.entry(WindowBasis::Elevation.as_str()).or_default() += 1;
    Ok(Placed::Cut)
}

/// The set's window types (Q6711): each scheduled window's mark and width (drawing units, `k`
/// per inch), widest first.
fn window_types(spec: Option<&cadaddy_walk3d::BuildingSpec>, k: f64) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = spec
        .iter()
        .flat_map(|sp| sp.schedule.rows.iter())
        .filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window)
        .filter_map(|r| Some((r.mark.trim().to_string(), r.width_in.filter(|w| w.is_finite() && *w > 0.0)? * k)))
        .take(MAX_WINDOW_TAGS)
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// The type a window `w` wide drawn with no tag is (Q6711): the scheduled type of its width
/// (within `storefront.json` `type_width_tol_in`, 6": the plan's rough opening against the type's
/// frame size, Q6904), the nearest; the first listed of two as near.
fn type_of_width(types: &[(String, f64)], w: f64, k: f64) -> Option<String> {
    types
        .iter()
        .filter(|(_, tw)| (tw - w).abs() <= storefront::rules().type_width_tol_in * k)
        .min_by(|a, b| (a.1 - w).abs().total_cmp(&(b.1 - w).abs()))
        .map(|(m, _)| m.clone())
}

/// [`type_of_width`], spreading windows over the types the set schedules at one width (Q6911:
/// two service windows and a fixed one, all 4' wide): of the types as wide as the nearest
/// (within [`TYPICAL_WIDTH_IN`]), the first listed no window has yet (`built`: how many windows
/// of a mark there are), so each scheduled type is built once before any repeats; when all have
/// one, the nearest.
fn type_of_width_spread(types: &[(String, f64)], w: f64, k: f64, built: &dyn Fn(&str) -> usize) -> Option<String> {
    let nearest = type_of_width(types, w, k)?;
    let nw = types.iter().find(|(m, _)| *m == nearest).map(|(_, tw)| *tw)?;
    types.iter().filter(|(_, tw)| (tw - nw).abs() <= TYPICAL_WIDTH_IN * k).find(|(m, _)| built(m) == 0).map(|(m, _)| m.clone()).or(Some(nearest))
}

/// The head and sill (drawing units) most of the set's window types share (Q6711): what an
/// untyped window's are, rather than the building's default 5'-0" opening, when the set types
/// its windows. `None` when no type gives a head.
fn usual_type_heights(spec: Option<&cadaddy_walk3d::BuildingSpec>, types: &[(String, f64)], upf: f64) -> Option<(Option<f64>, Option<f64>)> {
    let mut seen: Vec<((i64, i64), usize, (Option<f64>, Option<f64>))> = Vec::new();
    for (mark, _) in types {
        let (head, sill) = window_heights(spec, mark, upf);
        let Some(h) = head else { continue };
        let key = ((h * 12.0 / upf).round() as i64, sill.map_or(-1, |s| (s * 12.0 / upf).round() as i64));
        match seen.iter_mut().find(|x| x.0 == key) {
            Some(x) => x.1 += 1,
            None => seen.push((key, 1, (Some(h), sill))),
        }
    }
    seen.iter().max_by(|a, b| a.1.cmp(&b.1)).map(|x| x.2)
}

/// Highest head or sill a schedule may give an opening above its floor, feet.
const MAX_OPENING_FT: f64 = 40.0;

/// Whether a window mark is a storefront's: its schedule row's type or frame says so (rule data
/// `openings.storefront_words`), or the mark has a storefront prefix (`openings.storefront_mark_prefixes`).
pub(crate) fn storefront_mark(mark: &str, row: Option<&cadaddy_walk3d::ScheduleRow>) -> bool {
    let words = cadaddy_mepfix::wordrules::words("openings.storefront_words");
    let says = |t: &Option<String>| t.as_deref().is_some_and(|t| words.iter().any(|w| t.to_ascii_uppercase().contains(&w.to_ascii_uppercase())));
    if row.is_some_and(|r| says(&r.kind_type) || says(&r.frame)) {
        return true;
    }
    mark_with_prefix(mark, cadaddy_mepfix::wordrules::words("openings.storefront_mark_prefixes"))
}

/// Why a glazed opening with no storefront mark is a storefront assembly (rule data
/// `storefront.json`, Q6904).
pub(crate) fn storefront_rule_basis() -> String {
    storefront::rules().storefront_basis.clone()
}

/// A storefront's frame length, feet ([`storefront::frame_lf`]), and why.
pub(crate) fn storefront_frame_lf(width_ft: f64, height_ft: f64, mullions: usize) -> (f64, &'static str) {
    (storefront::frame_lf(width_ft, height_ft, mullions), storefront::rules().frame_basis.as_str())
}

/// Whether `mark` is a window's or a storefront's by its prefix alone (`W5`, `W-2`, `SF1`; rule
/// data `openings.window_mark_prefixes`, `openings.storefront_mark_prefixes`).
pub(crate) fn window_mark_by_prefix(mark: &str) -> bool {
    mark_with_prefix(mark, cadaddy_mepfix::wordrules::words("openings.window_mark_prefixes"))
        || mark_with_prefix(mark, cadaddy_mepfix::wordrules::words("openings.storefront_mark_prefixes"))
}

/// Whether `mark` is one of the rule data's `prefixes` and a number of 1–3 digits, with an
/// optional letter after it (`W5`, `W-2`, `W3A`).
fn mark_with_prefix(mark: &str, prefixes: &[&str]) -> bool {
    let u = mark.trim().to_ascii_uppercase();
    prefixes.iter().any(|p| {
        let Some(rest) = u.strip_prefix(&p.to_ascii_uppercase()) else { return false };
        let rest = rest.strip_prefix(['-', '.']).unwrap_or(rest);
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let tail = rest.get(digits..).unwrap_or("");
        (1..=3).contains(&digits) && (tail.is_empty() || (tail.len() == 1 && tail.chars().all(|c| c.is_ascii_alphabetic())))
    })
}

/// A level's window tags against its windows (Q6311): per mark, the tags read and the windows
/// built; the windows with no type; the windows by why they are there; the tags with no window
/// and why; the marks with no schedule row.
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowTally {
    pub tagged: std::collections::BTreeMap<String, usize>,
    pub built: std::collections::BTreeMap<String, usize>,
    pub untyped: usize,
    pub by_basis: std::collections::BTreeMap<&'static str, usize>,
    pub no_host: Vec<(String, Vec2, &'static str)>,
    /// The gaps in outside walls with no door or window drawn in them: (from, to).
    pub open_holes: Vec<(Vec2, Vec2)>,
    pub storefront: usize,
    pub unscheduled: Vec<String>,
}

impl WindowTally {
    fn of(tags: &[WindowTag], leaves: &[Leaf], no_host: Vec<(String, Vec2, &'static str)>, spec: Option<&cadaddy_walk3d::BuildingSpec>) -> Self {
        let mut t = Self { no_host, ..Self::default() };
        for tag in tags {
            *t.tagged.entry(tag.mark.clone()).or_default() += 1;
        }
        for l in leaves.iter().filter(|l| l.window) {
            match &l.mark {
                Some(m) => *t.built.entry(m.clone()).or_default() += 1,
                None => t.untyped += 1,
            }
            if let Some(b) = l.basis {
                *t.by_basis.entry(b.as_str()).or_default() += 1;
            }
            let row = l.mark.as_deref().and_then(|m| spec.and_then(|sp| sp.schedule.row(m)));
            if l.storefront.is_some() || l.mark.as_deref().is_some_and(|m| storefront_mark(m, row)) {
                t.storefront += 1;
            }
        }
        t.unscheduled = t
            .tagged
            .keys()
            .chain(t.built.keys())
            .filter(|m| !spec.is_some_and(|sp| sp.schedule.row(m).is_some_and(|r| r.kind == cadaddy_walk3d::FamilyKind::Window)))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        t
    }

    /// The report row for `level` (positions in sheet units).
    pub(crate) fn to_json(&self, level: &str) -> Value {
        json!({
            key::LEVEL: level,
            "tagged": self.tagged,
            "built": self.built,
            "untyped": self.untyped,
            "by_basis": self.by_basis,
            "storefront": self.storefront,
            "no_host": self.no_host.iter().take(MAX_LISTED_TAGS).map(|(m, at, why)| json!({"mark": m, "at": [at.x, at.y], "why": why})).collect::<Vec<_>>(),
            "no_host_count": self.no_host.len(),
            "open_holes": self.open_holes.iter().take(MAX_LISTED_TAGS).map(|(a, b)| json!({"from": [a.x, a.y], "to": [b.x, b.y], "width": a.dist(*b)})).collect::<Vec<_>>(),
            "open_hole_count": self.open_holes.len(),
            "marks_without_schedule_row": self.unscheduled,
        })
    }
}

/// Most tags with no window listed in a level's report row.
const MAX_LISTED_TAGS: usize = 200;

/// Most window tags read on a level (each is weighed against the others with its mark).
const MAX_WINDOW_TAGS: usize = 2_000;

/// A window tag marks an opening up to this far (inches) past its middle's half width.
const TAG_REACH_IN: f64 = 48.0;

/// A tag's opening is within this (inches) of its mark's width.
const MARK_WIDTH_TOL_IN: f64 = 6.0;

/// A window mark drawn on a plan: where, its mark, and its schedule row's width (drawing units)
/// when the schedule gives one.
struct WindowTag {
    at: Vec2,
    mark: String,
    width: Option<f64>,
    /// Printed on another plan of the level ([`doortags::TagPoint::types_only`]): it types the
    /// window the plan draws by it, never makes one.
    types_only: bool,
}

/// Whether two gaps are one (the same ends, either way round).
/// Whether the gap `g`, found between two pieces of a wall line up to `t` thick, is the gap `x`
/// (`x.2` its wall's thickness) found again from its other piece (`k` units per inch): on the
/// same wall line, both of `x`'s ends within half the thicker wall of `g`'s line (as far apart as
/// two pieces of one line may stand), and its ends at `g`'s within a wall's thickness. A parallel
/// wall a wall's thickness away (furring, a chase wall against another) is another line (Q6452).
fn gap_found_again(x: (Vec2, Vec2, f64), g: (Vec2, Vec2), t: f64, k: f64) -> bool {
    let (x0, x1, xt) = x;
    let (g0, g1) = g;
    let len = g0.dist(g1);
    if !(len.is_finite() && len > 1e-9) {
        return false;
    }
    let n = ((g1 - g0) * (1.0 / len)).perp();
    let t = t.max(xt);
    let (off, tol) = (t / 2.0 + 0.01 * k, t.max(k));
    let same_line = n.dot(x0 - g0).abs() <= off && n.dot(x1 - g0).abs() <= off;
    same_line && ((x0.dist(g0) <= tol && x1.dist(g1) <= tol) || (x0.dist(g1) <= tol && x1.dist(g0) <= tol))
}

fn same_gap(a: (Vec2, Vec2), b: (Vec2, Vec2), k: f64) -> bool {
    let tol = 0.01 * k;
    (a.0.dist(b.0) <= tol && a.1.dist(b.1) <= tol) || (a.0.dist(b.1) <= tol && a.1.dist(b.0) <= tol)
}

/// Whether the plan draws glazing in the opening `a`–`b` of a wall `t` thick (`k` units per inch):
/// lines across it, in line with the wall, between its faces, stopping at its jambs, that cover
/// most of the opening: one line, or the pieces of one pane line broken at its mullions (each a
/// pane's width at least, Q6369). A bare gap has none (Q6293).
fn glazed(segs: &[super::perceive::geometry::Seg], a: Vec2, b: Vec2, t: f64, k: f64) -> bool {
    glazing(segs, a, b, t, k).is_some()
}

/// [`glazed`], and how many mullions the plan draws in it: `None` when no glazing is drawn.
/// A pane line may be broken at its mullions into any number of pieces, however wide the opening
/// (Q6904: a 15' storefront's pane lines stop at five mullions, each piece under a quarter of the
/// opening): each break no wider than a mullion ([`storefront::Rules::mullion_break_max_in`]),
/// and either a tick drawn across the frame at it or short beside the panes it parts (a dash's
/// break is as long as a dash). Its mullions: those breaks and the ticks drawn across the frame
/// inside the opening.
fn glazing(segs: &[super::perceive::geometry::Seg], a: Vec2, b: Vec2, t: f64, k: f64) -> Option<usize> {
    let len = a.dist(b);
    if !(len.is_finite() && len > 1e-9) {
        return None;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp();
    let rules = storefront::rules();
    // Strictly between the wall's faces (a face line running through is the wall, not glass).
    let band = (t / 2.0 - 0.25 * k).max(0.0);
    let reach = t + 2.0 * k;
    // The smallest piece of a pane line: a pane between mullions, not a dash.
    let piece = (GLAZING_PIECE * len).max(GLAZING_PIECE_MIN_IN * k);
    let (pane_min, ticked_min) = (GLAZING_PANE_MIN_IN * k, GLAZING_PIECE_MIN_IN * k);
    let edge = 0.5 * ticked_min;
    // Each line in the opening: its offset from the wall's line and its stretch along the opening;
    // and the ticks across the frame inside it (where along).
    let mut pieces: Vec<(f64, f64, f64)> = Vec::new();
    let mut ticks: Vec<f64> = Vec::new();
    let mut whole = false;
    for sg in segs.iter().take(MAX_OBJECTS) {
        let d = sg.b - sg.a;
        let l = d.len();
        if !l.is_finite() || l <= 1e-9 {
            continue;
        }
        let (o0, o1) = (n.dot(sg.a - a), n.dot(sg.b - a));
        let (p0, p1) = (u.dot(sg.a - a).min(u.dot(sg.b - a)), u.dot(sg.a - a).max(u.dot(sg.b - a)));
        // A tick: square to the opening, no longer than the wall is deep and a little, across
        // the frame (inside the wall's depth), inside the opening (not at a jamb).
        if u.dot(d).abs() <= 0.1 * l && l >= 0.5 * k && l <= t + 2.0 * reach {
            let m = (p0 + p1) / 2.0;
            let (lo, hi) = (o0.min(o1), o0.max(o1));
            if lo < t / 2.0 && hi > -t / 2.0 && m > edge && m < len - edge && ticks.len() < MAX_GLAZING_PIECES {
                ticks.push(m);
            }
            continue;
        }
        if l < ticked_min.min(GLAZING_COVER * len) || u.cross(d).abs() > 0.02 * l {
            continue;
        }
        if o0.abs() >= band || o1.abs() >= band {
            continue;
        }
        if p0 < -reach || p1 > len + reach {
            continue;
        }
        let (c0, c1) = (p0.max(0.0), p1.min(len));
        if c1 - c0 >= GLAZING_COVER * len {
            whole = true;
        }
        if c1 - c0 >= ticked_min && pieces.len() < MAX_GLAZING_PIECES {
            pieces.push(((o0 + o1) / 2.0, c0, c1));
        }
    }
    let tick_at = |x0: f64, x1: f64| ticks.iter().any(|m| *m >= x0 - k && *m <= x1 + k);
    // The mullions: the breaks of the line found, and the ticks (each mullion once).
    let mullions = |breaks: &[f64]| {
        let mut at: Vec<f64> = breaks.iter().chain(&ticks).copied().filter(|m| m.is_finite()).collect();
        at.sort_by(f64::total_cmp);
        let mut n = 0usize;
        let mut last = f64::NEG_INFINITY;
        for m in at {
            if m - last > rules.mullion_break_max_in * k {
                n += 1;
                last = m;
            }
        }
        n.min(storefront::MAX_MULLIONS)
    };
    if whole {
        return Some(mullions(&[]));
    }
    // The pieces of one pane line (the same offset, within a quarter inch) together.
    pieces.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
    let tol = 0.25 * k;
    let (break_max, share) = (rules.mullion_break_max_in * k, rules.mullion_break_share);
    let mut i = 0;
    while i < pieces.len() {
        let Some(&(off, ..)) = pieces.get(i) else { break };
        let line: Vec<(f64, f64)> = pieces.iter().skip(i).take_while(|p| p.0 - off <= tol).map(|p| (p.1, p.2)).collect();
        i += line.len().max(1);
        let mut line = line;
        line.sort_by(|x, y| x.0.total_cmp(&y.0));
        // Pieces a pane's width at least, wherever they are (Q6369).
        let (mut covered, mut to) = (0.0f64, f64::NEG_INFINITY);
        for &(c0, c1) in line.iter().filter(|(c0, c1)| c1 - c0 >= piece) {
            let from = c0.max(to);
            if c1 > from {
                covered += c1 - from;
            }
            to = to.max(c1);
        }
        if covered >= GLAZING_COVER * len {
            return Some(mullions(&[]));
        }
        // One run of panes parted at mullions (Q6904): each break a mullion's.
        let mut run: Option<(f64, f64, f64, Vec<f64>)> = None;
        for &(c0, c1) in &line {
            run = match run.take() {
                None => Some((c0, c1, c1 - c0, Vec::new())),
                Some((s, e, last, mut breaks)) => {
                    let gap = c0 - e;
                    let this = c1 - c0;
                    if gap <= tol {
                        Some((s, e.max(c1), this, breaks))
                    } else {
                        let ticked = tick_at(e, c0);
                        let short = gap <= share * last.min(this) && last >= pane_min && this >= pane_min;
                        if gap <= break_max && (ticked || short) {
                            if breaks.len() < storefront::MAX_MULLIONS {
                                breaks.push((e + c0) / 2.0);
                            }
                            Some((s, e.max(c1), this, breaks))
                        } else {
                            if e - s >= GLAZING_COVER * len {
                                return Some(mullions(&breaks));
                            }
                            Some((c0, c1, this, Vec::new()))
                        }
                    }
                }
            };
        }
        if let Some((s, e, _, breaks)) = run
            && e - s >= GLAZING_COVER * len
        {
            return Some(mullions(&breaks));
        }
    }
    None
}

/// The cells (feet) the plan's lines are indexed by when looking for glazing across a gap wider
/// than an opening (Q6904).
const WIDE_GLASS_CELL_FT: f64 = 10.0;

/// The plan's lines by the cells they cross (built on first use), for the glazing across gaps
/// wider than an opening (Q6904): a whole level's lines are looked at once per gap otherwise.
struct GlassIndex<'a> {
    segs: &'a [super::perceive::geometry::Seg],
    cell: f64,
    longest: f64,
    cells: std::cell::OnceCell<HashMap<(i64, i64), Vec<usize>>>,
}

impl<'a> GlassIndex<'a> {
    fn new(segs: &'a [super::perceive::geometry::Seg], cell: f64, longest: f64) -> Self {
        Self { segs, cell: cell.max(1.0), longest, cells: std::cell::OnceCell::new() }
    }

    fn at(&self, p: Vec2) -> (i64, i64) {
        ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64)
    }

    /// The lines by the gap `g0`–`g1` of a wall `t` thick (`k` units per inch).
    fn near(&self, g0: Vec2, g1: Vec2, t: f64, k: f64) -> Vec<super::perceive::geometry::Seg> {
        let cells = self.cells.get_or_init(|| {
            let mut m: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
            for (si, sg) in self.segs.iter().enumerate().take(MAX_OBJECTS) {
                let l = sg.a.dist(sg.b);
                if !(l.is_finite() && l <= self.longest * 1.1 + self.cell) {
                    continue;
                }
                let ((x0, y0), (x1, y1)) =
                    (self.at(Vec2::new(sg.a.x.min(sg.b.x), sg.a.y.min(sg.b.y))), self.at(Vec2::new(sg.a.x.max(sg.b.x), sg.a.y.max(sg.b.y))));
                if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > MAX_GLASS_CELLS {
                    continue;
                }
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        m.entry((x, y)).or_default().push(si);
                    }
                }
            }
            m
        });
        let pad = t.max(0.0) + 4.0 * k;
        let ((x0, y0), (x1, y1)) =
            (self.at(Vec2::new(g0.x.min(g1.x) - pad, g0.y.min(g1.y) - pad)), self.at(Vec2::new(g0.x.max(g1.x) + pad, g0.y.max(g1.y) + pad)));
        let mut ids: Vec<usize> = Vec::new();
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) <= MAX_GLASS_CELLS {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    ids.extend(cells.get(&(x, y)).into_iter().flatten().copied());
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().filter_map(|si| self.segs.get(si).cloned()).collect()
    }
}

/// Most cells one line or one gap looks at in a [`GlassIndex`].
const MAX_GLASS_CELLS: i64 = 400;

/// The ends of the wall pieces either side of a gap in their line wider than an opening
/// (`max_gap`) and up to a storefront run (`wide_max`), that glazing parted at a mullion at least
/// spans ([`glazing`], Q6904). `k`: units per inch.
fn wide_glazed_ends(walls: &[PlanWall], glass: &GlassIndex, (max_gap, wide_max): (f64, f64), k: f64) -> Vec<Vec2> {
    let mut out = Vec::new();
    if !(wide_max.is_finite() && max_gap.is_finite() && wide_max > max_gap) {
        return out;
    }
    let n = walls.len().min(10_000);
    let Some(walls) = walls.get(..n) else { return out };
    let grid = WallGrid::build(walls, wide_max);
    for (i, a) in walls.iter().enumerate() {
        let la = a.a.dist(a.b);
        if !(la.is_finite() && la > 1e-9) {
            continue;
        }
        for (start, end) in [(a.a, a.b), (a.b, a.a)] {
            let u = (end - start) * (1.0 / la);
            for &j in grid.at(end) {
                let Some(b) = walls.get(j).filter(|_| j != i) else { continue };
                let lb = b.a.dist(b.b);
                if !(lb.is_finite() && lb > 1e-9)
                    || u.cross((b.b - b.a) * (1.0 / lb)).abs() > 0.01
                    || u.perp().dot(b.a - start).abs() > a.thickness.max(b.thickness) / 2.0
                {
                    continue;
                }
                let (b0, b1) = (u.dot(b.a - start).min(u.dot(b.b - start)), u.dot(b.a - start).max(u.dot(b.b - start)));
                let gap = b0 - la;
                if b1 <= la || gap <= max_gap || gap > wide_max {
                    continue;
                }
                let (g0, g1) = (end, end + u * gap);
                let t = a.thickness.max(b.thickness);
                if out.len() < MAX_OBJECTS && glazing(&glass.near(g0, g1, t, k), g0, g1, t, k).is_some_and(|m| m > 0) {
                    out.push(g0);
                    out.push(g1);
                }
            }
        }
    }
    out
}

/// A pane line broken at mullions: each piece covers at least this share of the opening …
const GLAZING_PIECE: f64 = 0.25;
/// … and at least this (inches); a pane parted from the next by a break with no tick drawn
/// across it is at least [`GLAZING_PANE_MIN_IN`] wide (Q6904).
const GLAZING_PIECE_MIN_IN: f64 = 6.0;
const GLAZING_PANE_MIN_IN: f64 = 12.0;
/// Most pieces of glazing weighed in one opening (hostile drawings).
const MAX_GLAZING_PIECES: usize = 256;

/// The lines a plan's glazing may be drawn with ([`glazed`]): the level's own (`segs`), and the
/// lines inside the blocks it inserts no larger than a window ([`MAX_GLAZING_BLOCK_IN`]),
/// nested ones too (to [`GLAZING_BLOCK_DEPTH`]), where they stand in the plan (Q6369).
fn glazing_segments(
    d: &Drawing,
    ents: &[&Arc<Entity>],
    segs: &[super::perceive::geometry::Seg],
    gaps: &[(Vec2, Vec2, f64)],
    k: f64,
) -> Vec<super::perceive::geometry::Seg> {
    let mut out: Vec<super::perceive::geometry::Seg> = segs.to_vec();
    if gaps.is_empty() {
        return out;
    }
    let max_size = MAX_GLAZING_BLOCK_IN * k;
    // A window-sized block over one of the gaps (its box reaching the gap's middle).
    let small = |e: &Entity| {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        !b.is_empty()
            && b.width().max(b.height()) <= max_size
            && gaps.iter().take(MAX_OBJECTS).any(|(g0, g1, t)| {
                let m = (*g0 + *g1) * 0.5;
                let r = t.max(0.0) + 2.0 * k;
                m.x >= b.min.x - r && m.x <= b.max.x + r && m.y >= b.min.y - r && m.y <= b.max.y + r
            })
    };
    let mut stack: Vec<(Entity, usize)> = ents
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Insert(_)))
        .take(MAX_GLAZING_BLOCKS)
        .filter(|e| small(e))
        .map(|e| ((***e).clone(), 0))
        .collect();
    let mut inside: Vec<Arc<Entity>> = Vec::new();
    while let Some((e, depth)) = stack.pop() {
        if inside.len() >= MAX_GLAZING_BLOCK_LINES {
            break;
        }
        for x in super::modify::explode_kind(d, &e).unwrap_or_default().into_iter().take(MAX_GLAZING_BLOCK_LINES) {
            match x.kind {
                EntityKind::Insert(_) if depth + 1 < GLAZING_BLOCK_DEPTH && stack.len() < MAX_GLAZING_BLOCKS => stack.push((x, depth + 1)),
                EntityKind::Line(_) | EntityKind::LwPolyline(_) => inside.push(Arc::new(x)),
                _ => {}
            }
        }
    }
    let refs: Vec<&Arc<Entity>> = inside.iter().collect();
    out.extend(super::perceive::geometry::segments(&refs));
    out
}

/// A block larger than this (inches, either way) holds no window's glazing.
const MAX_GLAZING_BLOCK_IN: f64 = 240.0;
/// Blocks in blocks looked into, at most this deep.
const GLAZING_BLOCK_DEPTH: usize = 3;
/// Most blocks looked into on a level, and most lines taken from them (hostile drawings).
const MAX_GLAZING_BLOCKS: usize = 200_000;
const MAX_GLAZING_BLOCK_LINES: usize = 2_000_000;

/// A door swing drawn on a plan: its hinge (the centre), radius, two ends and source.
struct Swing {
    c: Vec2,
    r: f64,
    ends: [Vec2; 2],
    handle: Handle,
}

/// The door swings among `ents`: arcs and open polylines (a swing flattened, as prints arrive,
/// alone or joined to its leaf and the wall's lines, or printed dash by dash) on one circle
/// through 60–100°, a door's radius (16"–54" at `k` units per inch).
fn drawn_swings(ents: &[&Arc<Entity>], k: f64) -> Vec<Swing> {
    drawn_swings_counted(ents, k).0
}

/// [`drawn_swings`], and how many arcs were left out as pieces of one circle
/// ([`drop_circle_pieces`]).
fn drawn_swings_counted(ents: &[&Arc<Entity>], k: f64) -> (Vec<Swing>, usize) {
    let mut out = swing_candidates(ents, k);
    let pieces = drop_circle_pieces(&mut out, k);
    (out, pieces)
}

/// Leaves out the swings that are pieces of one circle drawn around something
/// ([`super::perceive::geometry::circle_pieces`], Q6756). How many swings were left out.
fn drop_circle_pieces(swings: &mut Vec<Swing>, k: f64) -> usize {
    let arcs: Vec<(Vec2, f64, [Vec2; 2])> = swings.iter().map(|s| (s.c, s.r, s.ends)).collect();
    let piece = super::perceive::geometry::circle_pieces(&arcs, k);
    let mut n = 0;
    let before = swings.len();
    swings.retain(|_| {
        let keep = !piece.get(n).copied().unwrap_or(false);
        n += 1;
        keep
    });
    before - swings.len()
}

/// The swing-like arcs among `ents`, before pieces of one circle are told apart.
fn swing_candidates(ents: &[&Arc<Entity>], k: f64) -> Vec<Swing> {
    let (rmin, rmax) = (16.0 * k, 54.0 * k);
    let mut out = Vec::new();
    for e in ents.iter().take(MAX_OBJECTS) {
        let swings: Vec<(Vec2, f64, [Vec2; 2])> = match &e.kind {
            EntityKind::Arc(a) => {
                let mut sweep = (a.end - a.start).rem_euclid(std::f64::consts::TAU);
                if sweep < 1e-9 {
                    sweep = std::f64::consts::TAU;
                }
                let c = a.center.xy();
                (60.0..=100.0)
                    .contains(&sweep.to_degrees())
                    .then(|| (c, a.radius, [c + Vec2::from_angle(a.start) * a.radius, c + Vec2::from_angle(a.end) * a.radius]))
                    .into_iter()
                    .collect()
            }
            EntityKind::LwPolyline(p) if !p.closed && (3..=200).contains(&p.vertices.len()) => {
                let pts = cadaddy_geom::Polyline { vertices: p.vertices.clone(), closed: false }.tessellate(1e-3);
                super::perceive::geometry::flat_swings(&pts).into_iter().map(|(c, r, _, ends)| (c, r, ends)).collect()
            }
            _ => Vec::new(),
        };
        for (c, r, ends) in swings.into_iter().filter(|(c, r, _)| c.is_finite() && (rmin..=rmax).contains(r)) {
            if out.len() >= MAX_OBJECTS {
                break;
            }
            out.push(Swing { c, r, ends, handle: e.handle });
        }
    }
    // A swing printed dashed, dash by dash (Q6487).
    for (handle, _, pts) in super::perceive::geometry::dash_runs(ents, k) {
        for (c, r, _, ends) in super::perceive::geometry::flat_swings(&pts) {
            if c.is_finite() && (rmin..=rmax).contains(&r) && out.len() < MAX_OBJECTS {
                out.push(Swing { c, r, ends, handle });
            }
        }
    }
    out
}

/// The hinge points of the door swings among `ents` (`k` units per inch).
pub(crate) fn swing_hinges(ents: &[&Arc<Entity>], k: f64) -> Vec<Vec2> {
    drawn_swings(ents, k).into_iter().map(|s| s.c).collect()
}

/// Walls looked at for the building's outline, at most (a level; hostile drawings).
const MAX_CLUSTERED: usize = 20_000;

/// Most passes [`outside_runs`] makes taking in a run of pairs from a wall's end.
const MAX_RUN_PASSES: usize = 64;
/// How near the walls' extents' edge (inches, past the run's thickness) a run of the outside wall
/// lies.
const OUTSIDE_EDGE_IN: f64 = 12.0;

/// Of the pairs `cands`, those that run on in line from the end of one of the `walls` (or of a
/// pair so taken: [`fills_a_wall`]), about as thick, along the edge of the walls' extents it runs
/// parallel to, where no wall is yet: the building's outside wall continued where it is drawn
/// with a lighter pen (Q6487).
fn outside_runs(
    cands: Vec<super::perceive::geometry::Pair>,
    walls: &[super::perceive::geometry::Pair],
    k: f64,
) -> Vec<super::perceive::geometry::Pair> {
    let b = cadaddy_geom::Bounds2::from_points(walls.iter().flat_map(|p| [p.c0, p.c1]).filter(|q| q.is_finite()));
    if b.is_empty() {
        return Vec::new();
    }
    // Running along an edge of the extents (an edge it is parallel to), near it.
    let on_edge = |p: &super::perceive::geometry::Pair| {
        let m = (p.c0 + p.c1) * 0.5;
        let d = p.c1 - p.c0;
        let reach = p.thickness.abs() + OUTSIDE_EDGE_IN * k;
        let edge = if d.x.abs() >= 20.0 * d.y.abs() {
            (m.y - b.min.y).abs().min((b.max.y - m.y).abs())
        } else if d.y.abs() >= 20.0 * d.x.abs() {
            (m.x - b.min.x).abs().min((b.max.x - m.x).abs())
        } else {
            f64::INFINITY
        };
        b.contains(m) && edge <= reach
    };
    // In line from the end of one of `ws` and about as thick: the rest of that wall.
    let continues = |p: &super::perceive::geometry::Pair, ws: &[super::perceive::geometry::Pair]| fills_a_wall(p.c0, p.c1, p.thickness, ws, k);
    // Along a wall already there (its finish or insulation lines): nothing to take in.
    let along = |p: &super::perceive::geometry::Pair, ws: &[super::perceive::geometry::Pair]| {
        let m = (p.c0 + p.c1) * 0.5;
        ws.iter().any(|w| seg_dist(m, w.c0, w.c1) <= 0.5 * (w.thickness + p.thickness))
    };
    let mut left: Vec<_> = cands.into_iter().filter(|p| on_edge(p) && !along(p, walls)).collect();
    let mut taken: Vec<super::perceive::geometry::Pair> = Vec::new();
    for _ in 0..MAX_RUN_PASSES {
        let (fill, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|p| !along(p, &taken) && (continues(p, walls) || continues(p, &taken)));
        left = rest;
        if fill.is_empty() {
            break;
        }
        taken.extend(fill);
    }
    taken
}

/// How much thicker or thinner than a wall (a share of its thickness) a pair running on from its
/// end may be and still be the rest of it: a 20" vanity or a 12" cooktop drawn lighter beside a
/// 4" partition's end is the thing standing there, no more of the partition (Q6276).
const FILL_THICKNESS_SHARE: f64 = 0.5;

/// Whether a pair (centreline `a`–`b`, `t` thick) runs in line with one of the walls, about as
/// thick ([`FILL_THICKNESS_SHARE`]), and meets its end (within its thickness and 3"): the rest of
/// that wall across a gap, not a thing beside it.
fn fills_a_wall(a: Vec2, b: Vec2, t: f64, walls: &[super::perceive::geometry::Pair], k: f64) -> bool {
    let len = a.dist(b);
    if len.is_nan() || len <= 1e-9 || !t.is_finite() {
        return false;
    }
    let u = (b - a) * (1.0 / len);
    walls.iter().any(|w| {
        let wl = w.c0.dist(w.c1);
        if wl.is_nan() || wl <= 1e-9 || (w.c1 - w.c0).cross(u).abs() > 0.05 * wl {
            return false;
        }
        if (t - w.thickness).abs() > FILL_THICKNESS_SHARE * w.thickness.abs() {
            return false;
        }
        let off = (w.c0 - a).cross(u).abs();
        let reach = t.max(w.thickness) + 3.0 * k;
        off <= 0.5 * t.max(w.thickness) && [a, b].iter().any(|p| p.dist(w.c0).min(p.dist(w.c1)) <= reach)
    })
}

/// How far (inches) a window's frame line may run past the jamb of the gap it is drawn in (into
/// the wall's end, or short of it), and still lie within the gap.
const FRAME_REACH_IN: f64 = 2.0;

/// How far (inches) a window's sill, stool or trim may be drawn past the face of the wall it is
/// in.
const FRAME_SILL_IN: f64 = 6.0;

/// Most pairs looked at as a window's frame across a gap (a level; hostile drawings).
const MAX_FRAME_CANDIDATES: usize = 200_000;
/// Most rounds a frame broken at its mullions is followed along (Q6904).
const MAX_FRAME_RUN: usize = 64;

/// How far (inches) a window unit's length may be from its scheduled type's width (the unit's
/// frame against the opening the schedule gives) and still be a window of that width (Q6911).
const UNIT_WIDTH_TOL_IN: f64 = 2.0;
/// How much deeper (inches) than the wall in line with it a window unit drawn in plan is at
/// least: its frame, sill or shelf standing proud of a face (Q6911).
const UNIT_PROUD_IN: f64 = 1.0;
/// Most window units looked at on a level (hostile drawings).
const MAX_UNITS: usize = 2_000;

/// The window units a level's plan draws (Q6911), and its face pairs that are theirs: a window
/// drawn in plan as its unit (a service window's frame with its sashes, its sill and shelf) is a
/// pair of `cands` a scheduled window type's width long (`widths`, drawing units, within
/// [`UNIT_WIDTH_TOL_IN`]), holding glazing or sash lines along it between its faces ([`glazing`]
/// over `lines`), in line with a wall: another pair of `cands`, its centreline in the unit's
/// depth, ending where the unit starts or stops and running on away from it, at least
/// [`UNIT_PROUD_IN`] thinner (the unit stands proud of the wall's face). Its faces are the
/// unit's, not a wall's: the wall is open there, the window's opening. A piece as deep as the
/// wall it continues stays a wall whatever is drawn in it. Returns which pairs are a unit's (the
/// unit's own and every reading lying inside one), and each unit (its centreline's ends and its
/// depth). `k`: drawing units per inch.
fn window_units(
    cands: &[super::perceive::geometry::Pair],
    lines: &[super::perceive::geometry::Seg],
    widths: &[f64],
    k: f64,
) -> (Vec<bool>, Vec<(Vec2, Vec2, f64)>) {
    let mut out = vec![false; cands.len()];
    let mut units: Vec<(Vec2, Vec2, f64)> = Vec::new();
    let widest = widths.iter().copied().filter(|w| w.is_finite()).fold(0.0f64, f64::max);
    if !(k.is_finite() && k > 0.0) || widest <= 0.0 || cands.len() < 2 {
        return (out, units);
    }
    let (tol, proud, reach) = (UNIT_WIDTH_TOL_IN * k, UNIT_PROUD_IN * k, FRAME_REACH_IN * k);
    let fits = |len: f64| widths.iter().any(|w| (len - w).abs() <= tol);
    let looked: Vec<usize> = cands.iter().enumerate().filter(|(_, c)| fits(c.c0.dist(c.c1))).map(|(i, _)| i).take(MAX_UNITS).collect();
    if looked.is_empty() {
        return (out, units);
    }
    // The pairs by the cells of their ends, the lines by their middles' (2' cells).
    let cell = 24.0 * k;
    let at = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut ends: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate().take(MAX_OBJECTS) {
        for p in [c.c0, c.c1] {
            if p.is_finite() {
                ends.entry(at(p)).or_default().push(i);
            }
        }
    }
    let mut line_cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, sg) in lines.iter().enumerate().take(MAX_OBJECTS) {
        let m = sg.a.mid(sg.b);
        if m.is_finite() && sg.a.dist(sg.b) <= widest + tol + cell {
            line_cells.entry(at(m)).or_default().push(i);
        }
    }
    let near = |cells: &HashMap<(i64, i64), Vec<usize>>, lo: Vec2, hi: Vec2| -> Vec<usize> {
        let ((x0, y0), (x1, y1)) = (at(lo), at(hi));
        let mut v: Vec<usize> = Vec::new();
        if x1.saturating_sub(x0).saturating_add(y1.saturating_sub(y0)) > 64 {
            return v;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                v.extend(cells.get(&(x, y)).into_iter().flatten().copied());
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    for &ci in &looked {
        let Some(c) = cands.get(ci) else { continue };
        let len = c.c0.dist(c.c1);
        if !(len.is_finite() && len > 1e-9 && c.thickness.is_finite()) {
            continue;
        }
        let (u, t) = ((c.c1 - c.c0) * (1.0 / len), c.thickness);
        let n = u.perp();
        let pad = Vec2::new(reach + t, reach + t);
        // The walls in line ending where it starts or stops (their centrelines in its depth),
        // running on away from it: one at least, and it stands proud of every one of them (a box
        // flush with a wall's face is that wall's opening drawn shut, not a unit).
        let mut in_line = 0usize;
        let mut proud_of_all = true;
        for p in [c.c0, c.c1] {
            for hi in near(&ends, p - pad, p + pad) {
                let Some(h) = cands.get(hi).filter(|_| hi != ci) else { continue };
                let hl = h.c0.dist(h.c1);
                if !(hl.is_finite() && hl > 1e-9) || u.cross((h.c1 - h.c0) * (1.0 / hl)).abs() > 0.02 {
                    continue;
                }
                let off = n.dot(h.c0.mid(h.c1) - c.c0.mid(c.c1));
                if off.abs() > t / 2.0 {
                    continue;
                }
                let (s0, s1) = (u.dot(h.c0 - c.c0).min(u.dot(h.c1 - c.c0)), u.dot(h.c0 - c.c0).max(u.dot(h.c1 - c.c0)));
                let at_end = (s1.abs() <= reach && s0 < -reach) || ((s0 - len).abs() <= reach && s1 > len + reach);
                if !at_end {
                    continue;
                }
                in_line += 1;
                // Both its faces inside the unit's, a quarter inch at least.
                if off.abs() + h.thickness / 2.0 > t / 2.0 - 0.25 * k || h.thickness + proud > t || n.dot(h.c0 - h.c1).abs() > 0.25 * k {
                    proud_of_all = false;
                }
            }
        }
        let wall_in_line = in_line > 0 && proud_of_all;
        if !wall_in_line {
            continue;
        }
        let (lo, hi) = (Vec2::new(c.c0.x.min(c.c1.x), c.c0.y.min(c.c1.y)) - pad, Vec2::new(c.c0.x.max(c.c1.x), c.c0.y.max(c.c1.y)) + pad);
        let here: Vec<super::perceive::geometry::Seg> = near(&line_cells, lo, hi).into_iter().filter_map(|i| lines.get(i).cloned()).collect();
        // Shut at both ends by a line across it (a unit's outline), with no hatching in it (a
        // wall's poché: diagonal lines), and glazing or sashes along it.
        let along = |sg: &super::perceive::geometry::Seg| (u.dot(sg.a - c.c0), u.dot(sg.b - c.c0), n.dot(sg.a - c.c0), n.dot(sg.b - c.c0));
        let shut = |at: f64| {
            here.iter().any(|sg| {
                let (p0, p1, o0, o1) = along(sg);
                (p0 - at).abs() <= reach && (p1 - at).abs() <= reach && (o0 - o1).abs() >= 0.75 * t
            })
        };
        let hatched = here
            .iter()
            .filter(|sg| {
                let (p0, p1, o0, o1) = along(sg);
                let (dp, dn) = ((p1 - p0).abs(), (o1 - o0).abs());
                let (pm, om) = ((p0 + p1) / 2.0, (o0 + o1) / 2.0);
                let inside = pm > 0.0 && pm < len && om.abs() < t / 2.0;
                inside && dp > 0.25 * dn && dn > 0.25 * dp && dp.hypot(dn) >= 0.25 * t
            })
            .count()
            > 1;
        if !shut(0.0) || !shut(len) || hatched || glazing(&here, c.c0, c.c1, t, k).is_none() {
            continue;
        }
        // One unit read twice (its outline and a frame line inside it): the deeper reading.
        let mid = c.c0.mid(c.c1);
        match units.iter().position(|(a, b, _)| a.mid(*b).dist(mid) <= t && (a.dist(*b) - len).abs() <= tol) {
            Some(i) => {
                if let Some(x) = units.get_mut(i).filter(|x| x.2 < t) {
                    *x = (c.c0, c.c1, t);
                }
            }
            None if units.len() < MAX_UNITS => units.push((c.c0, c.c1, t)),
            None => {}
        }
    }
    // The unit's readings: every pair in line lying within a unit's outline.
    for (i, c) in cands.iter().enumerate() {
        let Some(x) = out.get_mut(i) else { continue };
        *x = units.iter().any(|(a, b, t)| {
            let len = a.dist(*b);
            if !(len.is_finite() && len > 1e-9) {
                return false;
            }
            let u = (*b - *a) * (1.0 / len);
            let cl = c.c0.dist(c.c1);
            cl.is_finite()
                && cl > 1e-9
                && u.cross((c.c1 - c.c0) * (1.0 / cl)).abs() <= 0.02
                && [c.c0, c.c1].iter().all(|p| {
                    let s = u.dot(*p - *a);
                    s >= -reach && s <= len + reach && u.perp().dot(*p - *a).abs() <= t / 2.0 + 0.5 * k
                })
        });
    }
    (out, units)
}

/// The depth two walls in line share (Q6911): each given by its centreline's offset from a line
/// and its thickness; the shared depth's thickness and its middle's offset. `None` when they
/// share less than a quarter inch's depth (`k`-free: drawing units).
fn common_depth((off0, t0): (f64, f64), (off1, t1): (f64, f64)) -> Option<(f64, f64)> {
    let lo = (off0 - t0 / 2.0).max(off1 - t1 / 2.0);
    let hi = (off0 + t0 / 2.0).min(off1 + t1 / 2.0);
    (hi.is_finite() && lo.is_finite() && hi > lo).then(|| (hi - lo, (lo + hi) / 2.0))
}

/// Which of the pairs `cands` (faces in `faces`) are a window drawn across a gap in a wall, not a
/// wall bridging it (Q6424). A window's gap: a pair of `cands` lies between the ends of two of the
/// walls `hosts` in line (an opening's width apart: `range`, sheet units), its faces wholly
/// within the gap's extent and its centreline within the walls' depth, and a line of the level's
/// (`lines`) is drawn strictly between the walls' faces across the gap ([`glazed`]: the frame's
/// glazing or sill line, or two glazing lines from jamb to jamb paired up themselves). Every pair
/// of `cands` in line lying wholly within such a gap's extent, a face of it in the wall's depth or
/// both within a sill's projection past it ([`FRAME_SILL_IN`]), is the window's (its frame's
/// outline, an inner frame inset from the jambs, the frame paired with a sill, a sill's or a
/// stool's outline). The walls either
/// side must be walls: not themselves such a piece between two others (`hosts_are_cands`: the
/// same list), so a facade of short piers drawn with lines inside them between windows keeps its
/// piers. A wall piece in line with nothing inside it, and the pairs of a line running on past
/// the gap (a wall drawn with a line between its faces), stay walls. `k`: sheet units per inch.
fn frames_in_gaps(
    cands: &[super::perceive::geometry::Pair],
    faces: &[super::perceive::geometry::Seg],
    hosts: &[super::perceive::geometry::Pair],
    hosts_are_cands: bool,
    lines: &[super::perceive::geometry::Seg],
    (min_gap, max_gap): (f64, f64),
    k: f64,
) -> Vec<bool> {
    let mut out = vec![false; cands.len()];
    if !(k.is_finite() && k > 0.0 && min_gap.is_finite() && max_gap.is_finite() && max_gap >= min_gap) || cands.is_empty() || hosts.len() < 2 {
        return out;
    }
    let (reach, tol, sill) = (FRAME_REACH_IN * k, 0.5 * k, FRAME_SILL_IN * k);
    let longest = max_gap + 2.0 * reach;
    let (break_max, wide_max) = (storefront::rules().mullion_break_max_in * k, (storefront::rules().max_glazed_opening_ft * 12.0 * k).max(max_gap));
    let seg_len = |i: usize| faces.get(i).map(|s| s.a.dist(s.b));
    // A pair no longer than an opening, nor are its faces.
    let short = |p: &super::perceive::geometry::Pair| {
        p.c0.dist(p.c1) <= longest && p.faces.iter().all(|&f| seg_len(f).is_some_and(|l| l.is_finite() && l <= longest))
    };
    if !cands.iter().any(short) {
        return out;
    }
    // The hosts by the cells of their ends, the lines and the short pairs by their middles' (2'
    // cells).
    let cell = 24.0 * k;
    let at = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut host_cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, h) in hosts.iter().enumerate().take(MAX_OBJECTS) {
        if h.c0.is_finite() && h.c1.is_finite() && h.thickness.is_finite() {
            for p in [h.c0, h.c1] {
                host_cells.entry(at(p)).or_default().push(i);
            }
        }
    }
    let mut line_cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in lines.iter().enumerate().take(MAX_OBJECTS) {
        let m = s.a.mid(s.b);
        if m.is_finite() && s.a.dist(s.b) <= longest + 2.0 * max_gap.max(cell) {
            line_cells.entry(at(m)).or_default().push(i);
        }
    }
    let mut cand_cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate().take(MAX_FRAME_CANDIDATES) {
        let m = c.c0.mid(c.c1);
        if m.is_finite() && short(c) {
            cand_cells.entry(at(m)).or_default().push(i);
        }
    }
    let near = |cells: &HashMap<(i64, i64), Vec<usize>>, lo: Vec2, hi: Vec2| -> Vec<usize> {
        let ((x0, y0), (x1, y1)) = (at(lo), at(hi));
        let mut v: Vec<usize> = Vec::new();
        // A gap spans a few cells (at most an opening's width and a wall's depth).
        if (x1 - x0).saturating_add(y1 - y0) > 64 {
            return v;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                v.extend(cells.get(&(x, y)).into_iter().flatten().copied());
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    // The window gaps: (start, direction, length, host thickness, the hosts either side).
    let mut gaps: Vec<(Vec2, Vec2, f64, f64, [usize; 2])> = Vec::new();
    // The pairs that are such a window's piece between two others (whatever those are).
    let mut pieces = vec![false; cands.len()];
    for (ci, c) in cands.iter().enumerate().take(MAX_FRAME_CANDIDATES) {
        if !short(c) || gaps.len() >= MAX_FRAME_CANDIDATES {
            continue;
        }
        let len = c.c0.dist(c.c1);
        if !(len.is_finite() && len > 1e-9) {
            continue;
        }
        let u = (c.c1 - c.c0) * (1.0 / len);
        let n = u.perp();
        // The walls in line ending at either end of it: (end along it, centreline offset,
        // thickness, host) — before its start, and past its end.
        type Side = Option<(f64, f64, f64, usize)>;
        let (mut before, mut after): (Side, Side) = (None, None);
        // A frame broken at its mullions (Q6904): the pairs in line with it (its offset and
        // depth), each a mullion's break from the next, are one frame, its walls at the run's
        // ends: (start, end) along it.
        let (mut cs, mut ce) = (0.0f64, len);
        // A joint at `j` (along it) is a mullion's: a pane line between the frame's faces, at
        // one offset, runs up to it on one side and on from it on the other (a pier between two
        // windows has no pane line through it).
        let pane_across = |j: f64| -> bool {
            let at = c.c0 + u * j;
            let r = Vec2::new(break_max + cell, break_max + cell);
            let band = (c.thickness / 2.0 - 0.25 * k).max(0.0);
            let (mut left, mut right): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
            for li in near(&line_cells, at - r, at + r) {
                let Some(sg) = lines.get(li) else { continue };
                let d = sg.b - sg.a;
                let l = d.len();
                if !(l.is_finite() && l > 1e-9) || u.cross(d).abs() > 0.02 * l {
                    continue;
                }
                let (o0, o1) = (n.dot(sg.a - c.c0), n.dot(sg.b - c.c0));
                if o0.abs() >= band || o1.abs() >= band {
                    continue;
                }
                let (p0, p1) = (u.dot(sg.a - c.c0).min(u.dot(sg.b - c.c0)), u.dot(sg.a - c.c0).max(u.dot(sg.b - c.c0)));
                let off = (o0 + o1) / 2.0;
                if p0 < j - 6.0 * k && p1 > j + 6.0 * k {
                    left.push(off);
                    right.push(off);
                    continue;
                }
                if p1 >= j - break_max - tol && p1 <= j + break_max && p0 < j - 6.0 * k {
                    left.push(off);
                }
                if p0 <= j + break_max + tol && p0 >= j - break_max && p1 > j + 6.0 * k {
                    right.push(off);
                }
            }
            left.iter().any(|a| right.iter().any(|b| (a - b).abs() <= 0.25 * k))
        };
        for _ in 0..MAX_FRAME_RUN {
            let pad = Vec2::new(break_max + longest / 2.0 + cell, break_max + longest / 2.0 + cell);
            let (p, q) = (c.c0 + u * cs, c.c0 + u * ce);
            let (lo, hi) = (Vec2::new(p.x.min(q.x), p.y.min(q.y)) - pad, Vec2::new(p.x.max(q.x), p.y.max(q.y)) + pad);
            let mut grew = false;
            for di in near(&cand_cells, lo, hi) {
                let Some(dp) = cands.get(di) else { continue };
                let dl = dp.c0.dist(dp.c1);
                if !(dl.is_finite() && dl > 1e-9)
                    || u.cross((dp.c1 - dp.c0) * (1.0 / dl)).abs() > 0.02
                    || n.dot(dp.c0 - c.c0).abs() > tol
                    || (dp.thickness - c.thickness).abs() > tol
                {
                    continue;
                }
                let (d0, d1) = (u.dot(dp.c0 - c.c0).min(u.dot(dp.c1 - c.c0)), u.dot(dp.c0 - c.c0).max(u.dot(dp.c1 - c.c0)));
                if d1 > ce + tol && d0 > cs && d0 <= ce + break_max && pane_across((ce + d0.max(ce - tol)) / 2.0) {
                    ce = d1;
                    grew = true;
                }
                if d0 < cs - tol && d1 < ce && d1 >= cs - break_max && pane_across((cs + d1.min(cs + tol)) / 2.0) {
                    cs = d0;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let broken = cs < -tol || ce > len + tol;
        let r = Vec2::new(reach + cell, reach + cell);
        let (from, to) = (c.c0 + u * cs, c.c0 + u * ce);
        let mut by: Vec<usize> = near(&host_cells, from - r, from + r);
        by.extend(near(&host_cells, to - r, to + r));
        for hi in by {
            let Some(h) = hosts.get(hi) else { continue };
            let hl = h.c0.dist(h.c1);
            if hl.is_nan() || hl <= 1e-9 || u.cross((h.c1 - h.c0) * (1.0 / hl)).abs() > 0.02 {
                continue;
            }
            // Its centreline within the wall's depth.
            let off = n.dot(h.c0 - c.c0);
            if off.abs() > h.thickness / 2.0 + tol {
                continue;
            }
            let (s0, s1) = (u.dot(h.c0 - c.c0).min(u.dot(h.c1 - c.c0)), u.dot(h.c0 - c.c0).max(u.dot(h.c1 - c.c0)));
            // The thickest wall of each side: the wall, not a lining of it.
            let pick = |cur: Side, end: f64| match cur {
                Some(x) if x.2 >= h.thickness => Some(x),
                _ => Some((end, off, h.thickness, hi)),
            };
            if (s1 - cs).abs() <= reach && s0 < cs - reach {
                before = pick(before, s1);
            } else if (s0 - ce).abs() <= reach && s1 > ce + reach {
                after = pick(after, s0);
            }
        }
        let (Some((g0, off0, t0, h0)), Some((g1, off1, t1, h1))) = (before, after) else { continue };
        let gap = g1 - g0;
        // A frame parted at mullions may span a storefront run, wider than an opening.
        if gap < min_gap || gap > if broken { wide_max } else { max_gap } {
            continue;
        }
        // Both faces wholly within the gap's extent.
        let within = c.faces.iter().all(|&f| {
            faces.get(f).is_some_and(|s| {
                let (p0, p1) = (u.dot(s.a - c.c0), u.dot(s.b - c.c0));
                p0.min(p1) >= g0 - reach && p0.max(p1) <= g1 + reach
            })
        });
        if !within {
            continue;
        }
        // Glazing (or a sill line) drawn between the walls' faces across the gap.
        let (t, off) = (t0.min(t1), (off0 + off1) / 2.0);
        let (a, b) = (c.c0 + u * g0 + n * off, c.c0 + u * g1 + n * off);
        let pad = Vec2::new(t + reach, t + reach);
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)) - pad, Vec2::new(a.x.max(b.x), a.y.max(b.y)) + pad);
        let here: Vec<super::perceive::geometry::Seg> = near(&line_cells, lo, hi).into_iter().filter_map(|i| lines.get(i).cloned()).collect();
        // Between the faces of both walls (Q6911): two walls either side not on one centreline
        // (a lining or a thicker reading on one side) share only part of their depth, and a face
        // of either inside the other's depth is a wall's face, no glazing.
        let Some((gt, goff)) = common_depth((off0, t0), (off1, t1)) else { continue };
        let (ga, gb) = (c.c0 + u * g0 + n * goff, c.c0 + u * g1 + n * goff);
        if glazing(&here, ga, gb, gt, k).is_some_and(|mullions| gap <= max_gap || mullions > 0) {
            if let Some(x) = pieces.get_mut(ci) {
                *x = true;
            }
            gaps.push((a, u, gap, t, [h0, h1]));
        }
    }
    // Each gap whose walls either side are walls (not pieces between two others themselves):
    // every pair wholly within it, in line, is the window's.
    for (a, u, len, t, hs) in gaps {
        if hosts_are_cands && hs.iter().any(|&h| pieces.get(h).copied().unwrap_or(false)) {
            continue;
        }
        let n = u.perp();
        let b = a + u * len;
        let pad = Vec2::new(t + reach, t + reach);
        let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)) - pad, Vec2::new(a.x.max(b.x), a.y.max(b.y)) + pad);
        for ci in near(&cand_cells, lo, hi) {
            let Some(c) = cands.get(ci) else { continue };
            let cl = c.c0.dist(c.c1);
            if cl.is_nan() || cl <= 1e-9 || u.cross((c.c1 - c.c0) * (1.0 / cl)).abs() > 0.02 {
                continue;
            }
            let inside = c.faces.iter().all(|&f| {
                faces.get(f).is_some_and(|s| {
                    let (p0, p1) = (u.dot(s.a - a), u.dot(s.b - a));
                    p0.min(p1) >= -reach && p0.max(p1) <= len + reach
                })
            });
            // A face of it in the wall's depth (a frame line, paired with another of the window's
            // lines however far out), or both within a sill's projection past its face (a sill's,
            // a stool's or trim's outline).
            let off = |f: usize| faces.get(f).map(|s| n.dot(s.a.mid(s.b) - a).abs());
            let framed = c.faces.iter().any(|&f| off(f).is_some_and(|o| o <= t / 2.0 + tol))
                || c.faces.iter().all(|&f| off(f).is_some_and(|o| o <= t / 2.0 + sill));
            if inside
                && framed
                && let Some(x) = out.get_mut(ci)
            {
                *x = true;
            }
        }
    }
    out
}

/// The share of a plan's lines (on its wall layers) drawn solid for its screened lines to be left
/// out of its walls: less, the plan is drawn in grey throughout (an underlay, a faded set).
const SOLID_SHARE: f64 = 0.2;

/// Whether a colour is a light screen: a grey nearer white than black (true colour, or ACI 9,
/// 253, 254), which a print draws what isn't built in. A mid grey (ACI 8) can be built work drawn
/// lighter (the windows in a wall).
fn screened(c: cadaddy_color::Color) -> bool {
    match c {
        cadaddy_color::Color::True(cadaddy_color::Rgb(r, g, b)) => {
            r.abs_diff(g) <= 8 && g.abs_diff(b) <= 8 && r.abs_diff(b) <= 8 && (150..=240).contains(&r)
        }
        cadaddy_color::Color::Index(i) => matches!(i, 9 | 253 | 254),
        _ => false,
    }
}

/// The root of `i` in a union-find forest (halving the path on the way).
fn root(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i) else { break };
        if p == i {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = gp;
        }
        i = gp;
    }
    i
}

/// The fills (solids, hatches, traces) among a level's objects: their extents.
fn fills(d: &Drawing, ents: &[&Arc<Entity>]) -> Vec<(Vec2, Vec2)> {
    ents.iter()
        .filter(|e| matches!(e.kind, EntityKind::Hatch(_) | EntityKind::Solid(_) | EntityKind::Trace(_)))
        .filter_map(|e| {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (!b.is_empty() && b.min.is_finite() && b.max.is_finite()).then_some((b.min, b.max))
        })
        .take(MAX_OBJECTS)
        .collect()
}

/// Whether the wall `w` (running across or up the plan) is filled along its body: a fill no wider
/// than the wall over its middle and at least half its length (the poché a drafter gives a cut
/// wall; a floor's hatch spreads far wider).
fn poched(w: &PlanWall, fills: &[(Vec2, Vec2)], k: f64) -> bool {
    let d = w.b - w.a;
    let across_x = d.x.abs() >= d.y.abs();
    let len = d.len();
    // Only walls along the plan's axes: a fill's extents say nothing of a slanted one.
    if len <= 1e-9 || d.x.abs().min(d.y.abs()) > 0.05 * len {
        return false;
    }
    let mid = w.a.mid(w.b);
    let slack = 2.0 * k;
    fills.iter().any(|(lo, hi)| {
        let ((a0, a1), (c0, c1), m_along, m_across) =
            if across_x { ((lo.x, hi.x), (lo.y, hi.y), mid.x, mid.y) } else { ((lo.y, hi.y), (lo.x, hi.x), mid.y, mid.x) };
        let (w0, w1) = if across_x { (w.a.x.min(w.b.x), w.a.x.max(w.b.x)) } else { (w.a.y.min(w.b.y), w.a.y.max(w.b.y)) };
        let along = a1.min(w1) - a0.max(w0);
        (a0 - slack..=a1 + slack).contains(&m_along)
            && (c0 - slack..=c1 + slack).contains(&m_across)
            && c1 - c0 <= w.thickness + slack
            && along >= 0.5 * len
    })
}

/// A wall's body hatched (Q6909): diagonal strokes of a poché pattern, at least one every this
/// many inches along it, three at least.
const HATCH_STROKE_EVERY_IN: f64 = 24.0;
const HATCH_STROKES_MIN: usize = 3;
/// A poché stroke spans at least this share of the wall's thickness across it, and this many
/// inches (a floor pattern's specks and a symbol's marks are shorter).
const HATCH_SPAN: (f64, f64) = (0.4, 2.0);
/// A poché stroke runs across the wall at an angle between these, degrees (a pattern's 45°; a
/// shelf's slats and a counter's ends square across, and its edges along, are no hatch).
const HATCH_ANGLE_DEG: (f64, f64) = (20.0, 70.0);
/// Strokes looked at for one wall, at most.
const MAX_HATCH_NEAR: usize = 20_000;

/// Whether the wall `w` is hatched along its body (Q6909): diagonal strokes (a poché pattern drawn
/// as lines, as prints arrive) with both ends inside its body, spanning a good part of it across
/// ([`HATCH_SPAN`]), at least one every
/// [`HATCH_STROKE_EVERY_IN`] along it. A cut wall drawn light on a print (a shell's walls poché'd
/// by the architect) is a wall all the same. `grid` indexes `segs`; `k` is drawing units an inch.
fn hatched(w: &PlanWall, segs: &[super::perceive::geometry::Seg], grid: &WallGrid, k: f64) -> bool {
    let len = w.a.dist(w.b);
    if !(len > 1e-9 && len.is_finite() && w.thickness.is_finite() && w.thickness > 0.0 && k > 0.0) {
        return false;
    }
    let u = (w.b - w.a) * (1.0 / len);
    let n = u.perp();
    let half = 0.5 * w.thickness + 0.25 * k;
    let (sin_lo, sin_hi) = (HATCH_ANGLE_DEG.0.to_radians().sin(), HATCH_ANGLE_DEG.1.to_radians().sin());
    let cell = grid.cell;
    let steps = (len / cell).ceil().clamp(0.0, 4096.0) as usize;
    let mut near: Vec<usize> = Vec::new();
    for st in 0..=steps {
        near.extend_from_slice(grid.at(w.a + u * (st as f64 * cell).min(len)));
        if near.len() > MAX_HATCH_NEAR {
            break;
        }
    }
    near.sort_unstable();
    near.dedup();
    let inside = |p: Vec2| {
        let (s, o) = (u.dot(p - w.a), n.dot(p - w.a));
        s >= 0.0 && s <= len && o.abs() <= half
    };
    let strokes = near
        .iter()
        .filter_map(|&i| segs.get(i))
        .filter(|sg| {
            let sl = sg.a.dist(sg.b);
            if sl <= 1e-9 || !inside(sg.a) || !inside(sg.b) {
                return false;
            }
            let sin = u.cross((sg.b - sg.a) * (1.0 / sl)).abs();
            // Across a good part of the body (a floor pattern's specks and a symbol's marks are
            // no poché).
            (sin_lo..=sin_hi).contains(&sin) && (n.dot(sg.b - sg.a)).abs() >= (HATCH_SPAN.0 * w.thickness).max(HATCH_SPAN.1 * k)
        })
        .count();
    strokes >= HATCH_STROKES_MIN.max((len / (HATCH_STROKE_EVERY_IN * k)).floor() as usize)
}

/// A wall piece within this many inches of a legend wall type's thickness is of that type.
const TYPE_THICKNESS_SLACK_IN: f64 = 0.5;

/// The room names lettered on a level's plan (where each is): a text with letters, 2 to 40
/// characters, at most four words, none of the marks a note or label carries (`/ : = " # % @ ;`).
fn room_names(ents: &[&Arc<Entity>]) -> Vec<Vec2> {
    ents.iter()
        .filter_map(|e| {
            let (text, at) = match &e.kind {
                EntityKind::Text(t) => (t.value.clone(), t.justify_point()),
                EntityKind::MText(t) => (cadaddy_fonts::plain_mtext(&t.contents), t.insert.xy()),
                _ => return None,
            };
            let n = text.trim().chars().count();
            let words = text.split_whitespace().count();
            let named = (2..=40).contains(&n)
                && words <= 4
                && text.chars().filter(|c| c.is_alphabetic()).count() >= 2
                && !text.contains(['/', ':', '=', '"', '#', '%', '@', ';']);
            (named && at.is_finite()).then_some(at)
        })
        .take(MAX_OBJECTS)
        .collect()
}

/// Two dimension strings side by side stand at least this far apart, inches.
const DIMENSION_STRINGS_APART_IN: f64 = 10.0;
/// A wall along a dimension line beside it runs parallel to it: their directions' cross product
/// at most this (about 1°).
const STRING_WALL_PARALLEL: f64 = 0.02;
/// The wall a dimension line runs beside is at least this thick, inches (a partition's studs and
/// boards; thinner pairs are the string's own linework: its figure's box, a tick).
const STRING_WALL_MIN_IN: f64 = 2.0;
/// A wall's face on a dimension string's line: this far off it at most, inches.
const STRING_LINE_TOL_IN: f64 = 0.75;
/// A wall kept beside a dimension string runs on from a wall read outside the string's band
/// across at most this, inches (the wall drawn in pieces, cut where another meets or crosses it).
const STRING_WALL_JOIN_IN: f64 = 8.0;
/// Two pieces of one wall are as thick within this, inches, or within [`STRING_WALL_SAME_SHARE`].
const STRING_WALL_SAME_IN: f64 = 1.0;
/// Two pieces of one wall are as thick within this share of the thicker.
const STRING_WALL_SAME_SHARE: f64 = 0.25;
/// A wall a kept piece's end stands on runs across it: their directions' cross product at least
/// this (30°).
const STRING_WALL_ACROSS: f64 = 0.5;
/// Pieces beside dimension strings weighed for a partition, at most (hostile drawings: each is
/// weighed against each).
const MAX_STRING_WALL_PIECES: usize = 2_000;

/// A text that is a figure in feet (`12'-6"`, `38'-8 3/8"`, `3'`): a dimension's.
fn is_dimension_figure(e: &Entity) -> bool {
    let value = match &e.kind {
        EntityKind::Text(t) => t.value.as_str(),
        EntityKind::MText(t) => t.contents.as_str(),
        _ => return false,
    };
    let c: Vec<char> = value.trim().chars().collect();
    c.len() <= 16 && c.windows(2).any(|w| matches!(w, [d, '\''] if d.is_ascii_digit())) && !c.iter().any(char::is_ascii_lowercase)
}

/// Line pairs that are no wall: a pair with a dimension's figure lettered between its lines is two
/// dimension strings side by side, and a pair across one of those is its extension lines (a wall
/// stops at the building's face; a dimension string runs outside it). How many were dropped.
fn drop_dimension_strings(found: &mut Vec<super::perceive::geometry::Pair>, figures: &[Vec2], k: f64) -> usize {
    if figures.is_empty() {
        return 0;
    }
    let between = |p: &super::perceive::geometry::Pair, at: Vec2| {
        let len = p.c0.dist(p.c1);
        if len.is_nan() || len <= 0.0 {
            return false;
        }
        let u = (p.c1 - p.c0) * (1.0 / len);
        let along = (at - p.c0).dot(u);
        along >= 0.0 && along <= len && (at - p.c0).cross(u).abs() <= p.thickness / 2.0
    };
    // Two strings stand at least this far apart: closer, a figure between the lines is one
    // lettered across a wall.
    let is_string = |p: &super::perceive::geometry::Pair| p.thickness >= DIMENSION_STRINGS_APART_IN * k && figures.iter().any(|f| between(p, *f));
    let strings: Vec<&super::perceive::geometry::Pair> = found.iter().filter(|p| is_string(p)).collect();
    if strings.is_empty() {
        return 0;
    }
    // A dimension line run beside a wall pairs with the wall's face, its figure between them: that
    // pair is no wall, but the wall whose face it took stays (Q6900: a partition's run beside a
    // dimension string was dropped with it, and the two rooms either side traced as one). The
    // wall: a pair as thick as one ([`STRING_WALL_MIN_IN`] up to two strings' spacing), no figure
    // between its own lines (not the box round the figure), along the string, a face of it on one
    // of the string's lines (the wall drawn in pieces: each piece's).
    let face_of_string = |q: &super::perceive::geometry::Pair| {
        let lq = q.c0.dist(q.c1);
        if is_string(q)
            || !(lq.is_finite() && lq > 0.0)
            || q.thickness < STRING_WALL_MIN_IN * k
            || q.thickness >= DIMENSION_STRINGS_APART_IN * k
            || figures.iter().any(|f| between(q, *f))
        {
            return false;
        }
        let uq = (q.c1 - q.c0) * (1.0 / lq);
        let tol = STRING_LINE_TOL_IN * k;
        strings.iter().any(|p| {
            let len = p.c0.dist(p.c1);
            if !(len.is_finite() && len > 0.0) || ((p.c1 - p.c0) * (1.0 / len)).cross(uq).abs() > STRING_WALL_PARALLEL {
                return false;
            }
            // Across the string (from its middle line): its two lines, and the wall's.
            let u = (p.c1 - p.c0) * (1.0 / len);
            let off = (q.c0.mid(q.c1) - p.c0).cross(u);
            let lines = [-p.thickness / 2.0, p.thickness / 2.0];
            p.faces.iter().any(|f| q.faces.contains(f))
                || lines.iter().any(|l| (off - q.thickness / 2.0 - l).abs() <= tol || (off + q.thickness / 2.0 - l).abs() <= tol)
        })
    };
    let strings: Vec<(Vec2, Vec2, f64)> = strings.iter().map(|p| (p.c0, p.c1, p.thickness)).collect();
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let reaches = |p: &super::perceive::geometry::Pair| {
        strings.iter().any(|&(a, b, t)| {
            // Reaching the string: an end within its width, or crossing it.
            let crosses = side(a, b, p.c0) * side(a, b, p.c1) < 0.0 && side(p.c0, p.c1, a) * side(p.c0, p.c1, b) < 0.0;
            crosses || seg_dist(p.c0, a, b) <= t / 2.0 || seg_dist(p.c1, a, b) <= t / 2.0
        })
    };
    // The face-of-a-string pair is kept only where it is a partition really drawn (Q6932: kept
    // alone it added walls no plan draws: a string's line paired with a lining or the edge of a
    // counter). It runs on from a wall read outside the strings' band (the same wall's line, about
    // as thick, the two ends at most a crossing wall apart; or from another such kept piece), or
    // both its ends stand on walls read outside the band.
    let solid: Vec<&super::perceive::geometry::Pair> = found.iter().filter(|p| !is_string(p) && !reaches(p)).collect();
    let tol = STRING_LINE_TOL_IN * k;
    let axis = |p: &super::perceive::geometry::Pair| {
        let l = p.c0.dist(p.c1);
        (l.is_finite() && l > 0.0).then(|| ((p.c1 - p.c0) * (1.0 / l), l))
    };
    let continues = |q: &super::perceive::geometry::Pair, r: &super::perceive::geometry::Pair| {
        let (Some((uq, lq)), Some((ur, _))) = (axis(q), axis(r)) else { return false };
        if ur.cross(uq).abs() > STRING_WALL_PARALLEL
            || (r.thickness - q.thickness).abs() > (STRING_WALL_SAME_IN * k).max(STRING_WALL_SAME_SHARE * q.thickness)
        {
            return false;
        }
        let off = (r.c0.mid(r.c1) - q.c0).cross(uq).abs();
        let (s0, s1) = {
            let (a, b) = ((r.c0 - q.c0).dot(uq), (r.c1 - q.c0).dot(uq));
            (a.min(b), a.max(b))
        };
        let apart = if s1 < 0.0 {
            -s1
        } else if s0 > lq {
            s0 - lq
        } else {
            0.0
        };
        off <= tol + (r.thickness - q.thickness).abs() / 2.0 && apart <= STRING_WALL_JOIN_IN * k
    };
    let on_wall = |q: &super::perceive::geometry::Pair, end: Vec2| {
        let Some((uq, _)) = axis(q) else { return false };
        solid.iter().any(|r| {
            axis(r).is_some_and(|(ur, _)| ur.cross(uq).abs() > STRING_WALL_ACROSS)
                && seg_dist(end, r.c0, r.c1) <= (r.thickness + q.thickness) / 2.0 + tol
        })
    };
    // The pieces beside a string, run by run: a run is the pieces of one wall end to end (the
    // wall drawn in pieces; its stretches outside the band may pair with the string's line too).
    let candidates: Vec<usize> = (0..found.len()).filter(|&i| found.get(i).is_some_and(face_of_string)).take(MAX_STRING_WALL_PIECES).collect();
    let mut run_of: Vec<usize> = (0..candidates.len()).collect();
    fn root(run_of: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = run_of.get(i) {
            if p == i {
                break;
            }
            let up = run_of.get(p).copied().unwrap_or(p);
            if let Some(r) = run_of.get_mut(i) {
                *r = up;
            }
            i = p;
        }
        i
    }
    for x in 0..candidates.len() {
        for y in x + 1..candidates.len() {
            let (Some(q), Some(r)) = (candidates.get(x).and_then(|&i| found.get(i)), candidates.get(y).and_then(|&i| found.get(i))) else {
                continue;
            };
            if continues(q, r) || continues(r, q) {
                let (a, b) = (root(&mut run_of, x), root(&mut run_of, y));
                if let Some(v) = run_of.get_mut(a) {
                    *v = b;
                }
            }
        }
    }
    let mut runs: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for x in 0..candidates.len() {
        let r = root(&mut run_of, x);
        if let Some(&i) = candidates.get(x) {
            runs.entry(r).or_default().push(i);
        }
    }
    let mut kept = vec![false; found.len()];
    for members in runs.values() {
        let pieces: Vec<&super::perceive::geometry::Pair> = members.iter().filter_map(|&i| found.get(i)).collect();
        let Some(longest) = pieces.iter().copied().max_by(|a, b| a.c0.dist(a.c1).total_cmp(&b.c0.dist(b.c1))) else { continue };
        let Some((u, _)) = axis(longest) else { continue };
        // The run's two far ends, along the longest piece's line.
        let ends = pieces.iter().flat_map(|p| [p.c0, p.c1]);
        let lo = ends.clone().min_by(|a, b| (*a - longest.c0).dot(u).total_cmp(&(*b - longest.c0).dot(u)));
        let hi = ends.max_by(|a, b| (*a - longest.c0).dot(u).total_cmp(&(*b - longest.c0).dot(u)));
        let held = pieces.iter().any(|q| solid.iter().any(|r| continues(q, r)))
            || lo.zip(hi).is_some_and(|(lo, hi)| on_wall(longest, lo) && on_wall(longest, hi));
        if held {
            for &i in members {
                if let Some(k) = kept.get_mut(i) {
                    *k = true;
                }
            }
        }
    }
    let before = found.len();
    let mut spared = kept.iter();
    found.retain(|p| {
        let spare = spared.next().copied().unwrap_or(false);
        !is_string(p) && (spare || !reaches(p))
    });
    before - found.len()
}

/// A dimension line's tick (its architectural terminator: a short slash across the line at each
/// extension line): this long, at least and at most, inches of the building (a 1/16" to 1/8"
/// printed slash on a 1/8" to 1/2" plan).
const TICK_LEN_IN: (f64, f64) = (1.5, 14.0);
/// A tick crosses its line at 45°: between these angles, degrees (a wall's crossing lines run
/// square to it).
const TICK_ANGLE_DEG: (f64, f64) = (25.0, 65.0);
/// A tick's middle lies on its line: this far off it at most, inches.
const TICK_ON_LINE_IN: f64 = 0.75;
/// Ticks this close along the line are one tick (drawn as two strokes, a heavy one as several),
/// inches.
const TICK_SAME_IN: f64 = 1.0;
/// An extension line runs square to its dimension line: this far off square at most, degrees.
const EXTENSION_SQUARE_DEG: f64 = 3.0;

/// A dimension's figure is lettered along its line: its middle at most this many of its text
/// heights off the line.
const FIGURE_OFF_LINE_HEIGHTS: f64 = 2.0;
/// A figure runs along its line: its baseline this far off the line's direction at most, degrees.
const FIGURE_ALONG_DEG: f64 = 10.0;

/// A dimension figure on the plan (`12'-6"`): its middle, the direction its letters run and its
/// text height.
pub(crate) struct Figure {
    pub at: Vec2,
    pub dir: Vec2,
    pub height: f64,
}

/// A text that starts with a measurement (`12'-6"`, `4 1/2"`, `6 1/2" CL OF BOLLARD`,
/// `3'-4"x7'-2" R.O.`): what a dimension's figure reads, its note after it or not.
fn starts_with_measurement(e: &Entity) -> bool {
    let value = match &e.kind {
        EntityKind::Text(t) => t.value.clone(),
        EntityKind::MText(t) => cadaddy_fonts::plain_mtext(&t.contents),
        _ => return false,
    };
    let head: String = value.trim().chars().take_while(|c| c.is_ascii_digit() || matches!(c, ' ' | '/' | '-' | '.' | '\'' | '"')).collect();
    head.starts_with(|c: char| c.is_ascii_digit()) && head.contains(['\'', '"'])
}

/// The dimension figures among `ents` ([`starts_with_measurement`]).
fn dimension_figures(d: &Drawing, ents: &[&Arc<Entity>]) -> Vec<Figure> {
    ents.iter()
        .filter(|e| starts_with_measurement(e))
        .filter_map(|e| {
            let (rotation, height) = match &e.kind {
                EntityKind::Text(t) => (t.rotation, t.height),
                EntityKind::MText(t) => (t.rotation, t.height),
                _ => return None,
            };
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            (!b.is_empty() && rotation.is_finite() && height.is_finite() && height > 0.0).then(|| Figure {
                at: b.center(),
                dir: Vec2::new(rotation.cos(), rotation.sin()),
                height,
            })
        })
        .take(MAX_OBJECTS)
        .collect()
}

/// The lines among `segs` that are dimension lines (Q6713): two or more ticks (short strokes among
/// `strokes` crossing the line at about 45°, their middles on it) along it, and a dimension's
/// figure lettered along it between its first and last tick. A wall's face never is: a hatch's
/// slashes stop at the face, and the ticks of a dimension drawn up to the face (no extension
/// line) sit on it with their figures lettered square to it.
fn dimension_lines(
    segs: &[super::perceive::geometry::Seg],
    strokes: &[super::perceive::geometry::Seg],
    figures: &[Figure],
    k: f64,
) -> Vec<Option<Vec<f64>>> {
    let mut out = vec![None; segs.len()];
    let (lo, hi) = (TICK_LEN_IN.0 * k, TICK_LEN_IN.1 * k);
    let ticks: Vec<(Vec2, Vec2)> = strokes
        .iter()
        .filter(|s| {
            let len = s.a.dist(s.b);
            len >= lo && len <= hi
        })
        .map(|s| (s.a.mid(s.b), (s.b - s.a) * (1.0 / s.a.dist(s.b))))
        .collect();
    if ticks.is_empty() || figures.is_empty() || !hi.is_finite() || hi <= 0.0 {
        return out;
    }
    // The ticks by grid cell (a tick's length a side), so each line looks only along itself.
    let cell = hi;
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, (m, _)) in ticks.iter().enumerate() {
        grid.entry(key(*m)).or_default().push(i);
    }
    let (sin_lo, sin_hi) = (TICK_ANGLE_DEG.0.to_radians().sin(), TICK_ANGLE_DEG.1.to_radians().sin());
    let on = TICK_ON_LINE_IN * k;
    for (si, s) in segs.iter().enumerate() {
        let len = s.a.dist(s.b);
        if !len.is_finite() || len <= 2.0 * lo {
            continue;
        }
        let u = (s.b - s.a) * (1.0 / len);
        // Where along the line its ticks sit (a tick at an end of it counts: the line stops at
        // its last tick, or just past it).
        let mut at: Vec<f64> = Vec::new();
        let steps = ((len / cell).ceil() as usize).min(1 << 16);
        let (mut seen, mut cells) = (std::collections::HashSet::new(), Vec::new());
        for n in 0..=steps {
            let (cx, cy) = key(s.a + u * (len * n as f64 / steps.max(1) as f64));
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if seen.insert((cx + dx, cy + dy)) {
                        cells.push((cx + dx, cy + dy));
                    }
                }
            }
        }
        for c in cells {
            for &i in grid.get(&c).into_iter().flatten() {
                let Some(&(m, dir)) = ticks.get(i) else { continue };
                let along = (m - s.a).dot(u);
                let off = (m - s.a).cross(u).abs();
                let sin = dir.cross(u).abs();
                // Ticks a tick's length past its ends too: an extension line there is the next
                // dimension's in the string, drawn as its own line.
                if off <= on && along >= -hi && along <= len + hi && sin >= sin_lo && sin <= sin_hi {
                    at.push(along);
                }
            }
        }
        at.sort_by(f64::total_cmp);
        let mut own: Vec<f64> = at.iter().copied().filter(|x| *x >= -on && *x <= len + on).collect();
        own.dedup_by(|b, a| (*b - *a).abs() <= TICK_SAME_IN * k);
        at.dedup_by(|b, a| (*b - *a).abs() <= TICK_SAME_IN * k);
        let (Some(&first), Some(&last)) = (own.first(), own.last()) else { continue };
        let sin_along = FIGURE_ALONG_DEG.to_radians().sin();
        let lettered = || {
            figures.iter().any(|f| {
                let along = (f.at - s.a).dot(u);
                f.dir.cross(u).abs() <= sin_along
                    && (f.at - s.a).cross(u).abs() <= FIGURE_OFF_LINE_HEIGHTS * f.height
                    && along >= first
                    && along <= last
            })
        };
        if own.len() >= 2 && lettered() {
            out[si] = Some(at);
        }
    }
    out
}

/// The lines among `segs` that are a dimension's extension lines (Q6713): square to a dimension
/// line (`dimension`: its ticks along it), crossing it at one of its ticks and ending just past it
/// (a tick's length at most). A wall's face drawn up to a dimension's tick runs on past it.
fn extension_lines(segs: &[super::perceive::geometry::Seg], dimension: &[Option<Vec<f64>>], k: f64) -> Vec<bool> {
    let mut out = vec![false; segs.len()];
    let lines: Vec<(&super::perceive::geometry::Seg, &Vec<f64>)> =
        segs.iter().zip(dimension).filter_map(|(s, d)| d.as_ref().map(|t| (s, t))).take(MAX_OBJECTS).collect();
    if lines.is_empty() {
        return out;
    }
    let past = TICK_LEN_IN.1 * k;
    let square = EXTENSION_SQUARE_DEG.to_radians().sin();
    for (si, s) in segs.iter().enumerate() {
        let len = s.a.dist(s.b);
        if !len.is_finite() || len <= 1e-9 {
            continue;
        }
        let v = (s.b - s.a) * (1.0 / len);
        out[si] = lines.iter().any(|(dl, ticks)| {
            let dlen = dl.a.dist(dl.b);
            if dlen <= 1e-9 {
                return false;
            }
            let u = (dl.b - dl.a) * (1.0 / dlen);
            if v.dot(u).abs() > square {
                return false;
            }
            // How far each end of the line is off the dimension line (signed), and where it
            // crosses it.
            let (oa, ob) = ((s.a - dl.a).cross(u), (s.b - dl.a).cross(u));
            let near = oa.abs().min(ob.abs());
            if near > past || (oa.abs() > past) == (ob.abs() > past) {
                return false;
            }
            let t = if (ob - oa).abs() > 1e-12 { oa / (oa - ob) } else { 0.0 };
            let along = (s.a + (s.b - s.a) * t - dl.a).dot(u);
            ticks.iter().any(|&x| (x - along).abs() <= TICK_SAME_IN * k)
        });
    }
    out
}

/// A thin panel (a toilet partition, a door leaf drawn open, a grab bar, a shelf) is drawn as two
/// lines closer than any wall is thick: at least this far apart (and under the wall limits'
/// `min_thick`), inches.
const PANEL_MIN_IN: f64 = 0.25;
/// Two panels stand closer than this, inches: the air between them (a leaf against its
/// partition's pilaster, two partitions) pairs up like a wall's faces. No wall is this thin with
/// a panel's line along each of its faces (a stud wall drawn with its boards reads the boards'
/// outer lines as its faces).
const PANEL_AIR_MAX_IN: f64 = 4.0;
/// A panel's other line runs along the face this share of the pair at least.
const PANEL_ALONG_SHARE: f64 = 0.5;

/// Line pairs that are no wall (Q6713): thinner than [`PANEL_AIR_MAX_IN`], with each face a thin
/// panel's line (another line along it closer than any wall is thick), one of the panels standing
/// outside the pair or no wall's core between the panels: the air between two panels (a toilet
/// partition's and a leaf's, two partitions'), or that and the panels. A thin wall drawn with its
/// boards' lines inside its faces (its studs between them) stays. How many were dropped.
fn drop_between_panels(
    segs: &[super::perceive::geometry::Seg],
    found: &mut Vec<super::perceive::geometry::Pair>,
    lim: &super::perceive::geometry::Limits,
    k: f64,
) -> usize {
    let air = PANEL_AIR_MAX_IN * k;
    if !found.iter().any(|p| p.thickness < air) {
        return 0;
    }
    let (near, far) = (PANEL_MIN_IN * k, lim.min_thick);
    if !(far > near && near > 0.0) {
        return 0;
    }
    // The lines by direction (half a degree) and by where they cross their normal (a panel's
    // width a step): a panel's other line is in the same or the next bucket.
    let key = |sg: &super::perceive::geometry::Seg| -> Option<(i64, i64)> {
        let d = sg.b - sg.a;
        let ang = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
        let bucket = (ang * 2.0).round() as i64 % 360;
        let th = (bucket as f64 / 2.0).to_radians();
        let off = Vec2::new(-th.sin(), th.cos()).dot(sg.a);
        off.is_finite().then(|| (bucket, (off / far).floor() as i64))
    };
    let mut buckets: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, sg) in segs.iter().enumerate() {
        if let Some(k) = key(sg) {
            buckets.entry(k).or_default().push(i);
        }
    }
    // The panels' other lines beside face `f` of a pair: how far each is from it, toward the
    // pair's other face `o` (negative: outside the pair).
    let partners = |f: usize, o: usize, length: f64| -> Vec<f64> {
        let mut out = Vec::new();
        let (Some(fs), Some(os), Some((b, c))) = (segs.get(f), segs.get(o), segs.get(f).and_then(key)) else { return out };
        let len = fs.a.dist(fs.b);
        if len <= 1e-9 {
            return out;
        }
        let u = (fs.b - fs.a) * (1.0 / len);
        let toward = (os.a.mid(os.b) - fs.a).cross(u).signum();
        for db in -1..=1 {
            for dc in -1..=1 {
                for &q in buckets.get(&((b + db).rem_euclid(360), c + dc)).into_iter().flatten() {
                    let Some(qs) = segs.get(q).filter(|_| q != f && q != o) else { continue };
                    let qlen = qs.a.dist(qs.b);
                    if qlen <= 1e-9 || ((qs.b - qs.a) * (1.0 / qlen)).cross(u).abs() > 0.02 {
                        continue;
                    }
                    let off = (qs.a.mid(qs.b) - fs.a).cross(u);
                    if off.abs() < near || off.abs() >= far {
                        continue;
                    }
                    let (x0, x1) = {
                        let (x, y) = ((qs.a - fs.a).dot(u), (qs.b - fs.a).dot(u));
                        (x.min(y), x.max(y))
                    };
                    if x1.min(len) - x0.max(0.0) >= PANEL_ALONG_SHARE * length.min(len) && out.len() < 8 {
                        out.push(off * toward);
                    }
                }
            }
        }
        out
    };
    let before = found.len();
    found.retain(|p| {
        if p.thickness >= air {
            return true;
        }
        let [f0, f1] = p.faces;
        let (in0, in1) = (partners(f0, f1, p.length), partners(f1, f0, p.length));
        if in0.is_empty() || in1.is_empty() {
            return true;
        }
        // A panel standing outside the pair, or the two panels' inner lines closer than any
        // wall's core (a wall drawn with its boards' lines inside its faces has its studs between).
        let outside = in0.iter().chain(&in1).any(|o| *o < 0.0);
        let core = in0.iter().filter(|o| **o > 0.0).any(|a| in1.iter().filter(|o| **o > 0.0).any(|b| p.thickness - a - b < lim.min_thick));
        !(outside || core)
    });
    before - found.len()
}

/// The strokes a dimension's ticks may be drawn with: the lines and polylines, and the edges of
/// small filled shapes (a print's heavy slash arrives as a fill, two thin triangles), also inside
/// the blocks placed on the plan (a print's symbol reader can take a tick beside a device into
/// the device's block).
fn tick_strokes(d: &Drawing, ents: &[&Arc<Entity>], k: f64) -> Vec<super::perceive::geometry::Seg> {
    let inside: Vec<Arc<Entity>> = ents
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Insert(_)))
        .filter_map(|e| super::modify::explode_kind(d, e))
        .flatten()
        .filter(|e| !matches!(e.kind, EntityKind::Insert(_)))
        .take(MAX_OBJECTS)
        .map(Arc::new)
        .collect();
    let ents: Vec<&Arc<Entity>> = ents.iter().copied().chain(inside.iter()).collect();
    let mut out = super::perceive::geometry::segments(&ents);
    let most = TICK_LEN_IN.1 * k;
    for e in &ents {
        if out.len() >= MAX_OBJECTS {
            break;
        }
        let EntityKind::Hatch(h) = &e.kind else { continue };
        for l in &h.loops {
            let pts: Vec<Vec2> = l.vertices.iter().map(|v| v.p).filter(|p| p.is_finite()).collect();
            let small = pts.iter().all(|p| pts.iter().all(|q| p.dist(*q) <= most));
            if pts.len() < 3 || pts.len() > 8 || !small {
                continue;
            }
            for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
                if a.dist(*b) > 1e-9 {
                    out.push(super::perceive::geometry::Seg {
                        a: *a,
                        b: *b,
                        layer: e.common.layer.to_string(),
                        outline_width: f64::INFINITY,
                        unit_run: false,
                        weight: 0,
                    });
                }
            }
        }
    }
    out
}

/// Short pairs side by side at least this many, each sharing a face with the next and all as
/// thick (within [`LADDER_SAME_SHARE`]) and at least [`LADDER_STEP_IN`], are a ladder.
const LADDER_RUNGS: usize = 4;
const LADDER_SAME_SHARE: f64 = 0.1;
/// A ladder's rungs (a flight's treads) stand at least this far apart, inches: a wall's layer
/// lines don't.
const LADDER_STEP_IN: f64 = 6.0;

/// Drops the short face pairs (`squat`) that stand in a ladder (Q6713): [`LADDER_RUNGS`] or more
/// side by side, each sharing a face with the next, all as thick and a step apart (a flight's
/// tread lines between a stringer and the wall). A jamb is no rung of one (a jamb drawn with its
/// layers shares faces with its layers' pairs, unevenly and closer). `k` is drawing units per
/// inch. How many were dropped.
fn drop_ladders(squat: &mut Vec<super::perceive::geometry::Pair>, k: f64) -> usize {
    let mut parent: Vec<usize> = (0..squat.len()).collect();
    let mut by_face: HashMap<usize, usize> = HashMap::new();
    for (i, p) in squat.iter().enumerate() {
        for f in p.faces {
            match by_face.get(&f).copied() {
                Some(j) => {
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if ri != rj
                        && let Some(x) = parent.get_mut(ri)
                    {
                        *x = rj;
                    }
                }
                None => {
                    by_face.insert(f, i);
                }
            }
        }
    }
    let roots: Vec<usize> = (0..squat.len()).map(|i| root(&mut parent, i)).collect();
    // Each group's size and its thinnest and thickest pair.
    let mut group: HashMap<usize, (usize, f64, f64)> = HashMap::new();
    for (r, p) in roots.iter().zip(squat.iter()) {
        let e = group.entry(*r).or_insert((0, f64::INFINITY, 0.0));
        e.0 += 1;
        e.1 = e.1.min(p.thickness);
        e.2 = e.2.max(p.thickness);
    }
    let ladder =
        |r: &usize| group.get(r).is_some_and(|&(n, lo, hi)| n >= LADDER_RUNGS && lo >= LADDER_STEP_IN * k && hi <= lo * (1.0 + LADDER_SAME_SHARE));
    let before = squat.len();
    let mut n = 0;
    squat.retain(|_| {
        let keep = !roots.get(n).is_some_and(ladder);
        n += 1;
        keep
    });
    before - squat.len()
}

/// Line pairs that are no wall: both faces tread lines of one stair flight
/// ([`super::stairs::tread_lines`]: a row of four or more equal lines a tread apart, stopping on
/// the stringers or the enclosure's walls at both ends). How many were dropped, and the tread
/// lines (a flight's footprint, Q6879).
pub(crate) fn drop_stair_treads(
    segs: &[super::perceive::geometry::Seg],
    found: &mut Vec<super::perceive::geometry::Pair>,
    k: f64,
) -> (usize, Vec<(Vec2, Vec2)>) {
    if found.is_empty() {
        return (0, Vec::new());
    }
    let lines: Vec<(Vec2, Vec2)> = segs.iter().map(|s| (s.a, s.b)).collect();
    let treads = super::stairs::tread_lines(&lines, k);
    let tread = |i: usize| treads.get(i).copied().unwrap_or(false);
    let before = found.len();
    found.retain(|p| {
        let [a, b] = p.faces;
        !(tread(a) && tread(b))
    });
    let tread_lines = lines.iter().zip(&treads).filter(|(_, t)| **t).map(|(l, _)| *l).collect();
    (before - found.len(), tread_lines)
}

/// Keep the building on a plan drawn in `region` (sheet units, `upf` per foot). The building is
/// the walls that touch one another (within 4'), in clusters of at least a tenth of the largest's
/// length (its walls', at most its extents' perimeter: the partitions inside it add none), found
/// among the walls shorter than 40% of the region (a grid line or the border runs the sheet's
/// length). Every wall reaching more than 2' (and its thickness) out of those
/// clusters' extents goes: grid lines out to their bubbles, dimension strings and match lines
/// beside the building, the border and the title block. A stack of walls side by side all
/// running one way (rows of a table, stripes: no corner) is no building either. A cluster drawn at a larger scale (its
/// walls [`ENLARGED_THICKER`] the largest cluster's or more) is an enlarged view and goes too.
fn keep_building(walls: &mut Vec<PlanWall>, region: [f64; 4], upf: f64, shell: &[[f64; 4]]) {
    let span = (region[2] - region[0]).abs().max((region[3] - region[1]).abs());
    let link = 4.0 * upf;
    if !(span.is_finite() && span > 0.0 && link.is_finite() && link > 0.0) || walls.len() < 4 || walls.len() > MAX_CLUSTERED {
        return;
    }
    let short: Vec<usize> = (0..walls.len()).filter(|&i| walls.get(i).is_some_and(|w| w.a.dist(w.b) < 0.4 * span)).collect();
    if short.len() < 4 {
        return;
    }
    // Cells the link wide; each wall sits in every cell its extents (grown by the link) touch,
    // so two walls within the link share a cell.
    let cell = |v: f64| (v / link).floor() as i64;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, &i) in short.iter().enumerate() {
        let Some(w) = walls.get(i) else { continue };
        let (x0, x1) = (cell(w.a.x.min(w.b.x) - link), cell(w.a.x.max(w.b.x) + link));
        let (y0, y1) = (cell(w.a.y.min(w.b.y) - link), cell(w.a.y.max(w.b.y) + link));
        if x1.saturating_sub(x0).saturating_mul(y1.saturating_sub(y0)) > 10_000 {
            continue;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                grid.entry((x, y)).or_default().push(k);
            }
        }
    }
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let gap = |a: &PlanWall, b: &PlanWall| {
        let crossing = side(b.a, b.b, a.a) * side(b.a, b.b, a.b) < 0.0 && side(a.a, a.b, b.a) * side(a.a, a.b, b.b) < 0.0;
        if crossing { 0.0 } else { seg_dist(a.a, b.a, b.b).min(seg_dist(a.b, b.a, b.b)).min(seg_dist(b.a, a.a, a.b)).min(seg_dist(b.b, a.a, a.b)) }
    };
    let mut parent: Vec<usize> = (0..short.len()).collect();
    let mut compared = 0usize;
    for members in grid.values() {
        for (n, &ka) in members.iter().enumerate() {
            for &kb in members.iter().skip(n + 1) {
                compared += 1;
                if compared > 20_000_000 {
                    return;
                }
                let (Some(a), Some(b)) = (short.get(ka).and_then(|&i| walls.get(i)), short.get(kb).and_then(|&i| walls.get(i))) else { continue };
                if gap(a, b) <= link {
                    let (ra, rb) = (root(&mut parent, ka), root(&mut parent, kb));
                    if ra != rb
                        && let Some(x) = parent.get_mut(ra)
                    {
                        *x = rb;
                    }
                }
            }
        }
    }
    let mut length: HashMap<usize, f64> = HashMap::new();
    let roots: Vec<usize> = (0..short.len()).map(|k| root(&mut parent, k)).collect();
    for (k, &i) in short.iter().enumerate() {
        let r = roots.get(k).copied().unwrap_or(k);
        *length.entry(r).or_insert(0.0) += walls.get(i).map_or(0.0, |w| w.a.dist(w.b));
    }
    // The largest cluster's size is its walls' length, at most the perimeter of its extents: the
    // partitions inside a building make it no bigger an outline, so they raise no bar for the
    // pieces of its outside walls standing apart across an opening (Q6939: drawn partitions found
    // beside a dimension string dropped the building's west wall, the shell short 217 sf).
    let largest = {
        let (mut top, mut len) = (None, 0.0);
        for (r, l) in &length {
            if *l > len {
                (top, len) = (Some(*r), *l);
            }
        }
        let mut b = cadaddy_geom::Bounds2::EMPTY;
        for (k, &i) in short.iter().enumerate() {
            if top.is_some_and(|t| roots.get(k) == Some(&t))
                && let Some(w) = walls.get(i)
            {
                b = b.union(&cadaddy_geom::Bounds2::from_points([w.a, w.b]));
            }
        }
        if b.is_empty() { len } else { len.min(2.0 * (b.width() + b.height())) }
    };
    if largest <= 0.0 {
        return;
    }
    // A view drawn at a larger scale beside the plan (an enlarged unit, stair or toilet plan, a
    // detail) is no more building: its walls read thicker than the plan's own (Q5273), at
    // [`ENLARGED_THICKER`] the plan's typical wall or more. The plan is the cluster that covers
    // the most building: the longest in walls of its own thickness (an enlarged view is long on
    // the sheet only for its scale).
    let mut thick: HashMap<usize, Vec<f64>> = HashMap::new();
    for (k, &i) in short.iter().enumerate() {
        if let (Some(&r), Some(w)) = (roots.get(k), walls.get(i))
            && w.thickness.is_finite()
        {
            thick.entry(r).or_default().push(w.thickness);
        }
    }
    let median = |r: usize| {
        let mut v = thick.get(&r).cloned().unwrap_or_default();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let main =
        length.iter().filter_map(|(r, l)| median(*r).filter(|t| *t > 0.0).map(|t| (*r, l / t))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(r, _)| r);
    let main_t = main.and_then(median).filter(|t| *t > 0.0);
    let enlarged = |r: usize| Some(r) != main && main_t.zip(median(r)).is_some_and(|(m, t)| t >= ENLARGED_THICKER * m);
    // A stack of walls side by side all running one way turns no corner: rows of a table,
    // stripes, a run of parallel linework beside the plan (Q6583), no building. (A cluster of
    // one wall, or of pieces in line, is a building's side whose corners are its long walls.)
    // Each cluster's first direction (half-turn degrees), whether it turns, and the lines across
    // it its walls stand on.
    let mut turns: HashMap<usize, (f64, bool, Vec<f64>)> = HashMap::new();
    for (k, &i) in short.iter().enumerate() {
        let (Some(&r), Some(w)) = (roots.get(k), walls.get(i)) else { continue };
        let d = w.b - w.a;
        let ang = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
        let e = turns.entry(r).or_insert((ang, false, Vec::new()));
        let off = (ang - e.0).abs();
        if off.min(180.0 - off) > ONE_WAY_DEG {
            e.1 = true;
            continue;
        }
        let n = Vec2::new(-e.0.to_radians().sin(), e.0.to_radians().cos());
        let at = n.dot(w.a.mid(w.b));
        if e.2.len() < ONE_WAY_ROWS && !e.2.iter().any(|o| (o - at).abs() <= (w.thickness / 2.0).max(1.0)) {
            e.2.push(at);
        }
    }
    let one_way = |r: usize| Some(r) != main && turns.get(&r).is_some_and(|t| !t.1 && t.2.len() >= ONE_WAY_ROWS);
    let mut dropped = vec![false; walls.len()];
    let mut b = cadaddy_geom::Bounds2::EMPTY;
    for (k, &i) in short.iter().enumerate() {
        let r = roots.get(k).copied().unwrap_or(k);
        if length.get(&r).copied().unwrap_or(0.0) < 0.1 * largest || one_way(r) {
            continue;
        }
        if enlarged(r) {
            if let Some(x) = dropped.get_mut(i) {
                *x = true;
            }
        } else if let Some(w) = walls.get(i) {
            b = b.union(&cadaddy_geom::Bounds2::from_points([w.a, w.b]));
        }
    }
    if b.is_empty() {
        return;
    }
    // A small building alone in its region can have no short walls along a side (its sides all
    // longer than the short walls above): the storey's shell is the building too, and so is a
    // long wall whose ends both meet walls (a corner, a tee, or in line with one across an
    // opening) and that meets a wall of the building's (Q6713). A grid line runs on past the
    // building to its bubble, a dimension string to its extension lines, and the border meets
    // nothing.
    for r in shell {
        b = b.union(&cadaddy_geom::Bounds2::from_points([Vec2::new(r[0], r[1]), Vec2::new(r[2], r[3])]));
    }
    let mut kept: Vec<bool> = vec![false; walls.len()];
    for (k, &i) in short.iter().enumerate() {
        let r = roots.get(k).copied().unwrap_or(k);
        if length.get(&r).copied().unwrap_or(0.0) >= 0.1 * largest
            && !one_way(r)
            && !enlarged(r)
            && let Some(x) = kept.get_mut(i)
        {
            *x = true;
        }
    }
    // Whether the end `p` of wall `w` meets wall `o`: on it (within its half thickness and the
    // reach), or `o` in line with `w` beyond `p` across an opening.
    let meets = |p: Vec2, w: &PlanWall, o: &PlanWall| {
        let reach = (2.0 * w.thickness).max(upf);
        if seg_dist(p, o.a, o.b) <= reach + o.thickness / 2.0 {
            return true;
        }
        let (lw, lo) = (w.a.dist(w.b), o.a.dist(o.b));
        if lw <= 1e-9 || lo <= 1e-9 {
            return false;
        }
        let (u, v) = ((w.b - w.a) * (1.0 / lw), (o.b - o.a) * (1.0 / lo));
        let off = ((o.a.mid(o.b)) - w.a).cross(u).abs();
        u.cross(v).abs() <= 0.02 && off <= (w.thickness + o.thickness) / 2.0 && seg_dist(p, o.a, o.b) <= LONG_WALL_OPENING_FT * upf
    };
    let long: Vec<usize> = (0..walls.len()).filter(|i| short.binary_search(i).is_err()).collect();
    let mut compared = 0usize;
    'rounds: for _ in 0..LONG_WALL_ROUNDS {
        let mut grew = false;
        for &i in &long {
            let Some(w) = walls.get(i).filter(|_| !kept.get(i).copied().unwrap_or(true)) else { continue };
            compared += 3 * walls.len();
            if compared > MAX_LONG_WALL_TESTS {
                break 'rounds;
            }
            let meet = |p: Vec2| -> (bool, bool) {
                let (mut any, mut own) = (false, false);
                for (j, o) in walls.iter().enumerate() {
                    if j != i && meets(p, w, o) {
                        any = true;
                        own |= kept.get(j).copied().unwrap_or(false);
                    }
                }
                (any, own)
            };
            let ((a_any, a_own), (b_any, b_own)) = (meet(w.a), meet(w.b));
            // Or a wall of the building's ending on it (a tee into it).
            let teed =
                || walls.iter().enumerate().any(|(j, o)| j != i && kept.get(j).copied().unwrap_or(false) && (meets(o.a, o, w) || meets(o.b, o, w)));
            if a_any && b_any && (a_own || b_own || teed()) {
                b = b.union(&cadaddy_geom::Bounds2::from_points([w.a, w.b]));
                if let Some(x) = kept.get_mut(i) {
                    *x = true;
                }
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    let inside = |p: Vec2, m: f64| p.x >= b.min.x - m && p.x <= b.max.x + m && p.y >= b.min.y - m && p.y <= b.max.y + m;
    let mut n = 0;
    walls.retain(|w| {
        let gone = dropped.get(n).copied().unwrap_or(false);
        n += 1;
        let m = 2.0 * upf + w.thickness;
        !gone && inside(w.a, m) && inside(w.b, m)
    });
}

/// Rounds of taking long walls meeting the building's walls into it (each round reaches one wall
/// further from the short walls' clusters).
const LONG_WALL_ROUNDS: usize = 6;
/// A long wall meets a wall in line with it across an opening at most this wide, feet (the widest
/// gap the shell closes).
const LONG_WALL_OPENING_FT: f64 = 10.0;
/// Most wall pairs weighed for long walls meeting the building (hostile drawings).
const MAX_LONG_WALL_TESTS: usize = 20_000_000;

/// Walls within this of one direction (degrees) run one way: a cluster of them turns no corner.
const ONE_WAY_DEG: f64 = 10.0;
/// A stack of at least this many walls side by side, all one way, is rows of linework.
const ONE_WAY_ROWS: usize = 3;

/// How much thicker than the plan's typical wall a separate cluster's walls read when it is a
/// view at a larger scale (an enlarged plan at 1/4" beside a 1/8" plan reads twice as thick).
const ENLARGED_THICKER: f64 = 1.8;

/// Drawn swings in an opening at least this many times those on a solid wall: the plan breaks
/// its walls for its doors.
const BROKEN_WALL_SHARE: usize = 2;

/// Whether a door swing hinged at `at` (radius `width`, arc ends `ends`) shuts along the wall
/// `w`: one end of its arc lies on the wall's line (within its thickness and 2"), most of a leaf
/// away from the hinge along it. An arc that touches a wall at its centre but shuts across or
/// off it (a fixture, a piece of equipment, furniture) is no door in that wall.
fn swing_shuts_along(w: &PlanWall, at: Vec2, ends: [Vec2; 2], width: f64, k: f64) -> bool {
    let len = w.a.dist(w.b);
    if !(len > 1e-9 && width.is_finite() && width > 0.0) {
        return false;
    }
    let u = (w.b - w.a) * (1.0 / len);
    let line_tol = w.thickness.max(2.0 * k) + 2.0 * k;
    ends.iter().any(|e| u.perp().dot(*e - w.a).abs() <= line_tol && u.dot(*e - at).abs() >= 0.7 * width)
}

/// Whether the wall line of `walls[wi]` runs solid through the opening a swing hinged at `at`
/// shuts across: one piece of that line (parallel, on it within half the thicker one's
/// thickness) reaches 6" past both the hinge and the shut end. A door is drawn where the wall
/// stops; an arc drawn on a solid wall (a parapet's equipment, a fixture against a wall) is not
/// one. A piece only across the opening (a header drawn in plan) is no solid wall.
fn solid_through_grid(walls: &[PlanWall], grid: Option<&WallGrid>, wi: usize, at: Vec2, ends: [Vec2; 2], k: f64) -> bool {
    let Some(w) = walls.get(wi) else { return false };
    let len = w.a.dist(w.b);
    if len <= 1e-9 {
        return false;
    }
    let u = (w.b - w.a) * (1.0 / len);
    // The shut end: the arc's end farthest along the wall from the hinge.
    let shut = if u.dot(ends[0] - at).abs() >= u.dot(ends[1] - at).abs() { ends[0] } else { ends[1] };
    let (s0, s1) = (u.dot(at - w.a).min(u.dot(shut - w.a)), u.dot(at - w.a).max(u.dot(shut - w.a)));
    let past = 6.0 * k;
    let check = |c: &PlanWall| -> bool {
        let lc = c.a.dist(c.b);
        if lc <= 1e-9 || u.cross((c.b - c.a) * (1.0 / lc)).abs() > 0.01 || u.perp().dot(c.a - w.a).abs() > w.thickness.max(c.thickness) / 2.0 {
            return false;
        }
        let (c0, c1) = (u.dot(c.a - w.a).min(u.dot(c.b - w.a)), u.dot(c.a - w.a).max(u.dot(c.b - w.a)));
        c0 <= s0 - past && c1 >= s1 + past
    };
    if let Some(g) = grid { g.at(at).iter().any(|&i| check(&walls[i])) } else { walls.iter().any(check) }
}

/// One door per swing: a swing drawn twice (an arc and its chords, a path stroked twice on the
/// print), or found both from its swing and at a gap, is one door; the same for window panes.
/// Leaves are the same when their ends lie within `tol` of each other's. The doors and windows
/// left, when any were dropped. The dropped leaves (source, window, hinge) go to `gone`.
fn one_per_swing(leaves: &mut Vec<Leaf>, tol: f64, gone: &mut Vec<(Handle, bool, Vec2)>) -> Option<(usize, usize)> {
    if !(tol.is_finite() && tol > 0.0) {
        return None;
    }
    let cell = |p: Vec2| ((p.x / tol).floor() as i64, (p.y / tol).floor() as i64);
    let mut seen: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut kept: Vec<Leaf> = Vec::with_capacity(leaves.len());
    let mut dropped = false;
    for l in leaves.drain(..) {
        let same =
            |o: &Leaf| o.window == l.window && ((o.a.dist(l.a) <= tol && o.b.dist(l.b) <= tol) || (o.a.dist(l.b) <= tol && o.b.dist(l.a) <= tol));
        let (cx, cy) = cell(l.a);
        let dup =
            (-1..=1).any(|dx| (-1..=1).any(|dy| seen.get(&(cx + dx, cy + dy)).is_some_and(|ix| ix.iter().any(|&i| kept.get(i).is_some_and(same)))));
        if dup {
            dropped = true;
            gone.push((l.source, l.window, l.a));
            continue;
        }
        seen.entry(cell(l.a)).or_default().push(kept.len());
        seen.entry(cell(l.b)).or_default().push(kept.len());
        kept.push(l);
    }
    *leaves = kept;
    dropped.then(|| (leaves.iter().filter(|l| !l.window).count(), leaves.iter().filter(|l| l.window).count()))
}

/// Door leaves looked at for openings shared by two leaves, at most (a level; hostile drawings).
const MAX_PAIRED: usize = 5_000;

/// One door per opening. A pair meeting in the middle of the opening (a double door, its leaves
/// swinging to one side or to either side) becomes one door with two leaves, and a swing on the
/// same side overlapping another's span (the same leaf read again from another hinge) goes.
/// Swings to either side of a wall over the same span (back-to-back connecting doors) stay doors
/// of their own. `tol`: how near
/// a pair's closed ends meet. How many leaves were folded into another or dropped; those go to
/// `same`.
fn one_door_per_opening(leaves: &mut Vec<Leaf>, tol: f64, same: &mut Vec<(Handle, bool, Vec2)>) -> usize {
    if !(tol.is_finite() && tol > 0.0) || leaves.len() > MAX_PAIRED {
        return 0;
    }
    // A swing: its closing direction, opening direction and width.
    let swing = |l: &Leaf| -> Option<(Vec2, Vec2, f64)> {
        if l.window || l.pair.is_some() {
            return None;
        }
        let along = l.along?;
        let w = l.a.dist(l.b);
        if !(w.is_finite() && w > tol) {
            return None;
        }
        let v = (l.b - l.a) * (1.0 / w);
        (v.dot(along).abs() < 0.5).then_some((along, v, w))
    };
    let mut gone = vec![false; leaves.len()];
    let mut folded = 0;
    for i in 0..leaves.len() {
        if gone.get(i).copied().unwrap_or(true) {
            continue;
        }
        for j in i + 1..leaves.len() {
            let (Some(li), Some(lj)) = (leaves.get(i), leaves.get(j)) else { continue };
            let (Some((ai, vi, wi)), Some((aj, vj, wj))) = (swing(li), swing(lj)) else {
                if swing(li).is_none() {
                    break;
                }
                continue;
            };
            if gone.get(j).copied().unwrap_or(true)
                || ai.cross(aj).abs() > 0.1
                || vi.dot(vj).abs() <= 0.5
                || ai.perp().dot(lj.a - li.a).abs() > li.thickness.max(lj.thickness) + tol
            {
                continue;
            }
            let (ci, cj) = (li.a + ai * wi, lj.a + aj * wj);
            let (p, q) = (ai.dot(lj.a - li.a), ai.dot(cj - li.a));
            let overlap = wi.min(p.max(q)) - p.min(q).max(0.0);
            let pair = (lj.a, lj.b);
            // A double door's frame spans both leaves' openings: the two ends farthest apart.
            let frame = match (li.frame, lj.frame) {
                (Some((a0, a1)), Some((b0, b1))) => {
                    let ends = [a0, a1, b0, b1];
                    let mut best = (a0, a1);
                    for (n, &p0) in ends.iter().enumerate() {
                        for &p1 in ends.iter().skip(n + 1) {
                            if p0.dist(p1) > best.0.dist(best.1) {
                                best = (p0, p1);
                            }
                        }
                    }
                    Some(best)
                }
                (f, g) => f.or(g),
            };
            // Swinging to the same side, or a pair's leaves swinging to either side (Q6729: two
            // arcs from one opening, meeting in its middle, are its two leaves).
            let same_side = vi.dot(vj) > 0.5;
            if same_side && overlap > 0.5 * wi.min(wj) {
                // The same leaf again.
            } else if ai.dot(aj) < -0.9 && ai.dot(ci - cj).abs() <= tol && overlap <= 0.5 * wi.min(wj) {
                if let Some(l) = leaves.get_mut(i) {
                    l.pair = Some(pair);
                    l.frame = frame;
                }
            } else {
                continue;
            }
            if let Some(g) = gone.get_mut(j) {
                *g = true;
            }
            folded += 1;
        }
    }
    let mut k = 0;
    leaves.retain(|l| {
        let keep = !gone.get(k).copied().unwrap_or(false);
        k += 1;
        if !keep {
            same.push((l.source, l.window, l.a));
        }
        keep
    });
    folded
}

/// A door's scheduled width this many times its drawn leaf (its swing's radius) is a pair of
/// that leaf: two leaves, one drawn, the other hung at the far jamb (a 6'-0" pair drawn with one
/// 3'-0" swing).
const PAIR_OF_LEAF: (f64, f64) = (1.8, 2.2);

/// Whether a door scheduled `width` wide whose drawn leaf is `leaf` wide is a pair of it.
pub(crate) fn pair_of_leaf(width: f64, leaf: f64) -> bool {
    leaf.is_finite() && leaf > 1e-9 && width.is_finite() && (PAIR_OF_LEAF.0..=PAIR_OF_LEAF.1).contains(&(width / leaf))
}

/// A wall shorter than this (inches) whose middle lies under a door's swing is the leaf, its
/// hardware or a line drawn about the door read as a wall: no wall stands where a door swings.
const SWING_STUB_IN: f64 = 24.0;

/// What [`open_walls_across_doors`] did: walls cut for a door's opening, walls that were only the
/// opening's own line, short walls under a swing.
#[derive(Debug, Default, PartialEq, Eq)]
struct DoorClearing {
    opened: usize,
    opening_lines: usize,
    under_swings: usize,
}

/// No wall stands across a door (Q6729): every wall running along a door's opening line within
/// the door's frame depth (its host, a second reading of it, a wall built back to back with it)
/// is cut at the opening, between the door's sill and head; a wall lying wholly inside the
/// opening with no opening of its own is the line the plan draws across it (where the leaf shuts,
/// a threshold, a header) and goes; a wall shorter than [`SWING_STUB_IN`] under a single door's
/// swing goes. Doors only: windows keep their host's reading.
fn open_walls_across_doors(walls: &mut Vec<PlanWall>, leaves: &[Leaf], k: f64) -> DoorClearing {
    let mut out = DoorClearing::default();
    if !(k.is_finite() && k > 0.0) {
        return out;
    }
    let mut gone = vec![false; walls.len()];
    for l in leaves.iter().filter(|l| !l.window).take(MAX_OBJECTS) {
        let Some((f0, f1)) = l.frame else { continue };
        let fl = f0.dist(f1);
        if !(fl.is_finite() && fl > k) {
            continue;
        }
        let uo = (f1 - f0) * (1.0 / fl);
        let (lo, hi) = (Vec2::new(f0.x.min(f1.x), f0.y.min(f1.y)), Vec2::new(f0.x.max(f1.x), f0.y.max(f1.y)));
        for (i, w) in walls.iter_mut().enumerate() {
            if gone.get(i).copied().unwrap_or(true) {
                continue;
            }
            let len = w.a.dist(w.b);
            let reach = w.thickness.max(l.thickness) + 2.0 * k;
            if len <= 1e-9
                || w.a.x.max(w.b.x) < lo.x - reach
                || w.a.x.min(w.b.x) > hi.x + reach
                || w.a.y.max(w.b.y) < lo.y - reach
                || w.a.y.min(w.b.y) > hi.y + reach
            {
                continue;
            }
            let u = (w.b - w.a) * (1.0 / len);
            // Along the opening's line, its body over the frame's line (a wall back to back with
            // the host touches it).
            if u.cross(uo).abs() > 0.05 || uo.perp().dot(w.a - f0).abs() > (w.thickness + l.thickness) / 2.0 + 0.5 * k {
                continue;
            }
            let (s0, s1) = (u.dot(f0 - w.a).min(u.dot(f1 - w.a)), u.dot(f0 - w.a).max(u.dot(f1 - w.a)));
            let (c0, c1) = (s0.max(0.0), s1.min(len));
            if c1 - c0 <= k {
                continue;
            }
            let cut_there = w.cuts.iter().any(|c| c.s0 < c1 - k && c.s1 > c0 + k);
            if !cut_there && s0 <= 2.0 * k && s1 >= len - 2.0 * k {
                if let Some(g) = gone.get_mut(i) {
                    *g = true;
                }
                out.opening_lines += 1;
                continue;
            }
            if w.cuts.iter().any(|c| !c.window && c.s0 <= c0 + 0.5 * k && c.s1 >= c1 - 0.5 * k) {
                continue;
            }
            w.cuts.push(Cut { s0: c0, s1: c1, window: false, head: l.head, sill: l.sill, lift: l.lift });
            out.opened += 1;
        }
        // A single door's swing: from the hinge, between the open leaf and where it shuts.
        let Some(along) = l.along.filter(|_| l.pair.is_none()) else { continue };
        let r = l.a.dist(l.b);
        if !(r.is_finite() && r > k) {
            continue;
        }
        let (e1, e2) = (l.b - l.a, along * r);
        let turn = e1.cross(e2);
        if turn.abs() <= 1e-9 * r * r {
            continue;
        }
        for (i, w) in walls.iter().enumerate() {
            if gone.get(i).copied().unwrap_or(true) || w.a.dist(w.b) >= SWING_STUB_IN * k {
                continue;
            }
            let v = (w.a + w.b) * 0.5 - l.a;
            if v.len() < r - k && e1.cross(v) * turn > 0.0 && v.cross(e2) * turn > 0.0 {
                if let Some(g) = gone.get_mut(i) {
                    *g = true;
                }
                out.under_swings += 1;
            }
        }
    }
    let mut i = 0;
    walls.retain(|_| {
        let keep = !gone.get(i).copied().unwrap_or(false);
        i += 1;
        keep
    });
    out
}

#[cfg(test)]
mod tests {
    /// Q6879: an outdoor room (a patio, a terrace) has a slab of its own, never the storey's
    /// floor; a room named for something else is indoors.
    #[test]
    fn a_patio_is_an_outdoor_room() {
        for name in ["Upper Patio", "TERRACE 210", "Covered Porch", "BALCONY"] {
            assert!(outdoor_room(name), "{name}");
        }
        for name in ["Dishwash", "Mechanical Room", "Patisserie", "DECKING STORAGE", ""] {
            assert!(!outdoor_room(name), "{name}");
        }
    }

    /// Q6410: a floor plate tiled in rectangles that meet in a T (one rectangle's side runs past
    /// two others') draws its outline only, facing up or down, as a sheet or a slab.
    #[test]
    fn a_floor_plate_draws_its_outline_not_its_rectangles() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        // A 20 x 20 square: the left half one rectangle, the right half two, meeting in a T at
        // (10, 10).
        let rects = vec![[v(0.0, 0.0), v(10.0, 20.0)], [v(10.0, 0.0), v(20.0, 10.0)], [v(10.0, 10.0), v(20.0, 20.0)]];
        let edges = vec![
            (v(0.0, 0.0), v(10.0, 0.0)),
            (v(10.0, 0.0), v(20.0, 0.0)),
            (v(20.0, 0.0), v(20.0, 10.0)),
            (v(20.0, 10.0), v(20.0, 20.0)),
            (v(20.0, 20.0), v(10.0, 20.0)),
            (v(10.0, 20.0), v(0.0, 20.0)),
            (v(0.0, 20.0), v(0.0, 0.0)),
        ];
        let o = super::outline::Outline { rects, edges };
        let len = |m: &Mesh| -> f64 {
            m.edges().iter().filter_map(|(a, b)| Some(m.vertices.get(*a as usize)?.xy().dist(m.vertices.get(*b as usize)?.xy()))).sum()
        };
        for down in [false, true] {
            let m = super::plate_faces(&o, 0.0, down);
            // The 80 of outline, none of the 40 of seams inside.
            assert!((len(&m) - 80.0).abs() < 1e-9, "facing down {down}: {} drawn of {:?}", len(&m), m.edges());
        }
        // The slab: its top and underside draw nothing of their own; the sides draw the outline
        // top and bottom and a vertical at each of the 4 corners only.
        let m = super::plate_slab(&o, 10.0, 1.0);
        // Where a vertical draws (the two sides meeting at a corner each have one there).
        let mut verticals: Vec<(i64, i64)> = m
            .edges()
            .iter()
            .filter_map(|(a, b)| Some((m.vertices.get(*a as usize)?.xy(), m.vertices.get(*b as usize)?.xy())))
            .filter(|(p, q)| p.dist(*q) < 1e-9)
            .map(|(p, _)| ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64))
            .collect();
        verticals.sort_unstable();
        verticals.dedup();
        let verticals = verticals.len();
        assert!((len(&m) - 160.0).abs() < 1e-9 && verticals == 4, "{} drawn, {verticals} verticals", len(&m));
    }

    fn line_pair(a: [f64; 2], b: [f64; 2], thickness: f64) -> crate::cmd::perceive::geometry::Pair {
        // Each pair its own two lines, as a reading gives them (Q6900 looks at the lines pairs share).
        static FACES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let f = FACES.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
        let (c0, c1) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        crate::cmd::perceive::geometry::Pair {
            layer: "0".into(),
            c0,
            c1,
            thickness,
            length: c0.dist(c1),
            confidence: 1.0,
            faces: [f, f + 1],
            weights: [0, 0],
        }
    }

    #[test]
    fn dimension_strings_and_their_extension_lines_are_no_walls() {
        let mut found = vec![
            // Two strings 15 apart above a building, a figure between them.
            line_pair([0.0, 500.0], [400.0, 500.0], 15.0),
            // An extension line pair from the building's corner across them.
            line_pair([40.0, 400.0], [40.0, 520.0], 8.0),
            // The building's walls: the top one is 100 below the string.
            line_pair([0.0, 400.0], [400.0, 400.0], 8.0),
            line_pair([0.0, 0.0], [0.0, 400.0], 8.0),
        ];
        let dropped = drop_dimension_strings(&mut found, &[Vec2::new(200.0, 503.0)], 1.0);
        assert_eq!(dropped, 2);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.thickness == 8.0 && p.c1.y <= 400.0), "the two walls stay");
    }

    /// Q6932: beside a dimension string only a partition really drawn is kept: one that runs on
    /// from a wall read outside the string's band (here in pieces, the stretches outside the band
    /// pairing with the string's line too). A lining 3½" off the exterior wall's inside face with
    /// a string beside it (a furring strip, a counter's edge) runs on from no wall as thick and
    /// stands on none at its ends: no wall.
    #[test]
    fn beside_a_dimension_string_only_a_drawn_partition_is_kept() {
        let mut found = vec![
            // The exterior walls, south and north (faces y 0/8 and 232/240).
            line_pair([0.0, 4.0], [360.0, 4.0], 8.0),
            line_pair([0.0, 236.0], [360.0, 236.0], 8.0),
            // A lining (faces y 8 and 11.5) and the string beside it (its line at y 22, its figure
            // between).
            line_pair([100.0, 9.75], [140.0, 9.75], 3.5),
            line_pair([100.0, 16.75], [140.0, 16.75], 10.5),
            // The string's line paired with the wall's inside face as well: the lining between.
            line_pair([100.0, 15.0], [140.0, 15.0], 14.0),
            // An 8" partition (faces x 176/184) in three pieces; a string beside the middle one
            // (its line at x 196), and the string's line paired with the far face too.
            line_pair([180.0, 8.0], [180.0, 60.0], 8.0),
            line_pair([180.0, 60.0], [180.0, 120.0], 8.0),
            line_pair([180.0, 120.0], [180.0, 232.0], 8.0),
            line_pair([190.0, 60.0], [190.0, 120.0], 12.0),
            line_pair([186.0, 60.0], [186.0, 120.0], 20.0),
        ];
        drop_dimension_strings(&mut found, &[Vec2::new(120.0, 17.0), Vec2::new(190.0, 80.0)], 1.0);
        let listed: Vec<String> = found.iter().map(|p| format!("{:?}-{:?} {}", p.c0, p.c1, p.thickness)).collect();
        assert!(!found.iter().any(|p| p.thickness == 3.5), "the lining: {listed:?}");
        assert_eq!(found.iter().filter(|p| p.thickness == 8.0 && p.c0.x == 180.0).count(), 3, "the partition whole: {listed:?}");
        assert_eq!(found.len(), 5, "{listed:?}");
    }

    #[test]
    fn a_figure_outside_a_walls_faces_leaves_the_wall() {
        // A room's dimension lettered beside a wall, not between its faces.
        let mut found = vec![line_pair([0.0, 0.0], [400.0, 0.0], 8.0)];
        assert_eq!(drop_dimension_strings(&mut found, &[Vec2::new(200.0, 12.0)], 1.0), 0);
        assert_eq!(found.len(), 1);
        // A figure lettered across a wall, between its faces, leaves it too: strings stand farther apart.
        assert_eq!(drop_dimension_strings(&mut found, &[Vec2::new(200.0, 1.0)], 1.0), 0);
        assert_eq!(found.len(), 1);
    }

    use super::*;
    use cadaddy_walk3d::CirculationKind::{Corridor, Hoistway, Stair};

    /// The walls planned on a 20' × 10' room of 6" walls (solid lines, or `all_grey`) with a bed's
    /// headboard drawn in it as two screened lines 3" apart.
    fn planned_with_a_grey_headboard(all_grey: bool) -> usize {
        let mut d = Drawing::new_imperial();
        let grey = cadaddy_color::Color::True(cadaddy_color::Rgb(170, 170, 170));
        let mut add = |a: (f64, f64), b: (f64, f64), screened: bool| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let line = cadaddy_doc::Line { a: Vec3::new(a.0 * 12.0, a.1 * 12.0, 0.0), b: Vec3::new(b.0 * 12.0, b.1 * 12.0, 0.0) };
            let mut e = Entity::new(h, EntityKind::Line(line));
            e.common.layer = "A-WALL".into();
            if screened || all_grey {
                e.common.color = grey;
            }
            d.model.push(e);
        };
        for (a, b) in [((0.0, 0.0), (20.0, 0.0)), ((20.0, 0.0), (20.0, 10.0)), ((20.0, 10.0), (0.0, 10.0)), ((0.0, 10.0), (0.0, 0.0))] {
            add(a, b, false);
        }
        for (a, b) in [((0.5, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))] {
            add(a, b, false);
        }
        add((5.0, 9.0), (10.0, 9.0), true);
        add((5.0, 8.75), (10.0, 8.75), true);
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        plan_level(&d, &g, &level, 12.0, &mut Vec::new()).walls.len()
    }

    /// Q6676: on a layer drawn as wall centrelines each line is a wall, but a revision cloud (a
    /// run of short arcs bulging one way), a dash-dot line's pieces (a slab edge) and a lone
    /// piece shorter than a door are none; a short stub against a wall still is.
    #[test]
    fn centreline_walls_are_never_clouds_dash_dot_lines_or_lone_short_pieces() {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        // A 20' x 10' room's centrelines (inches), and a 10" stub off its south wall.
        for (a, b) in [((0.0, 0.0), (240.0, 0.0)), ((240.0, 0.0), (240.0, 120.0)), ((240.0, 120.0), (0.0, 120.0)), ((0.0, 120.0), (0.0, 0.0))] {
            add(line(a, b));
        }
        add(line((120.0, 0.0), (120.0, 10.0)));
        // A 10" piece standing alone in the room.
        add(line((60.0, 60.0), (70.0, 60.0)));
        // A revision cloud over the room: fifteen 8" scallops, each a half circle in pieces.
        for i in 0..15 {
            let cx = 4.0 + 8.0 * f64::from(i);
            add(EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: (0..=6)
                    .map(|j| {
                        let t = std::f64::consts::PI * (1.0 - f64::from(j) / 6.0);
                        cadaddy_geom::PolyVertex {
                            p: Vec2::new(cx + 4.0 * t.cos(), 200.0 + 4.0 * t.sin()),
                            bulge: 0.0,
                            start_width: 0.0,
                            end_width: 0.0,
                        }
                    })
                    .collect(),
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }));
        }
        // A slab edge under the room drawn dash-dot: 24" dashes, 1" dots, 4" spaces.
        let mut x = 0.0;
        while x < 240.0 {
            add(line((x, -60.0), (x + 24.0, -60.0)));
            add(line((x + 28.0, -60.0), (x + 29.0, -60.0)));
            x += 33.0;
        }
        let spec: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
            "units_per_foot": 12.0,
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Centreline walls"}],
            "wall_types": [{"name": "Centreline walls", "thickness_in": 4.875, "from": "centerline"}]
        }))
        .unwrap();
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: Some(spec) };
        let mut notes = Vec::new();
        let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
        let ends: Vec<[[i64; 2]; 2]> =
            walls.iter().map(|w| [[w.a.x.round() as i64, w.a.y.round() as i64], [w.b.x.round() as i64, w.b.y.round() as i64]]).collect();
        assert_eq!(walls.len(), 5, "the room's four walls and the stub: {ends:?} {notes:#?}");
        assert!(ends.iter().any(|e| e[0][0] == 120 && e[1] == [120, 10]), "the stub against the wall stays: {ends:?}");
        assert!(walls.iter().all(|w| w.a.y > -5.0 && w.a.y < 125.0 && w.b.y > -5.0 && w.b.y < 125.0), "no cloud, no slab edge: {ends:?}");
        assert!(notes.iter().any(|n| n.contains("15 revision cloud scallops") && n.contains("1 lone pieces")), "{notes:#?}");
    }

    #[test]
    fn grey_glazing_in_line_with_a_wall_is_its_window_but_a_grey_headboard_is_no_wall() {
        let mut d = Drawing::new_imperial();
        let grey = cadaddy_color::Color::True(cadaddy_color::Rgb(170, 170, 170));
        let mut add = |a: (f64, f64), b: (f64, f64), screened: bool| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let line = cadaddy_doc::Line { a: Vec3::new(a.0 * 12.0, a.1 * 12.0, 0.0), b: Vec3::new(b.0 * 12.0, b.1 * 12.0, 0.0) };
            let mut e = Entity::new(h, EntityKind::Line(line));
            e.common.layer = "A-WALL".into();
            if screened {
                e.common.color = grey;
            }
            d.model.push(e);
        };
        // The room's south wall broken for a 4' window (8'–12'), its glazing two grey lines in line.
        for (a, b) in [
            ((0.0, 0.0), (8.0, 0.0)),
            ((12.0, 0.0), (20.0, 0.0)),
            ((20.0, 0.0), (20.0, 10.0)),
            ((20.0, 10.0), (0.0, 10.0)),
            ((0.0, 10.0), (0.0, 0.0)),
        ] {
            add(a, b, false);
        }
        for (a, b) in
            [((0.5, 0.5), (8.0, 0.5)), ((12.0, 0.5), (19.5, 0.5)), ((19.5, 0.5), (19.5, 9.5)), ((19.5, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))]
        {
            add(a, b, false);
        }
        add((8.0, 0.1), (12.0, 0.1), true);
        add((8.0, 0.4), (12.0, 0.4), true);
        add((5.0, 9.0), (10.0, 9.0), true);
        add((5.0, 8.75), (10.0, 8.75), true);
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let pl = plan_level(&d, &g, &level, 12.0, &mut Vec::new());
        let walls = &pl.walls;
        // The two pieces of the south wall and the other three walls: the grey glazing across the
        // gap is the window there, not a wall bridging it (Q6424), nor furniture.
        assert_eq!(walls.len(), 5, "{:?}", walls.iter().map(|w| (w.a / 12.0, w.b / 12.0)).collect::<Vec<_>>());
        assert!(walls.iter().all(|w| w.a.y.min(w.b.y) / 12.0 < 0.5 || w.a.y.max(w.b.y) / 12.0 > 9.0 || (w.a.x - w.b.x).abs() < 1.0));
        let windows: Vec<(Vec2, Vec2)> = pl.leaves.iter().filter(|l| l.window).map(|l| (l.a / 12.0, l.b / 12.0)).collect();
        assert_eq!(windows.len(), 1, "{windows:?}");
        assert!(windows.iter().all(|(a, b)| a.x.min(b.x) >= 7.9 && a.x.max(b.x) <= 12.1), "the window in the gap: {windows:?}");
    }

    /// The walls' thicknesses planned on a 30' x 20' room of 6" walls with a `partition`" partition
    /// off its west wall, 12' long, a 4" partition across its line 48" past its end, and a vanity
    /// drawn lighter (screened grey) `depth`" deep between them, in line with the first, its basin
    /// drawn in it or not, and the room's name in front of it (inches).
    fn planned_with_a_grey_vanity(partition: f64, depth: f64, basin: bool) -> Vec<f64> {
        let mut d = Drawing::new_imperial();
        let grey = cadaddy_color::Color::True(cadaddy_color::Rgb(170, 170, 170));
        let mut add = |kind: EntityKind, screened: bool| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            if screened {
                e.common.color = grey;
            }
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        let outline = |x0: f64, y0: f64, x1: f64, y1: f64| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].into_iter().map(|(x, y)| cadaddy_geom::PolyVertex::new(Vec2::new(x, y))).collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        add(outline(0.0, 0.0, 360.0, 240.0), false);
        add(outline(6.0, 6.0, 354.0, 234.0), false);
        let h = partition / 2.0;
        add(line((6.0, 120.0 - h), (150.0, 120.0 - h)), false);
        add(line((6.0, 120.0 + h), (150.0, 120.0 + h)), false);
        add(line((150.0, 120.0 - h), (150.0, 120.0 + h)), false);
        // A 4" partition off the south wall across the partition's line, 48" past its end.
        add(line((198.0, 6.0), (198.0, 160.0)), false);
        add(line((202.0, 6.0), (202.0, 160.0)), false);
        add(line((198.0, 160.0), (202.0, 160.0)), false);
        // The vanity between them, 48" wide, its middle 2" off the partition's line.
        add(outline(150.0, 122.0 - depth / 2.0, 198.0, 122.0 + depth / 2.0), true);
        if basin {
            add(outline(166.0, 118.0, 182.0, 126.0), true);
        }
        // The room's name lettered just in front of it (which keeps a stub against a wall).
        add(
            EntityKind::Text(cadaddy_doc::Text {
                insert: Vec3::new(160.0, 134.0, 0.0),
                align_pt: None,
                height: 4.0,
                value: "BATH".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: Default::default(),
                valign: Default::default(),
            }),
            false,
        );
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        plan_level(&d, &g, &level, 12.0, &mut Vec::new()).walls.iter().map(|w| w.thickness).collect()
    }

    /// Q6276: a vanity drawn lighter against a partition's end is no more of the partition: a pair
    /// drawn lighter runs a wall on across its end only when about as thick as it, and never when
    /// its outline holds a fixture (a basin). Without the basin, a pair about as thick still does
    /// (a stretch of the wall drawn lighter).
    #[test]
    fn a_vanity_drawn_lighter_at_a_partitions_end_is_no_wall() {
        let thick = |ts: &[f64], over: f64| ts.iter().filter(|t| **t > over).count();
        // A 19½" vanity at a 4" partition's end: the partition, never a 19½" wall.
        let ts = planned_with_a_grey_vanity(4.0, 19.5, true);
        assert_eq!(thick(&ts, 6.5), 0, "{ts:?}");
        assert!(ts.iter().any(|t| (t - 4.0).abs() < 0.1), "the partition stays: {ts:?}");
        assert_eq!(planned_with_a_grey_vanity(4.0, 19.5, false).iter().filter(|t| **t > 6.5).count(), 0);
        // A 16" vanity at a 12" chase wall's end, about as thick: its basin shows it a fixture.
        let ts = planned_with_a_grey_vanity(12.0, 16.0, true);
        assert_eq!(thick(&ts, 12.5), 0, "{ts:?}");
        assert!(ts.iter().any(|t| (t - 12.0).abs() < 0.1), "the chase wall stays: {ts:?}");
        // With nothing in it, the same pair is the chase wall drawn on lighter.
        let ts = planned_with_a_grey_vanity(12.0, 16.0, false);
        assert_eq!(thick(&ts, 12.5), 1, "{ts:?}");
    }

    #[test]
    fn a_screened_grey_pair_is_furniture_not_a_wall_unless_the_plan_is_all_grey() {
        assert_eq!(planned_with_a_grey_headboard(false), 4);
        // An underlay drawn in grey throughout: every pair is read as before (the headboard too).
        assert!(planned_with_a_grey_headboard(true) > 4);
        assert!(screened(cadaddy_color::Color::True(cadaddy_color::Rgb(170, 170, 170))) && screened(cadaddy_color::Color::Index(9)));
        // A mid grey (a window drawn lighter in its wall) is not.
        assert!(!screened(cadaddy_color::Color::True(cadaddy_color::Rgb(128, 128, 128))) && !screened(cadaddy_color::Color::Index(8)));
        assert!(!screened(cadaddy_color::Color::Index(7)) && !screened(cadaddy_color::Color::True(cadaddy_color::Rgb(0, 0, 0))));
        assert!(!screened(cadaddy_color::Color::True(cadaddy_color::Rgb(255, 0, 0))) && !screened(cadaddy_color::Color::ByLayer));
    }

    #[test]
    fn a_label_names_a_corridor_a_stair_or_an_elevator_and_a_note_does_not() {
        for (text, kind) in [("CORRIDOR", Corridor), ("Corr.", Corridor), ("HALLWAY", Corridor), ("STAIR 01", Stair), ("STAIR #2", Stair)] {
            assert_eq!(circulation_label(text), Some(kind), "{text}");
        }
        for (text, kind) in [("STAIRS", Stair), ("ELEV.", Hoistway), ("ELEVATOR 1", Hoistway), ("Elev. B", Hoistway)] {
            assert_eq!(circulation_label(text), Some(kind), "{text}");
        }
        for text in ["ELEV. 100'-0\"", "STAIR RAIL", "ELEVATION", "SEE STAIR DETAILS", "HALL OF FAME", ""] {
            assert_eq!(circulation_label(text), None, "{text}");
        }
    }

    #[test]
    fn a_stair_or_hoistway_on_one_storey_stands_on_the_others_and_a_corridor_does_not() {
        let r = |x0: f64, y0: f64, x1: f64, y1: f64| [Vec2::new(x0, y0), Vec2::new(x1, y1)];
        // Three plans side by side: two of the same building 1000 apart, one smaller.
        let (a, b, c) = (vec![r(0.0, 0.0, 600.0, 300.0)], vec![r(1000.0, 0.0, 1600.0, 300.0)], vec![r(2000.0, 0.0, 2300.0, 300.0)]);
        let found = vec![
            vec![
                (Hoistway, "ELEV.".to_string(), Some(vec![r(100.0, 100.0, 200.0, 180.0)])),
                // An L-shaped stair: its larger rectangle's middle.
                (Stair, "STAIR 1".to_string(), Some(vec![r(400.0, 0.0, 420.0, 20.0), r(400.0, 20.0, 500.0, 200.0)])),
                (Corridor, "CORRIDOR".to_string(), Some(vec![r(0.0, 140.0, 600.0, 160.0)])),
                (Stair, "STAIR 2".to_string(), None),
            ],
            vec![],
            vec![],
        ];
        let seeds = stacked_seeds(&[&a, &b, &c], &found, 12.0);
        assert!(seeds[0].is_empty() && seeds[2].is_empty(), "{seeds:?}");
        let want = [(Hoistway, "ELEV.", Vec2::new(1150.0, 140.0)), (Stair, "STAIR 1", Vec2::new(1450.0, 110.0))];
        assert_eq!(seeds[1].len(), want.len(), "{seeds:?}");
        for ((k, n, at), (wk, wn, wat)) in seeds[1].iter().zip(want) {
            assert!(*k == wk && n == wn && at.dist(wat) < 1e-9, "{seeds:?}");
        }
    }

    fn plan_wall(a: (f64, f64), b: (f64, f64)) -> PlanWall {
        PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 6.0,
            top: 108.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        }
    }

    /// Q6614: a pair of faces too short for a wall is a jamb only when a crossing wall holds one
    /// end and the other is an opening's side (a wall in line across the gap, or a door's swing on
    /// its end line), drawn closed, and no part of something set aside (a window's frame).
    #[test]
    fn a_squat_pair_is_a_jamb_only_held_capped_and_beside_an_opening() {
        use super::super::perceive::geometry::{Pair, Seg};
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let seg = |a: (f64, f64), b: (f64, f64)| Seg {
            a: v(a.0, a.1),
            b: v(b.0, b.1),
            layer: "A-WALL".into(),
            outline_width: f64::INFINITY,
            unit_run: false,
            weight: 0,
        };
        let thick = |a: (f64, f64), b: (f64, f64)| PlanWall { thickness: 9.0, ..plan_wall(a, b) };
        // A 6" piece of a 9" wall from a crossing wall's face (x 9) to its jamb line (x 15).
        let squat = vec![Pair {
            layer: "A-WALL".into(),
            c0: v(9.0, 4.5),
            c1: v(15.0, 4.5),
            thickness: 9.0,
            length: 6.0,
            confidence: 1.0,
            faces: [0, 1],
            weights: [0, 0],
        }];
        let faces = vec![seg((9.0, 0.0), (15.0, 0.0)), seg((9.0, 9.0), (15.0, 9.0))];
        let mut capped = faces.clone();
        capped.push(seg((15.0, 0.0), (15.0, 9.0)));
        let crossing = thick((4.5, -60.0), (4.5, 120.0));
        let beyond = thick((65.0, 4.5), (200.0, 4.5));
        let both = vec![crossing.clone(), beyond.clone()];
        assert_eq!(jamb_pairs(&squat, &capped, &[], &both, &[], 1.0), vec![0], "between the crossing wall and a 50\" opening");
        assert!(jamb_pairs(&squat, &faces, &[], &both, &[], 1.0).is_empty(), "its end at the opening not drawn closed");
        let frame = [(v(12.0, 4.5), v(60.0, 4.5), 9.0)];
        assert!(jamb_pairs(&squat, &capped, &frame, &both, &[], 1.0).is_empty(), "over a window's frame set aside");
        assert!(jamb_pairs(&squat, &capped, &[], std::slice::from_ref(&beyond), &[], 1.0).is_empty(), "no crossing wall holds it");
        let alone = vec![crossing.clone()];
        assert!(jamb_pairs(&squat, &capped, &[], &alone, &[], 1.0).is_empty(), "nothing at its other end");
        assert_eq!(jamb_pairs(&squat, &capped, &[], &alone, &[v(15.0, 0.5)], 1.0), vec![0], "a door hung on its end");
        assert!(jamb_pairs(&squat, &capped, &[], &alone, &[v(26.0, -6.0)], 1.0).is_empty(), "a swing off its end line");
        // A crossing wall across the gap: the wall beyond is another room's.
        let cut = vec![crossing, beyond, thick((40.0, -60.0), (40.0, 120.0))];
        assert!(jamb_pairs(&squat, &capped, &[], &cut, &[], 1.0).is_empty(), "a wall crosses the gap");
    }

    #[test]
    fn wall_pieces_in_line_of_one_thickness_are_one_wall() {
        let piece = |a: (f64, f64), b: (f64, f64), t: f64| PlanWall { thickness: t, ..plan_wall(a, b) };
        let mut walls = vec![
            // A wall in four pieces: touching, a ⅜" joint apart, overlapping, one drawn backwards.
            piece((0.0, 0.0), (16.0, 0.0), 7.6),
            piece((16.0, 0.0), (32.0, 0.0), 7.6),
            piece((32.375, 0.1), (48.0, 0.1), 7.6),
            piece((70.0, 0.0), (40.0, 0.0), 7.6),
            // In line past a door's 36" gap: a wall of its own.
            piece((106.0, 0.0), (200.0, 0.0), 7.6),
            // A thinner wall touching its end, and a 2" furring a wall's width off its line.
            piece((200.0, 0.0), (260.0, 0.0), 3.6),
            piece((0.0, 8.0), (70.0, 8.0), 2.0),
            // A wall across them.
            piece((100.0, -50.0), (100.0, 50.0), 7.6),
        ];
        assert_eq!(join_wall_pieces(&mut walls, &[], 1.0), 3);
        assert_eq!(walls.len(), 5);
        let w = &walls[0];
        assert!(w.a.dist(Vec2::new(0.0, 0.0)) < 0.2 && w.b.dist(Vec2::new(70.0, 0.0)) < 0.2, "{:?} {:?}", w.a, w.b);
        // Another wall type in line: two walls.
        let mut walls = vec![piece((0.0, 0.0), (16.0, 0.0), 7.6), PlanWall { wall_type: Some("B".into()), ..piece((16.0, 0.0), (32.0, 0.0), 7.6) }];
        assert_eq!(join_wall_pieces(&mut walls, &[], 1.0), 0);
        // In ½" units (k = 2) a ⅜" joint is 0.75 and still a joint; 6" is a gap.
        let mut walls = vec![piece((0.0, 0.0), (32.0, 0.0), 15.2), piece((32.75, 0.0), (64.0, 0.0), 15.2), piece((76.0, 0.0), (90.0, 0.0), 15.2)];
        assert_eq!(join_wall_pieces(&mut walls, &[], 2.0), 1);
        assert_eq!(walls.len(), 2);
        assert_eq!(join_wall_pieces(&mut walls, &[], f64::NAN), 0);
        // A header drawn across a door's opening, touching the wall each side: the swing hung at
        // one jamb and shutting at the other keeps three walls.
        let pieces = || vec![piece((0.0, 0.0), (100.0, 0.0), 4.0), piece((100.0, 0.0), (136.0, 0.0), 4.0), piece((136.0, 0.0), (300.0, 0.0), 4.0)];
        let mut walls = pieces();
        assert_eq!(join_wall_pieces(&mut walls, &[Vec2::new(100.0, 0.0), Vec2::new(100.0, 36.0), Vec2::new(136.0, 0.0)], 1.0), 0);
        // A swing elsewhere doesn't.
        let mut walls = pieces();
        assert_eq!(join_wall_pieces(&mut walls, &[Vec2::new(100.0, 120.0)], 1.0), 2);
    }

    /// The walls planned on a plan with one 8" block wall (7⅝" units, 15⅝" long, ⅜" joints), 21
    /// whole units and a cut one at each end, each block drawn as its own closed outline with its
    /// cores, and specks of the block's fill (a stippled plan's dots) on its faces.
    fn planned_block_wall(specks_layer: &str) -> Vec<PlanWall> {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind, layer: &str| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = layer.into();
            d.model.push(e);
        };
        let outline = |pts: &[(f64, f64)]| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y + 100.0), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let speck = |x: f64, y: f64| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(x, y + 100.0, 0.0), b: Vec3::new(x + 0.08, y + 100.0, 0.0) });
        let mut x = 0.0;
        for len in std::iter::once(7.625).chain(std::iter::repeat_n(15.625, 21)).chain(std::iter::once(11.625)) {
            add(outline(&[(x, 0.0), (x + len, 0.0), (x + len, 7.625), (x, 7.625)]), "A-WALL");
            if len > 15.0 {
                for c in [x + 1.5, x + 8.5] {
                    add(outline(&[(c, 1.5), (c + 5.6, 1.5), (c + 5.6, 6.1), (c, 6.1)]), "A-WALL");
                }
                for (sx, sy) in [(x + 3.0, 0.0), (x + 11.0, 7.625), (x + 7.0, 3.0)] {
                    add(speck(sx, sy), specks_layer);
                }
            }
            x += len + 0.375;
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}, {"layer": "FILL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        plan_level(&d, &g, &level, 12.0, &mut Vec::new()).walls
    }

    #[test]
    fn a_block_wall_drawn_block_by_block_on_a_stippled_plan_is_one_wall_end_to_end() {
        // The specks on the blocks' own layer, or on another wall layer (a print's geometry layer).
        for layer in ["A-WALL", "FILL"] {
            let walls = planned_block_wall(layer);
            let [w] = walls.as_slice() else { panic!("{layer}: {} walls: {:?}", walls.len(), walls.iter().map(|w| (w.a, w.b)).collect::<Vec<_>>()) };
            // From the first cut block's end to the last's: 7⅝ + 21 × 16 + 11⅝ = 355¼".
            let len = w.a.dist(w.b);
            assert!((len - 355.25).abs() < 0.5, "{layer}: {len}");
            assert!((w.thickness - 7.625).abs() < 0.1, "{layer}: {}", w.thickness);
        }
    }

    #[test]
    fn a_gap_another_wall_runs_across_is_no_opening() {
        // Two pieces of one line, x 0–100 and 172–300 (a 6' gap), inches.
        let mut walls = vec![plan_wall((0.0, 0.0), (100.0, 0.0)), plan_wall((172.0, 0.0), (300.0, 0.0))];
        let (g0, g1) = (Vec2::new(100.0, 0.0), Vec2::new(172.0, 0.0));
        // Nothing across: an opening.
        assert!(!gap_crossed(&walls, 0, 1, g0, g1));
        // A wall meeting the jamb end-on (the room's return wall) is no wall across it.
        walls.push(plan_wall((100.0, 0.0), (100.0, -96.0)));
        assert!(!gap_crossed(&walls, 0, 1, g0, g1));
        // A wall that lies along the gap's line is no wall across it either.
        walls.push(plan_wall((110.0, 0.0), (160.0, 0.0)));
        assert!(!gap_crossed(&walls, 0, 1, g0, g1));
        // A partition ending on the gap's line from one side (meeting an outside wall in a
        // window's gap) runs up to the opening, not across it.
        walls.push(plan_wall((136.0, 0.0), (136.0, 120.0)));
        assert!(!gap_crossed(&walls, 0, 1, g0, g1));
        // A demising wall running across the gap's middle: two walls lined up, no opening.
        walls.push(plan_wall((136.0, -120.0), (136.0, 120.0)));
        assert!(gap_crossed(&walls, 0, 1, g0, g1));
    }

    #[test]
    fn a_gap_across_a_corridor_is_no_opening_one_along_it_is() {
        // A corridor 66" wide (y 0–66) along x, inches.
        let corridor = cadaddy_walk3d::Circulation {
            kind: cadaddy_walk3d::CirculationKind::Corridor,
            level: "Level 2".into(),
            name: "CORRIDOR".into(),
            at: [500.0, 33.0],
            rects: vec![[[0.0, 0.0], [1000.0, 66.0]]],
        };
        let cs = [&corridor];
        // Two units' entry walls lined up across it: the gap runs y 0–66 at x 300.
        let (g0, g1) = (Vec2::new(300.0, 0.0), Vec2::new(300.0, 66.0));
        let u = (g1 - g0) * (1.0 / g0.dist(g1));
        assert!(in_corridor_air(&cs, (g0 + g1) * 0.5, u.perp(), 6.0));
        // A cased opening in the corridor's own wall (y −3, centreline): corridor one side only.
        let (h0, h1) = (Vec2::new(300.0, -3.0), Vec2::new(372.0, -3.0));
        let v = (h1 - h0) * (1.0 / h0.dist(h1));
        assert!(!in_corridor_air(&cs, (h0 + h1) * 0.5, v.perp(), 6.0));
        // A gap in a room, away from the corridor.
        let (k0, k1) = (Vec2::new(300.0, 100.0), Vec2::new(300.0, 160.0));
        let w = (k1 - k0) * (1.0 / k0.dist(k1));
        assert!(!in_corridor_air(&cs, (k0 + k1) * 0.5, w.perp(), 6.0));
        // No corridors traced: nothing is in a corridor's air.
        assert!(!in_corridor_air(&[], (g0 + g1) * 0.5, u.perp(), 6.0));
    }

    /// Walls given by their face lines (inches: y of each face, both faces broken at the same
    /// `gap` along x 0–300), in `order`: the level planned.
    fn plan_face_walls(faces: &[(f64, f64)], gap: (f64, f64)) -> (PlanLevel, Vec<String>) {
        let mut d = Drawing::new_imperial();
        for &(y0, y1) in faces {
            for y in [y0, y1] {
                for (x0, x1) in [(0.0, gap.0), (gap.1, 300.0)] {
                    let h = Handle(d.handseed);
                    d.handseed = h.0 + 1;
                    let mut e = Entity::new(h, EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(x0, y, 0.0), b: Vec3::new(x1, y, 0.0) }));
                    e.common.layer = "A-WALL".into();
                    d.model.push(e);
                }
            }
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
        (pl, notes)
    }

    /// Q6452: two parallel walls lying face to face (a furring or chase wall against another),
    /// each broken at the same station, are two gaps, one per wall line: each wall keeps its own
    /// opening (here a cased opening's header), whichever wall comes first. Before, the "each gap
    /// once" test took the second wall's gap for the first's (ends within a wall thickness) and
    /// left it a bare full-height hole.
    #[test]
    fn two_walls_face_to_face_each_keep_their_opening() {
        let gap = (100.0, 136.0);
        // Face lines: two 6" walls sharing a face line, and an 8" wall with a thinner one 1 1/2"
        // off its face; each in both orders.
        let cases: [&[(f64, f64)]; 4] =
            [&[(-3.0, 3.0), (3.0, 9.0)], &[(3.0, 9.0), (-3.0, 3.0)], &[(0.0, 8.0), (9.5, 13.5)], &[(9.5, 13.5), (0.0, 8.0)]];
        for faces in cases {
            let (pl, notes) = plan_face_walls(faces, gap);
            // The wall lines found (centreline y), each closer to the other than the thicker wall.
            let mut lines: Vec<f64> = pl.walls.iter().map(|w| w.a.y).collect();
            lines.sort_by(f64::total_cmp);
            lines.dedup_by(|a, b| (*a - *b).abs() < 0.5);
            let t = pl.walls.iter().map(|w| w.thickness).fold(0.0, f64::max);
            assert!(lines.len() == 2 && lines[1] - lines[0] <= t, "faces {faces:?}: two wall lines a wall apart: {:?} {notes:?}", wall_lines(&pl));
            for y in lines {
                let pieces: Vec<&PlanWall> = pl.walls.iter().filter(|w| (w.a.y - y).abs() < 0.5 && (w.b.y - y).abs() < 0.5).collect();
                assert_eq!(pieces.len(), 2, "faces {faces:?}: the wall at y {y} in two pieces: {:?} {notes:?}", wall_lines(&pl));
                let header = pieces.iter().flat_map(|w| w.extra.iter()).any(|(a, b, lo, _)| {
                    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
                    (x0 - gap.0).abs() < 1.0 && (x1 - gap.1).abs() < 1.0 && (*lo - pl.door_head).abs() < 1e-6
                });
                assert!(header, "faces {faces:?}: the wall at y {y} keeps its opening's header: {:?} {notes:?}", wall_lines(&pl));
            }
        }
    }

    /// Q6452: a gap is the same gap found again only on its own wall line: from its other piece
    /// (that piece's centreline up to half the thicker wall off, ends either way round) yes; from a
    /// parallel wall a wall's thickness away, no.
    #[test]
    fn a_gap_found_again_is_on_its_own_wall_line() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        let x = (v(100.0, 0.0), v(136.0, 0.0), 6.0);
        assert!(gap_found_again(x, (v(100.0, 0.0), v(136.0, 0.0)), 6.0, 1.0));
        assert!(gap_found_again(x, (v(136.0, 2.5), v(100.0, 2.5)), 6.0, 1.0), "the other piece, off-line by less than half the wall");
        assert!(gap_found_again(x, (v(101.0, 3.0), v(135.0, 3.0)), 4.0, 1.0), "half the thicker wall (the found one's) off");
        assert!(!gap_found_again(x, (v(100.0, 6.0), v(136.0, 6.0)), 6.0, 1.0), "a parallel wall sharing a face line");
        assert!(!gap_found_again(x, (v(100.0, -4.5), v(136.0, -4.5)), 6.0, 1.0), "a parallel wall 1 1/2\" off the face");
        assert!(!gap_found_again(x, (v(110.0, 0.0), v(146.0, 0.0)), 6.0, 1.0), "the same line, another station");
        // A gap of no length, or not a number: never a match.
        assert!(!gap_found_again(x, (v(100.0, 0.0), v(100.0, 0.0)), 6.0, 1.0));
        assert!(!gap_found_again(x, (v(f64::NAN, 0.0), v(136.0, 0.0)), 6.0, 1.0));
    }

    /// A planned level's walls: (from, to, thickness, extras).
    fn wall_lines(pl: &PlanLevel) -> Vec<((f64, f64), (f64, f64), f64, usize)> {
        pl.walls.iter().map(|w| ((w.a.x, w.a.y), (w.b.x, w.b.y), w.thickness, w.extra.len())).collect()
    }

    /// A 20' × 10' room of 6" walls (feet; two face lines each on A-WALL), its south and north
    /// walls broken at `south` and `north` (x from–to), with `extra` objects added (layer, kind).
    /// The level planned: (windows, notes).
    fn room_with_gaps(south: &[(f64, f64)], north: &[(f64, f64)], extra: Vec<(&str, EntityKind)>) -> (usize, Vec<String>) {
        let (pl, notes) = plan_room(south, north, extra, &|_| {});
        (pl.leaves.iter().filter(|l| l.window).count(), notes)
    }

    /// [`room_with_gaps`]'s room, `setup` run on the drawing first (its blocks): the level planned.
    fn plan_room(
        south: &[(f64, f64)],
        north: &[(f64, f64)],
        extra: Vec<(&str, EntityKind)>,
        setup: &dyn Fn(&mut Drawing),
    ) -> (PlanLevel, Vec<String>) {
        plan_room_with(south, north, extra, setup, None)
    }

    /// [`plan_room`] with a building spec (its schedule, tags and sheets).
    fn plan_room_with(
        south: &[(f64, f64)],
        north: &[(f64, f64)],
        extra: Vec<(&str, EntityKind)>,
        setup: &dyn Fn(&mut Drawing),
        spec: Option<cadaddy_walk3d::BuildingSpec>,
    ) -> (PlanLevel, Vec<String>) {
        plan_room_in(None, south, north, extra, setup, spec)
    }

    /// [`plan_room_with`] on a level whose plan is the `region` of the sheets (inches).
    fn plan_room_in(
        region: Option<[f64; 4]>,
        south: &[(f64, f64)],
        north: &[(f64, f64)],
        extra: Vec<(&str, EntityKind)>,
        setup: &dyn Fn(&mut Drawing),
        spec: Option<cadaddy_walk3d::BuildingSpec>,
    ) -> (PlanLevel, Vec<String>) {
        let mut d = Drawing::new_imperial();
        setup(&mut d);
        let mut push = |d: &mut Drawing, layer: &str, kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = layer.into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| {
            EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0 * 12.0, a.1 * 12.0, 0.0), b: Vec3::new(b.0 * 12.0, b.1 * 12.0, 0.0) })
        };
        // A run from x0 to x1 at y, broken at the gaps.
        let run = |d: &mut Drawing, y: f64, x0: f64, x1: f64, gaps: &[(f64, f64)], push: &mut dyn FnMut(&mut Drawing, &str, EntityKind)| {
            let mut from = x0;
            for &(g0, g1) in gaps {
                push(d, "A-WALL", line((from, y), (g0, y)));
                from = g1;
            }
            push(d, "A-WALL", line((from, y), (x1, y)));
        };
        run(&mut d, 0.0, 0.0, 20.0, south, &mut push);
        run(&mut d, 0.5, 0.5, 19.5, south, &mut push);
        run(&mut d, 10.0, 0.0, 20.0, north, &mut push);
        run(&mut d, 9.5, 0.5, 19.5, north, &mut push);
        for (a, b) in [((20.0, 0.0), (20.0, 10.0)), ((0.0, 10.0), (0.0, 0.0)), ((19.5, 0.5), (19.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))] {
            push(&mut d, "A-WALL", line(a, b));
        }
        for (layer, kind) in extra {
            push(&mut d, layer, kind);
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let mut level = rules.levels[0].clone();
        level.region = region;
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec };
        let mut notes = Vec::new();
        let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
        (pl, notes)
    }

    /// The windows of a planned level: (width in inches, basis).
    fn windows_of(pl: &PlanLevel) -> Vec<(f64, Option<&'static str>)> {
        pl.leaves.iter().filter(|l| l.window).map(|l| ((l.a.dist(l.b) * 10.0).round() / 10.0, l.basis.map(WindowBasis::as_str))).collect()
    }

    /// A block named `name` holding `lines` (feet, from its base at the origin).
    fn block_of(d: &mut Drawing, name: &str, lines: &[((f64, f64), (f64, f64))]) {
        let mut b = cadaddy_doc::Block::new(name);
        for (i, (a, c)) in lines.iter().enumerate() {
            b.entities.push(Entity::new(Handle(900_000 + i as u64), line_ft(*a, *c)));
        }
        d.blocks.insert(name.to_string(), Arc::new(b));
    }

    fn insert_ft(block: &str, at: (f64, f64)) -> EntityKind {
        EntityKind::Insert(cadaddy_doc::Insert {
            block: block.into(),
            insert: Vec3::new(at.0 * 12.0, at.1 * 12.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        })
    }

    #[test]
    fn glazing_drawn_inside_a_symbol_block_in_the_gap_makes_it_a_window() {
        // A print's repeated window symbol arrives as a block (its name says nothing): its two
        // pane lines span the 4' gap between the wall's faces (Q6369; before, a bare gap).
        let panes = [((0.0, 0.2), (4.0, 0.2)), ((0.0, 0.3), (4.0, 0.3))];
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], vec![("A-GLAZ", insert_ft("SYM-7", (8.0, 0.0)))], &|d| block_of(d, "SYM-7", &panes));
        assert_eq!(windows_of(&pl), [(48.0, Some("glazing"))], "{notes:?}");
        // The same block's lines over no gap (a symbol elsewhere) make no window of a bare gap.
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], vec![("A-GLAZ", insert_ft("SYM-7", (2.0, 4.0)))], &|d| block_of(d, "SYM-7", &panes));
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        // Nested one block deep: still the glazing.
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], vec![("A-GLAZ", insert_ft("OUTER", (8.0, 0.0)))], &|d| {
            block_of(d, "SYM-7", &panes);
            let mut outer = cadaddy_doc::Block::new("OUTER");
            outer.entities.push(Entity::new(Handle(910_000), insert_ft("SYM-7", (0.0, 0.0))));
            d.blocks.insert("OUTER".into(), Arc::new(outer));
        });
        assert_eq!(windows_of(&pl).len(), 1, "{notes:?}");
    }

    #[test]
    fn a_pane_line_broken_at_its_mullion_is_glazing_but_a_dashed_line_is_not() {
        // Two panes, the line broken at the mullion in the middle: each piece under 3/4 of the gap.
        let panes = vec![("A-GLAZ", line_ft((8.0, 0.25), (9.9, 0.25))), ("A-GLAZ", line_ft((10.1, 0.25), (12.0, 0.25)))];
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], panes, &|_| {});
        assert_eq!(windows_of(&pl), [(48.0, Some("glazing"))], "{notes:?}");
        // Three panes too.
        let panes = vec![
            ("A-GLAZ", line_ft((8.0, 0.25), (9.25, 0.25))),
            ("A-GLAZ", line_ft((9.4, 0.25), (10.6, 0.25))),
            ("A-GLAZ", line_ft((10.75, 0.25), (12.0, 0.25))),
        ];
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], panes, &|_| {});
        assert_eq!(windows_of(&pl).len(), 1, "{notes:?}");
        // A dashed line across the gap (a header overhead, 6" dashes): no glass.
        let dashes: Vec<(&str, EntityKind)> =
            (0..6).map(|i| ("A-ANNO", line_ft((8.0 + 0.75 * f64::from(i), 0.25), (8.5 + 0.75 * f64::from(i), 0.25)))).collect();
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], dashes, &|_| {});
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        // Pieces on two different lines (one per face's side) don't add up to one pane line.
        let split = vec![("A-GLAZ", line_ft((8.0, 0.15), (9.9, 0.15))), ("A-GLAZ", line_ft((10.1, 0.35), (12.0, 0.35)))];
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], split, &|_| {});
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
    }

    #[test]
    fn a_tag_with_no_width_of_its_own_is_still_its_window() {
        // W7 outside the south wall, which the plan draws through; no schedule, no opening by it.
        // The plan draws the window's jambs across the wall 3' apart: the window is that wide
        // (Q6369; before, no window and the tag reported "no width").
        let jambs =
            vec![("A-ANNO", text_ft((10.0, -1.5), "W7")), ("A-WALL", line_ft((8.5, 0.0), (8.5, 0.5))), ("A-WALL", line_ft((11.5, 0.0), (11.5, 0.5)))];
        let (pl, notes) = plan_room(&[], &[], jambs, &|_| {});
        assert_eq!(windows_of(&pl), [(36.0, Some("tag_jambs"))], "{notes:?}");
        assert_eq!(pl.leaves.iter().find(|l| l.window).and_then(|l| l.mark.clone()).as_deref(), Some("W7"));
        // No jambs drawn: the level's typical window (the north wall's tagged 4' W1).
        let typical = vec![("A-ANNO", text_ft((10.0, -1.5), "W7")), ("A-ANNO", text_ft((10.0, 11.5), "W1"))];
        let (pl, notes) = plan_room(&[], &[(8.0, 12.0)], typical, &|_| {});
        let mut got = windows_of(&pl);
        got.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(got, [(48.0, Some("tag")), (48.0, Some("tag_typical_width"))], "{notes:?}");
        // Neither: no window, and the tag is reported with why.
        let (pl, notes) = plan_room(&[], &[], vec![("A-ANNO", text_ft((10.0, -1.5), "W7"))], &|_| {});
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        assert!(pl.window_tally.no_host.iter().any(|(m, _, why)| m == "W7" && why.contains("no jambs drawn")), "{:?}", pl.window_tally.no_host);
        // The inferred ones say so: not drawn, and why.
        assert!(!WindowBasis::TagJambs.drawn() && !WindowBasis::TagTypicalWidth.drawn());
        assert!(WindowBasis::TagTypicalWidth.why().contains("typical window width"));
    }

    #[test]
    fn a_window_sized_by_its_jambs_stands_between_them_not_at_its_tag() {
        // Jambs 8'4" and 14'4" across the south wall (72"); the tag off-centre at 9'2", 20"
        // outside the wall. The window fills the drawn opening, 100" to 172", and the wall is cut
        // there (Q6450; before, centred on the tag: 74" to 146").
        let (j0, j1) = (100.0 / 12.0, 172.0 / 12.0);
        for tag_x in [110.0 / 12.0, 160.0 / 12.0, 136.0 / 12.0] {
            let jambs = vec![
                ("A-ANNO", text_ft((tag_x, -20.0 / 12.0), "W7")),
                ("A-WALL", line_ft((j0, 0.0), (j0, 0.5))),
                ("A-WALL", line_ft((j1, 0.0), (j1, 0.5))),
            ];
            let (pl, notes) = plan_room(&[], &[], jambs, &|_| {});
            assert_eq!(windows_of(&pl), [(72.0, Some("tag_jambs"))], "tag at {tag_x}: {notes:?}");
            let leaf = pl.leaves.iter().find(|l| l.window).map(|l| (l.a.x.min(l.b.x).round(), l.a.x.max(l.b.x).round()));
            assert_eq!(leaf, Some((100.0, 172.0)), "tag at {tag_x}: {notes:?}");
            // The wall's window cut is the same stretch.
            let cuts: Vec<(f64, f64)> = pl
                .walls
                .iter()
                .flat_map(|w| {
                    let u = (w.b - w.a) * (1.0 / w.a.dist(w.b));
                    w.cuts.iter().filter(|c| c.window).map(move |c| {
                        let (x0, x1) = ((w.a + u * c.s0).x, (w.a + u * c.s1).x);
                        (x0.min(x1).round(), x0.max(x1).round())
                    })
                })
                .collect();
            assert_eq!(cuts, [(100.0, 172.0)], "tag at {tag_x}: {notes:?}");
        }
    }

    /// A window schedule's rows: (mark, width in inches, type).
    fn window_spec(rows: &[(&str, f64, &str)]) -> cadaddy_walk3d::BuildingSpec {
        let mut sp = cadaddy_walk3d::BuildingSpec::default();
        sp.schedule.rows = rows
            .iter()
            .map(|(mark, w, ty)| cadaddy_walk3d::ScheduleRow {
                kind: cadaddy_walk3d::FamilyKind::Window,
                mark: (*mark).into(),
                width_in: Some(*w),
                height_in: Some(48.0),
                sill_ft: None,
                head_ft: None,
                kind_type: Some((*ty).to_string()).filter(|t| !t.is_empty()),
                frame: None,
                fire_rating: None,
                hardware: None,
                qty: None,
            })
            .collect();
        sp
    }

    /// Q6711: glazing drawn in an opening with no tag is the type the set schedules at its width
    /// (that type's sill and head); glazing of no type's width takes the head and sill most of the
    /// types share, never the default 5'-0" opening; a gap under the building's smallest opening
    /// is wall whatever is drawn across it, and a narrow window of no scheduled type stays (a
    /// set's sheets may not list every type). Before, the windows were untyped 2' to 7' ones.
    #[test]
    fn untagged_glazing_takes_the_scheduled_type_of_its_width() {
        let mut sp = cadaddy_walk3d::BuildingSpec::default();
        let row = |mark: &str, w: f64, h: f64, sill: f64| cadaddy_walk3d::ScheduleRow {
            kind: cadaddy_walk3d::FamilyKind::Window,
            mark: mark.into(),
            width_in: Some(w),
            height_in: Some(h),
            sill_ft: Some(sill),
            head_ft: None,
            kind_type: None,
            frame: None,
            fire_rating: None,
            hardware: None,
            qty: None,
        };
        // A door row of a window's mark is another opening's, not the window's type.
        let door = cadaddy_walk3d::ScheduleRow { kind: cadaddy_walk3d::FamilyKind::Door, ..row("W-10", 36.0, 84.0, 0.0) };
        sp.schedule.rows = vec![door, row("W-10", 120.0, 96.0, 0.0), row("W-12", 96.0, 96.0, 0.0), row("W-11", 48.0, 48.0, 3.0)];
        let glass = vec![
            ("A-GLAZ", line_ft((5.0, 0.25), (15.0, 0.25))),
            ("A-GLAZ", line_ft((3.0, 9.75), (9.0, 9.75))),
            ("A-GLAZ", line_ft((12.0, 9.75), (13.25, 9.75))),
        ];
        let (pl, notes) = plan_room_with(&[(5.0, 15.0)], &[(3.0, 9.0), (12.0, 13.25)], glass, &|_| {}, Some(sp));
        let mut got: Vec<(f64, Option<String>, Option<&'static str>, Option<f64>, Option<f64>)> = pl
            .leaves
            .iter()
            .filter(|l| l.window)
            .map(|l| (l.a.dist(l.b).round(), l.mark.clone(), l.basis.map(WindowBasis::as_str), l.head.map(f64::round), l.sill.map(f64::round)))
            .collect();
        got.sort_by(|a, b| b.0.total_cmp(&a.0));
        assert_eq!(
            got,
            [
                (120.0, Some("W-10".into()), Some("glazing_type"), Some(96.0), Some(0.0)),
                (72.0, None, Some("glazing_type_heights"), Some(96.0), Some(0.0)),
            ],
            "{notes:?}"
        );
        // A narrow window of no scheduled type (two feet, under half the narrowest) stays: the
        // set's sheets may not list every type.
        let glass = vec![("A-GLAZ", line_ft((5.0, 0.25), (7.0, 0.25)))];
        let (pl, notes) = plan_room_with(&[(5.0, 7.0)], &[], glass, &|_| {}, Some(window_spec(&[("W-9", 60.0, "")])));
        assert_eq!(windows_of(&pl), [(24.0, Some("glazing_type_heights"))], "{notes:?}");
        assert_eq!(WindowBasis::GlazingType.made(), cadaddy_walk3d::Made::Derived);
        assert!(WindowBasis::GlazingTypeHeights.why().contains("most of the set's window types share"));
        // A set with no window types keeps its glazing as drawn (untyped, the building's default).
        let glass = vec![("A-GLAZ", line_ft((8.0, 9.75), (9.5, 9.75)))];
        let (pl, notes) = plan_room_with(&[], &[(8.0, 9.5)], glass, &|_| {}, None);
        assert_eq!(windows_of(&pl), [(18.0, Some("glazing"))], "{notes:?}");
    }

    /// Q6911: a window drawn in plan as its unit (a service window's frame with its sashes, a 4'
    /// box deeper than the wall, standing proud of both its faces) is the window, not a 4' wall:
    /// before, the box was read as a wall piece and the scheduled window was never built.
    fn unit_box(x0: f64, x1: f64) -> Vec<(&'static str, EntityKind)> {
        vec![
            ("A-WALL", line_ft((x0, -0.1), (x1, -0.1))),
            ("A-WALL", line_ft((x1, -0.1), (x1, 0.6))),
            ("A-WALL", line_ft((x1, 0.6), (x0, 0.6))),
            ("A-WALL", line_ft((x0, 0.6), (x0, -0.1))),
            ("A-GLAZ", line_ft((x0 + 0.1, 0.2), (x1 - 0.1, 0.2))),
            ("A-GLAZ", line_ft((x0 + 0.1, 0.3), (x1 - 0.1, 0.3))),
        ]
    }

    fn unit_spec() -> cadaddy_walk3d::BuildingSpec {
        let mut sp = cadaddy_walk3d::BuildingSpec::default();
        let row = |mark: &str, w: f64| cadaddy_walk3d::ScheduleRow {
            kind: cadaddy_walk3d::FamilyKind::Window,
            mark: mark.into(),
            width_in: Some(w),
            height_in: Some(44.0),
            sill_ft: Some(2.75),
            head_ft: None,
            kind_type: None,
            frame: None,
            fire_rating: None,
            hardware: None,
            qty: None,
        };
        sp.schedule.rows = vec![row("SW-1", 48.0), row("SW-2", 48.0), row("FX-9", 96.0)];
        sp
    }

    /// Q6955: a scheduled storefront type no plan tags anywhere is set in the outside wall run as
    /// long as it is wide (within 1'-0"), with no other opening in it: the nearest run first,
    /// each run once, as many as its quantity. A window type that is no storefront, a tagged
    /// type, a type of no run's length, and a run with an opening get none. Before, none was
    /// built (the type listed short).
    #[test]
    fn an_untagged_scheduled_type_goes_into_the_wall_run_its_width() {
        // (mark, width in, quantity, its frame says storefront).
        let spec = |rows: &[(&str, f64, Option<u32>, bool)]| {
            let mut sp = cadaddy_walk3d::BuildingSpec::default();
            sp.schedule.rows = rows
                .iter()
                .map(|(mark, w, qty, sf)| cadaddy_walk3d::ScheduleRow {
                    kind: cadaddy_walk3d::FamilyKind::Window,
                    mark: (*mark).into(),
                    width_in: Some(*w),
                    height_in: Some(96.0),
                    sill_ft: Some(0.0),
                    head_ft: None,
                    kind_type: None,
                    frame: sf.then(|| "ALUM STOREFRONT".to_string()),
                    fire_rating: None,
                    hardware: None,
                    qty: *qty,
                })
                .collect();
            sp
        };
        // (mark, width ft, along x: a long side's run) of the windows set by width.
        let by_width = |pl: &PlanLevel| -> Vec<(String, f64, bool)> {
            pl.leaves
                .iter()
                .filter(|l| l.window && l.basis == Some(WindowBasis::ScheduleWidth))
                .map(|l| {
                    (l.mark.clone().unwrap_or_default(), (l.a.dist(l.b) / 12.0 * 10.0).round() / 10.0, (l.b.x - l.a.x).abs() > (l.b.y - l.a.y).abs())
                })
                .collect()
        };
        // The room's long sides are 19'-0" runs between the short walls' faces, its short sides
        // 9'-0". A 19'-0" storefront: one long side (its quantity is one); an 8'-6" storefront:
        // one short side; an 8'-0" window (no storefront by its frame, mark or width): none, a
        // window no tag was read for is never set by its width.
        let rows = [("SF-1", 228.0, None, true), ("SF-2", 102.0, None, true), ("W-7", 96.0, None, false)];
        let (pl, notes) = plan_room_with(&[], &[], Vec::new(), &|_| {}, Some(spec(&rows)));
        let got = by_width(&pl);
        assert_eq!(got.len(), 2, "{got:?} {notes:?}");
        assert!(got.iter().any(|(m, w, long)| m == "SF-1" && (*w - 19.0).abs() < 0.05 && *long), "{got:?}");
        assert!(got.iter().any(|(m, w, long)| m == "SF-2" && (*w - 8.5).abs() < 0.05 && !*long), "{got:?}");
        assert!(notes.iter().any(|n| n.contains("scheduled storefront types no plan tags")), "{notes:?}");
        assert_eq!(WindowBasis::ScheduleWidth.made(), cadaddy_walk3d::Made::Inferred);
        assert!(WindowBasis::ScheduleWidth.why().contains("not tagged on plan"));
        // Each a storefront assembly (wider than 8').
        assert!(pl.leaves.iter().filter(|l| l.basis == Some(WindowBasis::ScheduleWidth)).all(|l| l.storefront.is_some()));
        // Wider than 8'-0" it is a storefront by its width alone: set.
        let (pl, _) = plan_room_with(&[], &[], Vec::new(), &|_| {}, Some(spec(&[("W-8", 104.0, None, false)])));
        assert_eq!(by_width(&pl).len(), 1, "{:?}", by_width(&pl));
        // Two of it: both long sides.
        let (pl, _) = plan_room_with(&[], &[], Vec::new(), &|_| {}, Some(spec(&[("SF-1", 228.0, Some(2), true)])));
        assert_eq!(by_width(&pl).iter().filter(|(_, _, long)| *long).count(), 2, "{:?}", by_width(&pl));
        // An opening in the south side: that side is no run of its length (only the north).
        let (pl, notes) = plan_room_with(&[(8.0, 11.0)], &[], Vec::new(), &|_| {}, Some(spec(&[("SF-1", 228.0, Some(2), true)])));
        let got = by_width(&pl);
        assert_eq!(got.len(), 1, "{got:?} {notes:?}");
        assert!(pl.leaves.iter().any(|l| l.basis == Some(WindowBasis::ScheduleWidth) && l.a.y.min(l.b.y) > 60.0), "the north side");
        // Tagged on a plan (anywhere): its tags place it, not its width.
        let mut sp = spec(&[("SF-1", 228.0, None, true)]);
        sp.schedule.tags.push(cadaddy_walk3d::OpeningTag { mark: "SF-1".into(), at: [5000.0, 5000.0], ..Default::default() });
        let (pl, _) = plan_room_with(&[], &[], Vec::new(), &|_| {}, Some(sp));
        assert!(by_width(&pl).is_empty());
        // No run within 1'-0" of a 5'-0" storefront, nor of a 22'-0" one: none.
        let (pl, _) = plan_room_with(&[], &[], Vec::new(), &|_| {}, Some(spec(&[("SF-5", 60.0, None, true), ("SF-6", 264.0, None, true)])));
        assert!(by_width(&pl).is_empty(), "{:?}", by_width(&pl));
    }

    #[test]
    fn a_window_unit_drawn_proud_of_its_wall_is_the_window() {
        // The wall on one side stops 6" short of the unit (a post between): no frame across a gap.
        let (pl, notes) = plan_room_with(&[(4.5, 9.0)], &[], unit_box(5.0, 9.0), &|_| {}, Some(unit_spec()));
        assert_eq!(windows_of(&pl), [(48.0, Some("glazing_type"))], "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("1 window units drawn in plan")), "{notes:?}");
        // No wall where the unit is drawn.
        assert!(!pl.walls.iter().any(|w| w.a.y.max(w.b.y) < 6.0 && (61.0..107.0).contains(&w.a.mid(w.b).x)), "{:?}", wall_lines(&pl));
        // The schedule's types short of it: the 4' types share the one window, the 8' one has none.
        let short = window_types_short(Some(&unit_spec()), &[(0, pl)]);
        assert_eq!(short, [("SW-2".to_string(), 0, 1), ("FX-9".to_string(), 0, 1)]);
        // With no scheduled type of its width, or hatched (a wall's poché, not sashes), the box is
        // a wall as before.
        let mut sp = unit_spec();
        sp.schedule.rows.retain(|r| r.mark == "FX-9");
        let (pl, notes) = plan_room_with(&[(4.5, 9.0)], &[], unit_box(5.0, 9.0), &|_| {}, Some(sp));
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        let mut hatched = unit_box(5.0, 9.0);
        hatched.extend((0..6).map(|i| ("A-WALL", line_ft((5.2 + 0.6 * f64::from(i), -0.05), (5.6 + 0.6 * f64::from(i), 0.55)))));
        let (pl, notes) = plan_room_with(&[(4.5, 9.0)], &[], hatched, &|_| {}, Some(unit_spec()));
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        // A box flush with the wall's outside face is the wall's opening drawn shut, not a unit
        // standing proud of it (a guest room's window opening outline): no unit read.
        let mut flush = unit_box(5.0, 9.0);
        flush.retain(|(_, e)| !matches!(e, EntityKind::Line(l) if (l.a.y + 1.2).abs() < 1e-6 || (l.b.y + 1.2).abs() < 1e-6));
        flush.extend([
            ("A-WALL", line_ft((5.0, 0.0), (9.0, 0.0))),
            ("A-WALL", line_ft((5.0, 0.0), (5.0, 0.6))),
            ("A-WALL", line_ft((9.0, 0.0), (9.0, 0.6))),
            // A liner line inside the wall: a thinner reading of it the box does stand proud of.
            ("A-WALL", line_ft((0.5, 0.1), (4.5, 0.1))),
            ("A-WALL", line_ft((9.0, 0.1), (19.5, 0.1))),
        ]);
        let (_, notes) = plan_room_with(&[(4.5, 9.0)], &[], flush, &|_| {}, Some(unit_spec()));
        assert!(!notes.iter().any(|n| n.contains("window units drawn in plan")), "{notes:?}");
    }

    /// Q6911: a window unit at a corner with the short wall beyond it not read (no gap round it):
    /// its wall is built in line with the wall it stands proud of, on to the crossing wall, and
    /// the unit's window cut in it where drawn.
    #[test]
    fn a_window_unit_with_no_gap_round_it_gets_its_wall_and_window() {
        let (pl, notes) = plan_room_with(&[(15.5, 19.5)], &[], unit_box(15.5, 19.5), &|_| {}, Some(unit_spec()));
        assert_eq!(windows_of(&pl), [(48.0, Some("glazing_type"))], "{notes:?}");
        let w = pl.leaves.iter().find(|l| l.window).map(|l| (l.a.x.min(l.b.x).round(), l.a.x.max(l.b.x).round()));
        assert_eq!(w, Some((186.0, 234.0)), "{notes:?}");
        assert!(
            pl.walls.iter().any(|w| w.basis == Some(UNIT_WALL_WHY) && w.a.x.max(w.b.x) >= 234.0 && w.cuts.len() == 1),
            "{:?} {notes:?}",
            wall_lines(&pl)
        );
    }

    /// Q6911: a wall stretch between two walls in line that don't share one centreline (a
    /// thicker reading on one side) is wall: the faces of the stretch inside the thicker wall's
    /// depth are no glazing. Before, the faces were measured against the two walls' averaged
    /// centreline, a face read as glazing and the stretch built as an 8' window.
    #[test]
    fn a_wall_between_offset_walls_is_no_window() {
        let lines = vec![
            ("A-WALL", line_ft((4.0, 0.0), (12.0, 0.0))),
            ("A-WALL", line_ft((4.0, 0.5), (12.0, 0.5))),
            ("A-WALL", line_ft((12.0, -0.25), (16.0, -0.25))),
            ("A-WALL", line_ft((12.0, 0.5), (16.0, 0.5))),
            ("A-WALL", line_ft((12.0, -0.25), (12.0, 0.0))),
            ("A-WALL", line_ft((16.0, -0.25), (16.0, 0.5))),
        ];
        let (pl, notes) = plan_room_with(&[(4.0, 16.0)], &[], lines, &|_| {}, Some(unit_spec()));
        assert!(windows_of(&pl).is_empty(), "{notes:?} {:?}", wall_lines(&pl));
        assert_eq!(common_depth((0.0, 6.0), (-1.5, 9.0)), Some((6.0, 0.0)));
        assert_eq!(common_depth((0.0, 6.0), (10.0, 6.0)), None);
    }

    /// Q6911: windows typed by their width alone spread over the types scheduled at that width,
    /// each built once before any repeats (two service windows and a fixed one, all 4' wide).
    #[test]
    fn windows_typed_by_width_spread_over_the_types_of_that_width() {
        let types = vec![("FX-9".to_string(), 96.0), ("1".to_string(), 48.0), ("2".to_string(), 48.0), ("5".to_string(), 48.5)];
        let mut built: Vec<String> = Vec::new();
        for _ in 0..4 {
            let n = |m: &str| built.iter().filter(|b| *b == m).count();
            let m = type_of_width_spread(&types, 48.0, 1.0, &n);
            built.extend(m);
        }
        assert_eq!(built, ["1", "2", "5", "1"]);
        assert_eq!(type_of_width_spread(&types, 95.0, 1.0, &|_| 0).as_deref(), Some("FX-9"));
        assert_eq!(type_of_width_spread(&types, 70.0, 1.0, &|_| 0), None);
    }

    /// Q6930: the level's plan is read off one sheet (a dimension plan), its window tags printed on
    /// another of its plans (the reference floor plan): each tag is put onto the plan through the
    /// two sheets' registrations and types the window drawn by it (two 4' types, each tag printed
    /// by another opening than the width spread gives it), never by width. The plan draws its
    /// window marks in diamonds: a keynote's circled number printed nearer an opening is no tag,
    /// nor are numbers in no symbol the plan draws window marks in.
    /// Before, the tags never reached the plan and the openings were typed in schedule order.
    #[test]
    fn window_tags_printed_on_another_plan_of_the_level_type_its_openings() {
        let mut sp = window_spec(&[("1", 48.0, ""), ("2", 48.0, "")]);
        // The plan sheet P-2 put onto the reference P-1 1000" to its right.
        sp.sheets = vec![
            serde_json::from_value(json!({
                "number": "P-1", "level": "L1", "discipline": "A", "rect": [800.0, -200.0, 1_500.0, 300.0],
                "registration": {"reference": "P-1", "method": "reference", "a": 1.0, "b": 0.0, "tx": 0.0, "ty": 0.0, "matched": 0},
            }))
            .unwrap(),
            serde_json::from_value(json!({
                "number": "P-2", "level": "L1", "discipline": "A", "rect": [-200.0, -200.0, 500.0, 300.0],
                "registration": {"reference": "P-1", "method": "tags", "a": 1.0, "b": 0.0, "tx": 1_000.0, "ty": 0.0, "matched": 4},
            }))
            .unwrap(),
        ];
        let mark = |mark: &str, at: [f64; 2]| cadaddy_walk3d::OpeningTag { mark: mark.into(), at, ..Default::default() };
        // On P-1: "1" by the west opening and "2" by the east one, each in a diamond; a keynote's
        // circled 1 (with its 7) nearer the east opening.
        let (west, east) = (1_072.0, 1_168.0);
        sp.schedule.tags = vec![mark("1", [west, -24.0]), mark("2", [east, -24.0]), mark("1", [east - 4.0, -10.0])];
        let diamond = |c: (f64, f64)| {
            let v = |x: f64, y: f64| cadaddy_geom::PolyVertex { p: Vec2::new(c.0 + x, c.1 + y), ..Default::default() };
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: vec![v(6.0, 0.0), v(0.0, 6.0), v(-6.0, 0.0), v(0.0, -6.0)],
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let circle = |c: (f64, f64)| EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::new(c.0, c.1, 0.0), radius: 5.0 });
        // Lettering 4" high: its middle 1.4" right of and 2" over its insertion.
        let text_in = |at: (f64, f64), value: &str| text_ft(((at.0 - 1.4) / 12.0, (at.1 - 2.0) / 12.0), value);
        let mut ents = vec![
            ("A-ANNO", diamond((west, -24.0))),
            ("A-ANNO", text_in((west, -24.0), "1")),
            ("A-ANNO", diamond((east, -24.0))),
            ("A-ANNO", text_in((east, -24.0), "2")),
            ("A-ANNO", circle((east - 4.0, -10.0))),
            ("A-ANNO", text_in((east - 4.0, -10.0), "1")),
            ("A-ANNO", circle((east + 8.0, -10.0))),
            ("A-ANNO", text_in((east + 8.0, -10.0), "7")),
        ];
        // The openings drawn on P-2, glazed: 4'-8' and 12'-16' of the south wall.
        for (g0, g1) in [(4.0, 8.0), (12.0, 16.0)] {
            ents.push(("A-GLAZ", line_ft((g0, 0.2), (g1, 0.2))));
            ents.push(("A-GLAZ", line_ft((g0, 0.3), (g1, 0.3))));
        }
        let region = Some([-60.0, -60.0, 300.0, 180.0]);
        let (pl, notes) = plan_room_in(region, &[(4.0, 8.0), (12.0, 16.0)], &[], ents.clone(), &|_| {}, Some(sp.clone()));
        let got = window_spans_x(&pl);
        assert_eq!(got, [(48.0, 96.0, Some("1".into()), Some("tag")), (144.0, 192.0, Some("2".into()), Some("tag"))], "{notes:?}");
        // Another discipline's plan prints the same numbers (its keynotes): they type nothing.
        let mut other = sp.clone();
        if let Some(l) = other.sheets.first_mut() {
            l.discipline = Some("E".into());
        }
        let (pl, notes) = plan_room_in(region, &[(4.0, 8.0), (12.0, 16.0)], &[], ents.clone(), &|_| {}, Some(other));
        assert_eq!(window_spans_x(&pl).iter().map(|w| w.3).collect::<Vec<_>>(), [Some("glazing_type"); 2], "{notes:?}");
        // Its marks in no symbol it draws window marks in (a finish plan's codes): no tags either.
        let bare: Vec<(&str, EntityKind)> = ents.into_iter().filter(|(_, e)| matches!(e, EntityKind::Text(_) | EntityKind::Line(_))).collect();
        let (pl, notes) = plan_room_in(region, &[(4.0, 8.0), (12.0, 16.0)], &[], bare, &|_| {}, Some(sp));
        assert_eq!(window_spans_x(&pl).iter().map(|w| w.3).collect::<Vec<_>>(), [Some("glazing_type"); 2], "{notes:?}");
    }

    /// Q6955: a build before the sheets are registered registers them by their numbers itself;
    /// a window tag printed only on another plan of the level (registered onto the plan's own
    /// sheet, the reference) then only types what the plan draws by it (Q6930), so a type whose
    /// every tag is there got no window, though the build after the registration is stored
    /// builds it. The level is planned once more with those tags as the plan's own: the window
    /// at its tag on the outside wall. Before, none was built (the type listed short until a
    /// rebuild after the job's tag identity).
    #[test]
    fn window_tags_on_a_sheet_the_build_registers_itself_build_their_windows() {
        let mut sp = window_spec(&[("W2", 48.0, "")]);
        sp.sheets = vec![
            serde_json::from_value(json!({"number": "P-1", "level": "L1", "discipline": "A", "rect": [-100.0, -100.0, 400.0, 250.0]})).unwrap(),
            serde_json::from_value(json!({"number": "P-2", "level": "L1", "discipline": "A", "rect": [900.0, -100.0, 1_400.0, 250.0]})).unwrap(),
        ];
        // W2 printed on P-2 only, by the south wall's outside at 10' (no opening drawn there).
        sp.schedule.tags = vec![cadaddy_walk3d::OpeningTag { mark: "W2".into(), at: [1_120.0, -20.0], ..Default::default() }];
        // The room numbers both sheets print (P-2's 1000" to the right): the registration's.
        let mut ents: Vec<(&str, EntityKind)> = Vec::new();
        for (x, y, n) in [(3.0, 3.0, "101"), (16.0, 3.0, "102"), (3.0, 7.0, "103"), (16.0, 7.0, "104")] {
            ents.push(("A-ANNO", text_ft((x, y), n)));
            if n != "104" {
                ents.push(("A-ANNO", text_ft((x + 1_000.0 / 12.0, y), n)));
            }
        }
        let region = Some([-60.0, -60.0, 300.0, 180.0]);
        let (pl, notes) = plan_room_in(region, &[], &[], ents, &|_| {}, Some(sp));
        assert_eq!(window_spans_x(&pl), [(96.0, 144.0, Some("W2".into()), Some("tag_on_wall"))], "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("W2") && n.contains("planned again")), "{notes:?}");
    }

    /// Q6711: a storefront type with no sill stands on the floor and is its height tall (its head
    /// is not its height over the building's default sill); a window type with no sill sits on
    /// that default.
    #[test]
    fn a_storefront_type_is_its_height_tall_from_the_floor() {
        let mut sp = cadaddy_walk3d::BuildingSpec::default();
        let row = |mark: &str, h: f64, frame: Option<&str>| cadaddy_walk3d::ScheduleRow {
            kind: cadaddy_walk3d::FamilyKind::Window,
            mark: mark.into(),
            width_in: Some(120.0),
            height_in: Some(h),
            sill_ft: None,
            head_ft: None,
            kind_type: None,
            frame: frame.map(String::from),
            fire_rating: None,
            hardware: None,
            qty: None,
        };
        sp.schedule.rows = vec![row("01", 124.0, Some("STOREFRONT")), row("02", 48.0, None)];
        let sill = sp.openings.window_sill_ft * 12.0;
        assert_eq!(window_heights(Some(&sp), "01", 12.0), (Some(124.0), Some(0.0)));
        assert_eq!(window_heights(Some(&sp), "02", 12.0), (Some(sill + 48.0), None));
    }

    /// The windows' stretches along x (inches, rounded) with their marks and bases, left to right.
    fn window_spans_x(pl: &PlanLevel) -> Vec<(f64, f64, Option<String>, Option<&'static str>)> {
        let mut out: Vec<_> = pl
            .leaves
            .iter()
            .filter(|l| l.window)
            .map(|l| (l.a.x.min(l.b.x).round(), l.a.x.max(l.b.x).round(), l.mark.clone(), l.basis.map(WindowBasis::as_str)))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// The walls' window cuts along x (inches, rounded), left to right.
    fn window_cuts_x(pl: &PlanLevel) -> Vec<(f64, f64)> {
        let mut cuts: Vec<(f64, f64)> = pl
            .walls
            .iter()
            .flat_map(|w| {
                let u = (w.b - w.a) * (1.0 / w.a.dist(w.b));
                w.cuts.iter().filter(|c| c.window).map(move |c| {
                    let (x0, x1) = ((w.a + u * c.s0).x, (w.a + u * c.s1).x);
                    (x0.min(x1).round(), x0.max(x1).round())
                })
            })
            .collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        cuts
    }

    /// Q6730: a scheduled window (its width the schedule's) stands in the opening the plan draws
    /// for it (jambs across a wall drawn through), centred on it, wherever its tag is printed by
    /// it: inside the opening off-centre, or two feet past either jamb (over the solid wall).
    /// Before, it was centred at the tag's foot (74" to 146" for a tag at 110").
    #[test]
    fn a_scheduled_window_stands_in_its_drawn_opening_not_at_its_tag() {
        let (j0, j1) = (100.0 / 12.0, 172.0 / 12.0);
        for tag_x in [110.0, 160.0, 136.0, 196.0, 76.0] {
            let jambs = vec![
                ("A-ANNO", text_ft((tag_x / 12.0, -20.0 / 12.0), "W7")),
                ("A-WALL", line_ft((j0, 0.0), (j0, 0.5))),
                ("A-WALL", line_ft((j1, 0.0), (j1, 0.5))),
            ];
            let (pl, notes) = plan_room_with(&[], &[], jambs, &|_| {}, Some(window_spec(&[("W7", 72.0, "")])));
            assert_eq!(window_spans_x(&pl), [(100.0, 172.0, Some("W7".into()), Some("tag_opening"))], "tag at {tag_x}: {notes:?}");
            assert_eq!(window_cuts_x(&pl), [(100.0, 172.0)], "tag at {tag_x}: {notes:?}");
        }
        // A window narrower than its drawn opening stands in its middle; one wider than any
        // opening near its tag is still cut at its tag (no opening of its own drawn).
        let jambs = vec![
            ("A-ANNO", text_ft((190.0 / 12.0, -20.0 / 12.0), "W7")),
            ("A-WALL", line_ft((j0, 0.0), (j0, 0.5))),
            ("A-WALL", line_ft((j1, 0.0), (j1, 0.5))),
        ];
        let (pl, notes) = plan_room_with(&[], &[], jambs.clone(), &|_| {}, Some(window_spec(&[("W7", 60.0, "")])));
        assert_eq!(window_spans_x(&pl), [(106.0, 166.0, Some("W7".into()), Some("tag_opening"))], "{notes:?}");
        let (pl, notes) = plan_room_with(&[], &[], jambs, &|_| {}, Some(window_spec(&[("W7", 96.0, "")])));
        assert_eq!(window_spans_x(&pl), [(142.0, 238.0, Some("W7".into()), Some("tag_on_wall"))], "{notes:?}");
        assert!(WindowBasis::TagOpening.drawn() && !WindowBasis::TagOnWall.drawn());
    }

    /// Q6730: a facade of repeated windows whose tags are all printed the same way off to one
    /// side (over the pier beside each window): each window in its own drawn opening, never in a
    /// pier, even a pier as wide as the window.
    #[test]
    fn repeated_windows_tagged_beside_them_each_take_their_own_opening() {
        // 36" windows at 12"–48" and 84"–120", a 36" pier between; 30" windows at 150"–180"
        // and 204"–234" (a 24" pier). Each tag 26" right of its window's middle, over the pier
        // beside it (the last one's left of it: the wall ends to its right).
        let jamb = |x: f64| ("A-WALL", line_ft((x / 12.0, 0.0), (x / 12.0, 0.5)));
        let mut ents: Vec<(&str, EntityKind)> = [12.0, 48.0, 84.0, 120.0, 150.0, 180.0, 204.0, 234.0].into_iter().map(jamb).collect();
        for (x, mark) in [(56.0, "W1"), (128.0, "W1"), (191.0, "W2"), (193.0, "W2")] {
            ents.push(("A-ANNO", text_ft((x / 12.0, -20.0 / 12.0), mark)));
        }
        let (pl, notes) = plan_room_with(&[], &[], ents, &|_| {}, Some(window_spec(&[("W1", 36.0, ""), ("W2", 30.0, "")])));
        let got: Vec<(f64, f64, Option<String>)> = window_spans_x(&pl).into_iter().map(|(a, b, m, _)| (a, b, m)).collect();
        let want = [(12.0, 48.0, "W1"), (84.0, 120.0, "W1"), (150.0, 180.0, "W2"), (204.0, 234.0, "W2")];
        assert_eq!(got, want.map(|(a, b, m)| (a, b, Some(m.to_string()))), "{notes:?}");
        assert_eq!(window_cuts_x(&pl), want.map(|(a, b, _)| (a, b)), "{notes:?}");
    }

    /// Q6730: an opening the plan draws (jambs across an outside wall drawn through) with no tag of
    /// its own, the width of the tagged windows on the same facade, is that window (inferred, a
    /// typical window); an untagged opening of a width no window on its facade has stays wall, and
    /// so does one on another facade.
    #[test]
    fn an_untagged_drawn_opening_takes_the_type_of_the_same_windows_on_its_facade() {
        let jamb = |x: f64, y: f64| ("A-WALL", line_ft((x / 12.0, y), (x / 12.0, y + 0.5)));
        // South: W1 tagged at 40"–76", untagged 136"–172" (the same width) and 190"–230" (40", no
        // window of its width on the facade).
        // North: untagged 40"–76" (no tagged window on that facade).
        let mut ents: Vec<(&str, EntityKind)> =
            vec![jamb(40.0, 0.0), jamb(76.0, 0.0), jamb(136.0, 0.0), jamb(172.0, 0.0), jamb(190.0, 0.0), jamb(230.0, 0.0)];
        ents.extend([jamb(40.0, 9.5), jamb(76.0, 9.5)]);
        ents.push(("A-ANNO", text_ft((58.0 / 12.0, -20.0 / 12.0), "W1")));
        let (pl, notes) = plan_room_with(&[], &[], ents, &|_| {}, Some(window_spec(&[("W1", 36.0, "")])));
        let got = window_spans_x(&pl);
        assert_eq!(got, [(40.0, 76.0, Some("W1".into()), Some("tag_opening")), (136.0, 172.0, Some("W1".into()), Some("typical"))], "{notes:?}");
        assert!(pl.leaves.iter().filter(|l| l.window).all(|l| l.a.y.abs() < 6.0), "both on the south facade");
        assert!(notes.iter().any(|n| n.contains("untagged openings")), "{notes:?}");
    }

    /// Q6730: a window tag printed on an enlarged plan (another sheet registered onto the level's
    /// plan) is put onto the plan, and its window is built in the opening drawn for it, an inside
    /// wall's too; a tag on another level's region is not the level's.
    #[test]
    fn an_enlarged_plan_window_tag_builds_its_window_in_the_floor_plan_wall() {
        // A 5" partition across the room at x 10' with jambs 40"–76" drawn across it.
        let part = |x: f64| ("A-WALL", line_ft((x / 12.0, 0.5), (x / 12.0, 9.5)));
        let across = |y: f64| ("A-WALL", line_ft((117.5 / 12.0, y / 12.0), (122.5 / 12.0, y / 12.0)));
        let ents = vec![part(117.5), part(122.5), across(40.0), across(76.0)];
        let mut sp = window_spec(&[("W4", 36.0, "")]);
        let tag = |at: [f64; 2], level: Option<&str>| cadaddy_walk3d::OpeningTag {
            mark: "W4".into(),
            at,
            level: level.map(str::to_string),
            ..Default::default()
        };
        // The enlarged sheet at twice the plan's scale, its tag at (5280, 116) landing at
        // (130, 58) on the plan; another level's tag.
        sp.schedule.tags = vec![tag([5_280.0, 116.0], None), tag([130.0, 58.0], Some("L2"))];
        sp.sheets = vec![
            serde_json::from_value(json!({
                "number": "X-5", "level": "L1", "rect": [5_000.0, 0.0, 6_000.0, 1_000.0],
                "registration": {"reference": "X-1", "method": "tags", "a": 0.5, "b": 0.0, "tx": -2_510.0, "ty": 0.0, "matched": 6},
            }))
            .unwrap(),
        ];
        let (pl, notes) = plan_room_with(&[], &[], ents, &|_| {}, Some(sp));
        let got: Vec<(f64, f64, f64, Option<String>)> = pl
            .leaves
            .iter()
            .filter(|l| l.window)
            .map(|l| (l.a.x.round(), l.a.y.min(l.b.y).round(), l.a.y.max(l.b.y).round(), l.mark.clone()))
            .collect();
        assert_eq!(got, [(120.0, 40.0, 76.0, Some("W4".into()))], "{notes:?} {:?}", wall_lines(&pl));
        assert_eq!(pl.window_tally.tagged.get("W4"), Some(&1), "the other tag is another level's");
    }

    /// Q6931: a window's mark printed on a finish plan registered onto the level (a wall finish
    /// `W-1` beside its finish schedule) is that plan's code, never the window's tag: the same
    /// tag on an enlarged plan is put onto the plan and builds its window; on the finish plan it
    /// tags nothing.
    #[test]
    fn a_window_mark_on_a_finish_plan_tags_no_window() {
        let part = |x: f64| ("A-WALL", line_ft((x / 12.0, 0.5), (x / 12.0, 9.5)));
        let across = |y: f64| ("A-WALL", line_ft((117.5 / 12.0, y / 12.0), (122.5 / 12.0, y / 12.0)));
        let ents = vec![part(117.5), part(122.5), across(40.0), across(76.0)];
        let tagged_on = |title: &str| {
            let mut sp = window_spec(&[("W4", 36.0, "")]);
            sp.schedule.tags = vec![cadaddy_walk3d::OpeningTag { mark: "W4".into(), at: [5_280.0, 116.0], ..Default::default() }];
            sp.sheets = vec![
                serde_json::from_value(json!({
                    "number": "X-5", "title": title, "level": "L1", "rect": [5_000.0, 0.0, 6_000.0, 1_000.0],
                    "registration": {"reference": "X-1", "method": "tags", "a": 0.5, "b": 0.0, "tx": -2_510.0, "ty": 0.0, "matched": 6},
                }))
                .unwrap(),
            ];
            let (pl, notes) = plan_room_with(&[], &[], ents.clone(), &|_| {}, Some(sp));
            (pl.window_tally.tagged.get("W4").copied(), pl.leaves.iter().filter(|l| l.window).count(), notes)
        };
        let (tagged, windows, notes) = tagged_on("ENLARGED PLAN");
        assert_eq!((tagged, windows), (Some(1), 1), "{notes:?}");
        let (tagged, windows, notes) = tagged_on("FLOOR FINISH PLAN");
        assert_eq!((tagged, windows), (None, 0), "{notes:?}");
    }

    /// Q6730: a storefront the plan tags (its schedule row's type says storefront) between jambs
    /// drawn across the wall is built there, at the floor, its tag printed well off-centre.
    #[test]
    fn a_tagged_storefront_is_built_in_its_drawn_opening() {
        let (j0, j1) = (60.0, 184.0);
        let ents = vec![
            ("A-ANNO", text_ft((200.0 / 12.0, -24.0 / 12.0), "SF2")),
            ("A-WALL", line_ft((j0 / 12.0, 0.0), (j0 / 12.0, 0.5))),
            ("A-WALL", line_ft((j1 / 12.0, 0.0), (j1 / 12.0, 0.5))),
        ];
        let (pl, notes) = plan_room_with(&[], &[], ents, &|_| {}, Some(window_spec(&[("SF2", 124.0, "ALUMINUM STOREFRONT")])));
        assert_eq!(window_spans_x(&pl), [(60.0, 184.0, Some("SF2".into()), Some("tag_opening"))], "{notes:?}");
        assert_eq!(pl.window_tally.storefront, 1);
        assert_eq!(pl.leaves.iter().find(|l| l.window).and_then(|l| l.sill), Some(0.0), "a storefront's sill at the floor");
    }

    /// Q6910 rule 4: a schedule's one-letter mark read on a plan is a window tag only in a tag's
    /// outline (a circle, a closed outline, or lines shutting it in); a letter standing alone (a
    /// reading off a hatch or a word) is none. Before, every lone `J` typed a window.
    #[test]
    fn a_one_letter_mark_is_a_window_tag_only_in_a_tag_outline() {
        let sp = window_spec(&[("J", 48.0, ""), ("K", 48.0, ""), ("W5", 36.0, "")]);
        let square = |x: f64, y: f64, r: f64| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: [(x - r, y - r), (x + r, y - r), (x + r, y + r), (x - r, y + r)]
                    .iter()
                    .map(|(a, b)| cadaddy_geom::PolyVertex { p: Vec2::new(*a, *b), ..Default::default() })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let kinds = vec![
            // Alone: no tag.
            text_ft((10.0, 10.0), "J"),
            // In a circle round its lettering.
            text_ft((30.0, 10.0), "J"),
            EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::new(30.0 * 12.0 + 1.4, 10.0 * 12.0 + 2.0, 0.0), radius: 5.0 }),
            // In a closed outline.
            text_ft((40.0, 10.0), "K"),
            square(40.0 * 12.0 + 1.4, 10.0 * 12.0 + 2.0, 5.0),
            // A circle far too big for a tag (a column, a round table) is no tag's.
            text_ft((60.0, 10.0), "K"),
            EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::new(60.0 * 12.0 + 1.4, 10.0 * 12.0 + 2.0, 0.0), radius: 40.0 }),
            // A window mark by its prefix needs no outline.
            text_ft((50.0, 10.0), "W5"),
        ];
        let ents: Vec<Arc<Entity>> = kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Arc::new(Entity { handle: cadaddy_doc::Handle(i as u64 + 1), common: Default::default(), kind }))
            .collect();
        let refs: Vec<&Arc<Entity>> = ents.iter().collect();
        let mut got: Vec<(i64, String)> =
            window_marks_drawn(&Drawing::default(), Some(&sp), &refs).into_iter().map(|(p, m)| ((p.x / 12.0).round() as i64, m)).collect();
        got.sort();
        assert_eq!(got, [(30, "J".to_string()), (40, "K".to_string()), (50, "W5".to_string())]);
    }

    /// Q6910 rule 4: when the window schedule draws its marks in a symbol (a hexagon), a plan's
    /// tag of a schedule mark is a window's only in that symbol: the same letter in a wall
    /// type's diamond is none. A mark with a window prefix needs no symbol.
    #[test]
    fn a_schedule_mark_is_a_window_tag_only_in_the_sets_window_tag_symbol() {
        let mut sp = window_spec(&[("B", 120.0, ""), ("W5", 36.0, "")]);
        sp.schedule.window_tag = Some("sides:6".into());
        let polygon = |x: f64, y: f64, r: f64, n: usize| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: (0..=n)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / n as f64;
                        cadaddy_geom::PolyVertex { p: Vec2::new(x + r * a.cos(), y + r * a.sin()), ..Default::default() }
                    })
                    .collect(),
                closed: false,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let (c, d) = (|x: f64| x * 12.0 + 1.4, 10.0 * 12.0 + 2.0);
        let kinds = vec![
            // In a hexagon (drawn as an outline that comes back to its start): the window's tag.
            text_ft((10.0, 10.0), "B"),
            polygon(c(10.0), d, 5.0, 6),
            // In a diamond: a wall type's tag.
            text_ft((30.0, 10.0), "B"),
            polygon(c(30.0), d, 5.0, 4),
            // A window mark by its prefix, in no outline.
            text_ft((50.0, 10.0), "W5"),
        ];
        let ents: Vec<Arc<Entity>> = kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Arc::new(Entity { handle: cadaddy_doc::Handle(i as u64 + 1), common: Default::default(), kind }))
            .collect();
        let refs: Vec<&Arc<Entity>> = ents.iter().collect();
        let mut got: Vec<(i64, String)> =
            window_marks_drawn(&Drawing::default(), Some(&sp), &refs).into_iter().map(|(p, m)| ((p.x / 12.0).round() as i64, m)).collect();
        got.sort();
        assert_eq!(got, [(10, "B".to_string()), (50, "W5".to_string())]);
        // No symbol known: both B tags are tags.
        sp.schedule.window_tag = None;
        assert_eq!(window_marks_drawn(&Drawing::default(), Some(&sp), &refs).len(), 3);
    }

    fn line_ft(a: (f64, f64), b: (f64, f64)) -> EntityKind {
        EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0 * 12.0, a.1 * 12.0, 0.0), b: Vec3::new(b.0 * 12.0, b.1 * 12.0, 0.0) })
    }

    fn text_ft(at: (f64, f64), value: &str) -> EntityKind {
        EntityKind::Text(cadaddy_doc::Text {
            insert: Vec3::new(at.0 * 12.0, at.1 * 12.0, 0.0),
            align_pt: None,
            height: 4.0,
            value: value.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: Default::default(),
            valign: Default::default(),
        })
    }

    #[test]
    fn a_bare_gap_in_an_outside_wall_is_no_window() {
        // The south wall broken 8'–12' with nothing drawn in the gap: an opening, not a window
        // (before Q6293 every such gap became one).
        let (windows, notes) = room_with_gaps(&[(8.0, 12.0)], &[], Vec::new());
        assert_eq!(windows, 0, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("1 gaps in outside walls with no door or window drawn")), "{notes:?}");
        // Gaps in both outside walls, still nothing drawn in them: each an open hole listed for
        // review, where it is and how wide (Q6435; before, only a count in the notes).
        let (pl, notes) = plan_room(&[(3.0, 7.0), (12.0, 15.0)], &[(8.0, 12.0)], Vec::new(), &|_| {});
        assert!(windows_of(&pl).is_empty(), "{notes:?}");
        let mut holes: Vec<f64> = pl.window_tally.open_holes.iter().map(|(a, b)| (a.dist(*b) / 12.0 * 10.0).round() / 10.0).collect();
        holes.sort_by(f64::total_cmp);
        assert_eq!(holes, [3.0, 4.0, 4.0], "{notes:?}");
        let row = pl.window_tally.to_json("L1");
        assert_eq!(row["open_hole_count"], 3);
        assert_eq!(row["open_holes"].as_array().map(Vec::len), Some(3));
        // A gap a window fills is no hole.
        let glass = vec![("A-GLAZ", line_ft((8.0, 0.2), (12.0, 0.2))), ("A-GLAZ", line_ft((8.0, 0.3), (12.0, 0.3)))];
        let (pl, notes) = plan_room(&[(8.0, 12.0)], &[], glass, &|_| {});
        assert!(pl.window_tally.open_holes.is_empty() && windows_of(&pl).len() == 1, "{notes:?}");
    }

    #[test]
    fn glazing_lines_across_a_gap_make_it_a_window() {
        // Glass drawn across the gap, between the wall's faces (its own layer).
        let glass = vec![("A-GLAZ", line_ft((8.0, 0.2), (12.0, 0.2))), ("A-GLAZ", line_ft((8.0, 0.3), (12.0, 0.3)))];
        let (windows, notes) = room_with_gaps(&[(8.0, 12.0)], &[], glass);
        assert_eq!(windows, 1, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("1 drawn") && n.contains("0 inferred")), "{notes:?}");
        // A line running through the gap and far past its jambs (a dimension's, a grid's) is no glass.
        let (windows, notes) = room_with_gaps(&[(8.0, 12.0)], &[], vec![("A-ANNO", line_ft((-5.0, 0.25), (25.0, 0.25)))]);
        assert_eq!(windows, 0, "{notes:?}");
        // A line across only a sliver of the gap is no glass either.
        let (windows, notes) = room_with_gaps(&[(8.0, 12.0)], &[], vec![("A-ANNO", line_ft((8.0, 0.25), (9.0, 0.25)))]);
        assert_eq!(windows, 0, "{notes:?}");
    }

    /// Q6904: a pane line broken at its mullions into pieces each under a quarter of the
    /// opening (a 15' storefront of five bays) is glazing, however many the mullions; ticked
    /// breaks and short breaks count as mullions, dashes (breaks as long as a dash) don't.
    #[test]
    fn a_pane_line_parted_at_mullions_is_glazing_however_wide() {
        use super::super::perceive::geometry::Seg;
        let seg = |a: (f64, f64), b: (f64, f64)| Seg {
            a: Vec2::new(a.0 * 12.0, a.1 * 12.0),
            b: Vec2::new(b.0 * 12.0, b.1 * 12.0),
            layer: "A-GLAZ".into(),
            outline_width: f64::INFINITY,
            unit_run: false,
            weight: 0,
        };
        // Pieces between mullions every 3' along 0–15', broken `brk` inches, with ticks or not.
        let parted = |brk: f64, ticks: bool| -> Vec<Seg> {
            let mut v = Vec::new();
            let mut from = 0.0;
            for m in 1..=4 {
                let at = 3.0 * f64::from(m);
                v.push(seg((from, 0.0), (at - brk / 24.0, 0.0)));
                if ticks {
                    v.push(seg((at, -0.15), (at, 0.15)));
                }
                from = at + brk / 24.0;
            }
            v.push(seg((from, 0.0), (15.0, 0.0)));
            v
        };
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(180.0, 0.0));
        assert_eq!(glazing(&parted(2.0, true), a, b, 6.0, 1.0), Some(4), "ticked mullions");
        assert_eq!(glazing(&parted(2.0, false), a, b, 6.0, 1.0), Some(4), "2\" breaks between 3' panes");
        assert_eq!(glazing(&parted(10.0, true), a, b, 6.0, 1.0), None, "a break wider than a mullion");
        // One line drawn through with mullion ticks across it.
        let mut through = vec![seg((0.0, 0.0), (15.0, 0.0))];
        through.extend((1..=4).map(|m| seg((3.0 * f64::from(m), -0.15), (3.0 * f64::from(m), 0.15))));
        assert_eq!(glazing(&through, a, b, 6.0, 1.0), Some(4));
        assert_eq!(glazing(&through[..1], a, b, 6.0, 1.0), Some(0));
        // Dashes: 12" dashes, 6" breaks.
        let dashes: Vec<Seg> = (0..10).map(|i| seg((1.5 * f64::from(i), 0.0), (1.5 * f64::from(i) + 1.0, 0.0))).collect();
        assert_eq!(glazing(&dashes, a, b, 6.0, 1.0), None);
        // A plan: the 15' gap in the room's south wall parted at mullions is a window (before,
        // its pieces were each under the quarter of the opening a piece had to be: an open hole).
        let mut glass = Vec::new();
        let mut from = 2.5;
        for m in 1..=4 {
            let at = 2.5 + 3.0 * f64::from(m);
            glass.push(("A-GLAZ", line_ft((from, 0.25), (at - 1.0 / 12.0, 0.25))));
            glass.push(("A-GLAZ", line_ft((at, 0.15), (at, 0.35))));
            from = at + 1.0 / 12.0;
        }
        glass.push(("A-GLAZ", line_ft((from, 0.25), (17.5, 0.25))));
        let (pl, notes) = plan_room(&[(2.5, 17.5)], &[], glass, &|_| {});
        assert_eq!(windows_of(&pl), [(180.0, Some("glazing"))], "{notes:?}");
        assert!(pl.window_tally.open_holes.is_empty(), "{notes:?}");
        assert_eq!(pl.window_tally.storefront, 1, "wider than 8': a storefront assembly");
        let l = pl.leaves.iter().find(|l| l.window);
        assert_eq!(l.and_then(|l| l.storefront), Some(4), "its four mullions");
        assert_eq!(l.and_then(|l| l.sill), Some(0.0), "a storefront of no type stands on the floor");
    }

    /// Q6904: glazing with no tag is the scheduled type whose width is nearest within 6" (a
    /// 13'-10" opening is the 13'-6" type, not left untyped as at 3"), the type's heights.
    #[test]
    fn untagged_glazing_takes_the_nearest_type_within_six_inches() {
        let glass = vec![("A-GLAZ", line_ft((2.0, 0.25), (15.0 + 10.0 / 12.0, 0.25))), ("A-GLAZ", line_ft((9.0, 0.15), (9.0, 0.35)))];
        let sp = window_spec(&[("T-1", 162.0, ""), ("T-2", 214.0, ""), ("T-3", 172.0, "")]);
        let (pl, notes) = plan_room_with(&[(2.0, 15.0 + 10.0 / 12.0)], &[], glass, &|_| {}, Some(sp));
        let got: Vec<(f64, Option<String>)> = pl.leaves.iter().filter(|l| l.window).map(|l| (l.a.dist(l.b).round(), l.mark.clone())).collect();
        assert_eq!(got, [(166.0, Some("T-1".into()))], "{notes:?}");
        // Farther than 6" from every type: untyped.
        let glass = vec![("A-GLAZ", line_ft((2.0, 0.25), (16.5, 0.25)))];
        let (pl, notes) = plan_room_with(&[(2.0, 16.5)], &[], glass, &|_| {}, Some(window_spec(&[("T-1", 162.0, ""), ("T-2", 214.0, "")])));
        assert_eq!(pl.leaves.iter().filter(|l| l.window).map(|l| l.mark.clone()).collect::<Vec<_>>(), [None], "{notes:?}");
    }

    #[test]
    fn a_window_tag_marks_its_gap_and_its_width_stands_for_the_typical_ones() {
        // Two 4' gaps in the south wall, one tagged W5 outside it; a 6' gap in the north wall.
        let (windows, notes) = room_with_gaps(&[(3.0, 7.0), (11.0, 15.0)], &[(8.0, 14.0)], vec![("A-ANNO", text_ft((5.0, -1.5), "W5"))]);
        // The tagged gap is a window, the untagged 4' one the same window (typical, inferred);
        // the 6' gap has no window of its width drawn: an opening.
        assert_eq!(windows, 2, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("1 drawn") && n.contains("1 inferred")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("1 gaps in outside walls with no door or window drawn")), "{notes:?}");
        // A text that is no window mark (a room number, a door's) marks nothing.
        for text in ["R12", "D1", "WALL", "W"] {
            let (windows, notes) = room_with_gaps(&[(3.0, 7.0)], &[], vec![("A-ANNO", text_ft((5.0, -1.5), text))]);
            assert_eq!(windows, 0, "{text}: {notes:?}");
        }
        // A tag farther than its reach from every gap marks none.
        let (windows, notes) = room_with_gaps(&[(3.0, 7.0)], &[], vec![("A-ANNO", text_ft((5.0, -9.0), "W5"))]);
        assert_eq!(windows, 0, "{notes:?}");
    }

    /// A level planned from `lines` (feet, layer A-WALL unless given): its window panes' ends
    /// (feet) and the notes.
    fn plan_lines(lines: Vec<(&str, EntityKind)>) -> (Vec<(Vec2, Vec2)>, Vec<String>) {
        let (pl, notes) = plan_lines_level(lines);
        (pl.leaves.iter().filter(|l| l.window).map(|l| (l.a * (1.0 / 12.0), l.b * (1.0 / 12.0))).collect(), notes)
    }

    /// The level planned from `lines` (as [`plan_lines`]) and the notes.
    fn plan_lines_level(lines: Vec<(&str, EntityKind)>) -> (PlanLevel, Vec<String>) {
        plan_lines_level_with(lines, None)
    }

    /// The level planned from `lines` with the building spec `spec` (its schedules), and the notes.
    fn plan_lines_level_with(lines: Vec<(&str, EntityKind)>, spec: Option<cadaddy_walk3d::BuildingSpec>) -> (PlanLevel, Vec<String>) {
        let mut d = Drawing::new_imperial();
        for (layer, kind) in lines {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = layer.into();
            d.model.push(e);
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec };
        let mut notes = Vec::new();
        let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
        (pl, notes)
    }

    /// A wall's two face lines (feet) along x from `x0` to `x1` at `y` (its centreline), `t_in`
    /// inches thick, broken at `gaps` (x from–to).
    fn wall_x(y: f64, t_in: f64, x0: f64, x1: f64, gaps: &[(f64, f64)]) -> Vec<(&'static str, EntityKind)> {
        let h = t_in / 24.0;
        let mut out = Vec::new();
        for face in [y - h, y + h] {
            let mut from = x0;
            for &(g0, g1) in gaps {
                out.push(("A-WALL", line_ft((from, face), (g0, face))));
                from = g1;
            }
            out.push(("A-WALL", line_ft((from, face), (x1, face))));
        }
        out
    }

    /// The same along y at `x`.
    fn wall_y(x: f64, t_in: f64, y0: f64, y1: f64, gaps: &[(f64, f64)]) -> Vec<(&'static str, EntityKind)> {
        let h = t_in / 24.0;
        let mut out = Vec::new();
        for face in [x - h, x + h] {
            let mut from = y0;
            for &(g0, g1) in gaps {
                out.push(("A-WALL", line_ft((face, from), (face, g0))));
                from = g1;
            }
            out.push(("A-WALL", line_ft((face, from), (face, y1))));
        }
        out
    }

    /// A door swing (feet) hinged at `hinge`, `r` wide, from angle `a0` to `a1` (degrees).
    fn swing_ft(hinge: (f64, f64), r: f64, a0: f64, a1: f64) -> (&'static str, EntityKind) {
        (
            "A-DOOR",
            EntityKind::Arc(cadaddy_doc::Arc {
                center: Vec3::new(hinge.0 * 12.0, hinge.1 * 12.0, 0.0),
                radius: r * 12.0,
                start: a0.to_radians(),
                end: a1.to_radians(),
            }),
        )
    }

    /// The pieces over the gaps of the wall line on `y` (feet) that start above the floor
    /// (headers, a window's head): their x extents in feet, sorted.
    fn heads_on_line(pl: &PlanLevel, y: f64) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = pl
            .walls
            .iter()
            .flat_map(|w| w.extra.iter())
            .filter(|(a, b, lo, _)| *lo > pl.z0 + 1.0 && (a.y / 12.0 - y).abs() < 0.2 && (b.y / 12.0 - y).abs() < 0.2)
            .map(|(a, b, ..)| ((a.x.min(b.x) / 12.0), (a.x.max(b.x) / 12.0)))
            .collect();
        out.sort_by(|p, q| p.0.total_cmp(&q.0));
        out
    }

    #[test]
    fn a_doors_header_stops_at_the_wall_crossing_its_gap() {
        // A 40' x 30' building of 6" walls. Inside it a wall line on y = 15: A from the west wall
        // to x = 10, B from x = 25 to the east wall (a 15' gap between lined-up walls). A 4' door
        // hangs from A's end; a 5" wall at x = 15 crosses the gap (or ends on its line), the
        // stretch past it to B inside a room. Before Q6616 the door's header ran over the whole
        // gap, x 10–25, through the crossing wall and 10' into the room beyond.
        let building = |crossing: Vec<(&'static str, EntityKind)>, doors: Vec<(&'static str, EntityKind)>, gap: (f64, f64)| {
            let mut lines = Vec::new();
            lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
            lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
            lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
            lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
            lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[gap]));
            lines.extend(crossing);
            lines.extend(doors);
            plan_lines_level(lines)
        };
        let door_at_a = || vec![swing_ft((10.0, 15.0), 4.0, 0.0, 90.0)];
        for (what, crossing) in [("across the gap", wall_y(15.0, 5.0, 5.0, 25.0, &[])), ("ending on its line", wall_y(15.0, 5.0, 15.0, 25.0, &[]))] {
            let (pl, notes) = building(crossing, door_at_a(), (10.0, 25.0));
            assert!(pl.leaves.iter().any(|l| !l.window), "{what}: no door hung: {notes:?}");
            let heads = heads_on_line(&pl, 15.0);
            assert!(heads.iter().all(|(_, x1)| *x1 < 15.0), "{what}: a header past the crossing wall: {heads:?} {notes:?}");
            assert!(heads.iter().any(|(x0, x1)| (x0 - 10.0).abs() < 0.1 && *x1 > 14.5), "{what}: no header over the door: {heads:?} {notes:?}");
            assert!(notes.iter().any(|n| n.contains("1 stretches of a door's gap past a wall crossing it")), "{what}: {notes:?}");
        }
        // Two doors either side of a wall across a 10' gap (two units' entries): each keeps its
        // header, the crossing wall a pier between them.
        let doors = vec![swing_ft((10.0, 15.0), 4.0, 0.0, 90.0), swing_ft((20.0, 15.0), 4.0, 90.0, 180.0)];
        let (pl, notes) = building(wall_y(15.0, 5.0, 5.0, 25.0, &[]), doors, (10.0, 20.0));
        assert_eq!(pl.leaves.iter().filter(|l| !l.window).count(), 2, "{notes:?}");
        let heads = heads_on_line(&pl, 15.0);
        assert!(heads.iter().any(|(x0, x1)| (x0 - 10.0).abs() < 0.1 && *x1 > 14.5 && *x1 < 15.0), "west door: {heads:?} {notes:?}");
        assert!(heads.iter().any(|(x0, x1)| (x1 - 20.0).abs() < 0.1 && *x0 > 15.0 && *x0 < 15.5), "east door: {heads:?} {notes:?}");
        // A door in a gap no wall parts: its header over the whole gap, as before.
        let (pl, notes) = building(Vec::new(), door_at_a(), (10.0, 14.0));
        let heads = heads_on_line(&pl, 15.0);
        assert!(heads.iter().any(|(x0, x1)| (x0 - 10.0).abs() < 0.1 && (x1 - 14.0).abs() < 0.1), "{heads:?} {notes:?}");
    }

    /// Q6728: a wall's door openings are its doors', not the plan's gap: a gap wider than the
    /// door(s) in it is solid wall beside them (below the header), and the wall between two doors
    /// in one gap stays solid.
    /// Q6699: a swing narrower than a door (a cabinet's) and a row of stall swings on a partition
    /// too thin to frame a door in are no doors; a door in a wall gap, and a lone one in a thin
    /// wall, are.
    #[test]
    fn a_cabinets_swing_and_a_row_of_stalls_are_no_doors() {
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
        // An inside wall on y = 15: a 3' door at x 5, an 18" cabinet leaf at x 20.
        lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[(5.0, 8.0), (20.0, 21.5)]));
        lines.push(swing_ft((5.0, 15.0), 3.0, 0.0, 90.0));
        lines.push(swing_ft((20.0, 15.0), 1.5, 0.0, 90.0));
        // A 3" partition on y = 24 with three 2'-8" stall doors in a row.
        let stalls = [10.0, 13.667, 17.333];
        let gaps: Vec<(f64, f64)> = stalls.iter().map(|x| (*x, x + 2.667)).collect();
        lines.extend(wall_x(24.0, 3.0, 0.5, 39.5, &gaps));
        for x in stalls {
            lines.push(swing_ft((x, 24.0), 2.667, 0.0, 90.0));
        }
        // A 3" wall on x = 30 with one 3' door: alone, a door.
        lines.extend(wall_y(30.0, 3.0, 0.5, 15.0, &[(5.0, 8.0)]));
        lines.push(swing_ft((30.0, 5.0), 3.0, 90.0, 180.0));
        let (pl, notes) = plan_lines_level(lines);
        let doors: Vec<(f64, f64)> = pl.leaves.iter().filter(|l| !l.window).map(|l| (l.a.x / 12.0, l.a.y / 12.0)).collect();
        assert_eq!(doors.len(), 2, "{doors:?} {notes:?}");
        assert!(doors.iter().any(|d| (d.1 - 15.0).abs() < 1.0 && (d.0 - 5.0).abs() < 1.0), "the 3' door: {doors:?}");
        assert!(doors.iter().any(|d| (d.0 - 30.0).abs() < 1.0), "the lone door in the thin wall: {doors:?}");
        assert!(notes.iter().any(|n| n.contains("1 swings narrower than a door")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("3 swings in a row") && n.contains("toilet stall")), "{notes:?}");
    }

    /// Q6903: in a set with a door schedule, a swing it lists nowhere is a building door only in
    /// a wall a door frame is set in: a lone stall's door hung off a thin partition panel is not
    /// (before, it was built, with a frame and a trade-practice hardware set). A 2'-6" leaf by
    /// 3'-0" doors stays a door (an unlisted closet's), and with no door schedule the stall's
    /// door stays one too.
    #[test]
    fn a_set_with_a_door_schedule_builds_no_partition_door_it_does_not_list() {
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
        // An inside wall on y = 15: a 3'-0" door at x 5, a 2'-6" leaf at x 20.
        lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[(5.0, 8.0), (20.0, 22.5)]));
        lines.push(swing_ft((5.0, 15.0), 3.0, 0.0, 90.0));
        lines.push(swing_ft((20.0, 15.0), 2.5, 0.0, 90.0));
        // A 3" partition panel on x = 30 with one 3'-0" door hung off its end: alone.
        lines.extend(wall_y(30.0, 3.0, 0.5, 15.0, &[(5.0, 8.0)]));
        lines.push(swing_ft((30.0, 5.0), 3.0, 90.0, 180.0));
        let doors = |pl: &PlanLevel| -> Vec<(f64, f64)> { pl.leaves.iter().filter(|l| !l.window).map(|l| (l.a.x / 12.0, l.a.y / 12.0)).collect() };
        // No door schedule: three doors, as before.
        let (pl, notes) = plan_lines_level_with(lines.clone(), None);
        assert_eq!(doors(&pl).len(), 3, "{:?} {notes:?}", doors(&pl));
        // A door schedule of 3'-0" doors, none tagged on the plan.
        let row = |mark: &str| cadaddy_walk3d::ScheduleRow {
            kind: cadaddy_walk3d::FamilyKind::Door,
            mark: mark.into(),
            width_in: Some(36.0),
            height_in: Some(84.0),
            sill_ft: None,
            head_ft: None,
            kind_type: None,
            frame: None,
            fire_rating: None,
            hardware: None,
            qty: None,
        };
        let mut sp = cadaddy_walk3d::BuildingSpec::default();
        sp.schedule.rows = vec![row("101"), row("102"), row("103")];
        let (pl, notes) = plan_lines_level_with(lines, Some(sp));
        let built = doors(&pl);
        assert_eq!(built.len(), 2, "{built:?} {notes:?}");
        assert!(built.iter().any(|d| (d.1 - 15.0).abs() < 1.0 && (d.0 - 5.0).abs() < 1.0), "the 3' door: {built:?}");
        assert!(built.iter().any(|d| (d.1 - 15.0).abs() < 1.0 && (d.0 - 20.0).abs() < 1.0), "the 2'-6\" door: {built:?}");
        assert!(!built.iter().any(|d| (d.0 - 30.0).abs() < 1.0), "the partition's door: {built:?}");
        assert!(notes.iter().any(|n| n.contains("1 swings on lines too thin") && n.contains("toilet partition doors")), "{notes:?}");
    }

    #[test]
    fn a_gap_wider_than_its_doors_is_wall_beside_them() {
        // A 40' x 30' building of 6" walls, an inside wall line on y = 15 broken at `gap`.
        let building = |gap: (f64, f64), doors: Vec<(&'static str, EntityKind)>| {
            let mut lines = Vec::new();
            lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
            lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
            lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
            lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
            lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[gap]));
            lines.extend(doors);
            plan_lines_level(lines)
        };
        // Whether the wall line on y = 15 is solid at `x` (feet), 40" above the floor.
        let solid = |pl: &PlanLevel, x: f64| {
            pl.meshes().iter().filter(|(p, ..)| *p == Part::Wall).any(|(_, m, ..)| solid_at(m, x * 12.0, 15.0 * 12.0, pl.z0 + 40.0))
        };
        // Doors' widths along the line (feet) and the gap's open width at 40".
        let open_ft = |pl: &PlanLevel, gap: (f64, f64)| {
            let n = ((gap.1 - gap.0) * 48.0).round() as usize;
            (0..n).filter(|i| !solid(pl, gap.0 + (*i as f64 + 0.5) / 48.0)).count() as f64 / 48.0
        };
        // One 3' door hung at the west jamb of a 7'-6" gap (x 10–17.5): before Q6728 the 4'-6"
        // past it was a hole from the floor to the header.
        let (pl, notes) = building((10.0, 17.5), vec![swing_ft((10.0, 15.0), 3.0, 0.0, 90.0)]);
        assert_eq!(pl.leaves.iter().filter(|l| !l.window).count(), 1, "{notes:?}");
        assert!(!solid(&pl, 11.5), "the door's opening is open: {notes:?}");
        for x in [13.5, 15.0, 17.0] {
            assert!(solid(&pl, x), "a hole beside the door at x {x}: {notes:?}");
        }
        assert!((open_ft(&pl, (10.0, 17.5)) - 3.0).abs() < 0.1, "open {} ft for a 3' door: {notes:?}", open_ft(&pl, (10.0, 17.5)));
        assert!(notes.iter().any(|n| n.contains("beside their doors") && n.contains("built solid")), "{notes:?}");
        // Two 3' doors 15" apart in one gap (two rooms' entries off a corridor, x 10–17.25):
        // each its own opening, the wall between them solid.
        let gap = (10.0, 17.25);
        let doors = vec![swing_ft((10.0, 15.0), 3.0, 0.0, 90.0), swing_ft((17.25, 15.0), 3.0, 90.0, 180.0)];
        let (pl, notes) = building(gap, doors);
        assert_eq!(pl.leaves.iter().filter(|l| !l.window).count(), 2, "{notes:?}");
        assert!(!solid(&pl, 11.5) && !solid(&pl, 15.75), "the doors' openings: {notes:?}");
        assert!(solid(&pl, 13.625), "a hole between the two doors: {notes:?}");
        assert!((open_ft(&pl, gap) - 6.0).abs() < 0.1, "open {} ft for two 3' doors: {notes:?}", open_ft(&pl, gap));
        // A door hung 6" in from its gap's jamb (its leaf drawn off the jamb line): wall on both
        // sides of it.
        let (pl, notes) = building((10.0, 14.0), vec![swing_ft((10.5, 15.0), 3.0, 0.0, 90.0)]);
        assert!(solid(&pl, 10.2) && solid(&pl, 13.8) && !solid(&pl, 12.0), "{notes:?}");
        // A door filling its gap: open across it, nothing filled.
        let (pl, notes) = building((10.0, 13.0), vec![swing_ft((10.0, 15.0), 3.0, 0.0, 90.0)]);
        assert!((open_ft(&pl, (10.0, 13.0)) - 3.0).abs() < 0.1, "{notes:?}");
        assert!(!notes.iter().any(|n| n.contains("beside their doors")), "{notes:?}");
    }

    /// Q6728: a window placed at its tag clears the solid slots of its own wall line only; a
    /// wall meeting its line at a corner keeps its boxes.
    #[test]
    fn a_windows_span_takes_out_only_its_own_lines_slots() {
        let (mid, u) = (Vec2::new(100.0, 0.0), Vec2::new(1.0, 0.0));
        // A slot on the window's line within its span: cleared.
        assert!(in_window_span(Vec2::new(98.0, 0.0), Vec2::new(102.0, 0.0), mid, u, 24.0, 6.0));
        // Past its end: kept.
        assert!(!in_window_span(Vec2::new(130.0, 0.0), Vec2::new(134.0, 0.0), mid, u, 24.0, 6.0));
        // A perpendicular wall's box whose middle falls on the window's line: kept.
        assert!(!in_window_span(Vec2::new(110.0, -2.0), Vec2::new(110.0, 2.0), mid, u, 24.0, 6.0));
    }

    /// Q6728: a door in a wall meeting a gap's end (its jamb at the gap) is that wall's: the gap is
    /// no door opening of its own, and gets no door header over it.
    #[test]
    fn a_door_in_the_wall_at_a_gaps_end_makes_no_door_opening_of_the_gap() {
        // A 40' x 30' building; an inside wall line on y = 15 broken from x = 10 to 20 (a room
        // open to the hall beside it); a wall on x = 10.25 from the south wall up to y = 11.75,
        // a 3' door hung above it (hinge at y = 14.75, by the gap's west end, its leaf drawn open
        // to the west).
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[(10.0, 20.0)]));
        lines.extend(wall_y(10.25, 6.0, 0.5, 11.75, &[]));
        lines.push(swing_ft((10.25, 14.75), 3.0, 180.0, 270.0));
        lines.push(("A-DOOR", line_ft((10.25, 14.75), (7.25, 14.75))));
        let (pl, notes) = plan_lines_level(lines);
        let doors: Vec<&Leaf> = pl.leaves.iter().filter(|l| !l.window).collect();
        assert_eq!(doors.len(), 1, "{notes:?}");
        let frame = doors[0].frame.unwrap();
        assert!((frame.0.x - frame.1.x).abs() < 1.0, "the door is the x = 10.25 wall's: {frame:?} {notes:?}");
        // Before Q6728 a door header ran over the whole 10' gap, the hall open below it.
        let heads: Vec<(f64, f64)> = heads_on_line(&pl, 15.0).into_iter().filter(|(x0, x1)| *x1 > 10.5 && *x0 < 19.5).collect();
        assert!(heads.is_empty(), "a header over the gap: {heads:?} {notes:?}");
    }

    /// Q6756: a door in the wall at a gap's end, its leaf drawn standing open along the gap's
    /// line and as long as the gap is wide, is one door in its own wall. Since Q6728 the gap took
    /// a second door of its own width from the same swing (odd-width extra doors on print sets).
    #[test]
    fn a_door_at_a_gaps_end_drawn_open_along_it_is_one_door() {
        // A 40' x 30' building; an inside wall line on y = 15 broken from x = 10 to 13 (a 3' gap);
        // a wall on x = 10.25 from the south wall up to y = 11.75, its 3' door hinged at y = 14.75
        // by the gap's west jamb, shutting down onto that wall's end, its leaf drawn open to the
        // east along the gap.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[(10.0, 13.0)]));
        lines.extend(wall_y(10.25, 6.0, 0.5, 11.75, &[]));
        lines.push(swing_ft((10.25, 14.75), 3.0, 270.0, 360.0));
        lines.push(("A-DOOR", line_ft((10.25, 14.75), (13.25, 14.75))));
        let (pl, notes) = plan_lines_level(lines);
        let doors: Vec<&Leaf> = pl.leaves.iter().filter(|l| !l.window).collect();
        let frames: Vec<Option<(Vec2, Vec2)>> = doors.iter().map(|l| l.frame).collect();
        assert_eq!(doors.len(), 1, "one swing, one door: {frames:?} {notes:?}");
        let frame = doors[0].frame.unwrap();
        assert!((frame.0.x - frame.1.x).abs() < 1.0, "the door is the x = 10.25 wall's: {frame:?} {notes:?}");
    }

    /// An arc flattened to `n` chords (as prints arrive), `r` feet about `c`, from `a0` to `a1`
    /// degrees counter-clockwise.
    fn chord_arc_ft(c: (f64, f64), r: f64, a0: f64, a1: f64, n: usize) -> (&'static str, EntityKind) {
        let vertices = (0..=n)
            .map(|i| {
                let t = (a0 + (a1 - a0) * i as f64 / n as f64).to_radians();
                let p = Vec2::new((c.0 + r * t.cos()) * 12.0, (c.1 + r * t.sin()) * 12.0);
                cadaddy_geom::PolyVertex { p, bulge: 0.0, start_width: 0.0, end_width: 0.0 }
            })
            .collect();
        ("A-DOOR", EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: false, const_width: 0.0, elevation: 0.0, plinegen: false }))
    }

    /// Q6756: a round outline drawn around a piece of kitchen equipment, broken into three arcs of
    /// about 80° with gaps between them (as a print draws a kettle's clearance), hangs no door,
    /// though a wall line read across the equipment has a gap where one of its arcs ends. A real
    /// door swing in the same wall still hangs its door. Since Q6729 every such arc was a door of
    /// its own (a print set: five extra doors about 1'-4" wide in its kitchen).
    #[test]
    fn arcs_of_one_circle_with_gaps_between_them_are_no_doors() {
        // A 40' x 30' building; an inside wall line on y = 15 with two 3' gaps, at x = 10 to 13
        // and x = 25 to 28. About (10, 15): three arcs of one 3' circle, 0-80°, 120-200° and
        // 240-320°. At (25, 15): a door's 90° swing.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_x(29.75, 6.0, 0.0, 40.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_y(39.75, 6.0, 0.0, 30.0, &[]));
        lines.extend(wall_x(15.0, 6.0, 0.5, 39.5, &[(10.0, 13.0), (25.0, 28.0)]));
        for (a0, a1) in [(0.0, 80.0), (120.0, 200.0), (240.0, 320.0)] {
            lines.push(chord_arc_ft((10.0, 15.0), 3.0, a0, a1, 8));
        }
        lines.push(swing_ft((25.0, 15.0), 3.0, 0.0, 90.0));
        lines.push(("A-DOOR", line_ft((25.0, 15.0), (25.0, 18.0))));
        let (pl, notes) = plan_lines_level(lines);
        let doors: Vec<&Leaf> = pl.leaves.iter().filter(|l| !l.window).collect();
        let at = |x0: f64, x1: f64| doors.iter().filter(|l| [l.a, l.b].iter().any(|p| p.x >= x0 * 12.0 - 6.0 && p.x <= x1 * 12.0 + 6.0)).count();
        let hinges: Vec<(Vec2, Vec2)> = doors.iter().map(|l| (l.a, l.b)).collect();
        assert_eq!(at(10.0, 13.0), 0, "no door from the circle's arcs: {hinges:?} {notes:?}");
        assert_eq!(at(25.0, 28.0), 1, "the real door is kept: {hinges:?} {notes:?}");
        assert!(notes.iter().any(|n| n.contains("3 arcs that are pieces of one circle")), "{notes:?}");
    }

    /// Q6756: which swings are pieces of one circle: arcs of one centre and radius standing apart
    /// (all of them); not arcs that meet (a double-acting door, two leaves on one post), overlap
    /// (one swing drawn twice) or lie on other circles.
    #[test]
    fn circle_pieces_are_told_from_door_swings() {
        let sw = |c: (f64, f64), r: f64, a0: f64, a1: f64| {
            let c = Vec2::new(c.0, c.1);
            Swing { c, r, ends: [c + Vec2::from_angle(a0.to_radians()) * r, c + Vec2::from_angle(a1.to_radians()) * r], handle: Handle(1) }
        };
        let left = |mut v: Vec<Swing>| {
            drop_circle_pieces(&mut v, 1.0);
            v.len()
        };
        // Three pieces of one circle, and two: none kept.
        assert_eq!(left(vec![sw((0.0, 0.0), 17.4, 0.0, 80.0), sw((0.3, -0.2), 17.5, 120.0, 200.0), sw((0.0, 0.0), 17.4, 240.0, 320.0)]), 0);
        assert_eq!(left(vec![sw((0.0, 0.0), 30.0, 210.0, 290.0), sw((0.2, 0.0), 30.0, 330.0, 50.0)]), 0);
        // Ends given the other way round are the same sweep.
        assert_eq!(left(vec![sw((0.0, 0.0), 30.0, 80.0, 0.0), sw((0.0, 0.0), 30.0, 200.0, 120.0)]), 0);
        // A double-acting door drawn both ways (meeting where it shuts) and two leaves on one
        // post (meeting open): kept.
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 90.0), sw((0.0, 0.0), 36.0, 270.0, 360.0)]), 2);
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 90.0), sw((0.0, 0.0), 36.0, 90.0, 180.0)]), 2);
        // One swing drawn twice: kept (the doors' own rules make it one door).
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 90.0), sw((0.0, 0.0), 36.0, 5.0, 92.0)]), 2);
        // Two doors hinged a jamb apart, or of other sizes about one point: kept.
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 80.0), sw((40.0, 0.0), 36.0, 120.0, 200.0)]), 2);
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 80.0), sw((0.0, 0.0), 24.0, 120.0, 200.0)]), 2);
        // A lone swing, and no swings: nothing to do.
        assert_eq!(left(vec![sw((0.0, 0.0), 36.0, 0.0, 90.0)]), 1);
        assert_eq!(left(Vec::new()), 0);
    }

    /// Q6756: a swing hangs a door when the door was found from it (its handle) or is hinged
    /// where it is with a leaf as long; not a door hinged elsewhere or of another size.
    #[test]
    fn a_swing_hangs_the_door_found_from_it() {
        let k = 1.0;
        let sw = Swing { c: Vec2::new(0.0, 0.0), r: 36.0, ends: [Vec2::new(0.0, -36.0), Vec2::new(36.0, 0.0)], handle: Handle(7) };
        let door = |a: Vec2, b: Vec2, h: u64| Leaf {
            a,
            b,
            window: false,
            thickness: 6.0,
            source: Handle(h),
            head: None,
            sill: None,
            along: Some(Vec2::new(0.0, -1.0)),
            pair: None,
            frame: Some((a, a + Vec2::new(0.0, -36.0))),
            mark: None,
            basis: None,
            at_tag: None,
            lift: 0.0,
            storefront: None,
        };
        assert!(swing_hangs_a_door(&sw, &[door(Vec2::new(30.0, 30.0), Vec2::new(60.0, 30.0), 7)], k));
        assert!(swing_hangs_a_door(&sw, &[door(Vec2::new(0.0, -0.9), Vec2::new(36.0, -0.9), 9)], k));
        assert!(!swing_hangs_a_door(&sw, &[door(Vec2::new(40.0, 0.0), Vec2::new(76.0, 0.0), 9)], k));
        assert!(!swing_hangs_a_door(&sw, &[door(Vec2::new(0.0, -0.9), Vec2::new(24.0, -0.9), 9)], k));
        // A window is no door.
        let mut pane = door(Vec2::new(0.0, 0.0), Vec2::new(36.0, 0.0), 7);
        pane.window = true;
        assert!(!swing_hangs_a_door(&sw, &[pane], k));
    }

    #[test]
    fn a_line_pair_against_an_outside_walls_inside_face_hosts_no_window() {
        // A 20' x 10' room of 6" walls, the south wall solid. Against its inside face (0.25"
        // clear) two 3'-6" through-wall unit sleeves (a line pair 5" deep each) with 6' between them,
        // a window mark by that gap. The sleeves' gap is no outside wall's: the solid south wall
        // stands just past it. Before Q6308 the window was built there, inside the building
        // (the south wall's centreline was nearer than its own thickness, so the ray skipped it).
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_x(9.75, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 10.0, &[]));
        lines.extend(wall_y(19.75, 6.0, 0.0, 10.0, &[]));
        let y = 0.5 + 0.25 / 12.0 + 2.5 / 12.0;
        lines.extend(wall_x(y, 5.0, 3.0, 16.0, &[(6.5, 12.5)]));
        lines.push(("A-ANNO", text_ft((9.5, 2.0), "W5")));
        let (windows, notes) = plan_lines(lines);
        assert!(windows.is_empty(), "a window inside the building: {windows:?} {notes:?}");
        // The same gap in the outside wall itself, its window tagged the same: built there, in
        // the wall's thickness.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[(6.5, 12.5)]));
        lines.extend(wall_x(9.75, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 10.0, &[]));
        lines.extend(wall_y(19.75, 6.0, 0.0, 10.0, &[]));
        lines.push(("A-ANNO", text_ft((9.5, 2.0), "W5")));
        let (windows, notes) = plan_lines(lines);
        assert_eq!(windows.len(), 1, "{notes:?}");
        for (a, b) in &windows {
            assert!((a.y - 0.25).abs() < 0.05 && (b.y - 0.25).abs() < 0.05, "pane off the outside wall's centreline: {a:?} {b:?}");
        }
    }

    #[test]
    fn a_gap_across_a_corridor_between_lined_up_walls_is_no_window() {
        // Two rooms south of a 5' corridor and two north of it (6" walls, a 20' x 25' building),
        // their demising walls lined up on x = 10 and ending at the corridor walls. The corridor
        // is open at its east end (a gap in the outside wall), so a ray along it from the gap
        // between the demising walls meets no wall. A window mark sits in the corridor by that
        // gap. Before Q6308 the gap across the corridor was taken as an outside wall's and built
        // as a window standing across the corridor.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_x(24.75, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 25.0, &[]));
        lines.extend(wall_y(19.75, 6.0, 0.0, 25.0, &[(10.25, 14.75)]));
        lines.extend(wall_x(10.0, 6.0, 0.5, 19.5, &[]));
        lines.extend(wall_x(15.0, 6.0, 0.5, 19.5, &[]));
        lines.extend(wall_y(10.0, 6.0, 0.5, 9.75, &[]));
        lines.extend(wall_y(10.0, 6.0, 15.25, 24.5, &[]));
        lines.push(("A-ANNO", text_ft((10.8, 12.5), "W5")));
        let (windows, notes) = plan_lines(lines);
        assert!(windows.is_empty(), "a window across the corridor: {windows:?} {notes:?}");
        assert!(notes.iter().any(|n| n.contains("cross their line at both ends")), "{notes:?}");
    }

    #[test]
    fn glazing_or_a_tag_in_a_corridor_end_wins_over_the_walls_crossing_its_ends() {
        // A 30' x 20' building of 8" walls; a corridor between two 5" partitions on x = 12 and
        // x = 18 runs to the south outside wall, the partitions drawn on through it past its
        // outside face (fins). The outside wall is open between the partitions' faces, a 5' window
        // drawn there (glazing lines and a W5 tag). Before Q6510 the gap was taken as one
        // between two walls crossing its line at both ends: no window, no header.
        let building = |extra: Vec<(&'static str, EntityKind)>| {
            let mut lines = Vec::new();
            lines.extend(wall_x(1.0 / 3.0, 8.0, 0.0, 30.0, &[(12.0 - 2.5 / 12.0, 18.0 + 2.5 / 12.0)]));
            lines.extend(wall_x(20.0 - 1.0 / 3.0, 8.0, 0.0, 30.0, &[]));
            lines.extend(wall_y(1.0 / 3.0, 8.0, 0.0, 20.0, &[]));
            lines.extend(wall_y(30.0 - 1.0 / 3.0, 8.0, 0.0, 20.0, &[]));
            lines.extend(wall_y(12.0, 5.0, -1.5, 15.0, &[]));
            lines.extend(wall_y(18.0, 5.0, -1.5, 15.0, &[]));
            lines.extend(extra);
            plan_lines(lines)
        };
        let glass = || vec![("A-GLAZ", line_ft((12.5, 0.28), (17.5, 0.28))), ("A-GLAZ", line_ft((12.5, 0.39), (17.5, 0.39)))];
        let tag = || ("A-ANNO", text_ft((15.0, -1.0), "W5"));
        let mut both = glass();
        both.push(tag());
        for (what, extra) in [("glazing and a tag", both), ("glazing", glass()), ("a tag", vec![tag()])] {
            let (windows, notes) = building(extra);
            assert_eq!(windows.len(), 1, "{what}: {windows:?} {notes:?}");
            let (a, b) = windows[0];
            assert!((a.y - 1.0 / 3.0).abs() < 0.1 && (b.y - 1.0 / 3.0).abs() < 0.1, "{what}: off the outside wall: {a:?} {b:?}");
            assert!(a.x.min(b.x) > 11.9 && a.x.max(b.x) < 18.1, "{what}: not between the partitions: {a:?} {b:?}");
            assert!(notes.iter().any(|n| n.contains("window drawn wins over the walls crossing")), "{what}: {notes:?}");
        }
        // Nothing drawn in it: still no window.
        let (windows, notes) = building(Vec::new());
        assert!(windows.is_empty(), "{windows:?} {notes:?}");
        assert!(notes.iter().any(|n| n.contains("cross their line at both ends")), "{notes:?}");
    }

    #[test]
    fn a_tag_printed_off_centre_by_an_end_wall_slides_its_window_into_the_wall() {
        // A 20' x 7' corridor of 6" walls. A 5' gap in the south wall tagged W5 (the mark's
        // width); another W5 printed outside the west end wall a foot from its south corner. A
        // window centred at that tag runs past the end wall's corner: before Q6510 the tag had no
        // wall to hold it. Its window stands in the end wall, clear of the walls at its ends.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[(8.0, 13.0)]));
        lines.extend(wall_x(7.25, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 7.5, &[]));
        lines.extend(wall_y(19.75, 6.0, 0.0, 7.5, &[]));
        lines.push(("A-ANNO", text_ft((10.5, -1.0), "W5")));
        lines.push(("A-ANNO", text_ft((-1.0, 1.0), "W5")));
        let (windows, notes) = plan_lines(lines);
        assert_eq!(windows.len(), 2, "{windows:?} {notes:?}");
        let end = windows.iter().find(|(a, b)| a.x < 1.0 && b.x < 1.0).unwrap_or_else(|| panic!("no window in the end wall: {windows:?} {notes:?}"));
        let (y0, y1) = (end.0.y.min(end.1.y), end.0.y.max(end.1.y));
        assert!((y1 - y0 - 5.0).abs() < 0.05, "its type's width: {end:?}");
        assert!(y0 >= 0.5 - 0.05 && y1 <= 7.0 + 0.05, "in the wall, clear of the corners: {end:?}");
        assert!((end.0.x - 0.25).abs() < 0.1, "{end:?}");
    }

    #[test]
    fn a_window_tag_at_an_open_corridor_end_builds_the_end_wall_and_its_window() {
        // Two rooms' blocks either side of a 6' corridor (walls on y = 10 and y = 16, 6"); the
        // south block's outside wall on x = 20, the north block reaching out to x = 24. The plan
        // draws no wall across the corridor's east end (its window is in a block of its own):
        // a W5 tag just outside it (out of reach of the north block's wall), the mark's width
        // from a tagged 5' gap in the west wall. Before
        // Q6510 the tag had no wall to hold it and the end was left open.
        let plan_open = |tag_at: (f64, f64), west: &[(f64, f64)]| {
            let mut lines = Vec::new();
            lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[]));
            lines.extend(wall_y(0.25, 6.0, 0.0, 26.0, west));
            lines.extend(wall_y(20.0, 6.0, 0.0, 10.0, &[]));
            lines.extend(wall_x(10.0, 6.0, 0.0, 20.0, &[]));
            lines.extend(wall_x(16.0, 6.0, 0.0, 24.0, &[]));
            lines.extend(wall_y(24.0, 6.0, 16.0, 26.0, &[]));
            lines.extend(wall_x(25.75, 6.0, 0.0, 24.0, &[]));
            lines.push(("A-ANNO", text_ft((-1.0, 4.5), "W5")));
            lines.push(("A-ANNO", text_ft(tag_at, "W5")));
            plan_lines_level(lines)
        };
        let plan_level = |tag_at: (f64, f64)| plan_open(tag_at, &[(2.0, 7.0)]);
        let plan = |tag_at: (f64, f64)| {
            let (pl, notes) = plan_level(tag_at);
            (pl.leaves.iter().filter(|l| l.window).map(|l| (l.a * (1.0 / 12.0), l.b * (1.0 / 12.0))).collect::<Vec<_>>(), notes)
        };
        let (windows, notes) = plan((21.0, 11.0));
        assert_eq!(windows.len(), 2, "{windows:?} {notes:?}");
        let end =
            windows.iter().find(|(a, b)| a.x > 19.0 && b.x > 19.0).unwrap_or_else(|| panic!("no window at the open end: {windows:?} {notes:?}"));
        // In line with the south block's outside wall, centred between the corridor's walls.
        assert!((end.0.x - 20.0).abs() < 0.1 && (end.1.x - 20.0).abs() < 0.1, "{end:?}");
        let (y0, y1) = (end.0.y.min(end.1.y), end.0.y.max(end.1.y));
        assert!((y0 - 10.5).abs() < 0.1 && (y1 - 15.5).abs() < 0.1, "{end:?}");
        assert!(notes.iter().any(|n| n.contains("1 open ends of the plan")), "{notes:?}");
        // The end wall and its window say they were inferred, and why; the window keeps its mark.
        let (pl, _) = plan_level((21.0, 11.0));
        let parts = pl.meshes();
        let inferred = |part: Part| {
            parts.iter().filter(|(p, ..)| *p == part).any(|(_, _, _, tags, _)| {
                tags.iter().any(|t| t == "status:inferred") && tags.iter().any(|t| t.starts_with("basis:") && t.contains("open end"))
            })
        };
        assert!(inferred(Part::Wall), "no inferred end wall");
        assert!(inferred(Part::Glass), "no inferred window");
        assert!(parts.iter().any(|(p, _, _, tags, _)| *p == Part::Glass && tags.iter().any(|t| t == "found:tag_open_end")));
        assert_eq!(
            parts.iter().filter(|(p, _, _, tags, _)| *p == Part::Wall && tags.iter().any(|t| t == "status:inferred")).count(),
            1,
            "only the end wall is inferred"
        );
        // A tag well inside the corridor (past its reach of the end) builds nothing there.
        let (windows, notes) = plan((10.0, 13.0));
        assert_eq!(windows.len(), 1, "{windows:?} {notes:?}");
        // The corridor open at its west end too (a passage out): the tag printed outside the east
        // end still marks that end.
        let (pl, notes) = plan_open((21.0, 11.0), &[(2.0, 7.0), (10.25, 15.75)]);
        assert!(pl.leaves.iter().any(|l| l.window && (l.a.x / 12.0 - 20.0).abs() < 0.1 && (l.b.x / 12.0 - 20.0).abs() < 0.1), "{notes:?}");
    }

    #[test]
    fn a_ray_out_through_a_rooms_window_is_still_inside_the_building() {
        // A row of rooms: the south outside wall has a 4' window (glazing drawn) at x 8-12; the
        // room's north wall (on a corridor) has a 4' opening at the same x, nothing drawn in it;
        // the corridor's north wall is the building's, solid. A ray south from the inner opening
        // leaves through the window's opening: before Q6308 that made the inner wall an outside
        // wall and the opening a typical window (the drawn one's width) inside the building.
        let mut lines = Vec::new();
        lines.extend(wall_x(0.25, 6.0, 0.0, 20.0, &[(8.0, 12.0)]));
        lines.extend(wall_x(10.0, 6.0, 0.5, 19.5, &[(8.0, 12.0)]));
        lines.extend(wall_x(15.75, 6.0, 0.0, 20.0, &[]));
        lines.extend(wall_y(0.25, 6.0, 0.0, 16.0, &[]));
        lines.extend(wall_y(19.75, 6.0, 0.0, 16.0, &[]));
        lines.push(("A-GLAZ", line_ft((8.0, 0.2), (12.0, 0.2))));
        lines.push(("A-GLAZ", line_ft((8.0, 0.3), (12.0, 0.3))));
        let (windows, notes) = plan_lines(lines);
        assert_eq!(windows.len(), 1, "one window, in the outside wall: {windows:?} {notes:?}");
        assert!(windows.iter().all(|(a, b)| a.y < 0.6 && b.y < 0.6), "{windows:?}");
    }

    #[test]
    fn faces_outside_counts_walls_clear_past_its_face_not_the_same_wall_read_twice() {
        let w = |a: (f64, f64), b: (f64, f64), t: f64| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: t,
            top: 100.0,
            source: Handle(1),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        let (p, nrm) = (Vec2::new(50.0, 10.0), Vec2::new(0.0, 1.0));
        // Alone: outside both ways.
        assert!(faces_outside(p, nrm, 5.0, 1.0, &[], &[]));
        // A 7" wall touching its face south and a wall far north: inside.
        let touching = [w((0.0, 3.65), (100.0, 3.65), 7.3), w((0.0, 200.0), (100.0, 200.0), 6.0)];
        assert!(!faces_outside(Vec2::new(50.0, 10.2), nrm, 5.0, 1.0, &touching, &[]));
        // A 14" wall holding this 6" one inside its thickness (the same wall read twice): still
        // outside to the south.
        let holding = [w((0.0, 6.6), (100.0, 6.6), 14.0), w((0.0, 200.0), (100.0, 200.0), 6.0)];
        assert!(faces_outside(Vec2::new(50.0, 10.0), nrm, 6.0, 1.0, &holding, &[]));
        // Another wall's opening (a window's gap) south of it blocks the ray like the wall.
        let north = [w((0.0, 200.0), (100.0, 200.0), 6.0)];
        assert!(faces_outside(p, nrm, 6.0, 1.0, &north, &[]));
        assert!(!faces_outside(p, nrm, 6.0, 1.0, &north, &[(Vec2::new(40.0, -100.0), Vec2::new(60.0, -100.0), 6.0)]));
    }

    #[test]
    fn a_gap_between_walls_crossing_its_line_at_both_ends_is_found_but_not_a_jamb_return() {
        let w = |a: (f64, f64), b: (f64, f64)| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 6.0,
            top: 100.0,
            source: Handle(1),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        // Pieces 0 and 1 on x = 0 (y -100..-3 and 63..160); corridor walls on y = 0 and y = 60.
        let corridor =
            [w((0.0, -100.0), (0.0, -3.0)), w((0.0, 63.0), (0.0, 160.0)), w((-200.0, 0.0), (200.0, 0.0)), w((-200.0, 60.0), (200.0, 60.0))];
        assert!(gap_between_crossing_walls(&corridor, 0, 1, Vec2::new(0.0, -3.0), Vec2::new(0.0, 63.0), 6.0));
        // Partitions meeting the jambs from one side only (ending at the wall's line): no.
        let returns = [w((0.0, -100.0), (0.0, -3.0)), w((0.0, 63.0), (0.0, 160.0)), w((3.0, 0.0), (200.0, 0.0)), w((3.0, 60.0), (200.0, 60.0))];
        assert!(!gap_between_crossing_walls(&returns, 0, 1, Vec2::new(0.0, -3.0), Vec2::new(0.0, 63.0), 6.0));
        // Crossed at one end only: no.
        let one = [w((0.0, -100.0), (0.0, -3.0)), w((0.0, 63.0), (0.0, 160.0)), w((-200.0, 0.0), (200.0, 0.0))];
        assert!(!gap_between_crossing_walls(&one, 0, 1, Vec2::new(0.0, -3.0), Vec2::new(0.0, 63.0), 6.0));
        // Q6726: each corridor wall read as two pieces parted at the tee (overlapping, meeting
        // at the line, or a joint short of it): crossed, as by one wall.
        for (l, r) in [(3.0, -3.0), (0.0, 0.0), (-1.0, 1.0)] {
            let pieces = [
                w((0.0, -100.0), (0.0, -3.0)),
                w((0.0, 63.0), (0.0, 160.0)),
                w((-200.0, 0.0), (l, 0.0)),
                w((r, 0.0), (200.0, 0.0)),
                w((200.0, 60.0), (r, 60.0)),
                w((l, 60.0), (-200.0, 60.0)),
            ];
            assert!(gap_between_crossing_walls(&pieces, 0, 1, Vec2::new(0.0, -3.0), Vec2::new(0.0, 63.0), 6.0), "pieces to {l} and from {r}");
        }
        // Pieces of one side only, or ending well short of the line on one side: no.
        let short = [
            w((0.0, -100.0), (0.0, -3.0)),
            w((0.0, 63.0), (0.0, 160.0)),
            w((-200.0, 0.0), (-12.0, 0.0)),
            w((3.0, 0.0), (200.0, 0.0)),
            w((-200.0, 60.0), (200.0, 60.0)),
        ];
        assert!(!gap_between_crossing_walls(&short, 0, 1, Vec2::new(0.0, -3.0), Vec2::new(0.0, 63.0), 6.0));
    }

    /// A double-loaded corridor (feet; 6" walls drawn by their two face lines on A-WALL, each
    /// face broken where a wall tees into it): a 60' × 46' shell, the corridor's walls on
    /// y 20–20.5 and 26.5–27 (6' clear between them), demising walls on x 20 and x 40 on both
    /// sides of it, lined up and stopping at the corridor walls. `grid` adds a grid line on the
    /// x 20 axis across the whole plan, on that layer (none for no grid). The level planned.
    fn plan_corridor(grid: Option<&str>, corridor_pieces: bool) -> (PlanLevel, Vec<String>) {
        let mut d = Drawing::new_imperial();
        let mut push = |layer: &str, a: (f64, f64), b: (f64, f64)| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(
                h,
                EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0 * 12.0, a.1 * 12.0, 0.0), b: Vec3::new(b.0 * 12.0, b.1 * 12.0, 0.0) }),
            );
            e.common.layer = layer.into();
            d.model.push(e);
        };
        // A face along x at y from x0 to x1, broken at the tees (x from–to).
        let along_x = |push: &mut dyn FnMut(&str, (f64, f64), (f64, f64)), y: f64, x0: f64, x1: f64, breaks: &[(f64, f64)]| {
            let mut from = x0;
            for &(b0, b1) in breaks {
                push("A-WALL", (from, y), (b0, y));
                from = b1;
            }
            push("A-WALL", (from, y), (x1, y));
        };
        let along_y = |push: &mut dyn FnMut(&str, (f64, f64), (f64, f64)), x: f64, y0: f64, y1: f64, breaks: &[(f64, f64)]| {
            let mut from = y0;
            for &(b0, b1) in breaks {
                push("A-WALL", (x, from), (x, b0));
                from = b1;
            }
            push("A-WALL", (x, from), (x, y1));
        };
        let demising = [(19.75, 20.25), (39.75, 40.25)];
        // The shell: outside faces whole, inside faces broken at the walls teeing into them.
        for (a, b) in [((0.0, 0.0), (60.0, 0.0)), ((60.0, 0.0), (60.0, 46.0)), ((60.0, 46.0), (0.0, 46.0)), ((0.0, 46.0), (0.0, 0.0))] {
            push("A-WALL", a, b);
        }
        along_x(&mut push, 0.5, 0.5, 59.5, &demising);
        along_x(&mut push, 45.5, 0.5, 59.5, &demising);
        for x in [0.5, 59.5] {
            along_y(&mut push, x, 0.5, 45.5, &[(20.0, 20.5), (26.5, 27.0)]);
        }
        // The corridor's walls: the corridor face whole (or drawn unit by unit, each piece
        // ending at a demising axis), the room face broken at the demising walls' tees.
        for (corridor_face, room_face) in [(20.5, 20.0), (26.5, 27.0)] {
            if corridor_pieces {
                along_x(&mut push, corridor_face, 0.5, 59.5, &[(20.0, 20.0), (40.0, 40.0)]);
            } else {
                along_x(&mut push, corridor_face, 0.5, 59.5, &[]);
            }
            along_x(&mut push, room_face, 0.5, 59.5, &demising);
        }
        // The demising walls, south of the corridor and north of it; the one on x 40 south of
        // it with a 3' cased opening (y 8–11, its jambs drawn closed).
        for (x0, x1) in demising {
            for x in [x0, x1] {
                if x0 > 30.0 {
                    push("A-WALL", (x, 0.5), (x, 8.0));
                    push("A-WALL", (x, 11.0), (x, 20.0));
                } else {
                    push("A-WALL", (x, 0.5), (x, 20.0));
                }
                push("A-WALL", (x, 27.0), (x, 45.5));
            }
            if x0 > 30.0 {
                push("A-WALL", (x0, 8.0), (x1, 8.0));
                push("A-WALL", (x0, 11.0), (x1, 11.0));
            }
        }
        if let Some(layer) = grid {
            push(layer, (20.0, -4.0), (20.0, 50.0));
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
        (pl, notes)
    }

    /// Q6726: demising walls lined up across a double-loaded corridor, each stopping at a
    /// corridor wall, are two walls each: no wall element runs across the corridor, and no header
    /// (bulkhead) or door/window is built in the corridor between them, with or without a grid
    /// line on their axis (on its own layer or among the wall lines, as a flattened print draws
    /// it), whether the corridor walls are drawn whole or unit by unit. Before, the gap between the
    /// two demising walls (the corridor's width plus its walls) was taken as a cased opening in one
    /// wall and got a header across the corridor at the door head.
    #[test]
    fn demising_walls_lined_up_across_a_corridor_are_not_bridged() {
        for (grid, pieces) in [(None, false), (Some("S-GRID"), false), (Some("A-WALL"), false), (None, true), (Some("A-WALL"), true)] {
            let (pl, notes) = plan_corridor(grid, pieces);
            let case = format!("grid {grid:?}, corridor walls in pieces {pieces}");
            // In the corridor's air: x on a demising axis, y between the corridor walls' faces.
            let in_corridor = |p: Vec2| (20.5 * 12.0..=26.5 * 12.0).contains(&p.y);
            for x in [20.0 * 12.0, 40.0 * 12.0] {
                let on_axis = |w: &PlanWall| (w.a.x - x).abs() < 3.0 && (w.b.x - x).abs() < 3.0;
                // A wall on the axis covering the corridor's middle.
                let across: Vec<_> =
                    pl.walls.iter().filter(|w| on_axis(w) && w.a.y.min(w.b.y) < 23.5 * 12.0 && w.a.y.max(w.b.y) > 23.5 * 12.0).collect();
                assert!(across.is_empty(), "{case}: no wall across the corridor at x {x}: {:?} {notes:?}", wall_lines(&pl));
                // Headers, sills or fills in the corridor on the axis.
                let boxes: Vec<_> = pl
                    .walls
                    .iter()
                    .flat_map(|w| w.extra.iter())
                    .filter(|(a, b, ..)| {
                        (a.x - x).abs() < 3.0 && (b.x - x).abs() < 3.0 && (in_corridor(*a) || in_corridor(*b) || in_corridor(a.mid(*b)))
                    })
                    .collect();
                assert!(boxes.is_empty(), "{case}: no header across the corridor at x {x}: {boxes:?} {:?} {notes:?}", wall_lines(&pl));
                let leaves: Vec<_> = pl.leaves.iter().filter(|l| (l.a.x - x).abs() < 6.0 && in_corridor(l.a.mid(l.b))).collect();
                assert!(
                    leaves.is_empty(),
                    "{case}: no door or window in the corridor at x {x}: {:?}",
                    leaves.iter().map(|l| (l.a, l.b)).collect::<Vec<_>>()
                );
                // Both demising walls are built, up to the corridor walls (the one with the
                // cased opening either side of it).
                let spans: &[(f64, f64)] = if x > 300.0 { &[(1.0, 7.5), (11.5, 19.0), (28.0, 44.0)] } else { &[(1.0, 19.0), (28.0, 44.0)] };
                for &(lo, hi) in spans {
                    assert!(
                        pl.walls.iter().any(|w| on_axis(w) && w.a.y.min(w.b.y) <= lo * 12.0 && w.a.y.max(w.b.y) >= hi * 12.0),
                        "{case}: the demising wall at x {x}, y {lo}–{hi} built: {:?} {notes:?}",
                        wall_lines(&pl)
                    );
                }
            }
            // The cased opening drawn in a demising wall, nothing crossing it, keeps its header
            // and is listed with its reason.
            let header = pl.walls.iter().flat_map(|w| w.extra.iter()).any(|(a, b, lo, _)| {
                (a.x - 480.0).abs() < 3.0
                    && (a.y.min(b.y) - 96.0).abs() < 1.0
                    && (a.y.max(b.y) - 132.0).abs() < 1.0
                    && (*lo - pl.door_head).abs() < 1e-6
            });
            assert!(header, "{case}: the cased opening keeps its header: {:?} {notes:?}", wall_lines(&pl));
            assert!(
                notes.iter().any(|n| n.contains("1 gaps in a wall with no door or window") && n.contains("36 in")),
                "{case}: the cased opening listed: {notes:?}"
            );
            // The grid line is no wall: nothing stands outside the shell on its axis.
            assert!(
                !pl.walls.iter().any(|w| w.a.y.min(w.b.y) < -1.0 || w.a.y.max(w.b.y) > 47.0 * 12.0),
                "{case}: no wall from the grid line past the shell: {:?}",
                wall_lines(&pl)
            );
        }
    }

    /// Q6881: an OCR reading the PDF import kept for review is no window's mark; the same mark on
    /// a drawing layer is one.
    #[test]
    fn an_ocr_reading_kept_for_review_is_no_window_mark() {
        let mut d = Drawing::default();
        for (layer, x) in [("TEXT", 10.0), (cadaddy_io::pdf_read::OCR_REVIEW_LAYER, 50.0)] {
            let t = cadaddy_doc::Text {
                insert: Vec3::new(x, 10.0, 0.0),
                align_pt: None,
                height: 3.0,
                value: "W5".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::default(),
                valign: cadaddy_doc::VAlign::default(),
            };
            d.add(&cadaddy_doc::Space::Model, Common { layer: layer.into(), ..Common::default() }, EntityKind::Text(t)).ok();
        }
        let ents: Vec<&Arc<Entity>> = d.model.iter().collect();
        let marks: Vec<(f64, String)> = window_marks_drawn(&d, None, &ents).into_iter().map(|(at, m)| (at.x, m)).collect();
        assert_eq!(marks, [(10.0, "W5".to_string())]);
    }

    #[test]
    fn window_marks_are_a_window_prefix_and_a_number_or_a_schedule_rows_mark() {
        for m in ["W5", "w2", "W-3", "W.4", "W12A", "WIN5", "WDW 6".replace(' ', "").as_str(), " W7 "] {
            assert!(is_window_mark(m, &[]), "{m}");
        }
        for m in ["W", "W1234", "W1AB", "WD1", "D1", "R12", "WALL", "W-", "WINDOW", "", "W5 W6"] {
            assert!(!is_window_mark(m, &[]), "{m}");
        }
        // A schedule's own window marks, whatever their form.
        assert!(is_window_mark("A", &["A".into(), "B".into()]) && is_window_mark("b", &["A".into(), "B".into()]));
        assert!(!is_window_mark("C", &["A".into(), "B".into()]));
    }

    #[test]
    fn a_tag_marks_its_gap_and_a_wider_gap_holds_its_types_width() {
        let k = 1.0;
        // Three gaps in a line (inches): two 72" and a 108" one.
        let gaps = vec![
            (Vec2::new(0.0, 0.0), Vec2::new(72.0, 0.0), 6.0),
            (Vec2::new(200.0, 0.0), Vec2::new(272.0, 0.0), 6.0),
            (Vec2::new(400.0, 0.0), Vec2::new(508.0, 0.0), 6.0),
        ];
        let tag = |x: f64, mark: &str, width: Option<f64>| WindowTag { at: Vec2::new(x, -30.0), mark: mark.into(), width, types_only: false };
        let fit = |gap: usize, width: f64| Some(TagFit { gap, width });
        // W5 by each 72" gap, and one by the 108" gap: W5 is the 72" window, and the wider gap
        // holds a 72" W5 in its middle (Q6311: the plan's opening wider than its window).
        let tags = vec![tag(36.0, "W5", None), tag(236.0, "W5", None), tag(420.0, "W5", None)];
        let f = window_tag_fits(&tags, &gaps, k);
        assert_eq!(f.per_tag, vec![fit(0, 72.0), fit(1, 72.0), fit(2, 72.0)]);
        assert_eq!(f.width_of("W5"), Some(72.0));
        // A mark by one gap only is that gap's, at its width.
        assert_eq!(window_tag_fits(&[tag(420.0, "W2", None)], &gaps, k).per_tag, vec![fit(2, 108.0)]);
        // The schedule's width decides when there is one: a narrower gap is no window of it.
        let f = window_tag_fits(&[tag(420.0, "W3", Some(108.0)), tag(36.0, "W3", Some(108.0))], &gaps, k);
        assert_eq!(f.per_tag, vec![fit(2, 108.0), None]);
        // A tag between two gaps marks the nearer only.
        assert_eq!(window_tag_fits(&[tag(100.0, "W4", None)], &gaps, k).per_tag, vec![fit(0, 72.0)]);
        // A wider gap another tag fits is that tag's.
        let f = window_tag_fits(&[tag(420.0, "W7", Some(108.0)), tag(430.0, "W5", Some(72.0))], &gaps, k);
        assert_eq!(f.per_tag, vec![fit(2, 108.0), None]);
        // Out of reach of every gap: none, and no width read for its mark.
        let far = window_tag_fits(&[WindowTag { at: Vec2::new(36.0, -200.0), mark: "W5".into(), width: None, types_only: false }], &gaps, k);
        assert_eq!((far.width_of("W5"), far.per_tag), (None, vec![None]));
        assert!(window_tag_fits(&tags, &[], k).per_tag.iter().all(Option::is_none));
    }
    /// Q6297: a slot between two pieces of one wall line narrower than the smallest opening is
    /// built solid (a mullion, a post); one an opening's width, a hair, a tee or a parallel wall
    /// beside it is not.
    #[test]
    fn narrow_slots_close_mullion_gaps_only() {
        let k = 1.0;
        let walls = vec![
            plan_wall((0.0, 0.0), (30.0, 0.0)),
            // A 2" mullion slot, the next piece drawn backwards.
            plan_wall((62.0, 0.0), (32.0, 0.0)),
            // A 36" door's gap: an opening, left open.
            plan_wall((98.0, 0.0), (130.0, 0.0)),
            // A hair apart: one wall already.
            plan_wall((130.005, 0.0), (160.0, 0.0)),
            // A parallel wall 24" off the line, and a tee across its end: no slot.
            plan_wall((0.0, 24.0), (30.0, 24.0)),
            plan_wall((161.0, -20.0), (161.0, 20.0)),
        ];
        let grid = WallGrid::build(&walls, 48.0);
        let slots = narrow_slots(&walls, &grid, 18.0, k);
        assert_eq!(slots.len(), 1, "{slots:?}");
        let (_, a, b) = slots[0];
        let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
        assert!((lo - 30.0).abs() < 1e-6 && (hi - 32.0).abs() < 1e-6 && a.y.abs() < 1e-6, "{slots:?}");
    }

    /// Q6297: two walls at a corner that both stop short of it (a corner post between them) run
    /// on to it; walls in line, a wall whose crossing is past the reach and a tee are left alone.
    #[test]
    fn close_corners_runs_walls_on_to_a_post_corner_only() {
        let mut walls = vec![
            // An L: the side wall stops 6" short, the frame 8" short of their crossing at (0, 0).
            plan_wall((0.0, 120.0), (0.0, 6.0)),
            plan_wall((8.0, 0.0), (120.0, 0.0)),
            // Far apart: their crossing 40" past both ends, beyond the reach.
            plan_wall((300.0, 200.0), (300.0, 40.0)),
            plan_wall((340.0, 0.0), (500.0, 0.0)),
            // In line: no corner.
            plan_wall((600.0, 0.0), (700.0, 0.0)),
            plan_wall((706.0, 0.0), (800.0, 0.0)),
        ];
        assert_eq!(close_corners(&mut walls, 12.0), 1, "{:?}", walls.iter().map(|w| (w.a, w.b)).collect::<Vec<_>>());
        // The side wall now reaches the frame's centre line plus half its thickness, the frame the
        // side wall's.
        assert!(walls[0].b.dist(Vec2::new(0.0, -3.0)) < 1e-6, "{:?}", walls[0].b);
        assert!(walls[1].a.dist(Vec2::new(-3.0, 0.0)) < 1e-6, "{:?}", walls[1].a);
        assert!(walls[2].b.dist(Vec2::new(300.0, 40.0)) < 1e-9 && walls[3].a.dist(Vec2::new(340.0, 0.0)) < 1e-9);
        assert!(walls[4].b.dist(Vec2::new(700.0, 0.0)) < 1e-9 && walls[5].a.dist(Vec2::new(706.0, 0.0)) < 1e-9);
    }

    /// Q6637: a 40' × 30' building (6" walls; units inches), a partition across it with a door,
    /// and a kitchen's equipment drawn on the plan in its east half: shelving units as closed
    /// outlines 18" and 12" deep, an L of two units meeting at a corner, a row of three, a 6"
    /// box drawn line by line, a prep table's outline 2' deep with its shelf's line inside. The
    /// walls planned there, and the notes.
    fn planned_kitchen() -> (Vec<PlanWall>, Vec<String>) {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        let outline = |pts: &[(f64, f64)]| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| outline(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
        // The shell: its outside and inside faces.
        add(rect(0.0, 0.0, 480.0, 360.0));
        add(rect(6.0, 6.0, 474.0, 354.0));
        // The partition at x = 240, 4½" thick, broken for a 3' door hung at its lower piece's end.
        for x in [237.75, 242.25] {
            add(line((x, 6.0), (x, 150.0)));
            add(line((x, 186.0), (x, 354.0)));
        }
        add(EntityKind::Arc(cadaddy_doc::Arc { center: Vec3::new(240.0, 150.0, 0.0), radius: 36.0, start: 0.0, end: std::f64::consts::FRAC_PI_2 }));
        // The kitchen: shelving 18" x 4', an L of 12" units, a row of three 2' units.
        add(rect(300.0, 90.0, 348.0, 108.0));
        add(rect(300.0, 200.0, 360.0, 212.0));
        add(rect(348.0, 150.0, 360.0, 200.0));
        for x in [300.0, 330.0, 360.0] {
            add(rect(x, 270.0, x + 24.0, 282.0));
        }
        // A 6" x 30" box drawn line by line.
        for (a, b) in [((420.0, 60.0), (420.0, 90.0)), ((426.0, 60.0), (426.0, 90.0)), ((420.0, 60.0), (426.0, 60.0)), ((420.0, 90.0), (426.0, 90.0))]
        {
            add(line(a, b));
        }
        // A prep table 2' x 6' with its undershelf's line 10" in.
        add(rect(380.0, 140.0, 452.0, 164.0));
        add(line((380.0, 150.0), (452.0, 150.0)));
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
        (walls, notes)
    }

    #[test]
    fn a_kitchens_shelving_and_equipment_standing_free_are_no_walls() {
        let (walls, notes) = planned_kitchen();
        let listed = || walls.iter().map(|w| format!("{:?}-{:?} {:.1}", w.a, w.b, w.thickness)).collect::<Vec<_>>().join("; ");
        let mid = |w: &PlanWall| w.a.mid(w.b);
        // Nothing in the kitchen but the shell: the equipment is no wall.
        let in_kitchen = walls.iter().filter(|w| {
            let m = mid(w);
            m.x > 260.0 && m.x < 465.0 && m.y > 20.0 && m.y < 340.0
        });
        assert_eq!(in_kitchen.count(), 0, "{}", listed());
        // The shell's four walls and the partition's two pieces, its door's hinge holding them.
        assert_eq!(walls.iter().filter(|w| (w.thickness - 6.0).abs() < 0.1 && w.a.dist(w.b) > 300.0).count(), 4, "{}", listed());
        assert_eq!(walls.iter().filter(|w| (w.thickness - 4.5).abs() < 0.1 && (mid(w).x - 240.0).abs() < 1.0).count(), 2, "{}", listed());
        assert_eq!(walls.len(), 6, "{}", listed());
        assert!(notes.iter().any(|n| n.contains("standing free inside the building")), "{notes:?}");
    }

    /// Q6670: a 40' × 30' building (6" walls; units inches), a partition across it with a door.
    /// In its east half a kitchen's equipment stands against the walls, each piece joined to one:
    /// three 12" x 30" units off the north wall, a 12" block 34" out from the south wall, a 4' x
    /// 5' box of 4" sides against the east wall, an 8" L off the partition and an 18" shelf along
    /// the north wall's face. In its west half, a closet against the north wall (4½" walls, a door
    /// in its front) and a 5' x 5' room against the west wall, its name lettered inside when
    /// `named`. The walls planned there, and the notes.
    fn planned_kitchen_against_walls(named: bool) -> (Vec<PlanWall>, Vec<String>) {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        let outline = |pts: &[(f64, f64)]| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| outline(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
        add(rect(0.0, 0.0, 480.0, 360.0));
        add(rect(6.0, 6.0, 474.0, 354.0));
        for x in [237.75, 242.25] {
            add(line((x, 6.0), (x, 150.0)));
            add(line((x, 186.0), (x, 354.0)));
        }
        add(EntityKind::Arc(cadaddy_doc::Arc { center: Vec3::new(240.0, 150.0, 0.0), radius: 36.0, start: 0.0, end: std::f64::consts::FRAC_PI_2 }));
        // The kitchen: units off the north wall, a block off the south wall.
        for x in [294.0, 324.0, 354.0] {
            add(rect(x, 324.0, x + 12.0, 354.0));
        }
        add(rect(300.0, 6.0, 312.0, 40.0));
        // A box of 4" sides, its back the east wall.
        for (a, b) in [
            ((474.0, 90.0), (430.0, 90.0)),
            ((430.0, 90.0), (430.0, 150.0)),
            ((430.0, 150.0), (474.0, 150.0)),
            ((474.0, 94.0), (434.0, 94.0)),
            ((434.0, 94.0), (434.0, 146.0)),
            ((434.0, 146.0), (474.0, 146.0)),
        ] {
            add(line(a, b));
        }
        // An 8" L off the partition: out 3'4", then down 2'.
        add(outline(&[(242.25, 254.0), (282.0, 254.0), (282.0, 222.0), (274.0, 222.0), (274.0, 246.0), (242.25, 246.0)]));
        // An 18" shelf 4' long along the north wall.
        add(rect(400.0, 336.0, 448.0, 354.0));
        // The closet: its sides, its front either side of a 30" door hung at the left piece's end.
        for (a, b) in [
            ((57.75, 291.75), (57.75, 354.0)),
            ((62.25, 296.25), (62.25, 354.0)),
            ((117.75, 296.25), (117.75, 354.0)),
            ((122.25, 291.75), (122.25, 354.0)),
            ((57.75, 291.75), (75.0, 291.75)),
            ((62.25, 296.25), (75.0, 296.25)),
            ((75.0, 291.75), (75.0, 296.25)),
            ((105.0, 291.75), (122.25, 291.75)),
            ((105.0, 296.25), (117.75, 296.25)),
            ((105.0, 291.75), (105.0, 296.25)),
        ] {
            add(line(a, b));
        }
        add(EntityKind::Arc(cadaddy_doc::Arc { center: Vec3::new(75.0, 294.0, 0.0), radius: 30.0, start: 0.0, end: std::f64::consts::FRAC_PI_2 }));
        // The small room against the west wall.
        for (a, b) in [
            ((6.0, 97.75), (68.25, 97.75)),
            ((6.0, 102.25), (63.75, 102.25)),
            ((6.0, 157.75), (63.75, 157.75)),
            ((6.0, 162.25), (68.25, 162.25)),
            ((63.75, 102.25), (63.75, 157.75)),
            ((68.25, 97.75), (68.25, 162.25)),
        ] {
            add(line(a, b));
        }
        if named {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(
                h,
                EntityKind::Text(cadaddy_doc::Text {
                    value: "STORAGE".into(),
                    insert: Vec3::new(20.0, 128.0, 0.0),
                    align_pt: None,
                    height: 6.0,
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "STANDARD".into(),
                    halign: cadaddy_doc::HAlign::default(),
                    valign: cadaddy_doc::VAlign::default(),
                }),
            );
            e.common.layer = "A-ANNO".into();
            d.model.push(e);
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
        (walls, notes)
    }

    /// Q6670: a wall filled solid along its body (its poché) is a cut wall; a floor's hatch
    /// round it, or a fill over a slanted wall, says nothing.
    #[test]
    fn a_wall_filled_along_its_body_is_poched() {
        let w = |a: (f64, f64), b: (f64, f64), t: f64| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: t,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        let stub = w((100.0, 300.0), (100.0, 246.0), 4.0);
        let own = [(Vec2::new(98.0, 246.0), Vec2::new(102.0, 300.0))];
        assert!(poched(&stub, &own, 1.0));
        // A fill over a third of it, a floor's hatch, nothing: not its poché.
        assert!(!poched(&stub, &[(Vec2::new(98.0, 280.0), Vec2::new(102.0, 300.0))], 1.0));
        assert!(!poched(&stub, &[(Vec2::new(0.0, 0.0), Vec2::new(480.0, 360.0))], 1.0));
        assert!(!poched(&stub, &[], 1.0));
        // Across the plan, and slanted.
        assert!(poched(&w((10.0, 50.0), (60.0, 50.0), 6.0), &[(Vec2::new(10.0, 47.0), Vec2::new(60.0, 53.0))], 1.0));
        assert!(!poched(&w((10.0, 10.0), (50.0, 50.0), 6.0), &[(Vec2::new(10.0, 10.0), Vec2::new(50.0, 50.0))], 1.0));
    }

    #[test]
    fn a_kitchens_equipment_against_the_walls_is_no_walls() {
        let (walls, notes) = planned_kitchen_against_walls(true);
        let listed = || walls.iter().map(|w| format!("{:?}-{:?} {:.1}", w.a, w.b, w.thickness)).collect::<Vec<_>>().join("; ");
        let mid = |w: &PlanWall| w.a.mid(w.b);
        let inside = |w: &PlanWall, x0: f64, x1: f64| {
            let m = mid(w);
            m.x > x0 && m.x < x1 && m.y > 8.0 && m.y < 352.0
        };
        // Nothing in the kitchen but the shell: the equipment against its walls is no wall.
        assert_eq!(walls.iter().filter(|w| inside(w, 245.0, 472.0)).count(), 0, "{}", listed());
        // The shell, the partition's two pieces, the closet's four (its door holds them) and the
        // named room's three stay.
        assert_eq!(walls.iter().filter(|w| (w.thickness - 6.0).abs() < 0.1 && w.a.dist(w.b) > 300.0).count(), 4, "{}", listed());
        assert_eq!(walls.iter().filter(|w| (w.thickness - 4.5).abs() < 0.1 && (mid(w).x - 240.0).abs() < 1.0).count(), 2, "{}", listed());
        assert_eq!(walls.iter().filter(|w| inside(w, 50.0, 130.0) && mid(w).y > 280.0).count(), 4, "{}", listed());
        assert_eq!(walls.iter().filter(|w| inside(w, 8.0, 70.0) && mid(w).y > 90.0 && mid(w).y < 170.0).count(), 3, "{}", listed());
        assert_eq!(walls.len(), 13, "{}", listed());
        assert!(notes.iter().any(|n| n.contains("hung on one wall line")), "{notes:?}");
        // Unnamed, with no door, the small room against the wall is a box of equipment.
        let (walls, _) = planned_kitchen_against_walls(false);
        assert_eq!(walls.iter().filter(|w| inside(w, 8.0, 70.0) && mid(w).y > 90.0 && mid(w).y < 170.0).count(), 0, "{}", listed());
        assert_eq!(walls.len(), 10);
    }

    /// Q6659: a 40' × 25' building (6" walls; units inches) printed with its reflected ceiling:
    /// a 6" partition between two rooms, a 2' ceiling grid in each room ending on the walls'
    /// faces, a 2' × 2' light fixture and a diffuser (its outline and three slot lines) set in the
    /// grid, a column grid line running through, out past the building. `grid`: the grid drawn
    /// in both directions (else none). The walls planned there, and the notes.
    fn planned_with_ceiling_grid(grid: bool) -> (Vec<PlanWall>, Vec<String>) {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        // The shell's faces and the partition's at x = 237 and 243.
        add(rect(0.0, 0.0, 480.0, 300.0));
        add(rect(6.0, 6.0, 474.0, 294.0));
        add(line((237.0, 6.0), (237.0, 294.0)));
        add(line((243.0, 6.0), (243.0, 294.0)));
        if grid {
            // Each room's grid: 2' apart, 14"-16" borders, the lines stopping on the walls' faces.
            for (x0, x1, first) in [(6.0, 237.0, 20.0), (243.0, 474.0, 259.0)] {
                let mut x = first;
                while x < x1 - 12.0 {
                    add(line((x, 6.0), (x, 294.0)));
                    x += 24.0;
                }
                let mut y = 22.0;
                while y < 282.0 {
                    add(line((x0, y), (x1, y)));
                    y += 24.0;
                }
            }
        }
        // The light fixture and the diffuser in room one's grid, and the diffuser's slots.
        add(rect(44.0, 118.0, 68.0, 142.0));
        add(rect(92.0, 118.0, 116.0, 142.0));
        for y in [124.0, 130.0, 136.0] {
            add(line((92.0, y), (116.0, y)));
        }
        // A column grid line through the building, out to its bubble.
        add(line((140.0, -120.0), (140.0, 420.0)));
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
        (walls, notes)
    }

    #[test]
    fn a_ceiling_grid_printed_on_the_plan_is_no_walls() {
        let (walls, notes) = planned_with_ceiling_grid(true);
        let listed = || walls.iter().map(|w| format!("{:?}-{:?} {:.1}", w.a, w.b, w.thickness)).collect::<Vec<_>>().join("; ");
        // The shell's four walls and the partition, 6" each; nothing paired with a grid line
        // (the fixtures' edges, the column grid line, the walls' faces 14"-16" from a border line).
        assert!(walls.iter().all(|w| (w.thickness - 6.0).abs() < 0.1), "{}", listed());
        assert_eq!(
            walls.iter().filter(|w| w.a.dist(w.b) > 280.0 && (w.a.x - 240.0).abs() < 1.0 && (w.b.x - 240.0).abs() < 1.0).count(),
            1,
            "the partition: {}",
            listed()
        );
        let length: f64 = walls.iter().map(|w| w.a.dist(w.b)).sum();
        let (bare, bare_notes) = planned_with_ceiling_grid(false);
        let bare_length: f64 = bare.iter().map(|w| w.a.dist(w.b)).sum();
        // The same walls as the plan without its ceiling grid.
        assert_eq!(walls.len(), bare.len(), "{} against {bare_notes:?}", listed());
        assert!((length - bare_length).abs() < 12.0, "{length} against {bare_length}: {}", listed());
        assert!(notes.iter().any(|n| n.contains("lines of a grid drawn over the floor")), "{notes:?}");
    }

    /// Q6583: a one-room-deep building (40' × 16', 6" walls; units inches) with what a plan
    /// draws beside its walls: a counter (a closed 24"-deep outline against the back wall, the
    /// line of its top 3" in from its front edge), a chase (two walls 17" apart, their faces 4"
    /// and 6" apart), and a wall read twice (four lines: two 3" readings 2" apart). The walls
    /// planned there.
    fn planned_small_building() -> Vec<PlanWall> {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        let outline = |pts: &[(f64, f64)]| {
            EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: pts
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            })
        };
        // The shell: its outside and inside faces.
        add(outline(&[(0.0, 0.0), (480.0, 0.0), (480.0, 192.0), (0.0, 192.0)]));
        add(outline(&[(6.0, 6.0), (474.0, 6.0), (474.0, 186.0), (6.0, 186.0)]));
        // The counter: 8' long, 24" deep against the back (north) wall's inside face; its top's
        // line 3" in from its front edge.
        add(outline(&[(48.0, 162.0), (144.0, 162.0), (144.0, 186.0), (48.0, 186.0)]));
        add(line((48.0, 165.0), (144.0, 165.0)));
        // The chase: a 4" wall and a 6" wall 17" apart, off the south wall's inside face, longer
        // than a room's side (shorter, with free ends and no wall type, they would be equipment
        // hung on the wall: Q6670).
        for x in [240.0, 244.0, 261.0, 267.0] {
            add(line((x, 6.0), (x, 110.0)));
        }
        // One wall read twice: lines 2", 1" and 2" apart.
        for x in [360.0, 362.0, 363.0, 365.0] {
            add(line((x, 6.0), (x, 110.0)));
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        plan_level(&d, &g, &level, 12.0, &mut Vec::new()).walls
    }

    #[test]
    fn casework_the_air_in_a_chase_and_a_wall_read_twice_are_no_more_walls() {
        let walls = planned_small_building();
        let mid_x = |w: &PlanWall| (w.a.x + w.b.x) / 2.0;
        let mid_y = |w: &PlanWall| (w.a.y + w.b.y) / 2.0;
        let listed = || walls.iter().map(|w| format!("{:?}-{:?} {:.1}", w.a, w.b, w.thickness)).collect::<Vec<_>>().join("; ");
        // The shell's four walls.
        let shell = walls.iter().filter(|w| (w.thickness - 6.0).abs() < 0.1 && (w.a.dist(w.b) > 150.0)).count();
        assert_eq!(shell, 4, "{}", listed());
        // Nothing inside the counter's outline: its edge and its top's line are the counter's.
        assert!(!walls.iter().any(|w| (48.0..=144.0).contains(&mid_x(w)) && mid_y(w) > 158.0 && mid_y(w) < 184.0), "{}", listed());
        // The chase: its two walls, not the 17" of air between them.
        let short = |w: &PlanWall| w.a.dist(w.b) < 150.0;
        let chase: Vec<&PlanWall> = walls.iter().filter(|w| short(w) && (238.0..=270.0).contains(&mid_x(w)) && mid_y(w) < 120.0).collect();
        assert_eq!(chase.len(), 2, "{}", listed());
        assert!(chase.iter().all(|w| w.thickness < 7.0), "{}", listed());
        // The wall read twice: one wall.
        assert_eq!(walls.iter().filter(|w| short(w) && (358.0..=367.0).contains(&mid_x(w)) && mid_y(w) < 120.0).count(), 1, "{}", listed());
        assert_eq!(walls.len(), 7, "{}", listed());
    }

    #[test]
    fn walls_back_to_back_stay_two_and_a_closet_drawn_as_one_outline_keeps_its_walls() {
        // Two walls sharing a face (6" and 4", touching): two walls, not one.
        let w = |a: (f64, f64), b: (f64, f64), t: f64| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: t,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        assert!(!same_wall(&w((0.0, 3.0), (100.0, 3.0), 6.0), &w((0.0, 8.0), (100.0, 8.0), 4.0), 1.0));
        // Two readings whose bodies overlap: one.
        assert!(same_wall(&w((0.0, 1.5), (100.0, 1.5), 3.0), &w((0.0, 3.5), (100.0, 3.5), 3.0), 1.0));
        // A U of walls round a 30" closet drawn as one outline (its own sides pair as the walls):
        // deeper than a wall, no deeper than casework, but its walls are its own sides.
        let pts = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(40.0, 40.0),
            Vec2::new(36.0, 40.0),
            Vec2::new(36.0, 4.0),
            Vec2::new(4.0, 4.0),
            Vec2::new(4.0, 40.0),
            Vec2::new(0.0, 40.0),
        ];
        let segs: Vec<crate::cmd::perceive::geometry::Seg> = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .map(|(a, b)| crate::cmd::perceive::geometry::Seg {
                a: *a,
                b: *b,
                layer: "A-WALL".into(),
                outline_width: 4.0,
                unit_run: false,
                weight: 0,
            })
            .collect();
        let lim = crate::cmd::perceive::geometry::Limits { min_thick: 2.5, max_thick: 20.0, min_len: 12.0 };
        let mut found = crate::cmd::perceive::geometry::pairs(&Drawing::new_imperial(), &segs, &lim);
        let before = found.len();
        assert!(before >= 3, "{before}");
        let n = crate::cmd::perceive::geometry::drop_casework_pairs(&segs, &mut found, std::slice::from_ref(&pts), 1.0);
        assert_eq!((n, found.len()), (0, before));
    }

    /// Q6939: a piece of the building's outside wall standing apart from the rest across
    /// openings wider than the walls' link (a 15' west wall between storefront gaps) stays
    /// however many partitions the rest holds: they add nothing to the building's outline, so
    /// they raise no bar for it. A short piece far off still goes.
    #[test]
    fn an_outside_wall_piece_apart_stays_however_many_partitions_inside() {
        let w = |a: (f64, f64), b: (f64, f64)| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 6.0,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        // A 50' x 20' building (inches), its west 10' open but for a 15' piece of wall.
        let mut walls = vec![w((120.0, 0.0), (600.0, 0.0)), w((120.0, 240.0), (600.0, 240.0)), w((600.0, 0.0), (600.0, 240.0))];
        let west = w((0.0, 30.0), (0.0, 210.0));
        walls.push(west.clone());
        let stray = w((1500.0, 1500.0), (1600.0, 1500.0));
        walls.push(stray.clone());
        for partitions in [0u32, 6] {
            let mut plan = walls.clone();
            for i in 0..partitions {
                let x = 180.0 + 60.0 * f64::from(i);
                plan.push(w((x, 0.0), (x, 240.0)));
            }
            keep_building(&mut plan, [-500.0, -500.0, 2000.0, 2000.0], 12.0, &[]);
            let has = |p: &PlanWall| plan.iter().any(|x| x.a == p.a && x.b == p.b);
            assert!(has(&west), "{partitions} partitions: the west wall stays: {:?}", plan.iter().map(|x| (x.a, x.b)).collect::<Vec<_>>());
            assert!(!has(&stray), "{partitions} partitions: the stray goes");
            assert_eq!(plan.len(), 4 + partitions as usize, "{partitions} partitions");
        }
    }

    #[test]
    fn a_stack_of_rows_beside_the_plan_is_no_building_but_a_side_alone_stays() {
        let w = |a: (f64, f64), b: (f64, f64)| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 6.0,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        // Rooms 10' square in a 3 x 2 grid (inches), on a 1,000" sheet region.
        let mut walls = Vec::new();
        for i in 0..=3 {
            let x = 120.0 * f64::from(i);
            walls.push(w((x, 0.0), (x, 120.0)));
            walls.push(w((x, 120.0), (x, 240.0)));
        }
        for j in 0..=2 {
            let y = 120.0 * f64::from(j);
            for i in 0..3 {
                walls.push(w((120.0 * f64::from(i), y), (120.0 * f64::from(i + 1), y)));
            }
        }
        let rooms = walls.len();
        // A table's rows beside it: three lines' pairs 8" apart, far off, one way.
        for k in 0..3 {
            let y = 700.0 + 8.0 * f64::from(k);
            walls.push(w((500.0, y), (800.0, y)));
        }
        keep_building(&mut walls, [0.0, 0.0, 1000.0, 1000.0], 12.0, &[]);
        assert_eq!(walls.len(), rooms, "the rows go, the rooms stay: {:?}", walls.iter().map(|x| (x.a, x.b)).collect::<Vec<_>>());
    }

    /// A level of walls in inches (12 a foot), its floor at `z0`: 7' door heads, 2'–7' windows.
    fn level_at(z0: f64, walls: Vec<PlanWall>) -> PlanLevel {
        PlanLevel {
            walls,
            leaves: Vec::new(),
            skipped: Vec::new(),
            z0,
            top: z0 + 238.8,
            door_head: 84.0,
            sill: 24.0,
            head: 84.0,
            k: 1.0,
            window_tally: WindowTally::default(),
            door_tags: doortags::DoorTagReport::default(),
            frames: Arc::default(),
            treads: Vec::new(),
            promotable: Vec::new(),
        }
    }

    /// A 6" wall from `a` to `b` (inches), up to `top`.
    fn plain_wall(a: (f64, f64), b: (f64, f64), top: f64) -> PlanWall {
        PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 6.0,
            top,
            source: Handle(1),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        }
    }

    /// An opening's leaf filling its frame `a`–`b`: a pane, or a door leaf standing open at `a`.
    fn leaf(a: (f64, f64), b: (f64, f64), window: bool) -> Leaf {
        let (a, b) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
        let open = if window { b } else { a + (b - a).perp() };
        Leaf {
            a,
            b: open,
            window,
            thickness: 6.0,
            source: Handle(2),
            head: None,
            sill: None,
            along: (!window).then(|| (b - a) * (1.0 / a.dist(b))),
            pair: None,
            frame: Some((a, b)),
            mark: None,
            basis: window.then_some(WindowBasis::Glazing),
            at_tag: None,
            lift: 0.0,
            storefront: None,
        }
    }

    /// Whether any box of `m` (8 vertices each) holds the point.
    fn solid_at(m: &Mesh, x: f64, y: f64, z: f64) -> bool {
        m.vertices.chunks(8).any(|b| {
            let lo = b.iter().fold((f64::MAX, f64::MAX, f64::MAX), |a, v| (a.0.min(v.x), a.1.min(v.y), a.2.min(v.z)));
            let hi = b.iter().fold((f64::MIN, f64::MIN, f64::MIN), |a, v| (a.0.max(v.x), a.1.max(v.y), a.2.max(v.z)));
            x > lo.0 && x < hi.0 && y > lo.1 && y < hi.1 && z > lo.2 && z < hi.2
        })
    }

    /// Q6451: a mezzanine's door in a wall of its own the storey builds full height goes to the
    /// storey's wall: cut there from the mezzanine's floor to its head, the leaf standing on that
    /// floor, on the storey's wall's centreline (the mezzanine's drawn 2" off it).
    #[test]
    fn a_mezzanine_door_in_a_removed_wall_is_cut_into_the_storey_wall() {
        let storey = level_at(0.0, vec![plain_wall((0.0, 0.0), (720.0, 0.0), 238.8)]);
        let mut mezz = level_at(120.0, Vec::new());
        mezz.leaves.push(leaf((1440.0, 2.0), (1476.0, 2.0), false));
        let gone = vec![plain_wall((1200.0, 2.0), (1920.0, 2.0), 238.8)];
        let mut planned = vec![(0, storey), (1, mezz)];
        let tall = [(Vec2::new(0.0, 0.0), Vec2::new(720.0, 0.0), 6.0)];
        let mut notes = Vec::new();
        rehost_mezzanine_openings(
            &mut planned,
            (1, Vec2::new(1200.0, 0.0), "M"),
            (0, Vec2::new(0.0, 0.0), "S"),
            (&[0], &tall),
            &gone,
            12.0,
            &mut notes,
        );
        assert!(planned[1].1.leaves.is_empty(), "nothing left on the mezzanine");
        let st = &planned[0].1;
        assert_eq!(st.leaves.len(), 1);
        let l = &st.leaves[0];
        assert!((l.lift - 120.0).abs() < 1e-9 && l.a.y.abs() < 1e-9 && (l.a.x - 240.0).abs() < 1e-9, "{:?} {}", l.a, l.lift);
        let c = &st.walls[0].cuts[0];
        assert!((c.s0 - 240.0).abs() < 1e-9 && (c.s1 - 276.0).abs() < 1e-9 && !c.window, "{c:?}");
        let meshes = st.meshes();
        let wall = &meshes.iter().find(|(p, ..)| *p == Part::Wall).unwrap().1;
        assert!(!solid_at(wall, 258.0, 0.0, 150.0), "the door's opening at the mezzanine");
        assert!(solid_at(wall, 258.0, 0.0, 60.0) && solid_at(wall, 258.0, 0.0, 220.0), "the wall under the mezzanine, over the door");
        let door = &meshes.iter().find(|(p, ..)| *p == Part::Door).unwrap().1;
        let zs = door.vertices.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v.z), hi.max(v.z)));
        assert!((zs.0 - 120.0).abs() < 1e-9 && (zs.1 - 204.0).abs() < 1e-9, "on the mezzanine's floor: {zs:?}");
        assert!(notes.iter().any(|n| n.contains("1 opening(s)") && n.contains("re-hosted")), "{notes:?}");
    }

    /// Q6451: an opening of a wall the storey builds where the storey has no wall to hold it
    /// (past the storey wall's end) is left out with a note, not left standing in the air.
    #[test]
    fn a_mezzanine_opening_with_no_storey_wall_is_left_out_with_a_note() {
        let storey = level_at(0.0, vec![plain_wall((0.0, 0.0), (720.0, 0.0), 238.8)]);
        let mut mezz = level_at(120.0, Vec::new());
        mezz.leaves.push(leaf((1940.0, 0.0), (1952.0, 0.0), true));
        // Its wall runs 40" past the storey's (97% along it: built by the storey).
        let gone = vec![plain_wall((1200.0, 0.0), (1960.0, 0.0), 238.8)];
        let mut planned = vec![(0, storey), (1, mezz)];
        let tall = [(Vec2::new(0.0, 0.0), Vec2::new(720.0, 0.0), 6.0)];
        let mut notes = Vec::new();
        rehost_mezzanine_openings(
            &mut planned,
            (1, Vec2::new(1200.0, 0.0), "M"),
            (0, Vec2::new(0.0, 0.0), "S"),
            (&[0], &tall),
            &gone,
            12.0,
            &mut notes,
        );
        assert!(planned[0].1.leaves.is_empty() && planned[1].1.leaves.is_empty() && planned[0].1.walls[0].cuts.is_empty());
        assert!(notes.iter().any(|n| n.contains("1 opening(s)") && n.contains("left out")), "{notes:?}");
    }

    /// Q6451: openings stacked in one stretch of wall (a storey's window under a mezzanine's
    /// re-hosted there) are both open, the wall solid between them.
    #[test]
    fn stacked_openings_in_one_wall_stretch_are_both_open() {
        let mut w = plain_wall((0.0, 0.0), (720.0, 0.0), 238.8);
        w.cuts.push(Cut { s0: 240.0, s1: 288.0, window: true, head: None, sill: None, lift: 0.0 });
        w.cuts.push(Cut { s0: 248.0, s1: 280.0, window: true, head: Some(84.0), sill: Some(24.0), lift: 120.0 });
        let pl = level_at(0.0, vec![w]);
        let meshes = pl.meshes();
        let wall = &meshes.iter().find(|(p, ..)| *p == Part::Wall).unwrap().1;
        for (x, z, open) in
            [(264.0, 50.0, true), (264.0, 100.0, false), (264.0, 170.0, true), (264.0, 220.0, false), (244.0, 170.0, false), (244.0, 50.0, true)]
        {
            assert_eq!(!solid_at(wall, x, 0.0, z), open, "at x {x}, z {z}");
        }
        assert!(solid_at(wall, 100.0, 0.0, 170.0) && solid_at(wall, 500.0, 0.0, 50.0), "the wall beside them");
    }

    /// Q6764: a 30' × 20' room of 6" walls (heavy outlines, 0.50 mm) cut in two by a partition
    /// drawn as `lines` (x in inches, pen in hundredths of a millimetre) from the room's south
    /// face to its north face.
    fn room_with_partition(lines: &[(f64, u16)]) -> Drawing {
        let mut d = Drawing::new_imperial();
        let mut add = |a: (f64, f64), b: (f64, f64), pen: u16| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let line = cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
            let mut e = Entity::new(h, EntityKind::Line(line));
            e.common.layer = "A-WALL".into();
            e.common.lineweight = cadaddy_doc::Lineweight::Mm100(pen);
            d.model.push(e);
        };
        for (x0, y0, x1, y1) in [(0.0, 0.0, 360.0, 240.0), (6.0, 6.0, 354.0, 234.0)] {
            add((x0, y0), (x1, y0), 50);
            add((x1, y0), (x1, y1), 50);
            add((x1, y1), (x0, y1), 50);
            add((x0, y1), (x0, y0), 50);
        }
        for &(x, pen) in lines {
            add((x, 6.0), (x, 234.0), pen);
        }
        d
    }

    /// The partition's wall as [`room_with_partition`]'s plan builds it (its centre's x and its
    /// thickness, inches), tagged with the 7¼" type `P7` (⅝" board, ½" resilient channel, a 2x6,
    /// ⅝" board) when `typed`, and the build's notes.
    fn partition_built(lines: &[(f64, u16)], typed: bool) -> (Option<(f64, f64)>, Vec<String>) {
        let d = room_with_partition(lines);
        let layer = |m: &str, t: f64, side: &str, cat: &str| json!({"material": m, "thickness_in": t, "side": side, "category": cat});
        let marks = if typed { json!([{"level": "L1", "a": [183.5, 6.0], "b": [183.5, 234.0], "wall_type": "P7"}]) } else { json!([]) };
        let spec: cadaddy_walk3d::BuildingSpec = serde_json::from_value(json!({
            "units_per_foot": 12.0,
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X"}],
            "wall_types": [
                {"name": "X", "thickness_in": 6, "from": "pairs"},
                {"name": "P7", "thickness_in": 7.25, "from": "pairs", "assembly": {"tag": "P7", "layers": [
                    layer("5/8\" gypsum board", 0.625, "side1", "board"),
                    layer("1/2\" resilient channel", 0.5, "side1", "furring"),
                    layer("2x6 wood studs", 5.5, "core", "framing"),
                    layer("5/8\" gypsum board", 0.625, "side2", "board")
                ]}}
            ],
            "walls": marks
        }))
        .unwrap();
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: Some(spec) };
        let mut notes = Vec::new();
        let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
        let part = walls.iter().find(|w| (w.a.x - w.b.x).abs() < 1.0 && w.a.x > 170.0 && w.a.x < 200.0).map(|w| ((w.a.x + w.b.x) / 2.0, w.thickness));
        (part, notes)
    }

    #[test]
    fn a_walls_faces_are_its_heavy_outline_and_thin_lines_inside_are_its_layers() {
        // Q6764: two heavy lines 7¼" apart (the type's total), a thin resilient channel line ⅝"
        // in from one and a thin stud face 1⅛" in from the other. The wall is 7¼" with its faces
        // on the heavy lines (it was 6⅛", one face on the thin stud line), typed or not.
        let drawn = [(180.0, 50), (180.625, 18), (186.125, 18), (187.25, 50)];
        for typed in [false, true] {
            let (w, notes) = partition_built(&drawn, typed);
            let (x, t) = w.unwrap_or_else(|| panic!("typed {typed}: no partition {notes:#?}"));
            assert!((t - 7.25).abs() < 0.01 && (x - 183.625).abs() < 0.01, "typed {typed}: centre {x}, {t}\" thick {notes:#?}");
        }
        // One heavy line left out of the print (its face not drawn): the heavy face stays where
        // it is drawn and the type's 7¼" is laid from it, the wall reported.
        let (w, notes) = partition_built(&drawn[..3], true);
        let (x, t) = w.unwrap_or_else(|| panic!("no partition {notes:#?}"));
        assert!((t - 7.25).abs() < 0.01 && (x - 183.625).abs() < 0.01, "centre {x}, {t}\" thick {notes:#?}");
        assert!(notes.iter().any(|n| n.contains("one face on a heavy outline line") && n.contains("1 walls")), "{notes:#?}");
        // Only the thin layer lines drawn: no face known, the type's 7¼" centred on them.
        let (w, notes) = partition_built(&drawn[1..3], true);
        let (x, t) = w.unwrap_or_else(|| panic!("no partition {notes:#?}"));
        assert!((t - 7.25).abs() < 0.01 && (x - 183.375).abs() < 0.01, "centre {x}, {t}\" thick {notes:#?}");
        assert!(notes.iter().any(|n| n.contains("centred on the drawn centre") && n.contains("1 walls")), "{notes:#?}");
        // Two heavy lines 6⅛" apart under a 7¼" type: the drawn faces stay, the wall reported.
        let (w, notes) = partition_built(&[(180.0, 50), (186.125, 50)], true);
        let (x, t) = w.unwrap_or_else(|| panic!("no partition {notes:#?}"));
        assert!((t - 6.125).abs() < 0.01 && (x - 183.0625).abs() < 0.01, "centre {x}, {t}\" thick {notes:#?}");
        assert!(notes.iter().any(|n| n.contains("both faces heavy outline lines") && n.contains("1 walls")), "{notes:#?}");
        // A print in one pen (no weights to tell a layer line by): read as before.
        let (w, notes) = partition_built(&[(180.0, 50), (180.625, 50), (186.125, 50), (187.25, 50)], false);
        assert!(w.is_some(), "{notes:#?}");
    }

    /// Two rooms side by side in a 24' × 30' box of 6" walls (feet; face lines on A-WALL), the
    /// partition between them (6" thick, centred on x 12) drawn as the `pieces` (y from–to), with
    /// `extra` objects added: the level planned.
    fn plan_two_rooms(pieces: &[(f64, f64)], extra: Vec<(&str, EntityKind)>) -> (PlanLevel, Vec<String>) {
        let mut d = Drawing::new_imperial();
        let push = |d: &mut Drawing, layer: &str, kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = layer.into();
            d.model.push(e);
        };
        let outer = [((0.0, 0.0), (24.0, 0.0)), ((24.0, 0.0), (24.0, 30.0)), ((24.0, 30.0), (0.0, 30.0)), ((0.0, 30.0), (0.0, 0.0))];
        let inner = [((0.5, 0.5), (23.5, 0.5)), ((23.5, 0.5), (23.5, 29.5)), ((23.5, 29.5), (0.5, 29.5)), ((0.5, 29.5), (0.5, 0.5))];
        for (a, b) in outer.into_iter().chain(inner) {
            push(&mut d, "A-WALL", line_ft(a, b));
        }
        for &(y0, y1) in pieces {
            for x in [11.75, 12.25] {
                push(&mut d, "A-WALL", line_ft((x, y0), (x, y1)));
            }
        }
        for (layer, kind) in extra {
            push(&mut d, layer, kind);
        }
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        let mut notes = Vec::new();
        let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
        (pl, notes)
    }

    /// The partition's line drawn dashed (6" dashes, 3" spaces) on both faces from `y0` to `y1`
    /// (feet), on `layer`: a wall overhead.
    fn dashed_faces(layer: &'static str, y0: f64, y1: f64) -> Vec<(&'static str, EntityKind)> {
        let mut out = Vec::new();
        for x in [11.75, 12.25] {
            let mut y = y0;
            while y + 0.5 <= y1 + 1e-9 {
                out.push((layer, line_ft((x, y), (x, y + 0.5))));
                y += 0.75;
            }
        }
        out
    }

    /// What the planned level builds over the partition's line from `y0` to `y1` (feet): the
    /// lowest and highest of the wall faces spanning it (inches), and their walls' tags.
    fn built_over(pl: &PlanLevel, y0: f64, y1: f64) -> Option<(f64, f64, Vec<String>)> {
        let mut out: Option<(f64, f64, Vec<String>)> = None;
        for (part, m, _, tags, _) in pl.meshes() {
            if part != Part::Wall {
                continue;
            }
            for f in &m.faces {
                let vs: Vec<Vec3> = f.v.iter().filter_map(|&i| m.vertices.get(i as usize).copied()).collect();
                let (lo_y, hi_y) = vs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.y), b.max(v.y)));
                let on_line = vs.iter().all(|v| v.x >= 138.0 && v.x <= 150.0);
                if on_line && lo_y <= y0 * 12.0 + 1.0 && hi_y >= y1 * 12.0 - 1.0 && lo_y >= y0 * 12.0 - 7.0 && hi_y <= y1 * 12.0 + 7.0 {
                    let (lo, hi) = vs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
                    let o = out.get_or_insert((lo, hi, tags.clone()));
                    o.0 = o.0.min(lo);
                    o.1 = o.1.max(hi);
                }
            }
        }
        out
    }

    /// Q6823: a dashed pair of lines over a wide opening, noted as wall above, is a wall from the
    /// opening's head up to the ceiling, the opening below left open. Before, the dashes were taken
    /// out as overhead lines and nothing was built: the opening stood full height.
    #[test]
    fn a_dashed_outline_noted_wall_above_is_built_over_the_opening() {
        // The partition stops 6' short of the far wall (y 23.5 to 29.5 open), the dashed outline
        // over that opening on the wall layer (a print's pen), noted beside it.
        let opening = (23.5, 29.5);
        let mut extra = dashed_faces("A-WALL", opening.0, opening.1);
        extra.push(("A-ANNO", text_ft((13.0, 26.5), "LINE OF WALL ABOVE")));
        let (pl, notes) = plan_two_rooms(&[(0.5, 23.5)], extra);
        let got = built_over(&pl, opening.0, opening.1);
        let Some((lo, hi, tags)) = got else { panic!("a wall over the opening: {:?} {notes:#?}", wall_lines(&pl)) };
        assert!((lo - pl.door_head).abs() < 0.5, "from the door head ({}), not the floor: {lo} {notes:#?}", pl.door_head);
        assert!(hi > pl.door_head + 12.0, "up to the wall's top: {hi}");
        assert!(tags.iter().any(|t| t == "status:inferred") && tags.iter().any(|t| t.starts_with("basis:")), "{tags:?}");
        assert!(notes.iter().any(|n| n.contains("noted as wall or soffit above an opening built")), "{notes:#?}");
        // Its thickness is the partition's it continues.
        let above = pl.walls.iter().find(|w| w.basis.is_some_and(|b| b == above::DOOR_HEAD_WHY));
        assert!(above.is_some_and(|w| (w.thickness - 6.0).abs() < 0.5), "{:?}", wall_lines(&pl));

        // The note gives the head, over two lines (a soffit), the outline on an annotation layer:
        // from that height (derived).
        let mut extra = dashed_faces("A-ANNO", opening.0, opening.1);
        extra.push(("A-ANNO", text_ft((13.0, 26.8), "SOFFIT ABOVE")));
        extra.push(("A-ANNO", text_ft((13.0, 26.3), "AT 7'-6\" A.F.F.")));
        let (pl, notes) = plan_two_rooms(&[(0.5, 23.5)], extra);
        let got = built_over(&pl, opening.0, opening.1);
        assert!(got.as_ref().is_some_and(|(lo, _, _)| (lo - 90.0).abs() < 0.5), "{got:?} {notes:#?}");
        assert!(got.is_some_and(|(_, _, tags)| tags.iter().any(|t| t == "status:derived")));

        // The note printed away in the room, its leader landing on the outline: still the outline's.
        let mut extra = dashed_faces("A-ANNO", opening.0, opening.1);
        extra.push(("A-ANNO", text_ft((16.0, 10.0), "WALL ABOVE")));
        extra.push(("A-ANNO", line_ft((15.8, 9.85), (12.3, 26.5))));
        let (pl, notes) = plan_two_rooms(&[(0.5, 23.5)], extra);
        assert!(built_over(&pl, opening.0, opening.1).is_some(), "{notes:#?}");

        // No note (an overhead line, a beam), or a note saying there is none: nothing built.
        for note in [None, Some("NO WALL ABOVE")] {
            let mut extra = dashed_faces("A-WALL", opening.0, opening.1);
            extra.extend(note.map(|n| ("A-ANNO", text_ft((13.0, 26.5), n))));
            let (pl, notes) = plan_two_rooms(&[(0.5, 23.5)], extra);
            assert!(built_over(&pl, opening.0, opening.1).is_none(), "{note:?}: {notes:#?}");
        }

        // A note with no dashed outline by it: listed, not built.
        let (pl, notes) = plan_two_rooms(&[(0.5, 23.5)], vec![("A-ANNO", text_ft((13.0, 26.5), "LINE OF WALL ABOVE"))]);
        assert!(built_over(&pl, opening.0, opening.1).is_none());
        assert!(notes.iter().any(|n| n.contains("with no dashed pair of lines")), "{notes:#?}");
    }

    /// Q6823: a gap between two pieces of the partition (a cased opening's header at the door head)
    /// noted as wall above with its height: the header is the wall above, from that height. Not
    /// built twice.
    #[test]
    fn a_noted_wall_above_a_cased_opening_sets_its_head() {
        let gap = (12.0, 18.0);
        let (pl, notes) = plan_two_rooms(&[(0.5, 12.0), (18.0, 29.5)], dashed_faces("A-WALL", gap.0, gap.1));
        let got = built_over(&pl, gap.0, gap.1);
        assert!(got.as_ref().is_some_and(|(lo, _, _)| (lo - pl.door_head).abs() < 0.5), "a cased opening: {got:?} {notes:#?}");
        let mut extra = dashed_faces("A-WALL", gap.0, gap.1);
        extra.push(("A-ANNO", text_ft((13.0, 15.0), "WALL ABOVE AT 7'-6\"")));
        let (pl, notes) = plan_two_rooms(&[(0.5, 12.0), (18.0, 29.5)], extra);
        let got = built_over(&pl, gap.0, gap.1);
        assert!(got.as_ref().is_some_and(|(lo, _, _)| (lo - 90.0).abs() < 0.5), "{got:?} {notes:#?}");
        assert!(!pl.walls.iter().any(|w| w.basis.is_some_and(|b| b == above::NOTED_HEAD_WHY)), "not built twice: {:?}", wall_lines(&pl));
        assert!(notes.iter().any(|n| n.contains("with a header already")), "{notes:#?}");
    }
    /// Q6713: the walls planned on a 30' x 20' room of 8" walls (inches, on the wall layer) with
    /// what `extra` draws in or round it.
    fn planned_room_with(extra: &dyn Fn(&mut dyn FnMut(EntityKind))) -> Vec<PlanWall> {
        let mut d = Drawing::new_imperial();
        let mut add = |kind: EntityKind| {
            let h = Handle(d.handseed);
            d.handseed = h.0 + 1;
            let mut e = Entity::new(h, kind);
            e.common.layer = "A-WALL".into();
            d.model.push(e);
        };
        let line = |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
        for (x0, y0, x1, y1) in [(0.0, 0.0, 360.0, 240.0), (8.0, 8.0, 352.0, 232.0)] {
            for (a, b) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
                add(line(a, b));
            }
        }
        extra(&mut add);
        let rules: Rules = serde_json::from_value(json!({
            "units_per_foot": 12,
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "kind": "wall"}]
        }))
        .unwrap();
        let level = rules.levels[0].clone();
        let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
        plan_level(&d, &g, &level, 12.0, &mut Vec::new()).walls
    }

    fn q6713_line(a: (f64, f64), b: (f64, f64)) -> EntityKind {
        EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) })
    }

    fn q6713_listed(walls: &[PlanWall]) -> String {
        walls.iter().map(|w| format!("{:?}-{:?} {:.1}", w.a, w.b, w.thickness)).collect::<Vec<_>>().join("; ")
    }

    #[test]
    fn a_dimension_string_beside_a_wall_is_no_wall() {
        assert_eq!(planned_room_with(&|_| {}).len(), 4);
        // The room's length dimensioned 10" below its south wall: the dimension line, a tick
        // (a 45° slash) at each end and its figure lettered over the line. Before Q6713 the line
        // and the wall's outside face read as a 10" wall.
        let walls = planned_room_with(&|add| {
            add(q6713_line((-6.0, -10.0), (366.0, -10.0)));
            for x in [0.0, 360.0] {
                add(q6713_line((x - 2.0, -12.0), (x + 2.0, -8.0)));
                add(q6713_line((x, -2.0), (x, -14.0)));
            }
            add(EntityKind::Text(cadaddy_doc::Text {
                insert: Vec3::new(170.0, -8.0, 0.0),
                align_pt: None,
                height: 4.0,
                value: "30'-0\"".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: Default::default(),
                valign: Default::default(),
            }));
        });
        assert_eq!(walls.len(), 4, "{}", q6713_listed(&walls));
        assert!(walls.iter().all(|w| (w.thickness - 8.0).abs() < 0.1), "{}", q6713_listed(&walls));
        // The same line with no ticks and no figure is a wall's other face (a wall it is).
        let walls = planned_room_with(&|add| add(q6713_line((-6.0, -10.0), (366.0, -10.0))));
        assert!(walls.len() > 4 || walls.iter().any(|w| w.thickness > 9.0), "{}", q6713_listed(&walls));
    }

    /// Q6900: the walls planned on the room split by an 8" partition (x 176-184), its faces drawn
    /// in three pieces (cut at y 60 and 120 by what meets them), with a dimension string inside
    /// the east room 12" off the partition along the middle piece (no ticks the dimension-line
    /// pass knows), its figure lettered between the line and the partition.
    fn planned_with_a_string_beside_a_partition(dimension: bool) -> Vec<PlanWall> {
        planned_room_with(&|add| {
            for x in [176.0, 184.0] {
                for (y0, y1) in [(8.0, 60.0), (60.0, 120.0), (120.0, 232.0)] {
                    add(q6713_line((x, y0), (x, y1)));
                }
            }
            if dimension {
                add(q6713_line((196.0, 60.0), (196.0, 120.0)));
                add(EntityKind::Text(cadaddy_doc::Text {
                    insert: Vec3::new(190.0, 80.0, 0.0),
                    align_pt: None,
                    height: 4.0,
                    value: "5'-0\"".into(),
                    rotation: std::f64::consts::FRAC_PI_2,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: Default::default(),
                    valign: Default::default(),
                }));
            }
        })
    }

    #[test]
    fn a_dimension_string_beside_a_partition_leaves_the_partition_whole() {
        // The partition runs wall to wall without the string; with it, still: its middle piece
        // (the stretch beside the string) is no "two strings side by side" (Q6900: the stretch
        // was dropped, the gap built as an opening and the two rooms traced as one).
        let covers = |walls: &[PlanWall], y: f64| {
            walls.iter().any(|w| {
                (w.a.x - 180.0).abs() < 2.0 && (w.b.x - 180.0).abs() < 2.0 && w.a.y.min(w.b.y) <= y && w.a.y.max(w.b.y) >= y && w.thickness < 10.0
            })
        };
        let plain = planned_with_a_string_beside_a_partition(false);
        assert!([30.0, 90.0, 200.0].iter().all(|y| covers(&plain, *y)), "{}", q6713_listed(&plain));
        let walls = planned_with_a_string_beside_a_partition(true);
        assert!([30.0, 90.0, 200.0].iter().all(|y| covers(&walls, *y)), "the partition beside the string: {}", q6713_listed(&walls));
        // The string's line and the partition's face are no wall of their own either.
        assert!(!walls.iter().any(|w| w.a.x.min(w.b.x) > 185.0 && w.a.x.max(w.b.x) < 200.0), "{}", q6713_listed(&walls));
    }

    #[test]
    fn a_toilet_partition_and_the_leaf_beside_it_are_no_wall() {
        // A partition panel (two lines 1" apart, 5' from the north wall's inside face) with its
        // stall door's leaf (a 1" outline) 1" beside it and the door's swing: the leaf's outer
        // line and the panel's far line read as a 3" wall before Q6713.
        let walls = planned_room_with(&|add| {
            for x in [100.0, 101.0] {
                add(q6713_line((x, 232.0), (x, 172.0)));
            }
            add(EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                vertices: [(98.0, 202.0), (99.0, 202.0), (99.0, 178.0), (98.0, 178.0)]
                    .iter()
                    .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                    .collect(),
                closed: true,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }));
            add(EntityKind::Arc(cadaddy_doc::Arc {
                center: Vec3::new(98.5, 178.0, 0.0),
                radius: 24.0,
                start: std::f64::consts::PI,
                end: 1.5 * std::f64::consts::PI,
            }));
        });
        assert_eq!(walls.len(), 4, "{}", q6713_listed(&walls));
    }

    #[test]
    fn a_lining_against_a_wall_is_its_layer_and_a_wall_back_to_back_stays() {
        // A 1" plywood lining on furring 2" off the west wall's inside face, wall to wall: the
        // lining's far line and the wall's face read as a 3" wall beside it before Q6713.
        let walls = planned_room_with(&|add| {
            for x in [10.0, 11.0] {
                add(q6713_line((x, 8.0), (x, 232.0)));
            }
        });
        assert_eq!(walls.len(), 4, "{}", q6713_listed(&walls));
        assert!(walls.iter().any(|w| (w.thickness - 11.0).abs() < 0.1), "the west wall with its lining: {}", q6713_listed(&walls));
        // A 4¾" partition built against it wall to wall (a chase wall) stands on its own: two walls.
        let walls = planned_room_with(&|add| add(q6713_line((12.75, 8.0), (12.75, 232.0))));
        assert_eq!(walls.len(), 5, "{}", q6713_listed(&walls));
    }

    #[test]
    fn a_small_buildings_long_sides_stay_with_its_rooms() {
        let w = |a: (f64, f64), b: (f64, f64)| PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: 8.0,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        };
        // A 50' x 37'6" building alone in a 1,000" region: its four sides all longer than the
        // short walls the building is found by (40% of the region), its rooms' walls at its west
        // end only. Before Q6713 the sides reaching past those rooms were left out.
        let mut walls = vec![
            w((0.0, 0.0), (600.0, 0.0)),
            w((600.0, 0.0), (600.0, 450.0)),
            w((600.0, 450.0), (0.0, 450.0)),
            w((0.0, 450.0), (0.0, 0.0)),
            w((200.0, 0.0), (200.0, 200.0)),
            w((0.0, 200.0), (200.0, 200.0)),
            w((200.0, 300.0), (200.0, 450.0)),
            w((0.0, 300.0), (200.0, 300.0)),
        ];
        keep_building(&mut walls, [0.0, 0.0, 1000.0, 1000.0], 12.0, &[]);
        assert_eq!(walls.len(), 8, "{:?}", walls.iter().map(|x| (x.a, x.b)).collect::<Vec<_>>());
        // A grid line across the sheet, its ends at its bubbles far off the building, still goes.
        let mut walls = vec![
            w((0.0, 0.0), (600.0, 0.0)),
            w((600.0, 0.0), (600.0, 450.0)),
            w((600.0, 450.0), (0.0, 450.0)),
            w((0.0, 450.0), (0.0, 0.0)),
            w((200.0, 0.0), (200.0, 200.0)),
            w((0.0, 200.0), (200.0, 200.0)),
            w((200.0, 300.0), (200.0, 450.0)),
            w((0.0, 300.0), (200.0, 300.0)),
            w((300.0, -300.0), (300.0, 900.0)),
        ];
        keep_building(&mut walls, [-50.0, -350.0, 1000.0, 1000.0], 12.0, &[]);
        assert_eq!(walls.len(), 8, "{:?}", walls.iter().map(|x| (x.a, x.b)).collect::<Vec<_>>());
    }
    #[test]
    fn short_pairs_in_a_ladder_are_treads_not_jambs() {
        let pair = |faces: [usize; 2], y: f64, t: f64| crate::cmd::perceive::geometry::Pair {
            layer: "A-WALL".into(),
            c0: Vec2::new(0.0, y),
            c1: Vec2::new(4.0, y),
            thickness: t,
            length: 4.0,
            confidence: 1.0,
            faces,
            weights: [0, 0],
        };
        // A flight's tread lines between a stringer and the wall: five 11" steps side by side.
        let mut squat: Vec<_> = (0..5).map(|i| pair([i, i + 1], 5.5 + 11.0 * i as f64, 11.0)).collect();
        // A jamb drawn with its boards' lines: three short pairs sharing faces, unevenly close.
        squat.push(pair([10, 11], 100.0, 0.6));
        squat.push(pair([11, 12], 102.0, 3.5));
        squat.push(pair([12, 13], 104.0, 0.6));
        squat.push(pair([13, 14], 105.0, 2.0));
        assert_eq!(drop_ladders(&mut squat, 1.0), 5);
        assert_eq!(squat.len(), 4);
    }

    /// Q6855: a dimension's figure letters the line its text runs along, not a line it stands
    /// beside: a building face's extension line with a short dimension's figure lettered 10"
    /// from it is no dimension string (it is the extension line the patio's trace drops).
    #[test]
    fn a_figure_letters_the_line_it_runs_along_not_one_beside_it() {
        let figure = (Vec2::new(100.0, 6.0), 0.0);
        let string = (Vec2::new(60.0, 0.0), Vec2::new(140.0, 0.0));
        let beside = (Vec2::new(110.0, -40.0), Vec2::new(110.0, 300.0));
        let (dims, rest) = split_dimension_pieces(vec![string, beside], &[figure], 12.0);
        assert_eq!(dims, vec![string]);
        assert_eq!(rest, vec![beside]);
        // Turned to run up the line, the figure letters it.
        let (dims, _) = split_dimension_pieces(vec![beside], &[(Vec2::new(104.0, 100.0), std::f64::consts::FRAC_PI_2)], 12.0);
        assert_eq!(dims, vec![beside]);
    }

    /// Q6855: a dashed line's dashes, and a rail's pieces between its posts, are one run.
    #[test]
    fn collinear_pieces_join_into_one_run() {
        let dashes: Vec<(Vec2, Vec2)> = (0..10).map(|k| (Vec2::new(13.5 * k as f64, 50.0), Vec2::new(13.5 * k as f64 + 9.0, 50.0))).collect();
        let runs = collinear_runs(&dashes, 12.0, 1.0);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert!((runs[0].0.dist(runs[0].1) - (13.5 * 9.0 + 9.0)).abs() < 1e-6, "{runs:?}");
        // A gap wider than the break joined: two runs.
        let apart = vec![(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)), (Vec2::new(30.0, 0.0), Vec2::new(40.0, 0.0))];
        assert_eq!(collinear_runs(&apart, 12.0, 1.0).len(), 2);
    }
}
