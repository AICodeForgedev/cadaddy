//! Rooms and their finishes follow their walls, doors and ceilings (Q6816).
//!
//! A room, its flooring, its base, the paint on the faces round it and its ceiling are all
//! derived from the walls, doors and ceilings built round it. Edits made after the build (walls
//! moved, thickened to their type, a ceiling lowered to its datum) used to leave every one of them
//! where it was first made: outlines off the faces, flooring the old outline, base the old
//! perimeter, wall paint up to a ceiling that had moved, ceiling paint off its board. After every
//! command that changes a wall, door, window or ceiling, and after a rebuild puts back the moves a
//! person made:
//!
//! - **The rooms it bounds are fitted to their faces again** ([`super::super::roomfit`]): each
//!   outline edge onto the room-side face of the wall along it. A room keeps its area as traced
//!   (`design:area_sf`) beside the one it has now, with the rule (`outline_by`).
//! - **Their ceilings follow them**: a ceiling's edge on the room's outline moves as the outline's
//!   edge did.
//! - **Their finishes are laid again**: flooring and base of those rooms, the paint on the faces of
//!   the walls round them and under a changed ceiling (up to the finished ceiling of the room each
//!   face looks into), and the ceilings' own paint, tiles and grid, by the same layout the build
//!   uses ([`super::relay_finishes`]). A piece edited by hand is kept.
//!
//! A room a person reshaped is not fitted again (only its finishes follow it), and a command that
//! laid finishes itself (a build, `bim.atoms.build`) is left as it left them. Nothing here
//! panics; every scan is capped.

use std::collections::HashSet;
use std::sync::Arc;

use cadaddy_geom::Bounds2;

use super::super::roomfit::{self, Faces};
use super::*;

/// Most changed elements followed in one command; more is a build or a load, not an edit.
const MAX_CHANGED: usize = 100_000;
/// Most rooms and ceilings followed in one pass.
const MAX_FOLLOWED: usize = 20_000;
/// How far (inches) a room's edge looks for its face, and round a change rooms are looked at.
const REACH_IN: f64 = 12.0;
/// How close (inches) a ceiling's point is to the room's outline to move with it.
const ON_OUTLINE_IN: f64 = 0.25;
/// The rule every change here cites.
pub(crate) const RULE: &str = "rooms, flooring, base, paint and ceilings are derived from the walls, doors and ceilings: a room's outline on the room-side faces of its walls, its flooring that outline, its base the perimeter less its doors, wall paint to the finished ceiling of the room it faces, ceiling paint on the board (Q6816)";

/// What changed of what the rooms and finishes are derived from.
#[derive(Default)]
struct Changed {
    /// By level (upper case): the plan boxes of the walls, doors, windows and ceilings changed,
    /// as they were and are.
    boxes: HashMap<String, Vec<Bounds2>>,
    walls: HashSet<Handle>,
    ceilings: HashSet<Handle>,
    /// Rooms whose body a person changed: their finishes follow, they are not fitted again.
    rooms: HashSet<Handle>,
}

fn level_key(l: &str) -> String {
    l.trim().to_ascii_uppercase()
}

fn mesh_of(e: &cadaddy_doc::Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

/// What a command changed from `before` to `now` that rooms and finishes follow; None: nothing,
/// or it laid finishes itself.
fn changed(before: &Drawing, now: &Drawing) -> Option<Changed> {
    let (added, modified, erased) = before.model.changes(&now.model);
    if added.len().saturating_add(modified.len()).saturating_add(erased.len()) > MAX_CHANGED {
        return None;
    }
    let mut ch = Changed::default();
    let note = |e: &cadaddy_doc::Entity, ch: &mut Changed| -> Option<String> {
        let part = super::super::wallgen::made_as(e)?;
        let level = level_key(&super::super::bspec::made_level(e).unwrap_or_default());
        if !matches!(part.as_str(), "wall" | "curtainwall" | "column" | "door" | "window" | "glass" | "ceiling" | "soffit" | "room") {
            return None;
        }
        if part != "room"
            && let Some(b) = mesh_of(e).and_then(roomfit::mesh_box)
        {
            ch.boxes.entry(level).or_default().push(b);
        }
        Some(part)
    };
    for (h, was, is) in added
        .iter()
        .map(|h| (h, None, now.model.get(*h)))
        .chain(modified.iter().map(|h| (h, before.model.get(*h), now.model.get(*h))))
        .chain(erased.iter().map(|h| (h, before.model.get(*h), None)))
    {
        // A command that laid finishes itself left them as it means them.
        if is.is_some_and(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes")) {
            return None;
        }
        if let (Some(a), Some(b)) = (was, is)
            && mesh_of(a).map(|m| &m.vertices) == mesh_of(b).map(|m| &m.vertices)
        {
            continue;
        }
        if let Some(a) = was {
            note(a, &mut ch);
        }
        if let Some(b) = is
            && let Some(part) = note(b, &mut ch)
        {
            match part.as_str() {
                "wall" => {
                    ch.walls.insert(*h);
                }
                "ceiling" | "soffit" => {
                    ch.ceilings.insert(*h);
                }
                // A room's body changed by hand: its finishes follow it.
                "room" if was.is_some() => {
                    ch.rooms.insert(*h);
                    if let Some(bx) = mesh_of(b).and_then(roomfit::mesh_box) {
                        let level = level_key(&super::super::bspec::made_level(b).unwrap_or_default());
                        ch.boxes.entry(level).or_default().push(bx);
                    }
                }
                _ => {}
            }
        }
    }
    (!ch.boxes.is_empty()).then_some(ch)
}

/// A room element as the follow sees it.
struct Room {
    handle: Handle,
    outline: Vec<Vec2>,
    z: f64,
    b: Bounds2,
}

/// A tag value (`key:` prefix) of a built element's WALLGEN tags replaced, or added.
fn set_tag(e: &mut cadaddy_doc::Entity, key: &str, value: String) {
    let mut x: Vec<RawTag> = e.common.xdata.to_vec();
    let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::super::wallgen::APP));
    let Some(at) = at else { return };
    let end = x.iter().enumerate().skip(at + 1).find(|(_, t)| t.code == 1001).map_or(x.len(), |(i, _)| i);
    let text = format!("{key}{value}");
    match x.iter_mut().take(end).skip(at + 1).find(|t| t.code == 1000 && t.value.starts_with(key)) {
        Some(t) => t.value = text,
        None => x.insert(end, RawTag { code: 1000, value: text }),
    }
    e.common.xdata = x.into();
}

