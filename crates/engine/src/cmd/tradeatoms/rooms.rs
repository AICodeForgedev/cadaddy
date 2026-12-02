//! The rooms' pieces: flooring by each room's finish (pieces by the product's size the
//! documents give), base as runs along its wall faces broken at its doors and at what stands
//! against its walls ([`base`], Q6866), each ceiling's boards (with
//! their tape, compound, screws and paint) or its tiles, mains, tees and wall angle, and the
//! toilet accessories the submittals list, in the rooms they name, and those a print set's
//! schedules list, with its toilet partitions, in its toilet rooms by their fixtures (Q6798).

use super::*;
use cadaddy_mepfix::key;

mod accessories;
mod actgrid;
mod base;
mod membrane;
mod rails;
mod zones;

/// Most rooms and ceilings laid out.
const MAX_ROOMS: usize = 100_000;

/// A polygon's perimeter.
fn perimeter(poly: &[Vec2]) -> f64 {
    let n = poly.len();
    (0..n).filter_map(|i| Some(poly.get(i)?.dist(*poly.get((i + 1) % n)?))).sum()
}

/// A thin plate over a polygon at `z` (`t` thick, up).
pub(super) fn plate(poly: &[Vec2], z: f64, t: f64) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    let n = poly.len();
    if n < 3 || t.is_nan() || t <= 0.0 {
        return m;
    }
    for p in poly {
        m.vertices.push(Vec3::new(p.x, p.y, z));
    }
    for p in poly {
        m.vertices.push(Vec3::new(p.x, p.y, z + t));
    }
    let n32 = u32::try_from(n).unwrap_or(0);
    m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).rev().collect(), hidden: 0 });
    m.faces.push(cadaddy_doc::MeshFace { v: (0..n32).map(|i| n32 + i).collect(), hidden: 0 });
    for i in 0..n32 {
        let j = (i + 1) % n32;
        m.faces.push(cadaddy_doc::MeshFace { v: vec![i, j, n32 + j, n32 + i], hidden: 0 });
    }
    m
}

/// A marker box at a point (an accessory, a bag of screws): `s` across, from `z` up `h`.
pub(super) fn marker(c: Vec2, s: f64, z: f64, h: f64) -> Block {
    Block::new(c - Vec2::new(s / 2.0, 0.0), c + Vec2::new(s / 2.0, 0.0), s, z, z + h)
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f64;
    let s = poly.iter().fold(Vec2::ZERO, |a, p| a + *p);
    s * (1.0 / n)
}

pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let upf = ctx.upf;
    let k = upf / 12.0;
    // Doors by level: each one's opening in its wall and its swing (Q6783).
    let doors: Vec<(String, DoorZone)> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("door"))
        .filter_map(|e| Some((super::super::bspec::made_level(e).unwrap_or_default(), DoorZone::of(e)?)))
        .take(MAX_ELEMENTS)
        .collect();
    if want("finishes") {
        let base_rules = base::BaseRules::of(r);
        let base_walls = accessories::walls(d);
        let base_standing = base::standing(d, &base_rules);
        let piece_sf = r.facts_of("finishes.flooring_piece_sf").filter_map(|f| f.number.map(|n| (f.clone(), n))).collect::<Vec<_>>();
        for rm in ctx.rooms.iter().take(MAX_ROOMS).filter(|rm| ctx.lays_room(rm.handle)) {
            let label = Ctx::room_label(rm);
            let area_sf = cadaddy_geom::shoelace(&rm.outline).abs() / (upf * upf);
            if area_sf < 1.0 {
                continue;
            }
            // Flooring by the room's finish; its pieces by the product the documents size.
            let finish = rm.finish.trim().to_string();
            let code = finish.to_ascii_uppercase();
            // (a scheduled finish is its mark and product: `SC-01 SEALED CONCRETE`; the documents
            // may size it by either)
            let mark = code.split_whitespace().next().unwrap_or("").to_string();
            let named = piece_sf.iter().find(|(f, _)| {
                let (v, q) = (f.value.to_ascii_uppercase(), f.quote.to_ascii_uppercase());
                !code.is_empty() && (v.contains(&code) || q.contains(&code) || (mark.len() >= 2 && (v.contains(&mark) || q.contains(&mark))))
            });
            let product = named.or_else(|| (piece_sf.len() == 1).then(|| piece_sf.first()).flatten());
            // (the room finish schedule's, or its finish plan's: where the set's finishes were read, Q6773)
            let spec_room = super::super::finishsched::spec_room(sp, &rm.level, &rm.name, &rm.number);
            let scheduled = spec_room
                .filter(|x| x.materials.floor.as_deref().is_some_and(|f| f.trim().eq_ignore_ascii_case(&finish)))
                .and_then(|x| x.finishes_source.as_deref());
            let finish_src = match scheduled {
                Some(doc) => Source::from_doc(SourceKind::Schedule, doc),
                None => Source::from_doc(SourceKind::Print, "the room's finish code on the plan"),
            };
            let (item, src) = match (&finish, product) {
                (f, _) if !f.is_empty() => (format!("flooring {f}"), finish_src),
                (_, Some((fact, _))) => {
                    (format!("flooring: {} (the only flooring the documents size; no finish on the plan)", fact.value), fact.source_of())
                }
                _ => {
                    ("flooring (no finish given)".into(), Source::from_doc(SourceKind::Default, "no finish code in the room or finish schedule read"))
                }
            };
            let mut p = Piece::new("finishes", "flooring", item, &rm.level, src);
            p.host = Some(rm.handle);
            p.room = label.clone();
            p.ty = finish.clone();
            p.area_sf = area_sf;
            if let Some((fact, sf)) = product.filter(|(_, sf)| *sf > 0.01) {
                p.qty = (area_sf / sf).ceil();
                p = p.with("piece_sf", num_text(*sf), fact.source_of()).with("product", fact.value.clone(), fact.source_of());
                if named.is_none() {
                    p = p.computed("product_match", "the only flooring the documents size (its finish code not in them)");
                }
            }
            p.custom = Some(plate(&rm.outline, rm.z, 0.25 * k));
            batch.push(p);
            // Base as runs along its wall faces: broken at its doors' openings and swings (a door
            // between two rooms in both), where nothing faces it, and where something fixed stands
            // against the wall (Q6866).
            let laid = base_of(d, rm, &doors, &base_walls, &base_standing, &base_rules, upf);
            if laid.length() / upf > 0.5 {
                let base_room = sp
                    .rooms
                    .iter()
                    .find(|x| x.name.eq_ignore_ascii_case(&rm.name) && x.number.as_deref().unwrap_or("") == rm.number)
                    .or(spec_room.filter(|x| x.finishes_source.is_some()));
                let base_item = base_room.and_then(|x| x.base.clone());
                // A base the schedule marks N/A (none) is not laid (Q6773).
                if base_item.as_deref().is_some_and(super::super::finishsched::no_finish) {
                    continue;
                }
                let base_doc = base_room.and_then(|x| x.finishes_source.clone()).unwrap_or_else(|| "the room finish schedule's base".into());
                let scheduled = base_item.is_some();
                let (item, src) = match base_item {
                    Some(b) => (b, Source::from_doc(SourceKind::Schedule, &base_doc)),
                    None => (format!("{} {}", inches_text(base_rules.height_in), r.text("finishes.base_item")), r.source("finishes.base_height_in")),
                };
                // Its height: the scheduled base's (`6" RUBBER BASE`), else the rules'.
                let (height_in, height_src) = match super::super::finishsched::base_height_in(&item) {
                    Some(h) if scheduled => (h, src.clone()),
                    _ => (base_rules.height_in, r.source("finishes.base_height_in")),
                };
                let t = base_rules.thick_in * k;
                let behind = laid.behind.iter().map(|(w, l)| format!("{w} {}", num_text(*l / upf))).collect::<Vec<_>>().join("; ");
                let basis = format!(
                    "{} base along the room's wall faces at the floor: its perimeter {} ft less its doors {} ft, what stands against its walls {} ft{}, sides with no wall face or too short to lay {} ft and its butt joints at inside corners {} ft ({})",
                    if scheduled { "the scheduled" } else { "the rules'" },
                    num_text(laid.perimeter / upf),
                    num_text(laid.doors / upf),
                    num_text(laid.behind_total() / upf),
                    if behind.is_empty() { String::new() } else { format!(" ({behind})") },
                    num_text((laid.open + laid.short) / upf),
                    num_text(laid.butt / upf),
                    base_rules.why,
                );
                let n = laid.runs.len();
                for (i, run) in laid.runs.iter().enumerate() {
                    let mut b = Piece::new("finishes", "base", item.clone(), &rm.level, src.clone());
                    b.host = Some(rm.handle);
                    b.room = label.clone();
                    b.length_ft = run.a.dist(run.b) / upf;
                    b.touches = run.walls.clone();
                    b = b
                        .computed("run", format!("{} of {n}", i + 1))
                        .computed("ends", run.ends.join(" / "))
                        .with("height_in", num_text(height_in), height_src.clone())
                        .with("thick_in", num_text(base_rules.thick_in), r.source("finishes.base_thick_in"))
                        .computed("room_perimeter_ft", num_text(laid.perimeter / upf))
                        .computed("doors_less_ft", num_text(laid.doors / upf))
                        .computed("behind_less_ft", num_text(laid.behind_total() / upf))
                        .computed("open_less_ft", num_text((laid.open + laid.short) / upf))
                        .computed("butt_less_ft", num_text(laid.butt / upf));
                    if !behind.is_empty() {
                        b = b.computed("behind", behind.clone());
                    }
                    if scheduled {
                        b.derived = Some(basis.clone());
                    } else {
                        b.inferred = Some(basis.clone());
                    }
                    let off = run.n * (t / 2.0);
                    b.blocks.push(Block::new(run.a + off, run.b + off, t, rm.z, rm.z + height_in * k));
                    batch.push(b);
                }
            }
        }
    }
    if want("drywall") || want("finishes") || want("framing") {
        ceilings(d, sp, r, ctx, batch, want, upf, k);
    }
    if want("specialties") {
        accessories(d, sp, r, ctx, batch, k);
        fixture_parts(d, sp, r, ctx, batch, k);
        // What a general note calls for at every exposed corner (Q6869).
        super::corners::lay_out(d, sp, r, ctx, batch);
        // What a general finish note calls for on the walls of a room type (Q6914).
        rails::lay_out(d, sp, r, ctx, batch, &doors, upf);
    }
}

