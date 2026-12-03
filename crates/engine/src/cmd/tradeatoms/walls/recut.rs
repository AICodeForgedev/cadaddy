//! A hosted opening owns its cut (Q6960).
//!
//! The build cuts each door's and window's opening into its wall's body: the wall is the boxes
//! between its openings, under its sills and over its heads. A door or window moved, scaled,
//! rotated or resized after the build used to leave that cut where it was built: the wall stayed
//! solid behind part of the glass (and open where the unit no longer stood), while the wall's own
//! pieces were laid round the unit as it stands. Now, after every command that changes a door or
//! window, and after a rebuild puts back the moves a person made:
//!
//! - **Every wall piece the opening overlaps is cut again**, as it stood before and as it stands
//!   now: each door and window standing in the wall's body (its frame along the wall, inside its
//!   faces) is cut to its outline as it stands now, a door from the floor.
//! - **An old opening is closed where no opening remains**: a hole in the wall that a changed
//!   door or window stood in, and that no door or window stands in now, is filled.
//! - **The wall's other holes stay as they are**: an opening that holds no door or window (a
//!   cased opening), one a unit stands beside (a frame against the face, built apart), a step in
//!   the wall's top.
//!
//! `bim.walls.recut` does the same for walls named or selected (every built wall, with none), from
//! the doors and windows that stand in them now: an edit made before this pass existed is put
//! right. The wall keeps a note of the re-cut and its rule; its trade pieces follow by the wall
//! pass ([`super::super::wallfollow`]), which sees its body changed. Nothing here panics; every scan
//! is capped.

use std::collections::HashSet;
use std::sync::Arc;

use super::*;

/// Most changed objects looked at in one command; more is a build or a load, not an edit.
const MAX_CHANGED: usize = 100_000;
/// Most walls re-cut in one pass.
const MAX_RECUT: usize = 50_000;
/// How far round a changed door or window (inches) its walls are looked for.
const NEAR_IN: f64 = 24.0;
/// The prop that notes a re-cut on the wall.
pub(crate) const NOTE_KEY: &str = "openings_cut";

/// The rule every re-cut cites.
pub(crate) const RULE: &str = "a hosted opening owns its cut: whenever a door or window is moved, scaled, rotated, re-typed or resized, every wall piece it stands in is cut to its outline as it stands now, and an old opening is closed where no opening remains (Q6960)";

/// What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recut {
    /// Walls looked at.
    pub walls: usize,
    /// Walls whose body was cut again.
    pub recut: usize,
    /// Openings cut that were not there (or not that size), and holes closed.
    pub opened: usize,
    pub closed: usize,
    /// Walls left as they are, and why (handle, why).
    pub skipped: Vec<(Handle, &'static str)>,
}

/// A wall body cut again: the new mesh, the openings it has that it did not, the holes it had
/// that it has not.
struct Cutting {
    mesh: Mesh,
    opened: usize,
    closed: usize,
}

/// The doors and windows of a model as the stud layout reads them, by level: those of `only` (all
/// with none).
fn units_of<'a>(ents: impl Iterator<Item = &'a cadaddy_doc::Entity>, only: Option<&HashSet<String>>, upf: f64) -> InWallIndex {
    let mut items: Vec<(String, InWall)> = Vec::new();
    for e in ents.take(MAX_ELEMENTS) {
        let Some(part) = super::super::super::wallgen::made_as(e).filter(|p| matches!(p.as_str(), "door" | "window")) else { continue };
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        if only.is_some_and(|o| !o.contains(&level.to_ascii_lowercase())) {
            continue;
        }
        if let Some(u) = unit_of(e, &part) {
            items.push((level, u));
        }
    }
    InWallIndex::new(items, upf)
}

/// Two holes are the same (within `tol` at each edge).
fn same_hole(a: &Hole, b: &Hole, tol: f64) -> bool {
    (a.s0 - b.s0).abs() <= tol && (a.s1 - b.s1).abs() <= tol && (a.z0 - b.z0).abs() <= tol && (a.z1 - b.z1).abs() <= tol
}