/// What a pass did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Followed {
    pub rooms_fitted: usize,
    pub ceilings_followed: usize,
    pub relaid: Value,
}

/// `d`'s rooms and finishes after the changes `ch` (module doc).
fn follow_changes(d: &mut Drawing, sp: &BuildingSpec, ch: &Changed) -> Followed {
    let mut out = Followed::default();
    let upf = upf_of(sp);
    let inch = upf / 12.0;
    let reach = REACH_IN * inch;
    let mut focus = Focus { walls: ch.walls.clone(), rooms: ch.rooms.clone(), ceilings: ch.ceilings.clone() };
    // Rooms, ceilings and walls by level.
    let mut rooms: HashMap<String, Vec<Room>> = HashMap::new();
    let mut ceilings: HashMap<String, Vec<(Handle, Bounds2)>> = HashMap::new();
    let mut walls: HashMap<String, Vec<(Handle, Bounds2)>> = HashMap::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        let Some(part) = super::super::wallgen::made_as(e) else { continue };
        if !matches!(part.as_str(), "room" | "ceiling" | "soffit" | "wall") {
            continue;
        }
        let level = level_key(&super::super::bspec::made_level(e).unwrap_or_default());
        if !ch.boxes.contains_key(&level) {
            continue;
        }
        let Some(m) = mesh_of(e) else { continue };
        let Some(b) = roomfit::mesh_box(m) else { continue };
        match part.as_str() {
            "room" => {
                let outline: Vec<Vec2> = m.vertices.iter().take(10_000).map(|v| v.xy()).collect();
                let z = m.vertices.first().map_or(0.0, |v| v.z);
                rooms.entry(level).or_default().push(Room { handle: e.handle, outline, z, b });
            }
            "wall" => walls.entry(level).or_default().push((e.handle, b)),
            _ => ceilings.entry(level).or_default().push((e.handle, b)),
        }
    }
    let mut fits: Vec<(String, Room, roomfit::Fit)> = Vec::new();
    for (level, boxes) in &ch.boxes {
        let grown: Vec<Bounds2> = boxes.iter().map(|b| roomfit::grown(b, reach)).collect();
        let near: Vec<Room> = rooms
            .remove(level)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| grown.iter().any(|g| roomfit::overlaps(&r.b, g)))
            .take(MAX_FOLLOWED)
            .collect();
        if near.is_empty() {
            // No room near: the walls under a changed ceiling still take its paint.
            for (h, b) in walls.get(level).into_iter().flatten() {
                if !ch.ceilings.is_empty() && grown.iter().any(|g| roomfit::overlaps(b, g)) {
                    focus.walls.insert(*h);
                }
            }
            continue;
        }
        let area = near.iter().fold(Bounds2::EMPTY, |acc, r| acc.union(&r.b));
        let faces = Faces::of_level(d, level, Some(roomfit::grown(&area, 2.0 * reach)), reach);
        let mut room_boxes: Vec<Bounds2> = Vec::new();
        for r in near {
            focus.rooms.insert(r.handle);
            room_boxes.push(roomfit::grown(&r.b, reach));
            if ch.rooms.contains(&r.handle) {
                continue;
            }
            if let Some(f) = roomfit::fit(&r.outline, &faces, reach, upf) {
                fits.push((level.clone(), r, f));
            }
        }
        // The walls round those rooms and under the changed ceilings: their faces' paint.
        for (h, b) in walls.get(level).into_iter().flatten() {
            if room_boxes.iter().chain(&grown).any(|g| roomfit::overlaps(b, g)) {
                focus.walls.insert(*h);
            }
        }
        // The ceilings over those rooms.
        for (h, b) in ceilings.get(level).into_iter().flatten() {
            if room_boxes.iter().any(|g| roomfit::overlaps(b, g)) {
                focus.ceilings.insert(*h);
            }
        }
    }
    // The rooms on their faces, and the ceilings on their outlines with them.
    for (level, r, f) in &fits {
        let Some(m) = super::super::bspec::floor_face(&f.outline, r.z) else { continue };
        let (old_sf, new_sf) = (cadaddy_geom::shoelace(&r.outline).abs() / (upf * upf), cadaddy_geom::shoelace(&f.outline).abs() / (upf * upf));
        let moved_in = f.moved / inch;
        let ok = d
            .modify_entity(r.handle, |e| {
                e.kind = EntityKind::Mesh(m);
                set_tag(e, "area_sf:", format!("{new_sf:.2}"));
                let mut ps = props::read(&e.common.xdata);
                if ps.get("design:area_sf").is_none() {
                    ps.set(
                        "design:area_sf",
                        Prop::new(format!("{old_sf:.2}"), Source::from_doc(SourceKind::Print, "the room as traced on the plan")).with_unit("sf"),
                    );
                }
                ps.set("outline_by", Prop::new("the room-side faces of its walls", Source::from_doc(SourceKind::Rule, RULE)));
                ps.set("outline_moved_in", Prop::new(num_text((moved_in * 100.0).round() / 100.0), Source::computed()));
                e.common.xdata = props::write(&e.common.xdata, &ps).into();
            })
            .is_ok();
        if !ok {
            continue;
        }
        out.rooms_fitted += 1;
        let tol = ON_OUTLINE_IN * inch;
        let rb = roomfit::grown(&r.b, reach);
        let mine: Vec<Handle> = ceilings.get(level).into_iter().flatten().filter(|(_, b)| roomfit::overlaps(b, &rb)).map(|(h, _)| *h).collect();
        for h in mine {
            let Some(e) = d.model.get(h) else { continue };
            let Some(m) = mesh_of(e) else { continue };
            let mut m2 = m.clone();
            let mut n = 0usize;
            for v in m2.vertices.iter_mut().take(1 << 16) {
                if let Some(q) = f.displace(v.xy(), tol).filter(|q| q.dist(v.xy()) > 1e-9) {
                    v.x = q.x;
                    v.y = q.y;
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            let z = m2.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            let sf: f64 =
                geo::flat_faces(&m2).iter().filter(|(_, fz)| (fz - z).abs() < 1e-6).map(|(p, _)| cadaddy_geom::shoelace(p).abs()).sum::<f64>()
                    / (upf * upf);
            let had_area = super::super::bimlook::made_tag(e, "area_sf").is_some();
            if d.modify_entity(h, |e| {
                e.kind = EntityKind::Mesh(m2);
                if had_area && sf.is_finite() {
                    set_tag(e, "area_sf:", format!("{sf:.2}"));
                }
                let mut ps = props::read(&e.common.xdata);
                ps.set("outline_by", Prop::new("its room's outline on the walls' faces", Source::from_doc(SourceKind::Rule, RULE)));
                e.common.xdata = props::write(&e.common.xdata, &ps).into();
            })
            .is_ok()
            {
                out.ceilings_followed += 1;
                focus.ceilings.insert(h);
            }
        }
    }
    // No layout has run: the next one lays every finish from the model as it is.
    if !d.model.iter().take(MAX_ELEMENTS).any(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes")) {
        return out;
    }
    // The walls, rooms and ceilings gone are no hosts.
    focus.walls.retain(|h| d.model.get(*h).is_some());
    focus.rooms.retain(|h| d.model.get(*h).is_some());
    focus.ceilings.retain(|h| d.model.get(*h).is_some());
    out.relaid = relay_finishes(d, sp, focus);
    out
}

/// The building spec of a drawing, if it has one.
fn spec_of(d: &Drawing) -> Option<BuildingSpec> {
    BuildingSpec::from_json(d.building_spec.as_deref()?).ok()
}

/// After a command: the rooms it bounds and their finishes follow the walls, doors and ceilings
/// it changed (module doc).
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A build this command made derives its rooms and finishes itself.
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    let Some(ch) = changed(before, &st.doc) else { return };
    let Some(sp) = spec_of(&st.doc) else { return };
    let Ok(d) = s.doc_mut() else { return };
    let f = follow_changes(d, &sp, &ch);
    if f.rooms_fitted > 0 || f.relaid.get("laid").and_then(Value::as_u64).unwrap_or(0) > 0 {
        s.echo(format!(
            "{} room(s) fitted to their walls' faces, {} ceiling(s) followed them, {} finish piece(s) laid again.",
            f.rooms_fitted,
            f.ceilings_followed,
            f.relaid.get("laid").and_then(Value::as_u64).unwrap_or(0)
        ));
    }
}

/// `d` changed from `before` outside a command (a rebuild putting back the moves a person made):
/// its rooms and finishes follow the same way.
pub(crate) fn follow(before: &Drawing, d: &mut Drawing) -> Option<Followed> {
    let ch = changed(before, d)?;
    let sp = spec_of(d)?;
    Some(follow_changes(d, &sp, &ch))
}