/// The base round a room ([`base::lay`]): its level's `doors`, the wall faces by it of `walls`
/// (by level, lower case), what of `standing` stands by it, and its body's floor.
fn base_of(
    d: &Drawing,
    rm: &RoomEl,
    doors: &[(String, DoorZone)],
    walls: &BTreeMap<String, Vec<accessories::Wall>>,
    standing: &[base::Standing],
    br: &base::BaseRules,
    upf: f64,
) -> base::Laid {
    let here: Vec<&DoorZone> = doors.iter().filter(|(lv, _)| lv.eq_ignore_ascii_case(&rm.level)).map(|(_, z)| z).collect();
    let level = rm.level.to_ascii_lowercase();
    let (lo, hi) = rm.outline.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |a, p| {
        (Vec2::new(a.0.x.min(p.x), a.0.y.min(p.y)), Vec2::new(a.1.x.max(p.x), a.1.y.max(p.y)))
    });
    let m = upf;
    let faces: Vec<base::FaceLine> = walls
        .get(&level)
        .into_iter()
        .flatten()
        .map(|w| w.line())
        .map(|(a, u, len, wall, z0, z1)| base::FaceLine { a, u, len, wall, z0, z1 })
        .filter(|f| {
            let e = f.a + f.u * f.len;
            f.a.x.min(e.x) <= hi.x + m && f.a.x.max(e.x) >= lo.x - m && f.a.y.min(e.y) <= hi.y + m && f.a.y.max(e.y) >= lo.y - m
        })
        .collect();
    let standing: Vec<&base::Standing> = standing.iter().filter(|x| x.level == level && x.near(lo, hi, m)).collect();
    let region = d.model.get(rm.handle).and_then(|e| match &e.kind {
        EntityKind::Mesh(m) => base::Region::of(m),
        _ => None,
    });
    base::lay(&rm.outline, &here, &faces, &standing, region.as_ref(), rm.z, br, upf)
}

/// What comes with the rooms' tubs and showers (Q6850): a unit's own walls, a curtain set
/// ([`accessories::unitfinish::fixture_parts`]).
fn fixture_parts(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, k: f64) {
    let fixtures = accessories::fixtures(d, r);
    if fixtures.is_empty() && sp.trades.get("unit_codes").is_none() {
        return;
    }
    let walls = accessories::walls(d);
    let among = accessories::Among::new(r, &fixtures, &walls, &sp.mount_notes);
    let v = accessories::unitfinish::fixture_parts(r, ctx, &among, batch, k);
    batch.checks.insert("fixture_parts".into(), v);
    let v = accessories::unitfinish::unit_codes(d, sp, ctx, &among, batch, k);
    batch.checks.insert("unit_codes".into(), v);
}

/// One threshold an opening (Q6914): a finish plan's threshold code at a door whose hardware set
/// holds one marks the set's ([`accessories::unitfinish::one_threshold_a_door`]). After the
/// openings are laid.
pub(super) fn one_threshold_a_door(batch: &mut Batch) {
    accessories::unitfinish::one_threshold_a_door(batch);
}

/// How far past its wall's half thickness a room's outline may lie in a door's opening and still
/// cross it, inches: a room is traced on its walls' faces (or their lines), a little off.
const DOOR_FACE_REACH_IN: f64 = 2.0;
/// The slack past a door's jambs and its swing's radius, inches: an outline traced on them.
const DOOR_ZONE_SLACK_IN: f64 = 0.5;
/// The slack round its swing's arc and leaf lines, inches: a room is traced on the swing drawn
/// at the jamb, a little off the hinge the frame sets the built swing at.
const DOOR_LEAF_SLACK_IN: f64 = 1.25;
/// A room's outline is looked at in steps this long, inches, for the part of it in a door's zone.
const BASE_STEP_IN: f64 = 0.25;
/// Steps looked at round one room, at most (a room's outline longer than this many steps is
/// looked at in longer ones).
const MAX_BASE_STEPS: usize = 400_000;

/// A built door where the base round a room stops (Q6783): its opening through its wall (its
/// jambs on the wall's line, half the wall's thickness each side) and its swing's arc and open
/// leaf. None is a wall face: a room's outline crosses the opening where the door shuts, or is
/// traced through the open doorway round the swing (leaving the quarter circle out of the room
/// the leaf opens into and giving it to the room it opens from), and no base runs on any of it.
/// Only a side of the outline wholly within the swing's circle is the swing's: a wall face
/// inside it or running past it (the wall the door stands open against) keeps its base.
/// Taken from the opening and swing the build recorded ([`super::super::wallgen::door_faces`]):
/// the door's mesh box also holds its leaf standing open across the wall, so the box's middle is
/// off the wall by up to half the leaf (a door drawn open square to its wall, as a typical unit's
/// plan draws its doors, is 1 1/2' off for a 3' leaf). A door with neither is its mesh box's
/// middle and longer side, its width taken off a room with a side within a foot, as before.
#[derive(Clone, Copy, Debug)]
struct DoorZone {
    /// The opening's middle on the wall's line, the unit vector along the wall, its width (jamb to
    /// jamb) and half its wall's thickness; none for a door with no recorded opening or swing.
    opening: Option<(Vec2, Vec2, f64, f64)>,
    /// Its swing: hinge, open end, shut end.
    swing: Option<[Vec2; 3]>,
    /// Its middle and width as its mesh box gives them (the fallback).
    boxed: (Vec2, f64),
}

impl DoorZone {
    fn of(e: &cadaddy_doc::Entity) -> Option<DoorZone> {
        let (lo, hi) = super::super::fieldview::mesh_box(e)?;
        let boxed = (Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0), (hi[0] - lo[0]).max(hi[1] - lo[1]));
        let opening =
            super::super::wallgen::door_faces(e).and_then(|f| {
                let along = f.normal.perp();
                (f.mid.is_finite() && along.is_finite() && along.len() > 0.5 && f.width.is_finite() && f.width > 0.0 && f.half.is_finite())
                    .then_some((f.mid, along, f.width, f.half.max(0.0)))
            });
        let moved = super::super::bspec::stacked_by(e);
        let moved = if moved.is_finite() { moved } else { Vec2::ZERO };
        let swing = super::super::wallgen::door_swing(e)
            .map(|ps| ps.map(|p| p + moved))
            .filter(|[h, o, s]| h.is_finite() && o.is_finite() && s.is_finite() && h.dist(*o) > 1e-9 && h.dist(*s) > 1e-9);
        (boxed.0.is_finite() && boxed.1.is_finite()).then_some(DoorZone { opening, swing, boxed })
    }

    /// Whether the door's opening or swing was recorded (else only its box is known).
    fn recorded(&self) -> bool {
        self.opening.is_some() || self.swing.is_some()
    }

    /// Whether a plan point of a side `a`-`b` of a room's outline is in the door's opening, or on
    /// its swing's arc or open leaf with the side wholly within the swing's circle (`upf`: units
    /// per foot).
    fn holds(&self, p: Vec2, (a, b): (Vec2, Vec2), upf: f64) -> bool {
        let slack = DOOR_ZONE_SLACK_IN * upf / 12.0;
        let leaf = DOOR_LEAF_SLACK_IN * upf / 12.0;
        let in_opening = self.opening.is_some_and(|(mid, along, width, half)| {
            let v = p - mid;
            v.dot(along).abs() <= width / 2.0 + slack && v.cross(along).abs() <= half + DOOR_FACE_REACH_IN * upf / 12.0
        });
        in_opening
            || self.swing.is_some_and(|[h, open, shut]| {
                let (v, o, s) = (p - h, open - h, shut - h);
                let r = o.len().max(s.len());
                // In the quarter circle: on the open leaf's side of the shut leaf's line and on
                // the shut leaf's side of the open leaf's line (the open leaf's slack only off
                // the door's wall: past the hinge's jamb is the wall's face) ...
                let turn = s.cross(o).signum();
                let past_open = if v.dot(o) / o.len() > leaf { leaf } else { slack };
                let inside = v.len() <= r + leaf && turn * s.cross(v) / s.len() >= -leaf && turn * v.cross(o) / o.len() >= -past_open;
                // ... on its arc or its open leaf, on a side traced round the swing (no further
                // from the hinge than the leaf is long).
                let traced = a.dist(h) <= r + leaf && b.dist(h) <= r + leaf;
                inside && traced && ((v.len() - r).abs() <= leaf || seg_dist(p, h, open) <= leaf)
            })
    }

    /// A box round the door's zone: `[x0, y0, x1, y1]`.
    fn extent(&self, upf: f64) -> [f64; 4] {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut add = |p: Vec2, r: f64| {
            b = [b[0].min(p.x - r), b[1].min(p.y - r), b[2].max(p.x + r), b[3].max(p.y + r)];
        };
        if let Some((mid, _, width, half)) = self.opening {
            add(mid, width / 2.0 + half + DOOR_FACE_REACH_IN * upf / 12.0);
        }
        if let Some([h, o, s]) = self.swing {
            add(h, o.dist(h).max(s.dist(h)) + upf);
        }
        b
    }
}

/// The length of a room's `outline` in the zones of its level's `doors` (`upf`: units per foot),
/// and the widths of the doors with no recorded zone by it: what the base round the room leaves
/// out at its doors.
#[cfg(test)]
fn base_cut(outline: &[Vec2], doors: &[&DoorZone], upf: f64) -> f64 {
    let laid = base::lay(outline, doors, &[], &[], None, 0.0, &base::BaseRules::of(&Rules::default()), upf);
    laid.doors
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + ab * t)
}

