//! The floor/ceiling and roof/ceiling assemblies' own layers (Q6779): what the type legend lists
//! under the deck of the assembly over each ceiling ([`super::super::floortypes::pick`]), laid
//! over that ceiling's area at its place in the stack, as pieces of its trade:
//! - the channel (resilient or furring) by its spacing, in rows across the framing, cut to stock;
//! - the batts in the framing's cavity, one per bay;
//! - a loose fill by its area and depth (a fill `TO THE DEPTH OF` the framing is as deep as it);
//! - the membrane's boards by the sheet where the room's ceiling is a suspended one (a lay-in
//!   ceiling under a rated membrane does not replace it). Under a gypsum ceiling the membrane is
//!   that ceiling, laid by the rooms' layout with the assembly's boards.
//!
//! The stack hangs from the underside of the framing over the ceiling (its documents', else the
//! members laid over it), the cavity's layers on it, the channel and boards under it; with
//! nothing over it, from the ceiling. The framing runs as the members over it do, else across
//! the area's short way. The finish, topping, deck, framing and roofing layers are the floors',
//! the framing's and the roof's own pieces.

use super::*;
use cadaddy_mepfix::key;

/// Most ceilings looked at, rows of one layer over one ceiling.
const MAX_AREAS: usize = 100_000;
const MAX_ROWS: usize = 4_000;

/// A built ceiling the assembly over it is laid over.
struct Area {
    handle: Handle,
    level: String,
    room: String,
    polys: Vec<Vec<Vec2>>,
    /// Its face (sheet units): the top of its boards or its grid.
    z: f64,
    area_sf: f64,
    /// A suspended (tile) ceiling: the membrane over it is the assembly's own.
    grid: bool,
    /// Its own ceiling type lists a channel (the ceiling's layout lays it).
    own_channel: bool,
}

/// What [`lay_out`] laid per assembly, for the report: the area under it and each layer's.
#[derive(Default)]
struct Tally {
    areas: usize,
    extent_sf: f64,
    inferred: usize,
    laid: BTreeMap<String, f64>,
}

/// The assembly's membrane over a gypsum ceiling: its boards (top first) and the channel they
/// are fastened through (material, depth in inches), each with its source.
pub(super) struct Membrane {
    pub boards: Vec<(String, f64, Source)>,
    pub channel: Option<(String, f64, Source)>,
}

/// The membrane of the assembly over a gypsum ceiling of `level` at `at` (that ceiling's boards
/// and the channel they hang from: [`lay_out`] lays the channel); None where no legend assembly
/// is over it.
pub(super) fn membrane(sp: &BuildingSpec, ctx: &Ctx, level: &str, at: Vec2) -> Option<Membrane> {
    let rm = ctx.room_at(level, at);
    let p = super::super::floortypes::pick(sp, level, rm.map_or("", |r| r.name.as_str()), rm.is_some_and(|r| r.guest))?;
    let src = source_of(&p);
    let boards: Vec<(String, f64, Source)> =
        p.t.layers.iter().filter(|l| l.category == "board").take(12).map(|l| (l.material.clone(), l.thickness_in.max(0.25), src.clone())).collect();
    let channel = p.t.layers.iter().find(|l| l.category == "furring").map(|l| (l.material.clone(), l.thickness_in.clamp(0.25, 4.0), src.clone()));
    (!boards.is_empty()).then_some(Membrane { boards, channel })
}

fn source_of(p: &super::super::floortypes::Pick) -> Source {
    let at = if p.t.source.is_empty() { String::new() } else { format!(" on {}", p.t.source) };
    let text = format!("type legend{at}: {}", p.why);
    if p.inferred { Source::from_doc(SourceKind::Rule, &text) } else { Source::from_doc(SourceKind::Legend, &text) }
}

