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
//! - **The rooms it bounds follow their faces** ([`super::super::roomfit::follow`]): each outline
//!   edge moves as far as the room-side face of the wall along it moved, so an edge along a wall
//!   the command left alone stays and an edit undone by another puts the room back (Q6821). A
//!   room keeps its area as traced (`design:area_sf`) beside the one it has now, with the rule
//!   (`outline_by`).
//! - **Their ceilings follow them**: a ceiling's edge on the room's outline moves as the outline's
//!   edge did.
//! - **The finishes the change reaches are laid again**: flooring and base of the rooms that moved
//!   (or that a person reshaped, or beside a changed door or window), the paint on the faces of
//!   the walls changed, meeting them or under a changed ceiling (up to the finished ceiling of the
//!   room each face looks into), and the changed or followed ceilings' own paint, tiles and grid,
//!   by the same layout the build uses ([`super::relay_finishes`]). Nothing else is touched, so an
//!   edit undone by another leaves them as they were (Q6821). A piece edited by hand is kept and
//!   stands in for what it covers ([`super::standin`]).
//!
//! A room a person reshaped is not fitted again (only its finishes follow it), and a command that
//! laid finishes itself (a build, `bim.atoms.build`) is left as it left them. Nothing here
//! panics; every scan is capped.

use cadaddy_mepfix::key;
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
    /// By level: the plan boxes of the doors, windows and glass changed (the base of the rooms
    /// beside them is less their openings).
    openings: HashMap<String, Vec<Bounds2>>,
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
    // A piece whose host the command changed went with it (a lowered ceiling carries what is laid
    // on it, Q6806): it was not laid by the command.
    let changed_hosts: HashSet<Handle> = modified.iter().copied().collect();
    let carried = |e: &cadaddy_doc::Entity| {
        props::read(&e.common.xdata).get(key::HOST).and_then(|p| Handle::parse_hex(p.text().trim())).is_some_and(|h| changed_hosts.contains(&h))
    };
    let note = |e: &cadaddy_doc::Entity, ch: &mut Changed| -> Option<String> {
        let part = super::super::wallgen::made_as(e)?;
        let level = level_key(&super::super::bspec::made_level(e).unwrap_or_default());
        if !matches!(part.as_str(), "wall" | "curtainwall" | "column" | "door" | "window" | "glass" | "ceiling" | "soffit" | "room") {
            return None;
        }
        if part != "room"
            && let Some(b) = mesh_of(e).and_then(roomfit::mesh_box)
        {
            if matches!(part.as_str(), "door" | "window" | "glass") {
                ch.openings.entry(level.clone()).or_default().push(b);
            }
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
        if is.is_some_and(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes") && !(was.is_some() && carried(e))) {
            return None;
        }
        if let (Some(a), Some(b)) = (was, is)
            && (mesh_of(a).map(|m| &m.vertices) == mesh_of(b).map(|m| &m.vertices)
                // A wall cut only for a thing set through it (Q6989): its finishes are laid round
                // the thing already.
                || (super::super::wallgen::made_as(b).as_deref() == Some("wall") && super::walls::recut::same_to_layout(a, b)))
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

/// `d`'s rooms and finishes after the changes `ch` from `before` (module doc).
fn follow_changes(before: &Drawing, d: &mut Drawing, sp: &BuildingSpec, ch: &Changed, reindex: bool) -> Followed {
    let mut out = Followed::default();
    let upf = upf_of(sp);
    let inch = upf / 12.0;
    let reach = REACH_IN * inch;
    let mut focus = Focus { walls: ch.walls.clone(), rooms: ch.rooms.clone(), ceilings: ch.ceilings.clone(), ..Focus::default() };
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
        let (faces_was, faces) = {
            let box_ = Some(roomfit::grown(&area, 2.0 * reach));
            (Faces::of_level(before, level, box_, reach), Faces::of_level(d, level, box_, reach))
        };
        let doors: Vec<Bounds2> = ch.openings.get(level).into_iter().flatten().map(|b| roomfit::grown(b, reach)).collect();
        for r in near {
            // Only what the change reaches is laid again (Q6821): a room whose outline follows its
            // faces, one a person reshaped, one beside a changed opening (its base).
            if ch.rooms.contains(&r.handle) || doors.iter().any(|g| roomfit::overlaps(&r.b, g)) {
                focus.rooms.insert(r.handle);
            }
            if ch.rooms.contains(&r.handle) {
                continue;
            }
            // Each edge moves as its face did (Q6821): one along a wall the command left alone
            // stays, and an edit undone puts the room back.
            if let Some(f) = roomfit::follow(&r.outline, &faces_was, &faces, reach, upf) {
                fits.push((level.clone(), r, f));
            }
        }
        // The walls the change reaches (those changed, meeting them, holding a changed opening,
        // under a changed ceiling): their faces' paint.
        for (h, b) in walls.get(level).into_iter().flatten() {
            if grown.iter().any(|g| roomfit::overlaps(b, g)) {
                focus.walls.insert(*h);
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
        focus.rooms.insert(r.handle);
        let tol = ON_OUTLINE_IN * inch;
        let rb = roomfit::grown(&r.b, reach);
        let mine: Vec<Handle> = ceilings.get(level).into_iter().flatten().filter(|(_, b)| roomfit::overlaps(b, &rb)).map(|(h, _)| *h).collect();
        for h in mine {
            let Some(e) = d.model.get(h) else { continue };
            let Some(m) = mesh_of(e) else { continue };
            let mut m2 = m.clone();
            let (mut n, mut on) = (0usize, 0usize);
            for v in m2.vertices.iter_mut().take(1 << 16) {
                let Some(q) = f.displace(v.xy(), tol) else { continue };
                on += 1;
                if q.dist(v.xy()) > 1e-9 {
                    v.x = q.x;
                    v.y = q.y;
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            // The room's own ceiling (flat, every point on the room's outline): the fitted outline,
            // its steps too; a ceiling over part of the room follows it point by point.
            let z0 = m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            let flat = m.vertices.iter().all(|v| (v.z - z0).abs() < 1e-6);
            if flat
                && on == m.vertices.len()
                && let Some(whole) = super::super::bspec::flat(&f.outline, z0)
            {
                m2 = whole;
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
    out.relaid = relay_finishes(d, sp, focus, reindex);
    out
}

/// The building spec of a drawing, if it has one.
fn spec_of(d: &Drawing) -> Option<BuildingSpec> {
    BuildingSpec::from_json(d.building_spec.as_deref()?).ok()
}

/// After a command: the rooms it bounds and their finishes follow the walls, doors and ceilings
/// it changed (module doc).
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    #[cfg(test)]
    if roomfit::OFF.with(std::cell::Cell::get) {
        return;
    }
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
    // The count index follows the pieces in the command's own pass after this one.
    let f = follow_changes(before, d, &sp, &ch, false);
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
    Some(follow_changes(before, d, &sp, &ch, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model's rooms and finishes against what they are derived from: rooms more than 1/2"
    /// (and 6") off the faces round them, flooring not its room's area, base not its room's
    /// perimeter less its doors, wall paint over the ceiling of its room, ceiling paint off its
    /// ceiling's underside.
    fn census(d: &Drawing) -> Value {
        let Some(sp) = spec_of(d) else { return json!("no spec") };
        let upf = upf_of(&sp);
        let inch = upf / 12.0;
        let reach = REACH_IN * inch;
        let mut faces: HashMap<String, Faces> = HashMap::new();
        let mut rooms: HashMap<Handle, (f64, f64)> = HashMap::new();
        let (mut off_half, mut off_six, mut n_rooms) = (0usize, 0usize, 0usize);
        let on = roomfit::OFF.with(std::cell::Cell::get);
        roomfit::OFF.with(|c| c.set(false));
        for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("room")) {
            let Some(m) = mesh_of(e) else { continue };
            let level = super::super::super::bspec::made_level(e).unwrap_or_default();
            let outline: Vec<Vec2> = m.vertices.iter().map(|v| v.xy()).collect();
            n_rooms += 1;
            let f = faces.entry(level_key(&level)).or_insert_with(|| Faces::of_level(d, &level, None, reach));
            if let Some(fit) = roomfit::fit(&outline, f, reach, upf) {
                if std::env::var("Q6816_SHOW").is_ok() && off_half < 4 {
                    let r = |v: &[Vec2]| v.iter().map(|p| format!("({:.1},{:.1})", p.x / inch, p.y / inch)).collect::<Vec<_>>().join(" ");
                    eprintln!(
                        "room {} lvl {level} moved {:.2} in\n  old {}\n  new {}",
                        e.handle.hex(),
                        fit.moved / inch,
                        r(&outline),
                        r(&fit.outline)
                    );
                }
                if fit.moved > 0.5 * inch {
                    off_half += 1;
                }
                if fit.moved > 6.0 * inch {
                    off_six += 1;
                }
            }
            let ring: Vec<Vec2> = outline.clone();
            let per: f64 = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum();
            rooms.insert(e.handle, (cadaddy_geom::shoelace(&outline).abs() / (upf * upf), per / upf));
        }
        roomfit::OFF.with(|c| c.set(on));
        // Independent of the fit: the share of each room's perimeter within 1/2" of an edge of a
        // built wall, door or window footprint on its level (any side, any way).
        let mut edges: HashMap<String, Vec<(Vec2, Vec2)>> = HashMap::new();
        for e in d.model.iter() {
            let Some(part) = super::super::super::wallgen::made_as(e) else { continue };
            if !matches!(part.as_str(), "wall" | "curtainwall" | "column" | "door" | "window" | "glass") {
                continue;
            }
            let Some(m) = mesh_of(e) else { continue };
            let lv = level_key(&super::super::super::bspec::made_level(e).unwrap_or_default());
            for p in super::super::super::validate::wall_pieces(m) {
                let o = &p.outline;
                edges.entry(lv.clone()).or_default().extend(o.iter().zip(o.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)));
            }
        }
        let seg = |p: Vec2, a: Vec2, b: Vec2| {
            let ab = b - a;
            let l = ab.dot(ab);
            let t = if l > 0.0 { ((p - a).dot(ab) / l).clamp(0.0, 1.0) } else { 0.0 };
            p.dist(a + ab * t)
        };
        let mut shares: Vec<f64> = Vec::new();
        for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("room")) {
            let Some(m) = mesh_of(e) else { continue };
            let lv = level_key(&super::super::super::bspec::made_level(e).unwrap_or_default());
            let es = edges.get(&lv).map(Vec::as_slice).unwrap_or(&[]);
            let o: Vec<Vec2> = m.vertices.iter().map(|v| v.xy()).collect();
            let (mut on_n, mut all) = (0usize, 0usize);
            for (a, b) in o.iter().zip(o.iter().cycle().skip(1)) {
                let k = ((a.dist(*b) / inch).ceil() as usize).clamp(1, 2_000);
                for j in 0..k {
                    let p = *a + (*b - *a) * ((j as f64 + 0.5) / k as f64);
                    all += 1;
                    let bx = Bounds2 { min: p - Vec2::new(inch, inch), max: p + Vec2::new(inch, inch) };
                    if es.iter().any(|(x, y)| roomfit::overlaps(&Bounds2::from_points([*x, *y]), &bx) && seg(p, *x, *y) <= 0.5 * inch) {
                        on_n += 1;
                    }
                }
            }
            if all > 0 {
                shares.push(on_n as f64 / all as f64);
            }
        }
        shares.sort_by(f64::total_cmp);
        let walled_median = shares.get(shares.len() / 2).copied().unwrap_or(0.0);
        let walled_under_80 = shares.iter().filter(|x| **x < 0.8).count();
        let ctx = Ctx::new(d, &sp, false);
        let ceil_z: HashMap<Handle, f64> = ctx.ceilings.iter().map(|c| (c.handle, c.z)).collect();
        let (mut floor_n, mut floor_bad, mut base_n) = (0usize, 0usize, 0usize);
        let mut base_by_room: HashMap<Handle, (f64, f64)> = HashMap::new();
        let (mut wp_n, mut wp_over, mut cp_n, mut cp_off) = (0usize, 0usize, 0usize, 0usize);
        for e in d.model.iter().filter(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes")) {
            let ps = props::read(&e.common.xdata);
            let num = |k: &str| ps.get(k).and_then(|p| p.text().trim().parse::<f64>().ok());
            let host = ps.get("host").and_then(|p| Handle::parse_hex(p.text().trim()));
            let kind = ps.get(super::super::super::mepatoms::ATOM_KEY).map(|p| p.text()).unwrap_or_default();
            let Some(m) = mesh_of(e) else { continue };
            let top = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
            match kind.as_str() {
                "flooring" => {
                    let Some((area, _)) = host.and_then(|h| rooms.get(&h)) else { continue };
                    floor_n += 1;
                    if (num("area_sf").unwrap_or(0.0) - area).abs() > 0.005 * area + 0.1 {
                        floor_bad += 1;
                    }
                }
                "base" => {
                    // Its runs (Q6866): their lengths and what the room's base leaves out, by room.
                    let Some(h) = host.filter(|h| rooms.contains_key(h)) else { continue };
                    base_n += 1;
                    let less = ["doors_less_ft", "behind_less_ft", "open_less_ft", "butt_less_ft"].iter().map(|k| num(k).unwrap_or(0.0)).sum::<f64>();
                    let e = base_by_room.entry(h).or_insert((0.0, less));
                    e.0 += num("length_ft").unwrap_or(0.0);
                }
                "paint" if ps.get("face").is_some_and(|f| f.text() == "ceiling") => {
                    let Some(z) = host.and_then(|h| ceil_z.get(&h)) else { continue };
                    cp_n += 1;
                    if (top - z).abs() > 0.25 * inch {
                        cp_off += 1;
                    }
                }
                "paint" => {
                    // A face the layout painted to the ceiling over it all along (not partly to the
                    // wall's top), checked 1" into the room it faces from its wall's middle.
                    if ps.get("top_by").map(|p| p.text()).as_deref() != Some("the ceiling over the face") {
                        continue;
                    }
                    let Some(b) = roomfit::mesh_box(m) else { continue };
                    let Some(wc) = host.and_then(|h| d.model.get(h)).and_then(|w| mesh_of(w)).and_then(roomfit::mesh_box).map(|w| w.center()) else {
                        continue;
                    };
                    let pc = b.center();
                    let thin_x = b.max.x - b.min.x < b.max.y - b.min.y;
                    let dir = if thin_x { Vec2::new((pc.x - wc.x).signum(), 0.0) } else { Vec2::new(0.0, (pc.y - wc.y).signum()) };
                    let level = super::super::super::bspec::made_level(e).unwrap_or_default();
                    let Some(c) = ctx.ceiling_el_at(&level, pc + dir * inch) else { continue };
                    wp_n += 1;
                    if top > c.z + 0.25 * inch {
                        wp_over += 1;
                        if std::env::var("Q6816_SHOW").is_ok() && wp_over <= 8 {
                            eprintln!(
                                "OVER paint room {:?} by {:.2} in over ceiling {}",
                                ps.get("room").map(|p| p.text()),
                                (top - c.z) / inch,
                                c.handle.hex()
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        let ceil_paint_all = d
            .model
            .iter()
            .filter(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes"))
            .filter(|e| {
                let ps = props::read(&e.common.xdata);
                ps.get("face").is_some_and(|f| f.text() == "ceiling")
            })
            .count();
        let painted: HashSet<String> = d
            .model
            .iter()
            .filter(|e| is_trade_piece(e) && trade_of(e).as_deref() == Some("finishes"))
            .filter_map(|e| {
                let ps = props::read(&e.common.xdata);
                ps.get("face").filter(|f| f.text() == "ceiling").and(ps.get("host")).map(|h| h.text())
            })
            .collect();
        let unpainted: Vec<String> = ctx
            .ceilings
            .iter()
            .filter(|c| !c.soffit && !painted.contains(&c.handle.hex()))
            .take(12)
            .map(|c| {
                let a: f64 = c.outlines.iter().map(|o| cadaddy_geom::shoelace(o).abs()).sum::<f64>() / (upf * upf);
                let e = d.model.get(c.handle);
                format!(
                    "{} {:.1}sf room:{:?} fb:{:?}",
                    c.handle.hex(),
                    a,
                    e.and_then(|e| super::super::super::bimlook::made_tag(e, "room").map(str::to_string)),
                    e.map(|e| props::read(&e.common.xdata).get("outline_by").is_some())
                )
            })
            .collect();
        let base_bad = base_by_room
            .iter()
            .filter(|(h, (len, less))| rooms.get(*h).is_some_and(|(_, per)| (len + less - per).abs() > 0.05 + 0.002 * per))
            .count();
        json!({
            "perimeter_on_walls_median": (walled_median * 1000.0).round() / 1000.0, "rooms_under_80pct_on_walls": walled_under_80,
            "ceiling_paint_all": ceil_paint_all, "ceilings": ctx.ceilings.len(), "unpainted_ceilings": unpainted,
            "rooms": n_rooms, "rooms_off_half_in": off_half, "rooms_off_6_in": off_six,
            "flooring": floor_n, "flooring_not_room_area": floor_bad, "base": base_n, "base_rooms": base_by_room.len(), "base_not_perimeter": base_bad,
            "wall_paint_to_its_ceiling": wp_n, "wall_paint_over_its_ceiling": wp_over, "ceiling_paint": cp_n, "ceiling_paint_off_board": cp_off,
        })
    }

    /// The hotel probe: `Q6816_CDY=<built .cdy>` (`Q6816_OFF=1`: the model as before the fix;
    /// `Q6816_BUILD=1`: built again first): the census as opened (and built), then every 4th
    /// straight wall thickened 1" about its middle and every 4th ceiling lowered 0.72", one
    /// command each, and the census again.
    #[test]
    #[ignore]
    fn probe_built_model() {
        let Ok(path) = std::env::var("Q6816_CDY") else { return };
        roomfit::OFF.with(|c| c.set(std::env::var("Q6816_OFF").is_ok()));
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = Session::new();
        let t = web_time::Instant::now();
        let o = s.execute("open", &json!({"path": path}));
        eprintln!(
            "open {:.1} s: {}",
            t.elapsed().as_secs_f64(),
            o.map(|v| v.to_string().chars().take(200).collect::<String>()).unwrap_or_else(|e| e.to_string())
        );
        eprintln!("as opened: {}", census(s.doc().unwrap_or(&Drawing::default())));
        if std::env::var("Q6816_BUILD").is_ok() {
            let t = web_time::Instant::now();
            let r = s.execute("model.build", &json!({"force": true}));
            eprintln!(
                "model.build {:.1} s: {}",
                t.elapsed().as_secs_f64(),
                r.map(|v| v.get("notes").map(|n| n.to_string()).unwrap_or_default().chars().take(400).collect::<String>())
                    .unwrap_or_else(|e| e.to_string())
            );
            eprintln!("as built: {}", census(s.doc().unwrap_or(&Drawing::default())));
        }
        let d = s.doc().cloned().unwrap_or_default();
        let inch = spec_of(&d).map_or(1.0, |sp| upf_of(&sp) / 12.0);
        // Straight walls along x or y: thickened 1" about their middle across their length.
        let mut walls: Vec<(Handle, &str, f64, Bounds2)> = Vec::new();
        for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("wall")) {
            let Some(b) = mesh_of(e).and_then(roomfit::mesh_box) else { continue };
            let (w, h) = (b.max.x - b.min.x, b.max.y - b.min.y);
            if w > 4.0 * h && h > 2.0 * inch && h < 14.0 * inch {
                walls.push((e.handle, "y", h, b));
            } else if h > 4.0 * w && w > 2.0 * inch && w < 14.0 * inch {
                walls.push((e.handle, "x", w, b));
            }
        }
        let mut ms = Vec::new();
        let n_edit: usize = std::env::var("Q6816_EDITS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
        for (h, axis, t, b) in walls.iter().step_by(4).take(n_edit) {
            let c = b.center();
            let t0 = web_time::Instant::now();
            if s.execute("3dscale", &json!({"handles": [h.hex()], "base": [c.x, c.y, 0.0], "factor": (t + inch) / t, "axis": axis})).is_ok() {
                ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let ceilings: Vec<Handle> = d
            .model
            .iter()
            .filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("ceiling"))
            .map(|e| e.handle)
            .step_by(4)
            .take(n_edit / 2)
            .collect();
        for h in &ceilings {
            let t0 = web_time::Instant::now();
            if s.execute("3dmove", &json!({"handles": [h.hex()], "delta": [0.0, 0.0, -0.72 * inch]})).is_ok() {
                ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let n = ms.len();
        ms.sort_by(f64::total_cmp);
        eprintln!(
            "edits {n} ({} walls, {} ceilings), ms per edit median {:?} max {:?}",
            walls.iter().step_by(4).take(120).count(),
            ceilings.len(),
            ms.get(n / 2),
            ms.last()
        );
        eprintln!("after edits: {}", census(s.doc().unwrap_or(&Drawing::default())));
    }
}