/// Each built ceiling as its boards (gypsum) or tiles and grid.
#[allow(clippy::too_many_arguments)]
fn ceilings(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool, upf: f64, k: f64) {
    let mut boards: Vec<super::ceilboard::BoardCeiling> = Vec::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("ceiling")).take(MAX_ROOMS) {
        // Following an edit: only the ceilings it touched (Q6816).
        if !ctx.lays_ceiling(e.handle) {
            continue;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let level = super::super::bspec::made_level(e).unwrap_or_default();
        let polys: Vec<(Vec<Vec2>, f64)> = geo::flat_faces(m);
        let Some(z) = polys.iter().map(|p| p.1).reduce(f64::min) else { continue };
        let polys: Vec<Vec<Vec2>> = polys.into_iter().filter(|p| (p.1 - z).abs() < 1e-6).map(|p| p.0).collect();
        let own_area = polys.iter().map(|p| cadaddy_geom::shoelace(p).abs()).sum::<f64>() / (upf * upf);
        if own_area < 1.0 {
            continue;
        }
        // Its own zone (Q6784): its outline less the zones of the reflected ceiling plan in it
        // (a ceiling split out of it, a soffit, one drawn twice): its quantities are the zone's.
        let zone = zones::zone_of(&polys, e.handle, &level, ctx);
        let area = zone.area / (upf * upf);
        let room = super::super::bimlook::made_tag(e, key::ROOM).map(str::to_string).filter(|x| !x.is_empty()).or_else(|| {
            let c = polys.first().map(|p| centroid(p))?;
            ctx.room_at(&level, c).map(Ctx::room_label)
        });
        let room = room.unwrap_or_default();
        let room_spec = super::super::ceilings::spec_room_of(sp, &level, &room);
        // A room the finish schedule leaves open to the structure has no ceiling (Q6773).
        if room_spec.is_some_and(super::super::finishsched::no_ceiling) {
            continue;
        }
        // Its type: the built ceiling's (the reflected ceiling plan's, or the one given its room),
        // else the one given its room since it was built.
        let tagged = super::super::bimlook::made_tag(e, "type").unwrap_or_default().to_string();
        let (ty_name, given_by) = if tagged.is_empty() {
            match room_spec.and_then(|r| Some((r.ceiling_type.clone()?, r.ceiling_type_source.clone()))) {
                Some((t, by)) => (t, Some(by.unwrap_or_else(|| "the room's ceiling type".into()))),
                None => (String::new(), None),
            }
        } else {
            (tagged, super::super::bimlook::made_tag(e, "type_source").map(str::to_string))
        };
        let ct = sp.ceiling_types.iter().find(|t| !ty_name.is_empty() && t.name.trim().eq_ignore_ascii_case(ty_name.trim()));
        let grid = matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Grid));
        if matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Open)) {
            continue;
        }
        // Its perimeter: its zone's outline (a built ceiling is triangles: never theirs).
        let per: f64 = zone.perimeter() / upf;
        let c0 = if zone.main_loop().len() >= 3 { centroid(zone.main_loop()) } else { polys.first().map(|p| centroid(p)).unwrap_or(Vec2::ZERO) };
        let room_el = ctx.room_at(&level, c0);
        tally_zone(batch, room_el, &zone, area, upf);
        if area < 1.0 {
            // Wholly another zone's (drawn twice, or every part split out of it): nothing of its own.
            continue;
        }
        if grid {
            if !want("finishes") {
                continue;
            }
            // The wall angle runs where the lay-in zone meets the walls (its room's outline, else
            // its own outline), not along the edge it shares with another zone.
            let walls: &[Vec<Vec2>] = match room_el {
                Some(r) => std::slice::from_ref(&r.outline),
                None => &zone.own,
            };
            let wall_runs = zones::along_runs(&zone, walls, upf);
            let wall_angle = wall_runs.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / upf;
            let tile = ct.and_then(|t| t.grid_in).unwrap_or_else(|| {
                let v = r.nums("finishes.act_tile_in");
                [v.first().copied().unwrap_or(24.0), v.get(1).copied().unwrap_or(24.0)]
            });
            let t_src = if ct.and_then(|t| t.grid_in).is_some() {
                Source::from_doc(SourceKind::Legend, &format!("ceiling type {ty_name}"))
            } else {
                r.source("finishes.act_tile_in")
            };
            let tile_sf = (tile[0] * tile[1] / 144.0).max(0.1);
            let main_sp = r.num("finishes.grid_main_spacing_ft", 4.0).max(1.0);
            // Laid at the module over its whole zone (Q6870): every part of it tiled, its grid
            // lines the zone's length; too big or complex a zone keeps its quantities by area.
            let (th, z0) = (0.75 * k, z - 0.75 * k);
            let layout = actgrid::lay(&zone, tile, main_sp * upf, upf, z0, th);
            let mut p =
                Piece::new("finishes", "tile", format!("acoustical ceiling tile {}x{}", num_text(tile[0]), num_text(tile[1])), &level, t_src.clone());
            p.host = Some(e.handle);
            p.room = room.clone();
            p.area_sf = area;
            p.qty = (area / tile_sf).ceil();
            p.ty = ty_name.clone();
            p = zone_props(p, &zone, area, upf);
            match layout.as_ref().filter(|l| !l.tiles.faces.is_empty()) {
                Some(l) => {
                    let r2 = |v: f64| num_text((v * 100.0).round() / 100.0);
                    p = p
                        .computed("tiles_laid", l.cells.to_string())
                        .computed("field_sf", r2(l.laid / (upf * upf)))
                        .computed("module_in", format!("{}x{}", num_text(l.along / k), num_text(l.across / k)));
                    p.custom = Some(l.tiles.clone());
                }
                None => p.custom = Some(plate(zone.main_loop(), z0, th)),
            }
            let ti = batch.push(p);
            let g_src = r.source("finishes.grid_main_spacing_ft");
            let Some(l) = layout else {
                // By area: one piece of each, its body a marker.
                let mains = area / main_sp;
                let short = tile[0].min(tile[1]) / 12.0;
                let tees = area / short.max(0.5);
                for (kind, item, len) in [
                    ("grid_main", "ceiling grid main runner", mains),
                    ("grid_tee", "ceiling grid cross tee", tees),
                    ("wall_angle", "ceiling wall angle", wall_angle),
                ] {
                    let mut g = Piece::new("finishes", kind, item, &level, g_src.clone());
                    g.host = Some(e.handle);
                    g.room = room.clone();
                    g.length_ft = len;
                    g = zone_props(g, &zone, area, upf).computed("laid_as", "by area: the zone too big or complex to lay out at the module");
                    g.blocks.push(marker(c0, 1.0 * k, z - 2.0 * k, 1.0 * k));
                    let gi = batch.push(g);
                    batch.link(gi, ti);
                }
                continue;
            };
            // Each main runner a run of its line across the zone (spliced from its stock), each
            // cross tee a piece between the mains, the short tees between those; the tee's face
            // flush with the tile's underside.
            let main_stock = r.num("finishes.grid_main_stock_ft", 12.0).max(1.0);
            let angle_stock = r.num("finishes.wall_angle_stock_ft", 12.0).max(1.0);
            let tee_size = |m: f64| format!("{}'", num_text((m / upf * 100.0).round() / 100.0));
            let sets: [(&'static str, &str, &[actgrid::Seg], f64, String); 3] = [
                ("grid_main", "ceiling grid main runner", &l.mains, 1.5, String::new()),
                ("grid_tee", "ceiling grid cross tee", &l.tees, 1.5, tee_size(main_sp * upf)),
                ("grid_tee", "ceiling grid cross tee", &l.short_tees, 1.0, tee_size(l.along)),
            ];
            for (kind, item, segs, h_in, size) in sets {
                for (a, b) in segs {
                    let len = a.dist(*b) / upf;
                    let mut g = Piece::new("finishes", kind, item, &level, g_src.clone());
                    g.host = Some(e.handle);
                    g.room = room.clone();
                    g.length_ft = len;
                    g.size = size.clone();
                    g.ty = ty_name.clone();
                    if kind == "grid_main" {
                        g.qty = (len / main_stock - 1e-6).ceil().max(1.0);
                        g = g.computed("spacing_ft", num_text(main_sp));
                    }
                    g.blocks.push(Block::new(*a, *b, 0.9375 * k, z0, z0 + h_in * k));
                    let gi = batch.push(g);
                    batch.link(gi, ti);
                }
            }
            for (a, b) in &wall_runs {
                let len = a.dist(*b) / upf;
                let mut g = Piece::new("finishes", "wall_angle", "ceiling wall angle", &level, g_src.clone());
                g.host = Some(e.handle);
                g.room = room.clone();
                g.length_ft = len;
                g.qty = (len / angle_stock - 1e-6).ceil().max(1.0);
                g = g
                    .computed("zone_perimeter_ft", num_text((per * 100.0).round() / 100.0))
                    .computed("along_walls_ft", num_text((wall_angle * 100.0).round() / 100.0))
                    .computed("walls_from", if room_el.is_some() { "its room's outline" } else { "its own outline (no room)" });
                g.blocks.push(Block::new(*a, *b, 0.875 * k, z0, z0 + 0.875 * k));
                let gi = batch.push(g);
                batch.link(gi, ti);
            }
            continue;
        }
        // Gypsum: its board layers: the ceiling type's; with no type, the membrane of the rated
        // assembly over the level (an assumption, with its basis); else the rules' default.
        let typed = ct.filter(|t| t.layers.iter().any(is_board)).map(|t| {
            let src = match &given_by {
                Some(by) => Source::from_doc(SourceKind::User, &format!("ceiling type {} given for the room ({by})", t.name)),
                None => Source::from_doc(SourceKind::Legend, &format!("ceiling type {}", t.name)),
            };
            (t, src)
        });
        let membrane = if ct.is_none() { rated_membrane(sp, r, &level, room_spec) } else { None };
        let rated = typed.as_ref().is_some_and(|(t, _)| rating_of(t).is_some()) || membrane.is_some();
        // The assembly's channel is laid with its other layers (Q6779), not here.
        let mut assembly_channel = false;
        let bu = match typed.or_else(|| membrane.map(|(t, why)| (t, Source::from_doc(SourceKind::Rule, &why)))) {
            Some((t, src)) => membrane::BuildUp::of_type(t, &src, r),
            // No ceiling type: the membrane of the legend's floor/ceiling or roof/ceiling assembly
            // over it (Q6779), hung under its channel; else the rules' ceiling.
            None => match super::assemblies::membrane(sp, ctx, &level, c0) {
                Some(m) => {
                    assembly_channel = m.channel.is_some();
                    let mut bu = membrane::BuildUp::of_boards(
                        m.boards.into_iter().map(|(material, th_in, src)| membrane::Board { material, th_in, src }).collect(),
                    );
                    bu.spacer = m.channel.map(|(material, depth_in, src)| membrane::Spacer { material, depth_in, spacing_in: None, src });
                    bu
                }
                None => {
                    let (board, th, n) = default_ceiling(r);
                    membrane::BuildUp::of_boards(
                        (0..n).map(|_| membrane::Board { material: board.clone(), th_in: th, src: r.source("drywall.ceiling_board") }).collect(),
                    )
                }
            },
        };
        // Where it hangs (Q6776): fastened to the framing over it, stacked from that framing's
        // underside down (its channel, then layer 1, layer 2…); suspended or with no framing
        // near: its last layer's underside at the room's ceiling height.
        let floor = sp.level(&level).map(|l| l.elevation_ft * upf).filter(|v| v.is_finite()).unwrap_or(0.0);
        let over = ctx.over(d, sp);
        let hang = membrane::hang(&polys, z, floor, &bu, rated, over, r, k);
        let face = hang.face();
        let change_in = (face - z) / k;
        let design_src = room_spec
            .and_then(|x| x.ceiling_source.as_deref())
            .map(super::super::mepatoms::rule_source)
            .unwrap_or_else(|| Source::from_doc(SourceKind::Print, "the built ceiling's height (the room's ceiling height)"));
        let mut extra: Vec<(&'static str, String, Source)> = vec![("hung_from", hang.why.clone(), hang.src.clone())];
        if change_in.abs() > 1.0 / 32.0 {
            extra.push(("ceiling_height_design", membrane::ft_in((z - floor) / k), design_src));
            extra.push(("ceiling_height_built", membrane::ft_in((face - floor) / k), Source::computed()));
            extra.push(("ceiling_height_change_in", num_text(change_in), Source::computed()));
        }
        tally_hang(batch, &hang, change_in, &level, &room, z, face, floor, k);
        if want("framing") && !assembly_channel {
            membrane::channel(&polys, &bu, &hang, r, &level, &room, e.handle, upf, batch);
        }
        if want("drywall") {
            // Boarded once every ceiling is known: the ceilings of one plane share one layout.
            let channel_words = r.words("drywall.ceiling_channel_words");
            let channel = assembly_channel
                || ct.is_some_and(|t| {
                    t.layers.iter().any(|l| {
                        let m = l.material.to_ascii_uppercase();
                        l.category.eq_ignore_ascii_case("furring") || channel_words.iter().any(|w| m.contains(w.as_str()))
                    })
                });
            boards.push(super::ceilboard::BoardCeiling {
                host: e.handle,
                level: level.clone(),
                room: room.clone(),
                // Layer 1's top (Q6776): under the framing over it less its channel, else its
                // boards over the room's ceiling height; under framing, sheet by sheet.
                z: face + bu.boards_in() * k,
                polys: polys.clone(),
                area,
                per,
                c0,
                layers: bu.boards.iter().map(|b| (b.material.clone(), b.th_in, b.src.clone())).collect(),
                channel,
                top: hang.under.is_some().then(|| {
                    let (hang, polys) = (hang.clone(), polys.clone());
                    Box::new(move |a: Vec2, c: Vec2| hang.top_at(over, &polys, a, c)) as Box<dyn Fn(Vec2, Vec2) -> f64>
                }),
                extra: extra.clone(),
            });
        }
        // Painted unless the room's scheduled ceiling finish is something else (Q6773).
        if want("finishes") && !room.is_empty() && !room_spec.is_some_and(super::super::finishsched::bare_ceiling) {
            // The paint system the specification gives gypsum board ceilings (Q6775).
            let (coats, coats_src, system) = super::walls::paint_system(r, "gypsum board", "ceilings");
            for coat in 1..=coats {
                let mut p = Piece::new("finishes", "paint", r.text("finishes.paint_item"), &level, coats_src.clone());
                if !system.is_empty() {
                    p = p.with("paint_system", system.clone(), coats_src.clone());
                }
                p.host = Some(e.handle);
                p.room = room.clone();
                p.ty = if coat == 1 && coats > 1 { "primer".into() } else { "finish coat".into() };
                p.area_sf = area;
                p = zone_props(p, &zone, area, upf);
                p = p.computed("coat", coat.to_string()).computed("face", "ceiling");
                p.custom = Some(plate(polys.first().map(Vec::as_slice).unwrap_or(&[]), face - 0.02 * k * (coat as f64 + 1.0), 0.02 * k));
                batch.push(p);
            }
        }
    }
    super::ceilboard::board(d, &boards, r, batch, upf, k);
    close_zones(batch, ctx);
}