/// The ceilings with their place and kind.
fn areas(d: &Drawing, sp: &BuildingSpec, ctx: &Ctx, upf: f64) -> Vec<Area> {
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("ceiling")).take(MAX_AREAS) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let level = super::super::bspec::made_level(e).unwrap_or_default();
        let faces = geo::flat_faces(m);
        let Some(z) = faces.iter().map(|p| p.1).reduce(f64::min) else { continue };
        let polys: Vec<Vec<Vec2>> = faces.into_iter().filter(|p| (p.1 - z).abs() < 1e-6).map(|p| p.0).collect();
        let area_sf = polys.iter().map(|p| cadaddy_geom::shoelace(p).abs()).sum::<f64>() / (upf * upf);
        if area_sf < 1.0 {
            continue;
        }
        let c = centroid(polys.first().map(Vec::as_slice).unwrap_or(&[]));
        let room = super::super::bimlook::made_tag(e, key::ROOM)
            .map(str::to_string)
            .filter(|x| !x.is_empty())
            .or_else(|| ctx.room_at(&level, c).map(Ctx::room_label))
            .unwrap_or_default();
        let room_spec = super::super::ceilings::spec_room_of(sp, &level, &room);
        let tagged = super::super::bimlook::made_tag(e, "type").unwrap_or_default().to_string();
        let ty_name = if tagged.is_empty() { room_spec.and_then(|r| r.ceiling_type.clone()).unwrap_or_default() } else { tagged };
        let ct = sp.ceiling_types.iter().find(|t| !ty_name.is_empty() && t.name.trim().eq_ignore_ascii_case(ty_name.trim()));
        if matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Open)) {
            continue;
        }
        out.push(Area {
            handle: e.handle,
            level,
            room,
            polys,
            z,
            area_sf,
            grid: matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Grid)),
            own_channel: ct.is_some_and(|t| t.layers.iter().any(|l| l.category == "furring")),
        });
    }
    out
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f64;
    poly.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / n)
}

/// The framing members laid over a ceiling: their direction (a unit vector) and the lowest
/// bottom and deepest depth (sheet units) of those over its area.
fn members_over(members: &[(Vec2, Vec2, f64, f64)], a: &Area, upf: f64) -> Option<(Vec2, f64, f64)> {
    let b = cadaddy_geom::Bounds2::from_points(a.polys.iter().flatten().copied());
    if b.is_empty() {
        return None;
    }
    let over: Vec<&(Vec2, Vec2, f64, f64)> = members
        .iter()
        .filter(|(p, q, z0, _)| {
            let m = (*p + *q) * 0.5;
            *z0 >= a.z - 1.0 / 12.0 * upf
                && *z0 <= a.z + 8.0 * upf
                && m.x >= b.min.x
                && m.x <= b.max.x
                && m.y >= b.min.y
                && m.y <= b.max.y
                && a.polys.iter().any(|poly| cadaddy_geom::point_in_polygon(poly, m))
        })
        .take(10_000)
        .collect();
    let bottom = over.iter().map(|m| m.2).reduce(f64::min)?;
    let depth = over.iter().map(|m| m.3 - m.2).fold(0.0, f64::max);
    // The direction most of their length runs (folded to a half turn).
    let mut sx = 0.0;
    let mut sy = 0.0;
    for (p, q, _, _) in &over {
        let v = *q - *p;
        let ang = 2.0 * v.y.atan2(v.x);
        let len = v.len();
        sx += len * ang.cos();
        sy += len * ang.sin();
    }
    let ang = sy.atan2(sx) / 2.0;
    let dir = Vec2::new(ang.cos(), ang.sin());
    dir.is_finite().then_some((dir, bottom, depth))
}

/// The way the framing over an area runs where no member is laid over it: across its short way
/// (joists bear on the walls the short way apart).
fn short_way(a: &Area) -> Vec2 {
    let b = cadaddy_geom::Bounds2::from_points(a.polys.iter().flatten().copied());
    if b.max.x - b.min.x <= b.max.y - b.min.y { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) }
}

/// A plan frame along `d`: `x` along it, `y` across.
#[derive(Clone, Copy)]
struct Frame {
    d: Vec2,
    n: Vec2,
}

impl Frame {
    fn new(d: Vec2) -> Frame {
        Frame { d, n: Vec2::new(-d.y, d.x) }
    }
    fn to(self, p: Vec2) -> Vec2 {
        Vec2::new(p.dot(self.d), p.dot(self.n))
    }
    fn from(self, q: Vec2) -> Vec2 {
        self.d * q.x + self.n * q.y
    }
}