/// `e` (a built wall) cut again from the doors and windows of `units` that stand in it, the
/// holes the ones of `gone` (as they stood before) stood in closed where no unit stands now
/// (module doc). `Ok(None)`: it is cut as they stand already. `k` drawing units an inch.
fn recut_wall(e: &cadaddy_doc::Entity, units: &InWallIndex, gone: &InWallIndex, k: f64) -> std::result::Result<Option<Cutting>, &'static str> {
    let EntityKind::Mesh(m) = &e.kind else { return Err("not a mesh") };
    let bx = boxes(m).filter(|b| !b.is_empty()).ok_or("its body is not the boxes a build makes")?;
    let w = read_wall(e).ok_or("its body has no line to read")?;
    let tol = (w.t * 0.05).max(1e-4);
    // Its boxes on its line (the ones `read_wall` read it from), and the rest (a header over the
    // gap after it standing on another line), kept as they are.
    let mut off_line: Vec<WBox> = Vec::new();
    for b in bx.iter().take(MAX_PER_WALL) {
        let d = b.b - b.a;
        let l = d.len();
        let along = l < 1e-9 || (d.x * w.u.y - d.y * w.u.x).abs() / l < 0.02;
        if !(along && ((b.a - w.o).dot(w.n)).abs() < w.t.max(b.t)) {
            off_line.push(*b);
            continue;
        }
        let mid = (b.a + b.b) * 0.5;
        if (b.t - w.t).abs() > tol || (mid - w.o).dot(w.n).abs() > tol {
            return Err("its body is not one thickness on one line");
        }
    }
    let area = tol * tol;
    let at = units_on(&w, units, k);
    let clip = |h: &Hole| Hole { s0: h.s0.max(w.s0), s1: h.s1.min(w.s1), z0: h.z0.max(w.zf), z1: h.z1.min(w.zt) };
    let cuts: Vec<Hole> =
        at.iter().filter(|x| x.hosted).map(|x| clip(&x.h)).filter(|h| h.s1 - h.s0 > tol && h.z1 - h.z0 > tol).take(MAX_PER_WALL).collect();
    let was: Vec<Hole> = units_on(&w, gone, k).iter().filter(|x| x.hosted).map(|x| clip(&x.h)).take(MAX_PER_WALL).collect();
    let standing: Vec<Hole> = at.iter().filter(|x| x.hosted).map(|x| x.h).collect();
    let beside: Vec<Hole> = at.iter().filter(|x| !x.hosted).map(|x| x.h).collect();
    let hits = |h: &Hole, list: &[Hole]| list.iter().any(|x| x.overlap(h.s0, h.s1, h.z0, h.z1) > area);
    // A hole a unit stands in now is that unit's (cut to it as it stands); one only a unit beside
    // the wall stands in stays; one a changed unit stood in and none stands in now is closed.
    let kept: Vec<Hole> = w.holes.iter().copied().filter(|h| !hits(h, &standing) && (hits(h, &beside) || !hits(h, &was))).collect();
    let open: Vec<Hole> = kept.into_iter().chain(cuts).collect();
    // Along the wall between every opening's ends: solid from its floor to its top less the
    // openings over that stretch; stretches with the same openings over them are one (as the
    // build makes it).
    let mut stops: Vec<f64> = [w.s0, w.s1].into_iter().chain(open.iter().flat_map(|h| [h.s0, h.s1])).collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() <= tol);
    let solid_at = |mid: f64| {
        let over = geo::merge(open.iter().filter(|h| h.s0 < mid && h.s1 > mid).map(|h| (h.z0, h.z1)).collect());
        let mut z = w.zf;
        let mut out: Vec<(f64, f64)> = Vec::new();
        for (lo, hi) in over.into_iter().chain(std::iter::once((w.zt, w.zt))) {
            if lo.min(w.zt) - z > tol {
                out.push((z, lo.min(w.zt)));
            }
            z = z.max(hi);
        }
        out
    };
    let mut rects: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut run: Option<(f64, f64, Vec<(f64, f64)>)> = None;
    let same =
        |a: &[(f64, f64)], b: &[(f64, f64)]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.0 - y.0).abs() <= tol && (x.1 - y.1).abs() <= tol);
    let flush = |r: (f64, f64, Vec<(f64, f64)>), rects: &mut Vec<(f64, f64, f64, f64)>| rects.extend(r.2.iter().map(|(z0, z1)| (r.0, r.1, *z0, *z1)));
    for pair in stops.windows(2).take(MAX_PER_WALL) {
        let &[p, q] = pair else { continue };
        if q - p <= tol {
            continue;
        }
        let solid = solid_at((p + q) / 2.0);
        match &mut run {
            Some((_, end, s)) if same(s, &solid) => *end = q,
            _ => {
                if let Some(r) = run.take() {
                    flush(r, &mut rects);
                }
                run = Some((p, q, solid));
            }
        }
    }
    if let Some(r) = run {
        flush(r, &mut rects);
    }
    // The same openings as it has: left as it is.
    let now = holes_of(&rects, w.s0, w.s1, w.zf, w.zt, w.t);
    let opened = now.iter().filter(|h| !w.holes.iter().any(|x| same_hole(h, x, tol))).count();
    let closed = w.holes.iter().filter(|h| !now.iter().any(|x| same_hole(h, x, tol))).count();
    if opened == 0 && closed == 0 {
        return Ok(None);
    }
    let mut mesh = Mesh { vertices: Vec::new(), faces: Vec::new(), kind: m.kind };
    for (s0, s1, z0, z1) in &rects {
        super::super::super::wallgen::add_box(&mut mesh, w.at(*s0, 0.0), w.at(*s1, 0.0), w.t, *z0, *z1);
    }
    for b in &off_line {
        super::super::super::wallgen::add_box(&mut mesh, b.a, b.b, b.t, b.z0, b.z1);
    }
    if mesh.faces.is_empty() {
        return Err("its openings take out its whole body");
    }
    Ok(Some(Cutting { mesh, opened, closed }))
}