/// Most ceilings listed in the check whose ceiling height and stacked finish disagree.
const MAX_LISTED: usize = 40;

/// A ceiling piece's zone (Q6784): its area, and what the zones in it took out of its outline.
fn zone_props(p: Piece, zone: &zones::Zone, area_sf: f64, upf: f64) -> Piece {
    let r2 = |v: f64| num_text((v * 100.0).round() / 100.0);
    let mut p = p.computed("zone_area_sf", r2(area_sf));
    if !zone.by.is_empty() {
        p = p
            .computed("zone_cut_sf", r2(zone.cut() / (upf * upf)))
            .computed("zone_cut_by", zone.by.iter().take(16).map(|h| h.hex()).collect::<Vec<_>>().join(" "));
    }
    if zone.too_complex {
        p = p.computed("zone_note", "outline too complex to cut: its own outline kept");
    }
    p
}

/// Count each ceiling's zone for the build's check (`ceilingZones`, Q6784): every ceiling of the
/// reflected ceiling plan its own, with its own area; the zones taken out of another; and per room
/// the ceilings' zone areas summed (checked against each room's area once all are in).
fn tally_zone(batch: &mut Batch, room: Option<&RoomEl>, zone: &zones::Zone, area_sf: f64, upf: f64) {
    let c = batch.checks.entry("ceilingZones".to_string()).or_insert_with(|| {
        json!({"rule": "each ceiling zone of the reflected ceiling plan is its own ceiling: its quantities from its own area and edges", "ceilings": 0, "cut": 0, "cutSf": 0.0, "wholeInAnother": 0, "tooComplex": 0, "byRoom": {}})
    });
    let bump = |c: &mut Value, key: &str, by: f64| {
        let n = c.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        c[key] = json!(((n + by) * 100.0).round() / 100.0);
    };
    bump(c, "ceilings", 1.0);
    if !zone.by.is_empty() {
        bump(c, "cut", 1.0);
        bump(c, "cutSf", zone.cut() / (upf * upf));
    }
    if area_sf < 1.0 {
        bump(c, "wholeInAnother", 1.0);
    }
    if zone.too_complex {
        bump(c, "tooComplex", 1.0);
    }
    if let Some(k) = room.map(|r| r.handle.hex())
        && let Some(by) = c.get_mut("byRoom").and_then(Value::as_object_mut)
        && (by.len() < MAX_ROOMS || by.contains_key(&k))
    {
        let n = by.get(&k).and_then(Value::as_f64).unwrap_or(0.0);
        by.insert(k, json!(n + area_sf));
    }
}

/// The check over the rooms once every ceiling is counted (Q6784): per room the sum of its
/// ceilings' zone areas against its area; the rooms over it (an area counted twice) listed.
fn close_zones(batch: &mut Batch, ctx: &Ctx) {
    let Some(c) = batch.checks.get_mut("ceilingZones") else { return };
    let by = c.get("byRoom").and_then(Value::as_object).cloned().unwrap_or_default();
    let upf = ctx.upf;
    let (mut checked, mut over, mut listed) = (0usize, 0usize, Vec::new());
    for rm in ctx.rooms.iter().take(MAX_ROOMS) {
        let label = Ctx::room_label(rm);
        let Some(sum) = by.get(&rm.handle.hex()).and_then(Value::as_f64) else { continue };
        let room_sf = cadaddy_geom::shoelace(&rm.outline).abs() / (upf * upf);
        checked += 1;
        if sum > room_sf * 1.01 + 1.0 {
            over += 1;
            if listed.len() < MAX_LISTED {
                listed.push(
                    json!({key::LEVEL: rm.level, key::ROOM: label, "roomSf": (room_sf * 10.0).round() / 10.0, "ceilingsSf": (sum * 10.0).round() / 10.0}),
                );
            }
        }
    }
    if let Some(o) = c.as_object_mut() {
        o.remove("byRoom");
        o.insert("roomsChecked".into(), json!(checked));
        o.insert("roomsOverCounted".into(), json!(over));
        o.insert("overCounted".into(), json!(listed));
    }
}

/// Count how a ceiling hangs for the build's check (`ceilingMembranes`): stacked under the
/// framing or hung at its height, and where the room's ceiling height and the finish as stacked
/// disagree (each listed with both).
#[allow(clippy::too_many_arguments)]
fn tally_hang(batch: &mut Batch, hang: &membrane::Hang, change_in: f64, level: &str, room: &str, z: f64, face: f64, floor: f64, k: f64) {
    let c = batch.checks.entry("ceilingMembranes".to_string()).or_insert_with(|| {
        json!({"rule": "drywall.ceiling_under_framing", "stackedUnderFraming": 0, "hungAtCeilingHeight": 0, "heightChanged": 0, "maxChangeIn": 0.0, "changed": []})
    });
    let bump = |c: &mut Value, key: &str| {
        let n = c.get(key).and_then(Value::as_u64).unwrap_or(0);
        c[key] = json!(n + 1);
    };
    bump(c, if hang.under.is_some() { "stackedUnderFraming" } else { "hungAtCeilingHeight" });
    if change_in.abs() > 1.0 / 32.0 {
        bump(c, "heightChanged");
        let most = c.get("maxChangeIn").and_then(Value::as_f64).unwrap_or(0.0);
        if change_in.abs() > most.abs() {
            c["maxChangeIn"] = json!((change_in * 1000.0).round() / 1000.0);
        }
        if let Some(list) = c.get_mut("changed").and_then(Value::as_array_mut)
            && list.len() < MAX_LISTED
        {
            list.push(json!({
                key::LEVEL: level,
                key::ROOM: room,
                "design": membrane::ft_in((z - floor) / k),
                "built": membrane::ft_in((face - floor) / k),
                "changeIn": (change_in * 1000.0).round() / 1000.0,
                "why": hang.why,
            }));
        }
    }
}

/// The ceiling fastened under the framing over a room (Q6776): its channel and boards, inches,
/// and what it is: the room's ceiling type, else the membrane of the rated assembly over its
/// level. None where that ceiling is suspended, tile or open, or no type is known. The trade
/// rules' data (a project's own trade rules come in at the build).
pub(super) fn under_framing_in(sp: &BuildingSpec, room: &cadaddy_walk3d::SpecRoom, level: &str) -> Option<(f64, String)> {
    let r = Rules::default();
    let named = room.ceiling_type.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let (t, why) = match named {
        Some(n) => (sp.ceiling_types.iter().take(500).find(|t| t.name.trim().eq_ignore_ascii_case(n))?, "the room's ceiling type"),
        None => (rated_membrane(sp, &r, level, Some(room))?.0, "the membrane of the rated assembly over it"),
    };
    if t.kind != cadaddy_walk3d::CeilingKind::Gypsum || !t.layers.iter().any(is_board) {
        return None;
    }
    let bu = membrane::BuildUp::of_type(t, &Source::computed(), &r);
    if bu.suspended.is_some() {
        return None;
    }
    let total = bu.spacer_in() + bu.boards_in();
    let channel = bu.spacer.as_ref().map(|s| format!("{} {} and ", inches_text(s.depth_in), s.material)).unwrap_or_default();
    let n = bu.boards.len();
    Some((total, format!("{why}, {}: {channel}{n} board layer{}", t.name, if n == 1 { "" } else { "s" })))
}

/// What a built gypsum ceiling is fastened up with (Q6777): the depth of its layers under the
/// framing it hangs from (channel and boards, inches), whether it is a rated membrane, and what
/// says so. The same type the ceiling's boards are laid from: its own (the RCP's or the one given
/// its room), else the rated assembly's membrane over its level, else the rules' ceiling.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Membrane {
    pub depth_in: f64,
    pub rated: bool,
    pub what: String,
}