/// The parts of `polys` (in frame coordinates) in the box `lo`–`hi`: their area and their extent.
fn clipped(polys: &[Vec<Vec2>], lo: Vec2, hi: Vec2) -> (f64, Option<(Vec2, Vec2)>) {
    let mut area = 0.0;
    let mut ext: Option<(Vec2, Vec2)> = None;
    for p in polys {
        let c = super::floors::clip_box(p, lo, hi);
        let a = cadaddy_geom::shoelace(&c).abs();
        if a <= 1e-9 {
            continue;
        }
        area += a;
        for v in &c {
            ext = Some(match ext {
                None => (*v, *v),
                Some((l, h)) => (Vec2::new(l.x.min(v.x), l.y.min(v.y)), Vec2::new(h.x.max(v.x), h.y.max(v.y))),
            });
        }
    }
    (area, ext)
}

pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    if sp.floor_types.is_empty() {
        return;
    }
    let upf = ctx.upf;
    let k = upf / 12.0;
    // The members the floors' and roof's layout laid: centreline, bottom, top.
    let members: Vec<(Vec2, Vec2, f64, f64)> = batch
        .pieces
        .iter()
        .filter(|p| matches!(p.kind, "joist" | "truss"))
        .flat_map(|p| p.blocks.iter().map(|b| (b.a, b.b, b.z0, b.z1)))
        .take(400_000)
        .collect();
    // The ceilings' own boards (the rooms' layout laid them): by ceiling and layer, square feet.
    let mut own_boards: HashMap<Handle, BTreeMap<String, f64>> = HashMap::new();
    for p in batch.pieces.iter().filter(|p| p.kind == "sheet") {
        let extra = |k: &str| p.extra.iter().find(|(x, _, _)| *x == k).map(|(_, v, _)| v.as_str());
        if let (Some(h), Some("ceiling")) = (p.host, extra("face")) {
            let layer = extra("layer").unwrap_or("1");
            *own_boards
                .entry(h)
                .or_default()
                .entry(format!("{} layer {layer} (the ceiling's)", p.item.split(',').next().unwrap_or("")))
                .or_insert(0.0) += p.area_sf;
        }
    }
    // The top of each gypsum ceiling's boards as the rooms' layout hung them (Q6776: under the
    // framing over it, less the channel): the assembly's channel and cavity go on them.
    let mut board_top: HashMap<Handle, f64> = HashMap::new();
    for p in batch.pieces.iter().filter(|p| p.kind == "sheet") {
        let extra = |k: &str| p.extra.iter().find(|(x, _, _)| *x == k).map(|(_, v, _)| v.as_str());
        if let (Some(h), Some("ceiling"), Some("1"), Some(m)) = (p.host, extra("face"), extra("layer"), p.custom.as_ref())
            && let Some(top) = m.vertices.iter().map(|v| v.z).filter(|z| z.is_finite()).reduce(f64::max)
        {
            let t = board_top.entry(h).or_insert(top);
            *t = t.max(top);
        }
    }
    let heights = super::super::ceilheight::Rule::load();
    let mut tally: BTreeMap<String, Tally> = BTreeMap::new();
    let mut unassigned = 0usize;
    for a in areas(d, sp, ctx, upf) {
        let rm = ctx.room_at(&a.level, centroid(a.polys.first().map(Vec::as_slice).unwrap_or(&[])));
        let Some(pick) = super::super::floortypes::pick(sp, &a.level, rm.map_or("", |r| r.name.as_str()), rm.is_some_and(|r| r.guest)) else {
            unassigned += 1;
            continue;
        };
        let t = pick.t;
        let src = source_of(&pick);
        let over = members_over(&members, &a, upf);
        // The channel's depth under the framing (the boards hang under it).
        let channel_in: f64 = t.layers.iter().filter(|l| l.category == "furring").map(|l| l.thickness_in).sum();
        // The underside of the framing over it: its documents', else the members', else the
        // ceiling's top (a suspended ceiling: the rule's height over it).
        let documented = super::super::ceilheight::structure_over(sp, &a.level, &heights)
            .map(|(s, why)| (s * upf, why))
            .filter(|(u, _)| u.is_finite() && *u >= a.z - 0.5 * k && *u <= a.z + 8.0 * upf);
        let laid = if a.grid { None } else { board_top.get(&a.handle).copied() };
        let (under, under_why) = match (laid, documented, over) {
            (Some(top), _, _) => (top + channel_in * k, "the ceiling's boards as hung (their top, plus the channel)".to_string()),
            (None, Some((u, why)), _) => (u, why),
            (None, None, Some((_, bottom, _))) => (bottom, "the framing members laid over it".to_string()),
            (None, None, None) if a.grid => {
                (a.z + r.num("drywall.membrane_over_grid_in", 12.0).clamp(0.0, 96.0) * k, r.source_text("drywall.membrane_over_grid_in"))
            }
            // The ceiling's boards hang from its top: the channel on them, the cavity over it.
            (None, None, None) => (a.z + channel_in * k, "the ceiling's top (no framing over it read)".to_string()),
        };
        let dir = over.map_or_else(|| short_way(&a), |o| o.0);
        let frame = Frame::new(dir);
        let fpolys: Vec<Vec<Vec2>> = a.polys.iter().map(|p| p.iter().map(|v| frame.to(*v)).collect()).collect();
        let fb = cadaddy_geom::Bounds2::from_points(fpolys.iter().flatten().copied());
        if fb.is_empty() {
            continue;
        }
        // The framing's spacing and depth: its documents', else the members', else the rules'.
        let roof = super::super::floortypes::under_roof(sp, &a.level);
        let (spacing_in, spacing_src) = framing_spacing(sp, r, &a.level, roof);
        let depth_in = framing_depth(sp, r, &a.level, roof, over.map(|o| o.2 / k));
        let ty = tally.entry(t.name.clone()).or_default();
        ty.areas += 1;
        ty.extent_sf += a.area_sf;
        if pick.inferred {
            ty.inferred += 1;
        }
        let base = |mut p: Piece| -> Piece {
            p.host = Some(a.handle);
            p.room = a.room.clone();
            if pick.inferred {
                p.inferred = Some(pick.why.clone());
            }
            p.with("assembly", t.name.clone(), src.clone()).computed("under_framing_at", under_why.clone())
        };
        let mut board_top = under - channel_in * k;
        let mut li = 0usize;
        for l in t.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS) {
            match l.category.as_str() {
                "furring" if want("framing") && !a.own_channel => {
                    let ft = channel(&a, &fb, frame, l, r, &base, &src, under, k, upf, batch);
                    *tally.entry(t.name.clone()).or_default().laid.entry(format!("{} (ft)", l.material)).or_insert(0.0) += ft;
                }
                "insulation" | "fill" if want("insulation") => {
                    let (th, th_src) = if l.thickness_in > 0.0 { (l.thickness_in, src.clone()) } else { (depth_in.0, depth_in.1.clone()) };
                    let sf = if l.category == "fill" {
                        fill(&a, l, &base, &src, th, &th_src, under, k, batch)
                    } else {
                        batts(&a, &fpolys, &fb, frame, l, r, &base, &src, th, (spacing_in, &spacing_src), under, k, upf, batch)
                    };
                    *tally.entry(t.name.clone()).or_default().laid.entry(l.material.clone()).or_insert(0.0) += sf;
                }
                "board" => {
                    li += 1;
                    let z1 = board_top;
                    board_top -= l.thickness_in * k;
                    if a.grid && want("drywall") {
                        let sf = sheets(&a, &fpolys, &fb, frame, l, r, &base, &src, li, board_top, z1, upf, batch);
                        *tally.entry(t.name.clone()).or_default().laid.entry(format!("{} layer {li}", l.material)).or_insert(0.0) += sf;
                    }
                }
                _ => {}
            }
        }
        if a.grid && want("drywall") && li > 0 {
            membrane_finish(&a, r, &base, li, board_top, k, upf, batch);
        }
        if !a.grid {
            let ty = tally.entry(t.name.clone()).or_default();
            for (layer, sf) in own_boards.get(&a.handle).into_iter().flatten() {
                *ty.laid.entry(layer.clone()).or_insert(0.0) += sf;
            }
        }
    }
    // Each assembly's area and the area (feet, for a channel) each of its layers was laid over.
    let mut check = serde_json::Map::new();
    for (name, t) in &tally {
        let layers: serde_json::Map<String, Value> = t.laid.iter().map(|(l, v)| (l.clone(), json!((v * 10.0).round() / 10.0))).collect();
        check.insert(
            name.clone(),
            json!({"ceilings": t.areas, "inferred": t.inferred, "extentSf": (t.extent_sf * 10.0).round() / 10.0, "laid": layers}),
        );
    }
    if !check.is_empty() || unassigned > 0 {
        batch.checks.insert("floorTypes".into(), json!({"byType": check, "ceilingsWithNone": unassigned}));
    }
}