/// A mesh's plan extents.
fn plan_box(e: &cadaddy_doc::Entity) -> Option<(Vec2, Vec2)> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let mut pts = m.vertices.iter().filter(|v| v.is_finite()).take(MAX_ELEMENTS);
    let first = pts.next()?;
    let (lo, hi) =
        pts.fold((first.xy(), first.xy()), |(lo, hi), p| (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y))));
    Some((lo, hi))
}

/// `walls` of `d` cut again (module doc), from its doors and windows as they stand and the ones of
/// `gone` as they stood: what to change, read without touching the drawing (a pass that changes
/// nothing leaves the drawing as it is, the same one).
fn plan(d: &Drawing, walls: &[Handle], gone: &InWallIndex, upf: f64) -> (Recut, Vec<(Handle, Cutting)>) {
    let mut out = Recut::default();
    let levels: HashSet<String> = walls
        .iter()
        .filter_map(|h| d.model.get(*h))
        .map(|e| super::super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase())
        .collect();
    let units = units_of(d.model.iter().map(|e| &**e), Some(&levels), upf);
    let k = upf / 12.0;
    let mut changes: Vec<(Handle, Cutting)> = Vec::new();
    for h in walls.iter().take(MAX_RECUT) {
        let Some(e) = d.model.get(*h) else { continue };
        out.walls += 1;
        match recut_wall(e, &units, gone, k) {
            Ok(Some(c)) => changes.push((*h, c)),
            Ok(None) => {}
            Err(why) => out.skipped.push((*h, why)),
        }
    }
    (out, changes)
}