/// A built ceiling's membrane; None for a lay-in (grid) or open ceiling.
pub(super) fn membrane_of(e: &cadaddy_doc::Entity, sp: &BuildingSpec, r: &Rules, ctx: &Ctx) -> Option<Membrane> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let level = super::super::bspec::made_level(e).unwrap_or_default();
    let polys: Vec<(Vec<Vec2>, f64)> = geo::flat_faces(m);
    let z = polys.iter().map(|p| p.1).reduce(f64::min)?;
    let c = polys.iter().find(|p| (p.1 - z).abs() < 1e-6).map(|p| centroid(&p.0))?;
    let room = super::super::bimlook::made_tag(e, key::ROOM)
        .map(str::to_string)
        .filter(|x| !x.is_empty())
        .or_else(|| ctx.room_at(&level, c).map(Ctx::room_label))
        .unwrap_or_default();
    let room_spec = super::super::ceilings::spec_room_of(sp, &level, &room);
    let tagged = super::super::bimlook::made_tag(e, "type").unwrap_or_default().to_string();
    let ty_name = if tagged.is_empty() { room_spec.and_then(|r| r.ceiling_type.clone()).unwrap_or_default() } else { tagged };
    let ct = sp.ceiling_types.iter().find(|t| !ty_name.is_empty() && t.name.trim().eq_ignore_ascii_case(ty_name.trim()));
    if matches!(ct.map(|t| t.kind), Some(cadaddy_walk3d::CeilingKind::Grid | cadaddy_walk3d::CeilingKind::Open)) {
        return None;
    }
    // Its layers from the room's face up to the framing: boards and the channel they are on.
    let depth = |t: &cadaddy_walk3d::CeilingType| -> f64 {
        t.layers.iter().take(12).take_while(|l| l.category != "framing").map(|l| l.thickness_in.max(0.0)).filter(|v| v.is_finite()).sum()
    };
    let typed = ct.filter(|t| t.layers.iter().any(is_board));
    if let Some(t) = typed {
        return Some(Membrane { depth_in: depth(t), rated: rating_of(t).is_some(), what: format!("ceiling type {}", t.name) });
    }
    if ct.is_none()
        && let Some((t, _)) = rated_membrane(sp, r, &level, room_spec)
    {
        return Some(Membrane { depth_in: depth(t), rated: true, what: format!("ceiling type {} (the rated assembly's membrane, assumed)", t.name) });
    }
    let (board, th, n) = default_ceiling(r);
    Some(Membrane {
        depth_in: th * n as f64,
        rated: ct.and_then(rating_of).is_some(),
        what: format!("{n} layer{} of {board} ({})", if n == 1 { "" } else { "s" }, r.source_text("drywall.ceiling_board")),
    })
}

/// A board layer of a ceiling build-up.
fn is_board(l: &cadaddy_walk3d::AssemblyLayer) -> bool {
    l.category == "board" || l.material.to_ascii_uppercase().contains("GYP")
}

/// The rules' ceiling with no type: its board, thickness (inches) and number of layers.
fn default_ceiling(r: &Rules) -> (String, f64, usize) {
    let board = Some(r.text("drywall.ceiling_board")).filter(|b| !b.trim().is_empty()).unwrap_or_else(|| "gypsum board ceiling".into());
    let th = r.num("drywall.ceiling_board_in", 0.625).clamp(0.25, 2.0);
    let n = r.num("drywall.ceiling_layers", 1.0).round().clamp(1.0, 6.0) as usize;
    (board, th, n)
}

/// A rated ceiling type's fire rating, when it has one (`1 HR`; not `NR`, `0 HR`).
pub(super) fn rating_of(t: &cadaddy_walk3d::CeilingType) -> Option<&str> {
    t.fire_rating.as_deref().map(str::trim).filter(|f| f.chars().any(|c| ('1'..='9').contains(&c)))
}

/// What an untyped ceiling of `level` is when the documents rate the assembly over the level:
/// over the top storey the roof/ceiling assembly, over any other the floor/ceiling assembly; its
/// membrane is a rated gypsum ceiling type of the ceiling legend: the one the room's ceiling
/// height comes from, else the one named for that assembly (rule words), else one named for
/// neither. The type and why (an assumption, the alternative said).
pub(super) fn rated_membrane<'a>(
    sp: &'a BuildingSpec,
    r: &Rules,
    level: &str,
    room: Option<&cadaddy_walk3d::SpecRoom>,
) -> Option<(&'a cadaddy_walk3d::CeilingType, String)> {
    let lv = sp.level(level)?;
    let rated: Vec<&cadaddy_walk3d::CeilingType> = sp
        .ceiling_types
        .iter()
        .take(500)
        .filter(|t| t.kind == cadaddy_walk3d::CeilingKind::Gypsum && rating_of(t).is_some() && t.layers.iter().any(is_board))
        .collect();
    if rated.is_empty() {
        return None;
    }
    let storey = |name: &str| !super::super::wallgen::roof_level(&sp.levels, name);
    let roof_over = !sp
        .levels
        .iter()
        .any(|o| storey(&o.name) && o.elevation_ft.is_finite() && lv.elevation_ft.is_finite() && o.elevation_ft > lv.elevation_ft + 1e-6);
    let (kind, words, other) = if roof_over {
        ("roof", r.words("drywall.roof_ceiling_words"), r.words("drywall.floor_ceiling_words"))
    } else {
        ("floor", r.words("drywall.floor_ceiling_words"), r.words("drywall.roof_ceiling_words"))
    };
    let words_of = |t: &str| -> Vec<String> {
        t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '-').filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let says = |t: &cadaddy_walk3d::CeilingType, ws: &[String]| {
        let have = words_of(&format!("{} {}", t.name, t.description));
        let have: Vec<String> = have.iter().flat_map(|w| w.split('-').map(str::to_string).collect::<Vec<_>>()).collect();
        ws.iter().any(|w| have.iter().any(|h| h == w))
    };
    let basis_words = room.and_then(|x| x.ceiling_source.as_deref()).map(words_of).unwrap_or_default();
    let from_basis: Vec<_> = rated.iter().copied().filter(|t| basis_words.iter().any(|w| w.eq_ignore_ascii_case(t.name.trim()))).collect();
    let named: Vec<_> = rated.iter().copied().filter(|t| says(t, &words)).collect();
    let neither: Vec<_> = rated.iter().copied().filter(|t| !says(t, &words) && !says(t, &other)).collect();
    let (tier, why) = if !from_basis.is_empty() {
        (from_basis, "the room's ceiling height is worked out from it".to_string())
    } else if !named.is_empty() {
        (named, format!("the type the legend names for the {kind}/ceiling assembly"))
    } else if !neither.is_empty() {
        let n = neither.len();
        (neither, if n == 1 { "the legend's only rated gypsum ceiling".into() } else { "the legend's first rated gypsum ceiling".into() })
    } else {
        return None;
    };
    let t = tier.first().copied()?;
    let others: Vec<&str> = tier.iter().skip(1).take(6).map(|x| x.name.as_str()).collect();
    let boards = t.layers.iter().filter(|l| is_board(l)).count();
    let desc = if t.description.trim().is_empty() { String::new() } else { format!(" ({})", t.description.trim()) };
    let (board, _, n) = default_ceiling(r);
    let mut text = format!(
        "assumed: no ceiling type given; the {kind}/ceiling assembly over level {} is rated ({}), so this ceiling is its membrane: ceiling type {}{desc} of the ceiling legend, {boards} board layer{} ({why})",
        lv.name,
        rating_of(t).unwrap_or_default(),
        t.name,
        if boards == 1 { "" } else { "s" },
    );
    if !others.is_empty() {
        text.push_str(&format!("; other rated types: {}", others.join(", ")));
    }
    text.push_str(&format!(
        "; alternative: {n} layer{} of {board} where this ceiling is not that assembly's membrane",
        if n == 1 { "" } else { "s" }
    ));
    Some((t, text))
}

/// The rooms of unit types (guest rooms): the room elements whose number a unit instance has.
fn unit_rooms<'a>(sp: &BuildingSpec, ctx: &'a Ctx) -> Vec<(&'a RoomEl, String)> {
    let units: Vec<(String, String, String)> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .take(50_000)
        .filter_map(|u| {
            let t = |k: &str| u.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
            let number = t("number");
            (!number.is_empty()).then(|| (t(key::LEVEL), number, if t("unit_type").is_empty() { t("type") } else { t("unit_type") }))
        })
        .collect();
    let mut out = Vec::new();
    for rm in &ctx.rooms {
        if rm.number.trim().is_empty() {
            continue;
        }
        if let Some((_, _, ty)) =
            units.iter().find(|(lv, n, _)| n.eq_ignore_ascii_case(rm.number.trim()) && (lv.is_empty() || lv.eq_ignore_ascii_case(&rm.level)))
        {
            out.push((rm, ty.clone()));
        }
    }
    out
}