/// The framing's spacing over a level (inches) and its source.
fn framing_spacing(sp: &BuildingSpec, r: &Rules, level: &str, roof: bool) -> (f64, Source) {
    let doc = if roof {
        sp.exterior.framing.iter().find(|f| f.spacing_in.is_finite() && f.spacing_in > 0.0).map(|f| (f.spacing_in, f.source.clone()))
    } else {
        let lv = sp.level(level);
        let above = lv.and_then(|lv| {
            sp.levels
                .iter()
                .filter(|o| o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6)
                .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        });
        above
            .and_then(|o| sp.floor_framing_of(&o.name))
            .filter(|f| f.spacing_in.is_finite() && f.spacing_in > 0.0)
            .map(|f| (f.spacing_in, f.source.clone()))
    };
    match doc {
        Some((s, why)) => (s.clamp(8.0, 48.0), Source::from_doc(SourceKind::Print, &why)),
        None => {
            let key = if roof { "framing.truss_spacing_in" } else { "framing.joist_spacing_in" };
            (r.num(key, 24.0).clamp(8.0, 48.0), r.source(key))
        }
    }
}

/// The framing's depth over a level (inches) and where it comes from: its documents', else the
/// members laid over it, else the rules'.
fn framing_depth(sp: &BuildingSpec, r: &Rules, level: &str, roof: bool, members_in: Option<f64>) -> (f64, Source) {
    let doc = if roof {
        sp.exterior.framing.iter().find(|f| f.depth_in.is_finite() && f.depth_in > 0.0).map(|f| (f.depth_in, f.source.clone()))
    } else {
        let lv = sp.level(level);
        let above = lv.and_then(|lv| {
            sp.levels
                .iter()
                .filter(|o| o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6)
                .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
        });
        above
            .and_then(|o| sp.floor_framing_of(&o.name))
            .filter(|f| f.depth_in.is_finite() && f.depth_in > 0.0)
            .map(|f| (f.depth_in, f.source.clone()))
    };
    match (doc, members_in.filter(|v| v.is_finite() && *v >= 3.0)) {
        (Some((v, why)), _) => (v.min(72.0), Source::from_doc(SourceKind::Print, &format!("the framing's depth: {why}"))),
        (None, Some(v)) => (v.min(72.0), Source::from_doc(SourceKind::Rule, "the framing's depth: the members laid over it")),
        (None, None) => (r.num("framing.joist_depth_in", 11.875).clamp(3.0, 72.0), r.source("framing.joist_depth_in")),
    }
}