/// The re-cuts [`plan`] made applied to `d`; each wall changed keeps a note of it.
fn apply(d: &mut Drawing, mut out: Recut, changes: Vec<(Handle, Cutting)>) -> Recut {
    for (h, c) in changes {
        let note = format!("re-cut to the doors and windows standing in it: {} opening(s) cut, {} closed", c.opened, c.closed);
        let ok = d.modify_entity(h, |e| {
            e.kind = EntityKind::Mesh(c.mesh);
            let mut ps = props::read(&e.common.xdata);
            ps.set(NOTE_KEY, Prop::new(note.as_str(), Source::from_doc(SourceKind::Rule, RULE)));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if ok.is_ok() {
            out.recut += 1;
            out.opened += c.opened;
            out.closed += c.closed;
        }
    }
    out
}

/// The built walls of `d` near the doors and windows `near` (level, plan extents), on their level.
fn walls_near(d: &Drawing, near: &[(String, Vec2, Vec2)], upf: f64) -> Vec<Handle> {
    let pad = NEAR_IN * upf / 12.0;
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if super::super::super::wallgen::made_as(e).as_deref() != Some("wall") {
            continue;
        }
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        let Some((lo, hi)) = plan_box(e) else { continue };
        let hit = near
            .iter()
            .any(|(l, a, b)| l.eq_ignore_ascii_case(&level) && a.x - pad <= hi.x && b.x + pad >= lo.x && a.y - pad <= hi.y && b.y + pad >= lo.y);
        if hit {
            out.push(e.handle);
            if out.len() >= MAX_RECUT {
                break;
            }
        }
    }
    out
}

/// The doors and windows changed from `before` to `now`: where they stand now and stood (level,
/// plan extents), and the ones changed or gone as they stood. None: nothing to re-cut.
fn changed_openings(before: &Drawing, now: &Drawing) -> Option<(Vec<(String, Vec2, Vec2)>, Vec<cadaddy_doc::Entity>)> {
    let (added, modified, erased) = before.model.changes(&now.model);
    if added.len().saturating_add(modified.len()).saturating_add(erased.len()) > MAX_CHANGED {
        return None;
    }
    let opening = |e: &cadaddy_doc::Entity| super::super::super::wallgen::made_as(e).is_some_and(|p| matches!(p.as_str(), "door" | "window"));
    let mut near = Vec::new();
    let mut was = Vec::new();
    let put = |e: &cadaddy_doc::Entity, near: &mut Vec<(String, Vec2, Vec2)>| {
        if let Some((lo, hi)) = plan_box(e) {
            near.push((super::super::super::bspec::made_level(e).unwrap_or_default(), lo, hi));
        }
    };
    for h in &modified {
        let (Some(a), Some(b)) = (before.model.get(*h), now.model.get(*h)) else { continue };
        if !(opening(a) || opening(b)) || (a.kind == b.kind && a.common.xdata == b.common.xdata) {
            continue;
        }
        put(a, &mut near);
        put(b, &mut near);
        was.push((**a).clone());
    }
    for e in added.iter().filter_map(|h| now.model.get(*h)).filter(|e| opening(e)) {
        put(e, &mut near);
    }
    for e in erased.iter().filter_map(|h| before.model.get(*h)).filter(|e| opening(e)) {
        put(e, &mut near);
        was.push((**e).clone());
    }
    (!near.is_empty()).then_some((near, was))
}

/// The re-cuts of `d`'s walls for the doors and windows changed from `before` (module doc).
fn follow_plan(before: &Drawing, d: &Drawing, upf: f64) -> Option<(Recut, Vec<(Handle, Cutting)>)> {
    let (near, was) = changed_openings(before, d)?;
    let walls = walls_near(d, &near, upf);
    if walls.is_empty() {
        return None;
    }
    let gone = units_of(was.iter(), None, upf);
    Some(plan(d, &walls, &gone, upf))
}

fn upf_of_doc(d: &Drawing) -> Option<f64> {
    let sp = BuildingSpec::from_json(d.building_spec.as_deref()?).ok()?;
    Some(upf_of(&sp))
}

/// After a command: the walls its changed doors and windows stand in, or stood in, are cut again
/// (module doc). Before the wall pass lays their pieces again.
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A build this command made cuts its walls itself.
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    let Some(upf) = upf_of_doc(&st.doc) else { return };
    let Some((r, changes)) = follow_plan(before, &st.doc, upf) else { return };
    if changes.is_empty() {
        return;
    }
    let Ok(d) = s.doc_mut() else { return };
    let r = apply(d, r, changes);
    if r.recut > 0 {
        s.echo(format!("{} wall(s) re-cut to the doors and windows standing in them ({} opening(s) cut, {} closed).", r.recut, r.opened, r.closed));
    }
}

/// `d` changed from `before` outside a command (a rebuild putting back the moves a person made):
/// its walls are re-cut the same way.
pub(crate) fn follow(before: &Drawing, d: &mut Drawing) -> Option<Recut> {
    let upf = upf_of_doc(d)?;
    let (r, changes) = follow_plan(before, d, upf)?;
    Some(if changes.is_empty() { r } else { apply(d, r, changes) })
}

/// `bim.walls.recut`: the walls named (`handles`), else selected, else every built wall, cut again
/// from the doors and windows standing in them now.
pub(crate) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let named = super::super::super::targets(s, p)?;
    let d = s.doc()?;
    let upf =
        upf_of_doc(d).ok_or_else(|| crate::EngineError::Other("bim.walls.recut: the drawing has no building spec (build a model first)".into()))?;
    let is_wall = |e: &cadaddy_doc::Entity| super::super::super::wallgen::made_as(e).as_deref() == Some("wall");
    let walls: Vec<Handle> = if named.is_empty() {
        d.model.iter().filter(|e| is_wall(e)).map(|e| e.handle).take(MAX_RECUT).collect()
    } else {
        let not: Vec<String> = named.iter().filter(|h| !d.model.get(**h).is_some_and(|e| is_wall(e))).map(|h| h.hex()).collect();
        if !not.is_empty() {
            return Err(crate::EngineError::Other(format!("bim.walls.recut: not built walls: {}", not.join(", "))));
        }
        named
    };
    let (r, changes) = plan(d, &walls, &InWallIndex::default(), upf);
    let r = if changes.is_empty() { r } else { apply(s.doc_mut()?, r, changes) };
    Ok(json!({
        "walls": r.walls,
        "recut": r.recut,
        "opened": r.opened,
        "closed": r.closed,
        "skipped": r.skipped.iter().take(200).map(|(h, why)| json!({"wall": h.hex(), "why": why})).collect::<Vec<_>>(),
        "rule": RULE,
    }))
}