/// The toilet accessories the submittals list, in the rooms their titles name: a unit's rooms
/// (guest rooms) or the public toilets. A quantity of one or more each takes the rooms in scope
/// a share each; a smaller one goes to the rooms of the class (accessible or not) whose number it
/// matches best (`4` grab bars to the 4 accessible units, `40` shower rods to the 40 others).
/// Each piece goes on a wall face of its room by its kind's rule ([`accessories`]): beside the
/// fixture it is set by, at its mounting height; never at the room's centre (Q6795).
fn accessories(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, k: f64) {
    let scheduled = |f: &&Fact| f.scope.starts_with(docs::SCHEDULED);
    let items: Vec<&Fact> = r.facts_of("specialties.accessory").filter(|f| !scheduled(f)).collect();
    let listed: Vec<&Fact> = r.facts_of("specialties.accessory").filter(scheduled).collect();
    let partitions: Vec<&Fact> = r.facts_of("specialties.partition").filter(scheduled).collect();
    let casework: Vec<&Fact> = r.facts_of("specialties.casework").filter(scheduled).collect();
    if items.is_empty() && listed.is_empty() && partitions.is_empty() && casework.is_empty() {
        batch
            .missing
            .insert("toilet accessories".into(), "no toilet accessory submittal or schedule read (bim.atoms.docs, the print set's schedules)".into());
        return;
    }
    let units = unit_rooms(sp, ctx);
    let public_words = r.words("specialties.public_room_words");
    // A public toilet by its name's words (whole words: `RR`, not the `RR` in a corridor).
    let public: Vec<&RoomEl> = ctx
        .rooms
        .iter()
        .filter(|rm| {
            let name = rm.name.to_ascii_uppercase();
            let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
            public_words.iter().any(|w| if w.contains(' ') { name.contains(w.as_str()) } else { words.contains(&w.as_str()) })
        })
        .collect();
    let fixtures = accessories::fixtures(d, r);
    let walls = accessories::walls(d);
    let among = accessories::Among::new(r, &fixtures, &walls, &sp.mount_notes);
    let kinds = accessories::kinds(r);
    let acc_words = r.words("specialties.accessible_words");
    // An accessible room: its unit type says so, or a fixture in it does.
    let accessible = |ty: &str, rm: &RoomEl| {
        let p = accessories::padded(ty);
        acc_words.iter().any(|w| p.contains(&accessories::padded(w))) || among.in_room(rm).iter().any(|f| f.accessible)
    };
    let mut unplaced = 0.0;
    let mut nth: BTreeMap<Handle, usize> = BTreeMap::new();
    let (mut on_fixture, mut on_room_wall) = (0usize, 0usize);
    // A print schedule's rows (Q6798): where no submittal lists the accessories (a submittal is
    // the one bought), in the toilet rooms by their fixtures.
    let restroom_kinds = r.words("specialties.restroom_fixtures");
    let mut restrooms = once(
        ctx.rooms.iter().filter(|rm| {
            public.iter().any(|p| p.handle == rm.handle)
                || among.in_room(rm).iter().any(|f| restroom_kinds.iter().any(|k| f.kind.eq_ignore_ascii_case(k)))
        }),
        k,
    );
    // A water closet or urinal in no room the model traced: a stand-in toilet room round it and
    // the fixtures by it (its accessories still go by it; the room is said to be untraced).
    let untraced = if listed.is_empty() && partitions.is_empty() { Vec::new() } else { untraced_toilet_rooms(sp, ctx, &among, &restroom_kinds, k) };
    restrooms.extend(untraced.iter());
    let mut sched = json!({"rows": listed.len(), "partition_rows": partitions.len(), "rooms": restrooms.len()});
    if !listed.is_empty() && items.is_empty() {
        let (by_fixture, on_wall, left) = scheduled_accessories(&listed, &restrooms, &among, &kinds, &accessible, &mut nth, batch, k);
        on_fixture += by_fixture;
        on_room_wall += on_wall;
        sched["placed"] = json!(by_fixture + on_wall);
        if !left.is_empty() {
            batch.notes.push(format!("{} scheduled toilet accessory rows not placed: {}", left.len(), left.join("; ")));
            sched["not_placed"] = json!(left);
        }
    } else if !listed.is_empty() {
        sched["kept_for_reference"] = json!("the submittals list the accessories bought: the schedule's rows are not placed again");
    }
    if !partitions.is_empty() {
        let (stalls, screens) = toilet_partitions(&partitions, &restrooms, &among, &accessories::PartitionRule::of(r), batch, k);
        sched["compartments"] = json!(stalls);
        sched["urinal_screens"] = json!(screens);
        if stalls + screens == 0 {
            batch.notes.push(format!(
                "{} scheduled toilet partition rows: no toilet room with two water closets or more (or one beside a urinal) in the model, no compartment built",
                partitions.len()
            ));
        }
    }
    if !casework.is_empty() {
        sched["casework"] = scheduled_casework(d, &casework, r, ctx, &among, batch, k);
    }
    batch.checks.insert("scheduled_accessories".into(), sched);
    for f in items {
        let Some(n) = f.number.filter(|n| *n >= 1.0) else { continue };
        let scope: Vec<(&RoomEl, bool)> = if f.scope.contains("unit rooms") {
            units.iter().map(|(rm, ty)| (*rm, accessible(ty, rm))).collect()
        } else if f.scope.contains("public") {
            public.iter().map(|rm| (*rm, accessible("", rm))).collect()
        } else {
            Vec::new()
        };
        if scope.is_empty() {
            unplaced += n;
            continue;
        }
        let rooms: Vec<(&RoomEl, bool)> = if n < scope.len() as f64 {
            // The class whose rooms the quantity shares out best, then the one taking fewer
            // each (one a room before two), then the accessible; a class it would give more
            // than a room takes (`specialties.max_per_room`) is not its.
            let most = r.num("specialties.max_per_room", 4.0);
            let class = |a: bool| scope.iter().copied().filter(|(_, x)| *x == a).collect::<Vec<_>>();
            let fit = |c: &[(&RoomEl, bool)]| {
                let per = (n / c.len().max(1) as f64).round().max(1.0);
                if c.is_empty() || per > most {
                    return (f64::INFINITY, f64::INFINITY);
                }
                ((per * c.len() as f64 - n).abs(), per)
            };
            let (acc, std) = (class(true), class(false));
            let (fa, fs) = (fit(&acc), fit(&std));
            if fa.0.is_infinite() && fs.0.is_infinite() {
                scope
            } else if fa.0.total_cmp(&fs.0).then(fa.1.total_cmp(&fs.1)).is_le() {
                acc
            } else {
                std
            }
        } else {
            scope
        };
        let per = (n / rooms.len().max(1) as f64).round().max(1.0);
        let kind = accessories::kind_of(&kinds, &f.scope, &f.value);
        let mut left = n;
        for (rm, acc) in rooms.iter() {
            if left < 1.0 {
                break;
            }
            let q = per.min(left);
            left -= q;
            let mut p = Piece::new("specialties", "accessory", f.value.clone(), &rm.level, f.source_of());
            p.host = Some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = q;
            p = p.computed("rooms", f.scope.clone());
            match kind {
                Some(kd) => {
                    let i = nth.entry(rm.handle).or_insert(0);
                    let at = among.place(kd, rm, *acc, *i, k);
                    *i += 1;
                    if at.by_fixture {
                        on_fixture += 1;
                    } else {
                        on_room_wall += 1;
                    }
                    p.ty = kd.kind.clone();
                    p = p.computed("position", at.position).computed(key::MOUNT_HEIGHT, at.height).computed("position_made", "inferred");
                    if let Some(w) = at.wall {
                        p.touches.push(w);
                    }
                    p.blocks.push(at.block);
                }
                None => {
                    unplaced += q;
                    continue;
                }
            }
            batch.push(p);
        }
        unplaced += left.max(0.0);
    }
    batch.checks.insert(
        "accessories".into(),
        json!({"by_fixture": on_fixture, "on_room_wall": on_room_wall, "unit_rooms": units.len(), "public_rooms": public.len(), "fixtures": fixtures.len()}),
    );
    if unplaced > 0.0 {
        batch.notes.push(format!("{unplaced} toilet accessories listed for rooms the model has none of (no unit rooms or public toilets matched)"));
    }
}

/// What a stand-in toilet room is named: the model traced no room round its fixtures.
const UNTRACED_ROOM: &str = "toilet room (not traced)";
/// Fixtures this many feet apart or nearer are one stand-in toilet room's; it reaches this many
/// feet past them.
const UNTRACED_GROUP_FT: f64 = 10.0;
const UNTRACED_MARGIN_FT: f64 = 4.0;

/// Stand-in toilet rooms (Q6798): each group of water closets and urinals (the rules' toilet
/// room fixtures) standing in no room the model traced, a box round them on their level's floor,
/// so a print schedule's accessories and partitions still go by them. None where every one is in
/// a room.
fn untraced_toilet_rooms(sp: &BuildingSpec, ctx: &Ctx, among: &accessories::Among, kinds: &[String], k: f64) -> Vec<RoomEl> {
    let loose: Vec<&accessories::Fixture> = among
        .fixtures
        .iter()
        .filter(|f| kinds.iter().any(|x| f.kind.eq_ignore_ascii_case(x)))
        .filter(|f| {
            let c = (f.lo + f.hi) * 0.5;
            !ctx.rooms.iter().any(|rm| rm.level.eq_ignore_ascii_case(&f.level) && cadaddy_geom::point_in_polygon(&rm.outline, c))
        })
        .take(MAX_UNTRACED)
        .collect();
    let reach = UNTRACED_GROUP_FT * 12.0 * k;
    let mut groups: Vec<(String, Vec2, Vec2)> = Vec::new();
    for f in loose {
        match groups.iter_mut().find(|(lv, lo, hi)| {
            lv.eq_ignore_ascii_case(&f.level) && f.lo.x <= hi.x + reach && f.hi.x >= lo.x - reach && f.lo.y <= hi.y + reach && f.hi.y >= lo.y - reach
        }) {
            Some(g) => {
                g.1 = Vec2::new(g.1.x.min(f.lo.x), g.1.y.min(f.lo.y));
                g.2 = Vec2::new(g.2.x.max(f.hi.x), g.2.y.max(f.hi.y));
            }
            None => groups.push((f.level.clone(), f.lo, f.hi)),
        }
    }
    let m = UNTRACED_MARGIN_FT * 12.0 * k;
    groups
        .into_iter()
        .map(|(level, lo, hi)| {
            let z = ctx
                .rooms
                .iter()
                .find(|rm| rm.level.eq_ignore_ascii_case(&level))
                .map(|rm| rm.z)
                .or_else(|| sp.levels.iter().find(|l| l.name.eq_ignore_ascii_case(&level)).map(|l| l.elevation_ft * 12.0 * k))
                .unwrap_or(0.0);
            let (a, b) = (lo - Vec2::new(m, m), hi + Vec2::new(m, m));
            RoomEl {
                level,
                name: UNTRACED_ROOM.to_string(),
                number: String::new(),
                finish: String::new(),
                outline: vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)],
                z: if z.is_finite() { z } else { 0.0 },
                handle: Handle(0),
                guest: false,
                bare_walls: false,
            }
        })
        .collect()
}

/// Most loose toilet fixtures looked at.
const MAX_UNTRACED: usize = 2_000;

/// Rooms with a room the model holds twice (the same level, name and number, its middle within a
/// foot) once (Q6798: a schedule's row laid once a room).
fn once<'a>(rooms: impl Iterator<Item = &'a RoomEl>, k: f64) -> Vec<&'a RoomEl> {
    let mut out: Vec<&RoomEl> = Vec::new();
    for rm in rooms {
        let c = centroid(&rm.outline);
        let twice = out.iter().any(|o| {
            o.level.eq_ignore_ascii_case(&rm.level)
                && o.name.trim().eq_ignore_ascii_case(rm.name.trim())
                && o.number.trim().eq_ignore_ascii_case(rm.number.trim())
                && centroid(&o.outline).dist(c) <= 12.0 * k
        });
        if !twice {
            out.push(rm);
        }
    }
    out
}

/// The words of every accessory kind the rules know.
pub(super) fn accessory_words(r: &Rules) -> Vec<String> {
    accessories::all_words(r)
}