/// The channel in rows across the framing (along `frame.n`), its spacing apart, cut to stock;
/// its feet.
#[allow(clippy::too_many_arguments)]
fn channel(
    a: &Area,
    fb: &cadaddy_geom::Bounds2,
    frame: Frame,
    l: &cadaddy_walk3d::AssemblyLayer,
    r: &Rules,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    under: f64,
    k: f64,
    upf: f64,
    batch: &mut Batch,
) -> f64 {
    let (spacing, sp_src) = match l.spacing_in.filter(|v| v.is_finite() && *v > 0.0) {
        Some(v) => (v, src.clone()),
        None => (r.num("framing.ceiling_channel_spacing_in", 16.0), r.source("framing.ceiling_channel_spacing_in")),
    };
    let step = spacing.clamp(8.0, 48.0) * k;
    let stock = r.num("framing.channel_stock_ft", 12.0).clamp(4.0, 24.0);
    let (z0, z1) = (under - l.thickness_in.max(0.25) * k, under);
    let mut total = 0.0;
    // The first row half a spacing in from the area's edge.
    let mut x = fb.min.x + step / 2.0;
    let mut n = 0;
    while x < fb.max.x && n < MAX_ROWS {
        let p = frame.from(Vec2::new(x, 0.0));
        let spans = geo::merge(a.polys.iter().flat_map(|poly| geo::inside_spans(poly, p, frame.n)).collect());
        for (s0, s1) in spans {
            let mut at = s0;
            for (len, cut) in geo::stock_cuts((s1 - s0) / upf, stock) {
                let to = (at + len * upf).min(s1);
                let mut c = base(Piece::new("framing", "furring", l.material.clone(), &a.level, src.clone()));
                c.size = inches_text(l.thickness_in);
                c.length_ft = len;
                c = c
                    .with("spacing_in", num_text(spacing), sp_src.clone())
                    .computed("cut", if cut { "true" } else { "false" })
                    .computed("face", "ceiling");
                c.blocks.push(Block::new(p + frame.n * at, p + frame.n * to, 2.0 * k, z0, z1));
                batch.push(c);
                total += len;
                at = to;
            }
        }
        x += step;
        n += 1;
    }
    total
}