/// The toilet accessories a print set's schedules list (Q6798), in its toilet rooms (a room with a
/// water closet or urinal, or named a toilet; a room the model holds twice, once): each row by
/// its words' kind, one by each fixture of the first kind its places list that the room has (a
/// tissue holder by each water closet, a mirror and a soap dispenser by each lavatory), one a room
/// for a kind the rules give one a room (a towel dispenser, a hand dryer), one on the longest wall
/// of a toilet room the model has none of its fixtures in. A grab bar row naming no length is the
/// side wall's 42 in bar and the rear wall's 36 in (ADA 604.5), at the room's accessible water
/// closets, else at its first (ADA 213.3.1). A QTY the row gives is the total, shared over the
/// rooms' places in turn. Each piece is derived: the schedule lists it, the rule says where and
/// how many; its mark and words are its item, its height the row's when its words give one.
/// Placed by a fixture, on a room's wall, and the rows not placed (with why).
#[allow(clippy::too_many_arguments)]
fn scheduled_accessories(
    facts: &[&Fact],
    rooms: &[&RoomEl],
    among: &accessories::Among,
    kinds: &[accessories::Kind],
    accessible: &dyn Fn(&str, &RoomEl) -> bool,
    nth: &mut BTreeMap<Handle, usize>,
    batch: &mut Batch,
    k: f64,
) -> (usize, usize, Vec<String>) {
    let (mut by_fixture, mut on_wall) = (0usize, 0usize);
    let mut left: Vec<String> = Vec::new();
    // The grab bar rows naming no length: one alone is the pair the code asks; two or more are
    // the pair's bars in turn (the side wall's 42 in, then the rear wall's 36 in).
    let lengthless: Vec<usize> = facts
        .iter()
        .enumerate()
        .filter(|(_, f)| accessories::kind_of(kinds, "", &f.quote).is_some_and(|k| k.kind == "grab bar") && no_length(&f.quote))
        .map(|(i, _)| i)
        .collect();
    if rooms.is_empty() {
        left.extend(
            facts
                .iter()
                .map(|f| format!("{} (no toilet room in the model: no room with a water closet, urinal or lavatory, none named a toilet)", f.value)),
        );
        return (0, 0, left);
    }
    for (fi, f) in facts.iter().enumerate() {
        // Its kind and length by its words (never its mark's digits: `XA-51`).
        let Some(kd) = accessories::kind_of(kinds, "", &f.quote) else {
            left.push(format!("{} (no accessory kind its words name)", f.value));
            continue;
        };
        // A grab bar of no length named: the pair the code asks at a water closet.
        let pair: Vec<&accessories::Kind> = match lengthless.iter().position(|i| *i == fi) {
            Some(_) if lengthless.len() == 1 => [42.0, 36.0].iter().filter_map(|l| accessories::kind_sized(kinds, "grab bar", *l)).collect(),
            Some(0) => accessories::kind_sized(kinds, "grab bar", 42.0).into_iter().collect(),
            Some(1) => accessories::kind_sized(kinds, "grab bar", 36.0).into_iter().collect(),
            _ => vec![kd],
        };
        let height = super::super::accsched::mounting(&f.quote).map(|(h, datum)| {
            (h, datum.unwrap_or_default().to_string(), format!("schedule {}: {}", f.source, f.quote.chars().take(100).collect::<String>()))
        });
        // Each room's places: (room, kind, fixture index or none).
        let mut slots: Vec<(&RoomEl, &accessories::Kind, Option<usize>)> = Vec::new();
        for rm in rooms {
            let here = among.in_room(rm);
            for kd in pair.iter().copied() {
                let set_by = kd.set_by();
                let of = set_by.iter().map(|at| (*at, here.iter().filter(|x| x.kind == *at).count())).find(|(_, n)| *n > 0);
                let any_restroom_fixture = !here.is_empty();
                match of {
                    Some(_) if kd.per_room() => slots.push((rm, kd, Some(0))),
                    Some((_, n)) if kd.accessible_first() => {
                        // At the accessible fixtures (sorted first), else at one.
                        let acc = here.iter().filter(|x| set_by.first().is_some_and(|a| x.kind == *a) && x.accessible).count();
                        for j in 0..acc.max(1).min(n) {
                            slots.push((rm, kd, Some(j)));
                        }
                    }
                    Some((_, n)) => {
                        for j in 0..n.min(MAX_PER_ROOM_SLOTS) {
                            slots.push((rm, kd, Some(j)));
                        }
                    }
                    None if !any_restroom_fixture => slots.push((rm, kd, None)),
                    None => {}
                }
            }
        }
        if slots.is_empty() {
            left.push(format!("{} (no {} in the model's toilet rooms)", f.value, pair.first().map_or(String::new(), |k| k.set_by().join(" or "))));
            continue;
        }
        // A QTY is the total: the places in turn (round again when it's more).
        let total = f.number.filter(|n| *n >= 1.0).map_or(slots.len(), |n| (n.round() as usize).min(slots.len() * MAX_PER_ROOM_SLOTS));
        for i in 0..total {
            let Some((rm, kd, fx)) = slots.get(i % slots.len()) else { break };
            let acc = accessible("", rm);
            let n = nth.entry(rm.handle).or_insert(0);
            let at = among.place_at(kd, rm, acc, fx.unwrap_or(0), *n, k, height.clone());
            *n += 1;
            if at.by_fixture {
                by_fixture += 1;
            } else {
                on_wall += 1;
            }
            let how_many = if kd.per_room() {
                "one in the room".to_string()
            } else if fx.is_some() {
                format!("one by each {} in the room", kd.set_by().first().copied().unwrap_or("fixture"))
            } else {
                "one in a toilet room the model has none of its fixtures in".to_string()
            };
            let mut p = Piece::new("specialties", "accessory", f.value.clone(), &rm.level, f.source_of());
            p.host = (rm.handle.0 != 0).then_some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = 1.0;
            p.ty = kd.kind.clone();
            p = p
                .computed("rooms", "the toilet rooms (rooms with a water closet, urinal or lavatory, or named a toilet)")
                .computed("mark", f.value.split_whitespace().next().unwrap_or_default().to_string())
                .computed("position", at.position)
                .computed(key::MOUNT_HEIGHT, at.height)
                .computed("position_made", "derived");
            p.derived = Some(format!("{} lists it; {how_many} ({})", f.source, kd.why()).chars().take(240).collect());
            if let Some(w) = at.wall {
                p.touches.push(w);
            }
            p.blocks.push(at.block);
            batch.push(p);
        }
    }
    (by_fixture, on_wall, left)
}

/// The countertops and casework a print set's schedules list (Q6798), in the room their sheet
/// names (an interior elevation sheet's `(KITCHEN)`; every room of that name): a run on the room's
/// longest wall face, its length the rules' usual run (a countertop over its cabinet: the room's
/// first countertop and first casework row share the run), inferred and unsure: no plan the job
/// reads draws its outline, the elevations give its length. A model whose casework is built from
/// its plans' casework already (`3D-Casework`) gets none of these. What was built, and the rows
/// not placed with why.
fn scheduled_casework(d: &Drawing, facts: &[&Fact], r: &Rules, ctx: &Ctx, among: &accessories::Among, batch: &mut Batch, k: f64) -> Value {
    if d.model.iter().take(MAX_ELEMENTS).any(|e| super::super::furniture::trade_of(e) == Some("cabinets")) {
        return json!({"skipped": "the model's casework is built from the plans' casework already"});
    }
    let num = |key: &str, dflt: f64| {
        let v = r.num(&format!("specialties.{key}"), dflt);
        if v.is_finite() && v > 0.0 { v } else { dflt }
    };
    let run = num("casework_run_in", 96.0);
    let (ct_depth, ct_thick, ct_top) = (num("countertop_depth_in", 25.0), num("countertop_thick_in", 1.5), num("countertop_top_in", 36.0));
    let (cab_depth, cab_tall) = (num("cabinet_depth_in", 24.0), num("cabinet_height_in", 34.5));
    let why = r.text("specialties.casework_source");
    let mut nth: BTreeMap<(Handle, bool), usize> = BTreeMap::new();
    let (mut built, mut left) = (0usize, Vec::new());
    for f in facts {
        let counter = f.scope.contains("(countertop)");
        let room = f.scope.split_once(&format!(") {}", docs::SCHEDULED_ROOM)).map(|(_, n)| n.trim().to_string()).unwrap_or_default();
        let rooms: Vec<&RoomEl> =
            if room.is_empty() { Vec::new() } else { once(ctx.rooms.iter().filter(|rm| rm.name.trim().eq_ignore_ascii_case(&room)), k) };
        if rooms.is_empty() {
            left.push(if room.is_empty() {
                format!("{} (its sheet names no room of the model)", f.value)
            } else {
                format!("{} (no room named {room} in the model)", f.value)
            });
            continue;
        }
        for rm in rooms {
            let i = nth.entry((rm.handle, counter)).or_insert(0);
            let (depth, z0, z1) =
                if counter { (ct_depth * k, rm.z + (ct_top - ct_thick) * k, rm.z + ct_top * k) } else { (cab_depth * k, rm.z, rm.z + cab_tall * k) };
            let (block, wall, face_len) = among.run_on_wall(rm, run * k, depth, z0, z1, *i, k);
            *i += 1;
            let len_in = block.a.dist(block.b) / k;
            let mut p = Piece::new("specialties", "casework", f.value.clone(), &rm.level, f.source_of());
            p.host = (rm.handle.0 != 0).then_some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = 1.0;
            p.ty = if counter { "countertop".into() } else { "casework".into() };
            p.length_ft = len_in / 12.0;
            p = p
                .computed("mark", f.value.split_whitespace().next().unwrap_or_default().to_string())
                .computed("room_by", format!("its schedule's sheet names the room ({room})"))
                .computed(
                    "position",
                    format!("a {} in run on the room's longest wall ({} in long)", num_text(len_in.round()), num_text((face_len / k).round())),
                )
                .computed(
                    "unsure",
                    "its length and place are the usual run's: no plan the job reads draws its outline; check the interior elevations",
                )
                .computed("position_made", "inferred");
            p.inferred = Some(format!("{} lists it for {room}; {why}", f.source).chars().take(240).collect());
            if let Some(w) = wall {
                p.touches.push(w);
            }
            p.blocks.push(block);
            batch.push(p);
            built += 1;
        }
    }
    if !left.is_empty() {
        batch.notes.push(format!("{} scheduled countertop and casework rows not placed: {}", left.len(), left.join("; ")));
    }
    json!({"built": built, "not_placed": left})
}

/// Most places one row takes in one room by its fixtures.
const MAX_PER_ROOM_SLOTS: usize = 64;

/// Whether an accessory row names no length (`GRAB BARS AT TOILET`, not `42" GRAB BAR`): no
/// measure in inches and no bare size number of a grab bar's.
fn no_length(item: &str) -> bool {
    !item.split(|c: char| !c.is_ascii_alphanumeric() && c != '"').any(|w| {
        let n = w.trim_end_matches('"');
        (w.ends_with('"') || (n.len() == 2 && n.chars().all(|c| c.is_ascii_digit()))) && n.parse::<f64>().is_ok_and(|v| (12.0..=60.0).contains(&v))
    })
}