/// A batt in each bay between the framing members (strips along the framing, its spacing wide);
/// the square feet laid.
#[allow(clippy::too_many_arguments)]
fn batts(
    a: &Area,
    fpolys: &[Vec<Vec2>],
    fb: &cadaddy_geom::Bounds2,
    frame: Frame,
    l: &cadaddy_walk3d::AssemblyLayer,
    r: &Rules,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    th: f64,
    (spacing_in, spacing_src): (f64, &Source),
    under: f64,
    k: f64,
    upf: f64,
    batch: &mut Batch,
) -> f64 {
    let (rv, r_src) = super::walls::r_value(r, &l.material, th);
    let item = if rv.is_empty() { l.material.clone() } else { format!("{}, {rv}", l.material) };
    let step = spacing_in * k;
    let mut total = 0.0;
    let mut y = fb.min.y;
    let mut n = 0;
    while y < fb.max.y - 1e-6 && n < MAX_ROWS {
        let (lo, hi) = (Vec2::new(fb.min.x, y), Vec2::new(fb.max.x, (y + step).min(fb.max.y)));
        let (area, ext) = clipped(fpolys, lo, hi);
        if let Some((elo, ehi)) = ext.filter(|_| area > 0.05 * upf * upf) {
            let mut p = base(Piece::new("insulation", "batt", item.clone(), &a.level, src.clone()));
            p.ty = rv.clone();
            p.size = inches_text(th);
            p.area_sf = area / (upf * upf);
            p = p
                .with("r_value", rv.clone(), r_src.clone())
                .with("bay_in", num_text(spacing_in), spacing_src.clone())
                .computed("face", "ceiling cavity");
            let cy = (elo.y + ehi.y) / 2.0;
            p.blocks.push(Block::new(
                frame.from(Vec2::new(elo.x, cy)),
                frame.from(Vec2::new(ehi.x, cy)),
                (ehi.y - elo.y).max(0.5 * k),
                under,
                under + th * k,
            ));
            batch.push(p);
            total += area / (upf * upf);
        }
        y += step;
        n += 1;
    }
    total
}

/// A loose fill over the area, its depth; the square feet laid.
#[allow(clippy::too_many_arguments)]
fn fill(
    a: &Area,
    l: &cadaddy_walk3d::AssemblyLayer,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    depth_in: f64,
    depth_src: &Source,
    under: f64,
    k: f64,
    batch: &mut Batch,
) -> f64 {
    let mut p = base(Piece::new("insulation", "fill", l.material.clone(), &a.level, src.clone()));
    p.size = inches_text(depth_in);
    p.area_sf = a.area_sf;
    p.volume_cf = a.area_sf * depth_in / 12.0;
    p = p.with("depth_in", num_text(depth_in), depth_src.clone()).computed("face", "ceiling cavity");
    let mut m = super::super::wallgen::empty_mesh();
    for poly in a.polys.iter().take(10_000) {
        let one = super::rooms::plate(poly, under, depth_in * k);
        let base_i = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
        m.vertices.extend(one.vertices.iter().copied());
        m.faces
            .extend(one.faces.iter().map(|f| cadaddy_doc::MeshFace { v: f.v.iter().map(|i| i.saturating_add(base_i)).collect(), hidden: f.hidden }));
    }
    p.custom = Some(m);
    batch.push(p);
    a.area_sf
}