/// The toilet partitions a print set's schedules list (Q6798), built by each toilet room's stall
/// layout ([`accessories::Among::stalls`]): a compartment round each water closet of a room with
/// two or more (or one beside a urinal), a screen between urinals side by side. Each is a piece of
/// the row's (a urinal screen of a row naming urinal screens, when one does), derived: the
/// schedule lists the partitions, the stall layout and the code say where and how many.
/// Compartments and screens built.
fn toilet_partitions(
    facts: &[&Fact],
    rooms: &[&RoomEl],
    among: &accessories::Among,
    pr: &accessories::PartitionRule,
    batch: &mut Batch,
    k: f64,
) -> (usize, usize) {
    let urinal_row = facts.iter().find(|f| accessories::padded(&f.value).contains(" URINAL "));
    let Some(stall_row) = facts.iter().find(|f| !accessories::padded(&f.value).contains(" URINAL ")).or(urinal_row) else { return (0, 0) };
    let screen_row = urinal_row.unwrap_or(stall_row);
    let (mut stalls, mut screens) = (0usize, 0usize);
    for rm in rooms {
        for st in among.stalls(rm, pr, k) {
            let f = if st.screen { screen_row } else { stall_row };
            let mut p = Piece::new("specialties", "partition", f.value.clone(), &rm.level, f.source_of());
            p.host = (rm.handle.0 != 0).then_some(rm.handle);
            p.room = Ctx::room_label(rm);
            p.qty = 1.0;
            p.ty = if st.screen { "urinal screen".into() } else { "toilet compartment".into() };
            p = p
                .computed("mark", f.value.split_whitespace().next().unwrap_or_default().to_string())
                .computed("position", st.position)
                .computed("position_made", "derived");
            let why = if st.screen { &pr.screen_why } else { &pr.why };
            p.derived = Some(format!("{} lists them; laid by the room's stall layout ({why})", f.source).chars().take(240).collect());
            if let Some(w) = st.wall {
                p.touches.push(w);
            }
            p.blocks.extend(st.blocks);
            if st.screen {
                screens += 1;
            } else {
                stalls += 1;
            }
            batch.push(p);
        }
    }
    (stalls, screens)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hotel probe (Q6866): `Q6866_CDY=<built .cdy>`, `Q6866_ROOMS=103,201` (room numbers):
    /// each room's base as laid now, its runs and where its outline has no wall face.
    #[test]
    #[ignore]
    fn probe_base_of_rooms() {
        let Ok(path) = std::env::var("Q6866_CDY") else { return };
        let want: Vec<String> = std::env::var("Q6866_ROOMS").unwrap_or_default().split(',').map(|x| x.trim().to_string()).collect();
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = crate::Session::new();
        let o = s.execute("open", &json!({"path": path}));
        eprintln!("open: {}", o.map(|v| v.to_string().chars().take(120).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let d = s.doc().cloned().unwrap_or_default();
        let Some(sp) = d.building_spec.as_deref().and_then(|j| BuildingSpec::from_json(j).ok()) else { return };
        let r = Rules::of(&d, &sp);
        let ctx = Ctx::new(&d, &sp, false);
        let upf = ctx.upf;
        let doors: Vec<(String, DoorZone)> = d
            .model
            .iter()
            .filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("door"))
            .filter_map(|e| Some((super::super::super::bspec::made_level(e).unwrap_or_default(), DoorZone::of(e)?)))
            .collect();
        let br = base::BaseRules::of(&r);
        let walls = accessories::walls(&d);
        let standing = base::standing(&d, &br);
        eprintln!("standing: {} ({:?})", standing.len(), standing.iter().map(|x| x.what.as_str()).collect::<std::collections::BTreeSet<_>>());
        for rm in ctx.rooms.iter().filter(|rm| want.contains(&rm.number)) {
            let laid = base_of(&d, rm, &doors, &walls, &standing, &br, upf);
            let f = |v: f64| v * 12.0 / upf;
            eprintln!(
                "room {} {} {}: perimeter {:.1}\" doors {:.1} behind {:?} open {:.1} short {:.1} butt {:.2}; {} runs",
                rm.level,
                rm.number,
                rm.name,
                f(laid.perimeter),
                f(laid.doors),
                laid.behind,
                f(laid.open),
                f(laid.short),
                f(laid.butt),
                laid.runs.len()
            );
            for (a, b) in &laid.open_at {
                eprintln!("   open ({:.1}, {:.1})-({:.1}, {:.1}) {:.1}\"", a.x, a.y, b.x, b.y, f(a.dist(*b)));
            }
            for run in &laid.runs {
                eprintln!("   run ({:.1}, {:.1})-({:.1}, {:.1}) {:?}", run.a.x, run.a.y, run.b.x, run.b.y, run.ends);
            }
            eprintln!("   outline {:?}", rm.outline.iter().map(|p| (p.x.round(), p.y.round())).collect::<Vec<_>>());
            let (lo, hi) =
                rm.outline.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |a, p| {
                    (Vec2::new(a.0.x.min(p.x), a.0.y.min(p.y)), Vec2::new(a.1.x.max(p.x), a.1.y.max(p.y)))
                });
            for x in standing.iter().filter(|x| x.near(lo, hi, 3.0 * upf)) {
                eprintln!("   standing {x:?}");
            }
        }
    }

    #[test]
    fn perimeters_and_plates() {
        let sq = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
        assert!((perimeter(&sq) - 40.0).abs() < 1e-9);
        assert_eq!(plate(&sq, 0.0, 1.0).faces.len(), 6);
        assert!(plate(&sq[..2], 0.0, 1.0).faces.is_empty());
        assert!((seg_dist(Vec2::new(5.0, 3.0), Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)) - 3.0).abs() < 1e-9);
    }

    /// Q6783: the base round a room runs on its wall faces only: a door's opening and its swing's
    /// arc and open leaf come off every room whose outline runs there, however the room was traced
    /// (across the shut door, or through the open doorway round the swing), never by where the
    /// open leaf puts the door's box.
    #[test]
    fn the_base_leaves_out_each_doors_opening_and_swing() {
        let upf = 12.0;
        let base = |outline: &[Vec2], doors: &[&DoorZone]| perimeter(outline) - base_cut(outline, doors, upf);
        let near = |got: f64, want: f64, what: &str| assert!((got - want).abs() < 1.5, "{what}: {got:.2} in, want {want:.2} in");
        // A 20' x 14' room (inches) north of a 6" corridor wall (its line y = -3", faces 0 and
        // -6"); its 3' entry door's jambs at x = 182" and 218", hinged at the east jamb on the
        // room's face, its leaf open north square to the wall.
        let door = DoorZone {
            opening: Some((Vec2::new(200.0, -3.0), Vec2::new(1.0, 0.0), 36.0, 3.0)),
            swing: Some([Vec2::new(218.0, 0.0), Vec2::new(218.0, 36.0), Vec2::new(182.0, 0.0)]),
            boxed: (Vec2::new(200.0, 16.5), 39.0),
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        // Traced across the shut door: its faces less the door, 816 - 36.
        near(base(&rect(0.0, 0.0, 240.0, 168.0), &[&door]), 780.0, "room traced across the door");
        // The corridor south of it, traced across too: the door comes off it as well.
        near(base(&rect(-60.0, -78.0, 300.0, -6.0), &[&door]), 864.0 - 36.0, "corridor traced across the door");
        // Traced through the open doorway: the room without the swing's quarter circle, the
        // corridor with it (up through the opening and round the swing).
        let arc: Vec<Vec2> = (0..=12)
            .map(|i| Vec2::polar(Vec2::new(218.0, 0.0), 36.0, std::f64::consts::PI - std::f64::consts::FRAC_PI_2 * i as f64 / 12.0))
            .collect();
        let mut notched = vec![Vec2::new(0.0, 0.0)];
        notched.extend(arc.iter().copied());
        notched.extend([Vec2::new(218.0, 0.0), Vec2::new(240.0, 0.0), Vec2::new(240.0, 168.0), Vec2::new(0.0, 168.0)]);
        near(base(&notched, &[&door]), 780.0, "room with the swing left out");
        let mut lobed = vec![Vec2::new(-60.0, -78.0), Vec2::new(300.0, -78.0), Vec2::new(300.0, -6.0), Vec2::new(218.0, -6.0), Vec2::new(218.0, 0.0)];
        lobed.extend(arc.iter().rev().copied());
        lobed.extend([Vec2::new(182.0, -6.0), Vec2::new(-60.0, -6.0)]);
        near(base(&lobed, &[&door]), 828.0, "corridor with the swing in it");
        // A wall face inside the swing (a closet's) or along it (the wall the door stands open
        // against, 1" off its leaf) keeps its base; the swing's arc, its leaf and the opening, as a
        // room is traced round them, are the door's.
        let on = |p: Vec2, a: Vec2, b: Vec2| door.holds(p, (a, b), upf);
        assert!(!on(Vec2::new(200.0, 20.0), Vec2::new(190.0, 20.0), Vec2::new(210.0, 20.0)), "a face inside the quarter circle");
        assert!(!on(Vec2::new(214.0, 18.0), Vec2::new(214.0, 6.0), Vec2::new(214.0, 30.0)), "a face 4\" inside the open leaf");
        assert!(!on(Vec2::new(219.0, 18.0), Vec2::new(219.0, 0.0), Vec2::new(219.0, 120.0)), "the wall the door stands open against");
        let (a0, a1) = (Vec2::polar(Vec2::new(218.0, 0.0), 36.5, 1.9), Vec2::polar(Vec2::new(218.0, 0.0), 36.5, 2.1));
        assert!(on(Vec2::polar(Vec2::new(218.0, 0.0), 36.5, 2.0), a0, a1), "the arc, traced 1/2\" out");
        assert!(on(Vec2::new(219.0, 18.0), Vec2::new(219.0, 0.0), Vec2::new(219.0, 36.0)), "the open leaf, traced at the jamb");
        assert!(on(Vec2::new(200.0, -5.0), Vec2::new(0.0, -6.0), Vec2::new(240.0, -6.0)), "the opening");
        assert!(!on(Vec2::new(222.0, 0.0), Vec2::new(218.0, 0.0), Vec2::new(240.0, 0.0)), "the face past the hinge's jamb");
        // The wall it stands open against, as a room's side: all its base.
        let against = vec![Vec2::new(0.0, 0.0), Vec2::new(219.0, 0.0), Vec2::new(219.0, 120.0), Vec2::new(0.0, 120.0)];
        near(base(&against, &[&door]), perimeter(&against) - 37.0, "a room whose side the open door stands against");
        // The room east of it (beyond a 6" wall) and a door a corridor's length away: nothing off.
        let beyond = rect(246.0, 0.0, 400.0, 168.0);
        near(base(&beyond, &[&door]), perimeter(&beyond), "the neighbour keeps its base");
        let far =
            DoorZone { opening: Some((Vec2::new(600.0, -3.0), Vec2::new(1.0, 0.0), 36.0, 3.0)), swing: None, boxed: (Vec2::new(600.0, -3.0), 36.0) };
        near(base(&rect(0.0, 0.0, 240.0, 168.0), &[&far]), 816.0, "a door elsewhere");
        // A door with no recorded opening or swing: its box's width, when its middle is within a
        // foot of a side; its open leaf's box 16 1/2" into the room is not.
        let boxed = |y: f64| DoorZone { opening: None, swing: None, boxed: (Vec2::new(200.0, y), 36.0) };
        near(base(&rect(0.0, 0.0, 240.0, 168.0), &[&boxed(6.0)]), 780.0, "an unrecorded door by the face");
        near(base(&rect(0.0, 0.0, 240.0, 168.0), &[&boxed(16.5)]), 816.0, "an unrecorded door's box 16 1/2\" in");
        // Hostile: no outline, a degenerate one, a NaN door, no doors.
        assert_eq!(base_cut(&[], &[&door], upf), 0.0);
        assert_eq!(base_cut(&[Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)], &[&door], upf), 0.0);
        let nan = DoorZone { opening: Some((Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, 0.0), 36.0, 3.0)), swing: None, boxed: (Vec2::ZERO, 36.0) };
        assert_eq!(base_cut(&rect(0.0, 0.0, 240.0, 168.0), &[&nan], upf), 0.0);
        assert_eq!(base_cut(&rect(0.0, 0.0, 240.0, 168.0), &[], upf), 0.0);
    }
}