/// One layer of the membrane's boards over a suspended ceiling, by the sheet: one grid over the
/// area, the sheets' long side across the framing; a sheet cut by its outline is one sheet (its
/// area what it covers). The square feet laid.
#[allow(clippy::too_many_arguments)]
fn sheets(
    a: &Area,
    fpolys: &[Vec<Vec2>],
    fb: &cadaddy_geom::Bounds2,
    frame: Frame,
    l: &cadaddy_walk3d::AssemblyLayer,
    r: &Rules,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    layer: usize,
    z0: f64,
    z1: f64,
    upf: f64,
    batch: &mut Batch,
) -> f64 {
    let sl = r.nums("drywall.sheet_lengths_ft").into_iter().fold(8.0f64, f64::max);
    let sw = r.num("drywall.sheet_width_ft", 4.0).clamp(1.0, 8.0);
    let (dx, dy) = (sw * upf, sl * upf);
    let ty = super::walls::board_type(r, &l.material);
    let mut total = 0.0;
    let mut n = 0usize;
    let mut y = fb.min.y;
    while y < fb.max.y - 1e-6 && n < 20_000 {
        let mut x = fb.min.x;
        while x < fb.max.x - 1e-6 && n < 20_000 {
            let (lo, hi) = (Vec2::new(x, y), Vec2::new(x + dx, y + dy));
            let (area, ext) = clipped(fpolys, lo, hi);
            if let Some((elo, ehi)) = ext.filter(|_| area > 0.01 * upf * upf) {
                let mut p = base(Piece::new("drywall", "sheet", format!("{}, {}x{}", l.material, num_text(sw), num_text(sl)), &a.level, src.clone()));
                p.ty = ty.clone();
                p.size = inches_text(l.thickness_in);
                p.area_sf = area / (upf * upf);
                p = p
                    .with("sheet_ft", format!("{}x{}", num_text(sw), num_text(sl)), r.source("drywall.sheet_lengths_ft"))
                    .computed("cut", if area < dx * dy * 0.999 { "true" } else { "false" })
                    .computed("face", "ceiling membrane")
                    .computed("layer", layer.to_string());
                let cx = (elo.x + ehi.x) / 2.0;
                p.blocks.push(Block::new(
                    frame.from(Vec2::new(cx, elo.y)),
                    frame.from(Vec2::new(cx, ehi.y)),
                    (ehi.x - elo.x).max(0.01 * upf),
                    z0,
                    z1,
                ));
                batch.push(p);
                total += area / (upf * upf);
                n += 1;
            }
            x += dx;
        }
        y += dy;
    }
    total
}

/// The screws and tape of a membrane over a suspended ceiling (its joints taped: a rated
/// membrane's joints are).
#[allow(clippy::too_many_arguments)]
fn membrane_finish(a: &Area, r: &Rules, base: &dyn Fn(Piece) -> Piece, layers: usize, z: f64, k: f64, upf: f64, batch: &mut Batch) {
    let sl = r.nums("drywall.sheet_lengths_ft").into_iter().fold(8.0f64, f64::max);
    let sw = r.num("drywall.sheet_width_ft", 4.0).max(1.0);
    let c0 = centroid(a.polys.first().map(Vec::as_slice).unwrap_or(&[]));
    let per: f64 = a
        .polys
        .iter()
        .map(|p| {
            let n = p.len();
            (0..n).filter_map(|i| Some(p.get(i)?.dist(*p.get((i + 1) % n)?))).sum::<f64>()
        })
        .sum::<f64>()
        / upf;
    let mut tp = base(Piece::new("drywall", "tape", r.text("drywall.tape_item"), &a.level, r.source("drywall.tape_item")));
    tp.length_ft = a.area_sf / sw + a.area_sf / sl + per;
    tp = tp.computed("at", "the membrane's joints and its edges");
    tp.blocks.push(Block::new(c0 - Vec2::new(0.5 * k, 0.0), c0 + Vec2::new(0.5 * k, 0.0), 1.0 * k, z - 1.0 * k, z));
    batch.push(tp);
    let mut sc = base(Piece::new("drywall", "screws", r.text("drywall.screw_item"), &a.level, r.source("drywall.screws_per_sf")));
    sc.qty = (a.area_sf * layers as f64 * r.num("drywall.screws_per_sf", 1.0)).round().max(1.0);
    sc.blocks.push(Block::new(c0 + Vec2::new(2.5 * k, 0.0), c0 + Vec2::new(3.5 * k, 0.0), 1.0 * k, z - 1.0 * k, z));
    batch.push(sc);
}
