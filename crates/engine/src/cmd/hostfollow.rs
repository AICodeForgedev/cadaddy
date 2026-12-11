//! Wall devices keep their host, face and place as the model is edited (Q6794).
//!
//! The build seats each wall device in a wall: its box in the wall, its front flush with the
//! face of the side it serves, `host_wall` naming the wall and `face_normal` the face's outward
//! direction. Edits made after the build used to leave all of that behind. A wall moved or
//! thickened onto its drawn faces left its devices on the old face (recessed into the wall or
//! standing in front of it), and a device moved by hand kept the host and face it had before (a
//! neighbouring wall, an erased one, a face pointing along the wall). After every command, and
//! after a rebuild puts back the moves a person made:
//!
//! - **A device follows its wall's face.** A wall the command moved or turned whole takes the
//!   devices it hosts along the same way. A wall reshaped (thickened, stretched) moves each hosted
//!   device across the wall by as far as the face it stands on moved there, so it keeps its offset
//!   to the face. It keeps where it was built (`design:location`) beside where it is now.
//! - **A moved device takes the wall it stands in.** Its host is the wall whose body its box
//!   stands in at its height (or against, for a fixture's body in front of a wall), the one it had
//!   while it still stands in that one. Its face is that wall's face on the side its box stands
//!   to (the face it had when it stands across the middle).
//! - **No link to a wall that is gone.** A device standing in no wall any more (moved out into a
//!   room, its wall erased) loses its host and face and says so for review.
//! - **A wall device is never left in a room's air (Q6957).** One a command moved or copied off
//!   every wall, a wall face within [`SNAP_IN`] that it sees, is set back with its back on that
//!   face (at its height, where along the wall it was put), marked unsure with how far it went
//!   (trade practice `E-WALL-DEVICE-ON-FACE`). Further out it is left where it was put, unhosted,
//!   for review. A copy takes the wall it stands in like a moved one; it never keeps its
//!   original's host.
//! - **A device on its wall stays there (Q6976).** One whose back is within [`ON_FACE_IN`] of a
//!   wall's face, turned the way that face is (its own wall first, whatever storey the wall is
//!   filed under: a wall built once for two storeys, a shaft), is on that wall: it is never set
//!   back, turned (not even to its wall's other face) or re-hosted off it. Only a device off
//!   every face is set back.
//! - **Its box goes with it.** After a rebuild (the build lays the boxes where the devices were
//!   built) every device moved since, by the moves put back or by this pass, takes its box, ring
//!   and what lands in them along the whole way (after a command the box follow does that).
//!
//! A device the command moved itself is otherwise left where the command put it: only its links
//! follow.

use cadaddy_mepfix::key;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::{Bounds2, Vec2, Vec3};

use super::mepatoms::follow::{self, Motion, Why};
use super::propfill::WithNote;
use crate::Session;

/// Most changed objects looked at in one command; more is a build or a load, not an edit.
const MAX_CHANGED: usize = 100_000;
/// Most devices and walls looked at.
const MAX_DEVICES: usize = 100_000;
const MAX_WALLS: usize = 500_000;
/// Most pieces of one wall.
const MAX_PIECES: usize = 256;
/// How far (inches) a body may stand off a wall's body and still be against it (a fixture's body
/// stands in front of its wall's face).
const AGAINST_IN: f64 = 0.5;
/// How far (inches) past a piece's run or height a body may stand and still be on that piece.
const SLACK_IN: f64 = 1.0;
/// How far round a body (inches) walls are looked at.
const NEAR_IN: f64 = 24.0;
/// A reshaped wall's piece runs along the one it was within this (the sine of the angle).
const PARALLEL_SIN: f64 = 0.02;
/// A body whose middle is this close (inches) to its wall's centreline stands to neither side.
const MIDDLE_IN: f64 = 0.05;
/// How far (inches) past its wall's end a piece laid on it may stand and still go with that end
/// (an end stud or plate set into the wall it meets).
const END_REACH_IN: f64 = 12.0;
/// A face this close (the cosine) to the one stored is the same face.
const SAME_FACE_COS: f64 = 0.999;
/// A wall device a command left this close to a wall's face (inches) is set back on it (the
/// build's reach, `HOST_SNAP_FT`); further out it stays, unhosted (Q6957).
const SNAP_IN: f64 = 36.0;
/// A wall device whose back is this close (inches) to a wall's face is on that wall: it is never
/// moved, turned or re-hosted (Q6976).
const ON_FACE_IN: f64 = 1.0;
/// A face this close (the cosine) to a device's stored face direction is the face it is on.
const FACING_COS: f64 = 0.98;

/// The rule every change here cites.
pub(crate) const RULE: &str = "a hosted element's host, face and place follow the geometry: it moves with its wall's face (keeping its offset to the face), a moved one takes the wall it stands in and that wall's face toward it, and none keeps a link to a wall that is gone (Q6794)";
const FOLLOWED: &str = "its front on its wall's face: it moved with its wall's face (the wall was moved or reshaped), keeping its offset to the face";
const REHOSTED: &str = "in the wall it stands in now: its host and face taken from where it was moved";
const UNHOSTED: &str = "review: it stands in no wall at its height (moved off its wall, or its wall is gone): no host or face";
const SET_BACK: &str = "review: a wall device moved off its wall: set back with its back on the nearest wall face it sees";
const FACE_NOTE: &str = "the face's outward direction (plan): toward its room";

/// What a pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// Devices moved with their wall's face.
    pub followed: usize,
    /// Devices whose host or face changed.
    pub rehosted: usize,
    /// Devices left with no host.
    pub unhosted: usize,
    /// Devices moved or copied off every wall set back on the nearest face (Q6957).
    pub set_back: usize,
}

/// After a command: the devices hosted in the walls it changed follow their faces, the devices it
/// moved take the wall they stand in (module doc). Before the boxes follow their devices.
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A build this command made seats its devices itself (and puts back the moves, `after_build`).
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    // Read only, first: a pass that writes nothing leaves the drawing shared.
    let changes = plan(before, &st.doc);
    if changes.0.is_empty() {
        return;
    }
    let Ok(d) = s.doc_mut() else { return };
    apply(d, changes.0);
    let k = changes.1;
    if k.followed > 0 || k.rehosted > 0 || k.unhosted > 0 || k.set_back > 0 {
        s.echo(format!(
            "{} device(s) moved with their wall's face, {} took the wall they stand in, {} set back on the nearest wall face, {} stand in no wall (review)",
            k.followed, k.rehosted, k.set_back, k.unhosted
        ));
    }
}

/// `d` changed from `before` outside a command (a rebuild putting back the moves a person made):
/// its devices follow the same way.
pub(crate) fn follow(before: &Drawing, d: &mut Drawing) -> Kept {
    let (changes, k) = plan(before, d);
    if !changes.is_empty() {
        apply(d, changes);
    }
    boxes_follow(before, d);
    k
}

/// The devices moved since the build `before` (by the moves put back, and by [`follow`]) take
/// their boxes, rings and what lands in them along, the whole way from where they were built:
/// the build laid the boxes where the devices were built, and outside a command no box follow
/// runs after it (Q6976). An element the moves put back themselves (a box moved by hand) stays.
fn boxes_follow(before: &Drawing, d: &mut Drawing) {
    let (_, modified, _) = before.model.changes(&d.model);
    if modified.len() > MAX_CHANGED {
        return;
    }
    let tol = upf_of(d) / 12.0 / 64.0;
    let mut moved: HashMap<Handle, Motion> = HashMap::new();
    let mut touched: HashSet<Handle> = HashSet::new();
    for h in modified {
        let (Some(a), Some(b)) = (before.model.get(h), d.model.get(h)) else { continue };
        if !is(b, "device") {
            touched.insert(h);
        } else if moved.len() < MAX_DEVICES
            && let Some(m) = follow::motion(a, b, tol)
        {
            moved.insert(h, m);
        }
    }
    follow::follow_moved_except(before, d, &moved, &touched, BOXES);
}

/// The notes on the boxes that followed a device this pass moved outside a command.
const BOXES: Why = Why {
    moved: "its device was moved by hand, moved with its wall's face or set back on a wall face",
    apart: "the devices it held were moved by hand, moved with their wall faces or set back on wall faces",
    relaid: "its end laid again to its box: its device was moved by hand, moved with its wall's face or set back on a wall face",
};

/// One device's new body (when it moved) and props.
type Change = (Handle, Option<Mesh>, Props);

fn apply(d: &mut Drawing, changes: Vec<Change>) {
    for (h, mesh, ps) in changes {
        let _ = d.modify_entity(h, |e| {
            if let Some(m) = mesh {
                e.kind = EntityKind::Mesh(m);
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
}

fn upf_of(d: &Drawing) -> f64 {
    d.building_spec
        .as_deref()
        .and_then(|j| cadaddy_walk3d::BuildingSpec::from_json(j).ok())
        .map(|sp| sp.units_per_foot)
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(12.0)
}

fn mesh_of(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

fn is(e: &Entity, part: &str) -> bool {
    super::wallgen::made_as(e).as_deref() == Some(part)
}

/// Whether `a` and `b` have the same body (a props-only change keeps it).
fn same_body(a: &Entity, b: &Entity) -> bool {
    match (mesh_of(a), mesh_of(b)) {
        (Some(x), Some(y)) => x.vertices == y.vertices,
        (None, None) => true,
        _ => false,
    }
}

/// The wall a device's `host_wall` names.
fn host_of(ps: &Props) -> Option<Handle> {
    ps.get(key::HOST_WALL).and_then(|p| Handle::parse_hex(p.text().trim()))
}

/// Whether a device is a wall device: it has (or had) a host or face, its mounting says wall, or
/// an earlier edit left it in no wall for review.
fn on_a_wall(ps: &Props) -> bool {
    host_of(ps).is_some()
        || normal_of(ps).is_some()
        || ps.get(key::MOUNTING).is_some_and(|p| p.text().trim().to_ascii_lowercase().starts_with("wall"))
        || ps.get("placement").is_some_and(|p| p.text() == UNHOSTED)
}

/// A device's stored face direction (`face_normal`, older models' `host_face`), unit length.
fn normal_of(ps: &Props) -> Option<Vec2> {
    ["face_normal", "host_face"].iter().find_map(|k| {
        let t = ps.get(k)?.text();
        let (x, y) = t.split_once(',')?;
        let v = Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?);
        (v.is_finite() && v.len() > 0.5).then(|| v * (1.0 / v.len()))
    })
}

/// A wall piece standing at some height: from `a` along `u` for `len`, `n` its left, `half` its
/// half thickness, from `z0` to `z1` (drawing units).
#[derive(Clone, Debug)]
struct Piece {
    wall: Handle,
    a: Vec2,
    u: Vec2,
    n: Vec2,
    len: f64,
    half: f64,
    z0: f64,
    z1: f64,
}

/// A wall element's pieces ([`super::validate::wall_pieces`]): a wall over a door is a piece from
/// the head up.
fn pieces(e: &Entity, upf: f64) -> Vec<Piece> {
    let Some(m) = mesh_of(e) else { return Vec::new() };
    let mut out = Vec::new();
    for p in super::validate::wall_pieces(m).into_iter().take(MAX_PIECES) {
        let ft: Vec<[f64; 2]> = p.outline.iter().map(|q| [q.x / upf, q.y / upf]).collect();
        let Ok(lines) = super::validate::footprint_centrelines(&ft) else { continue };
        for (a, b, thick) in lines {
            let (a, b) = (Vec2::new(a[0] * upf, a[1] * upf), Vec2::new(b[0] * upf, b[1] * upf));
            let len = (b - a).len();
            let half = thick * upf / 2.0;
            if !(len.is_finite() && len > 1e-9 && half.is_finite() && half > 0.0) {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            out.push(Piece { wall: e.handle, a, u, n: Vec2::new(-u.y, u.x), len, half, z0: p.z0, z1: p.z1 });
        }
    }
    out
}

/// A device's body in plan: its corners, its middle, and the middle of its height.
struct Body {
    pts: Vec<Vec2>,
    c: Vec2,
    z: f64,
}

fn body(m: &Mesh) -> Option<Body> {
    let pts: Vec<Vec2> = m.vertices.iter().map(|v| Vec2::new(v.x, v.y)).collect();
    let (z0, z1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
    let b = Bounds2::from_points(pts.iter().copied());
    let c = b.center();
    let z = (z0 + z1) / 2.0;
    (c.is_finite() && z.is_finite()).then_some(Body { pts, c, z })
}

/// How a body stands on a wall piece: the side of its centreline it stands to (along the piece's
/// `n`: +1 or -1) and how far it is off the piece's body (0 inside).
#[derive(Clone, Copy, Debug)]
struct Stand {
    side: f64,
    off: f64,
}

/// How `b` stands on piece `p`, when it stands in it or against it (within [`AGAINST_IN`]) at its
/// height: the side is the one its middle stands to, else the one `hint` (its face before) says.
fn stand(p: &Piece, b: &Body, inch: f64, hint: Option<Vec2>) -> Option<Stand> {
    let slack = SLACK_IN * inch;
    if b.z < p.z0 - slack || b.z > p.z1 + slack {
        return None;
    }
    let t = (b.c - p.a).dot(p.u);
    let past = (-t).max(t - p.len).max(0.0);
    if past > slack {
        return None;
    }
    let (lo, hi) = b.pts.iter().map(|q| (*q - p.a).dot(p.n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(s), z.max(s)));
    let reach = p.half + AGAINST_IN * inch;
    if !(lo.is_finite() && hi.is_finite()) || hi < -reach || lo > reach {
        return None;
    }
    let mid = (lo + hi) / 2.0;
    let side = if mid.abs() > MIDDLE_IN * inch {
        mid.signum()
    } else {
        match hint.map(|h| h.dot(p.n)) {
            Some(k) if k.abs() > 0.5 => k.signum(),
            _ => 1.0,
        }
    };
    let off = (mid.abs() - p.half).max(0.0) + past;
    Some(Stand { side, off })
}

/// The walls near a point, looked up once per pass, their pieces made when first asked for.
struct Walls<'d> {
    d: &'d Drawing,
    upf: f64,
    list: Vec<(Handle, Option<String>, Bounds2)>,
    cache: HashMap<Handle, Vec<Piece>>,
}

impl<'d> Walls<'d> {
    fn of(d: &'d Drawing, upf: f64) -> Self {
        let list = d
            .model
            .iter()
            .filter(|e| is(e, "wall"))
            .take(MAX_WALLS)
            .filter_map(|e| {
                let m = mesh_of(e)?;
                let b = Bounds2::from_points(m.vertices.iter().map(|v| Vec2::new(v.x, v.y)));
                (!b.is_empty()).then(|| (e.handle, super::bspec::made_level(e), b))
            })
            .collect();
        Walls { d, upf, list, cache: HashMap::new() }
    }

    /// The wall `b` stands in (of `level`, when both say one), and the face toward it: the one
    /// `keep` names while `b` stands in it, else the one it stands deepest in.
    fn host(&mut self, b: &Body, level: Option<&str>, keep: Option<Handle>, hint: Option<Vec2>, inch: f64) -> Option<(Handle, Vec2)> {
        let near = NEAR_IN * inch;
        let walls: Vec<Handle> = self
            .list
            .iter()
            .filter(|(_, l, _)| l.as_deref().zip(level).is_none_or(|(x, y)| x.eq_ignore_ascii_case(y)))
            .filter(|(_, _, bb)| b.c.x >= bb.min.x - near && b.c.x <= bb.max.x + near && b.c.y >= bb.min.y - near && b.c.y <= bb.max.y + near)
            .map(|(h, _, _)| *h)
            .collect();
        let mut best: Option<(bool, f64, Handle, Vec2)> = None;
        for w in walls {
            let (d, upf) = (self.d, self.upf);
            let ps = self.cache.entry(w).or_insert_with(|| d.model.get(w).map(|e| pieces(e, upf)).unwrap_or_default());
            for p in ps.iter() {
                let Some(st) = stand(p, b, inch, hint) else { continue };
                // The wall it had first, then the one it stands deepest in.
                let kept = keep == Some(p.wall);
                let better = best.as_ref().is_none_or(|(k, off, ..)| (kept && !*k) || (kept == *k && st.off < *off));
                if better {
                    best = Some((kept, st.off, p.wall, p.n * st.side));
                }
            }
        }
        best.map(|(_, _, w, out)| (w, out))
    }

    /// The wall face `b` already stands on (Q6976): a face of any wall at its height, whatever
    /// storey the wall is filed under (a wall built once for two storeys, a shaft), with `b`'s
    /// back within [`ON_FACE_IN`] in front of it (or in the wall), turned the way `b`'s stored
    /// face `hint` is (with none, the side its middle stands to): the wall `keep` names first,
    /// then the face nearest its back. The face's direction is `hint` when it has one, so the
    /// device keeps its own.
    fn face_on(&mut self, b: &Body, keep: Option<Handle>, hint: Option<Vec2>, inch: f64) -> Option<(Handle, Vec2)> {
        let near = NEAR_IN * inch;
        let walls: Vec<Handle> = self
            .list
            .iter()
            .filter(|(_, _, bb)| b.c.x >= bb.min.x - near && b.c.x <= bb.max.x + near && b.c.y >= bb.min.y - near && b.c.y <= bb.max.y + near)
            .map(|(h, _, _)| *h)
            .collect();
        let (slack, reach) = (SLACK_IN * inch, ON_FACE_IN * inch);
        let mut best: Option<(bool, f64, Handle, Vec2)> = None;
        for w in walls {
            let (d, upf) = (self.d, self.upf);
            let ps = self.cache.entry(w).or_insert_with(|| d.model.get(w).map(|e| pieces(e, upf)).unwrap_or_default());
            for p in ps.iter() {
                if b.z < p.z0 - slack || b.z > p.z1 + slack {
                    continue;
                }
                let t = (b.c - p.a).dot(p.u);
                if (-t).max(t - p.len) > slack {
                    continue;
                }
                let across: Vec<f64> = b.pts.iter().map(|q| (*q - p.a).dot(p.n)).collect();
                let side = match hint {
                    Some(h) if h.dot(p.n).abs() >= FACING_COS => h.dot(p.n).signum(),
                    Some(_) => continue,
                    None => {
                        let (lo, hi) = across.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(*s), z.max(*s)));
                        let mid = (lo + hi) / 2.0;
                        if !mid.is_finite() || mid.abs() <= MIDDLE_IN * inch {
                            continue;
                        }
                        mid.signum()
                    }
                };
                // Its back and front past the face on that side (negative: in the wall).
                let (back, front) =
                    across.iter().map(|s| side * s - p.half).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(s), z.max(s)));
                if !(back.is_finite() && front.is_finite()) || back > reach || front < -2.0 * p.half {
                    continue;
                }
                let gap = back.max(0.0);
                let kept = keep == Some(p.wall);
                if best.as_ref().is_none_or(|(k, g, ..)| (kept && !*k) || (kept == *k && gap < *g)) {
                    best = Some((kept, gap, p.wall, hint.unwrap_or(p.n * side)));
                }
            }
        }
        best.map(|(_, _, w, out)| (w, out))
    }

    /// The face of `level`'s walls nearest body `b`, within `reach` of it at its height, square in
    /// front of it (its middle across from the piece's run) and seen from it (no other wall's body
    /// between): the piece, and how far across (plan) to move `b` so its front is flush with that
    /// face, its back in the wall (Q6957).
    fn face_to_set_on(&mut self, b: &Body, level: Option<&str>, reach: f64, inch: f64) -> Option<(Piece, Vec2)> {
        let near = reach + NEAR_IN * inch;
        let walls: Vec<Handle> = self
            .list
            .iter()
            .filter(|(_, l, _)| l.as_deref().zip(level).is_none_or(|(x, y)| x.eq_ignore_ascii_case(y)))
            .filter(|(_, _, bb)| b.c.x >= bb.min.x - near && b.c.x <= bb.max.x + near && b.c.y >= bb.min.y - near && b.c.y <= bb.max.y + near)
            .map(|(h, _, _)| *h)
            .collect();
        let slack = SLACK_IN * inch;
        let mut here: Vec<Piece> = Vec::new();
        for w in walls {
            let (d, upf) = (self.d, self.upf);
            let ps = self.cache.entry(w).or_insert_with(|| d.model.get(w).map(|e| pieces(e, upf)).unwrap_or_default());
            here.extend(ps.iter().filter(|p| b.z >= p.z0 - slack && b.z <= p.z1 + slack).cloned());
        }
        let mut found: Vec<(f64, &Piece, f64)> = Vec::new();
        for p in &here {
            let t = (b.c - p.a).dot(p.u);
            if !(0.0..=p.len).contains(&t) {
                continue;
            }
            let (lo, hi) = b.pts.iter().map(|q| (*q - p.a).dot(p.n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(s), z.max(s)));
            if !(lo.is_finite() && hi.is_finite()) {
                continue;
            }
            // Its side of the piece, how far its back is off that face, and the move that puts its
            // front on the face.
            let (gap, shift) = if lo > p.half {
                (lo - p.half, p.half - hi)
            } else if hi < -p.half {
                (-p.half - hi, -p.half - lo)
            } else {
                continue;
            };
            if gap.is_finite() && gap <= reach {
                found.push((gap, p, shift));
            }
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0));
        found.into_iter().find_map(|(_, p, shift)| {
            let to = b.c + p.n * ((b.c - p.a).dot(p.n).signum() * p.half);
            let seen = !here.iter().any(|o| o.wall != p.wall && crosses(o, b.c, to + (b.c - to) * (inch / (b.c - to).len().max(inch))));
            seen.then(|| (p.clone(), p.n * shift))
        })
    }
}

/// Whether the segment from `a` to `b` runs through piece `p`'s body.
fn crosses(p: &Piece, a: Vec2, b: Vec2) -> bool {
    let local = |v: Vec2| ((v - p.a).dot(p.u), (v - p.a).dot(p.n));
    let (a0, b0) = (local(a), local(b));
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (from, step, lo, hi) in [(a0.0, b0.0 - a0.0, 0.0, p.len), (a0.1, b0.1 - a0.1, -p.half, p.half)] {
        if step.abs() < 1e-12 {
            if from < lo || from > hi {
                return false;
            }
            continue;
        }
        let (x, y) = ((lo - from) / step, (hi - from) / step);
        t0 = t0.max(x.min(y));
        t1 = t1.min(x.max(y));
        if t0 > t1 {
            return false;
        }
    }
    t1 - t0 > 1e-9
}

/// A rigid move in plan (a turn about the vertical through `pivot`, then a shift).
#[derive(Clone, Copy, Debug)]
struct Rigid {
    pivot: Vec3,
    cos: f64,
    sin: f64,
    shift: Vec3,
}

impl Rigid {
    fn apply(&self, p: Vec3) -> Vec3 {
        let (qx, qy) = (p.x - self.pivot.x, p.y - self.pivot.y);
        Vec3 {
            x: self.pivot.x + qx * self.cos - qy * self.sin + self.shift.x,
            y: self.pivot.y + qx * self.sin + qy * self.cos + self.shift.y,
            z: p.z + self.shift.z,
        }
    }
    fn turn(&self, v: Vec2) -> Vec2 {
        Vec2::new(v.x * self.cos - v.y * self.sin, v.x * self.sin + v.y * self.cos)
    }
}

fn centroid(vs: &[Vec3]) -> Option<Vec3> {
    if vs.is_empty() {
        return None;
    }
    let s = vs.iter().fold(Vec3::ZERO, |a, v| a + *v);
    let c = s * (1.0 / vs.len() as f64);
    c.is_finite().then_some(c)
}

/// How mesh `a` became `b` when it moved whole (turned about the vertical and shifted, every
/// vertex within `tol`); `None` when it was reshaped.
fn rigid(a: &Mesh, b: &Mesh, tol: f64) -> Option<Rigid> {
    if a.vertices.len() != b.vertices.len() {
        return None;
    }
    let (ca, cb) = (centroid(&a.vertices)?, centroid(&b.vertices)?);
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (p, q) in a.vertices.iter().zip(&b.vertices) {
        let (px, py, qx, qy) = (p.x - ca.x, p.y - ca.y, q.x - cb.x, q.y - cb.y);
        sxx += px * qx + py * qy;
        sxy += px * qy - py * qx;
    }
    let r = (sxx * sxx + sxy * sxy).sqrt();
    let (cos, sin) = if r > 1e-12 && r.is_finite() { (sxx / r, sxy / r) } else { (1.0, 0.0) };
    let m = Rigid { pivot: ca, cos, sin, shift: cb - ca };
    a.vertices.iter().zip(&b.vertices).all(|(p, q)| (m.apply(*p) - *q).len() <= tol.max(1e-6)).then_some(m)
}

/// How far (plan) the face `b` stands on moved from wall body `old` to `new` (reshaped), across
/// the wall where `b` stands: `None` when it stood on no piece of `old`, or no piece of `new` runs
/// there along it.
fn face_shift(old: &[Piece], new: &[Piece], b: &Body, inch: f64, hint: Option<Vec2>) -> Option<Vec2> {
    let slack = SLACK_IN * inch;
    let (po, st) = old.iter().filter_map(|p| stand(p, b, inch, hint).map(|s| (p, s))).min_by(|x, y| x.1.off.total_cmp(&y.1.off))?;
    let foot = po.a + po.u * (b.c - po.a).dot(po.u).clamp(0.0, po.len);
    let face_old = st.side * po.half;
    let mut best: Option<f64> = None;
    for q in new {
        if q.u.cross(po.u).abs() > PARALLEL_SIN || b.z < q.z0 - slack || b.z > q.z1 + slack {
            continue;
        }
        let t = (foot - q.a).dot(q.u);
        if t < -slack || t > q.len + slack {
            continue;
        }
        let centre = (q.a + q.u * t - po.a).dot(po.n);
        let shift = centre + st.side * q.half - face_old;
        if shift.is_finite() && best.is_none_or(|s| shift.abs() < s.abs()) {
            best = Some(shift);
        }
    }
    best.map(|s| po.n * s)
}

/// How far (plan) the centreline under `b` moved from wall body `old` to `new` (reshaped), across
/// the wall: for a body standing across the middle of its wall (a stud, a batt: the wall's core).
fn centre_shift(old: &[Piece], new: &[Piece], b: &Body, inch: f64) -> Option<Vec2> {
    let slack = SLACK_IN * inch;
    let (po, _) = old.iter().filter_map(|p| stand(p, b, inch, None).map(|s| (p, s))).min_by(|x, y| x.1.off.total_cmp(&y.1.off))?;
    let foot = po.a + po.u * (b.c - po.a).dot(po.u).clamp(0.0, po.len);
    let mut best: Option<f64> = None;
    for q in new {
        if q.u.cross(po.u).abs() > PARALLEL_SIN || b.z < q.z0 - slack || b.z > q.z1 + slack {
            continue;
        }
        let t = (foot - q.a).dot(q.u);
        if t < -slack || t > q.len + slack {
            continue;
        }
        let shift = (q.a + q.u * t - po.a).dot(po.n);
        if shift.is_finite() && best.is_none_or(|s| shift.abs() < s.abs()) {
            best = Some(shift);
        }
    }
    best.map(|s| po.n * s)
}

/// Whether `b` stands across the centreline of the piece of `old` it stands on.
fn across_middle(old: &[Piece], b: &Body, inch: f64) -> bool {
    let Some((po, _)) = old.iter().filter_map(|p| stand(p, b, inch, None).map(|s| (p, s))).min_by(|x, y| x.1.off.total_cmp(&y.1.off)) else {
        return false;
    };
    let (lo, hi) = b.pts.iter().map(|q| (*q - po.a).dot(po.n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(s), z.max(s)));
    lo < -MIDDLE_IN * inch && hi > MIDDLE_IN * inch
}

/// How far (plan) a body moves along its wall when the wall's end moved (reshaped from `old` to
/// `new`): one standing at an end (reaching it from inside, or set past it into the wall it meets)
/// goes with that end; one left past an end pulled back comes back inside it. A piece running
/// the whole wall (a plate) is not moved: it is laid again. `None`: neither.
fn along_shift(old: &[Piece], new: &[Piece], b: &Body, inch: f64) -> Option<Vec2> {
    let slack = SLACK_IN * inch;
    // The piece it stands on: across within its body (or against it), along within its run or
    // past an end by up to [`END_REACH_IN`] (an end stud set into the wall it meets).
    let reach = END_REACH_IN * inch;
    let span = |p: &Piece| b.pts.iter().map(|q| (*q - p.a).dot(p.u)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), s| (a.min(s), z.max(s)));
    let po = old
        .iter()
        .filter(|p| b.z >= p.z0 - slack && b.z <= p.z1 + slack)
        .filter(|p| ((b.c - p.a).dot(p.n)).abs() <= p.half + AGAINST_IN * inch)
        .filter(|p| {
            let (lo, hi) = span(p);
            lo >= -reach && hi <= p.len + reach
        })
        .min_by(|x, y| ((b.c - x.a).dot(x.n)).abs().total_cmp(&((b.c - y.a).dot(y.n)).abs()))?;
    let (lo, hi) = span(po);
    if !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    // The wall's own ends along that line, as it was and is (Q6978): every piece of it in line
    // with the one it stands on, at any height. A piece's end at a door's or window's edge (the
    // pier beside it, the head over it) is no end of the wall: what stands there stays.
    let (w0, w1) = line_extent(old, po, slack);
    let (n0, n1) = line_extent(new, po, slack);
    if !(w0.is_finite() && w1.is_finite() && n0.is_finite() && n1.is_finite()) {
        return None;
    }
    // At an end: it reaches the end (or past it, set into the wall it meets) from inside.
    let at_end = hi >= w1 - slack;
    let at_start = lo <= w0 + slack;
    if at_end && at_start {
        return None;
    }
    let tiny = slack / 64.0;
    let shift = if at_end && (n1 - w1).abs() > tiny {
        n1 - w1
    } else if at_start && (n0 - w0).abs() > tiny {
        n0 - w0
    } else if hi > n1 + tiny {
        n1 - hi
    } else if lo < n0 - tiny {
        n0 - lo
    } else {
        return None;
    };
    shift.is_finite().then(|| po.u * shift)
}

/// The extent along `po` (in its terms) of the pieces of `of` in line with it: parallel, their
/// centreline within its body across (`slack` beside). Infinite when none is.
fn line_extent(of: &[Piece], po: &Piece, slack: f64) -> (f64, f64) {
    of.iter()
        .filter(|q| q.u.cross(po.u).abs() <= PARALLEL_SIN && ((q.a - po.a).dot(po.n)).abs() <= po.half.max(q.half) + slack)
        .map(|q| {
            let (e0, e1) = ((q.a - po.a).dot(po.u), (q.a + q.u * q.len - po.a).dot(po.u));
            (e0.min(e1), e0.max(e1))
        })
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), (x, y)| (a.min(x), z.max(y)))
}

/// A piece laid on a wall (`piece`, its body) carried with the wall from `old` to `new` (Q6839): the
/// same move when the wall moved or turned whole; when it was reshaped, across the wall by as far
/// as the face it stands on moved there (one across the wall's middle, a stud or a batt, as far as
/// the centreline), and along it with the end it stands at (or back inside an end pulled back
/// past it). `None`: it stays (the wall did not move under it, or it stands on no piece of
/// it).
pub(crate) fn carried(old: &Entity, new: &Entity, piece: &Mesh, upf: f64) -> Option<Mesh> {
    let (ma, mb) = (mesh_of(old)?, mesh_of(new)?);
    let inch = upf / 12.0;
    let tol = inch / 64.0;
    let mut m = piece.clone();
    if let Some(r) = rigid(ma, mb, tol) {
        for v in &mut m.vertices {
            *v = r.apply(*v);
        }
        let moved = piece.vertices.iter().zip(&m.vertices).any(|(a, b)| (*a - *b).len() > tol);
        return moved.then_some(m);
    }
    let bd = body(piece)?;
    let (po, pn) = (pieces(old, upf), pieces(new, upf));
    let across = if across_middle(&po, &bd, inch) { centre_shift(&po, &pn, &bd, inch) } else { face_shift(&po, &pn, &bd, inch, None) };
    let sh = across.unwrap_or(Vec2::ZERO) + along_shift(&po, &pn, &bd, inch).unwrap_or(Vec2::ZERO);
    if !(sh.is_finite() && sh.len() > tol) {
        return None;
    }
    for v in &mut m.vertices {
        v.x += sh.x;
        v.y += sh.y;
    }
    Some(m)
}

fn location_text(m: &Mesh, stacked: Vec2, upf: f64) -> Option<String> {
    let b = body(m)?;
    let c = b.c - stacked;
    Some(format!("{:.2}, {:.2}, {:.2}", c.x / upf, c.y / upf, b.z / upf))
}

/// The changes to make (read only) and what they come to.
fn plan(before: &Drawing, now: &Drawing) -> (Vec<Change>, Kept) {
    let mut out = Vec::new();
    let mut k = Kept::default();
    let (added, modified, erased) = before.model.changes(&now.model);
    if modified.len().saturating_add(erased.len()) > MAX_CHANGED {
        return (out, k);
    }
    // The walls the command reshaped, moved or erased (as they were, and are), and the devices
    // it moved.
    // Each as its layouts read it: a cut for a thing set through it moves none of its faces (Q6989).
    let mut walls: HashMap<Handle, (Arc<Entity>, Option<Arc<Entity>>)> = HashMap::new();
    let mut moved: HashSet<Handle> = HashSet::new();
    for h in &modified {
        let (Some(a), Some(b)) = (before.model.get(*h), now.model.get(*h)) else { continue };
        if same_body(a, b) {
            continue;
        }
        if is(b, "wall") {
            // Cut only for a thing set through it (Q6989): none of its faces moved.
            if !super::tradeatoms::wall_same_to_layout(a, b) {
                walls.insert(*h, (super::tradeatoms::wall_layout_view(a), Some(super::tradeatoms::wall_layout_view(b))));
            }
        } else if is(b, "device") && moved.len() < MAX_DEVICES {
            moved.insert(*h);
        }
    }
    for h in &erased {
        if let Some(a) = before.model.get(*h).filter(|a| is(a, "wall")) {
            walls.insert(*h, (super::tradeatoms::wall_layout_view(a), None));
        }
    }
    // A wall device the command copied (its original's host and face in its props): it takes
    // the wall it stands in, as a moved one does (Q6957).
    if added.len() <= MAX_CHANGED {
        for h in &added {
            let Some(e) = now.model.get(*h).filter(|e| is(e, "device")) else { continue };
            let ps = props::read(&e.common.xdata);
            if moved.len() < MAX_DEVICES && on_a_wall(&ps) {
                moved.insert(*h);
            }
        }
    }
    if walls.is_empty() && moved.is_empty() {
        return (out, k);
    }
    // The devices standing in those walls the command left where they were.
    let mut todo: Vec<Handle> = moved.iter().copied().collect();
    if !walls.is_empty() {
        todo.extend(
            now.model
                .iter()
                .filter(|e| !moved.contains(&e.handle) && is(e, "device"))
                .filter(|e| host_of(&props::read(&e.common.xdata)).is_some_and(|w| walls.contains_key(&w)))
                .map(|e| e.handle)
                .take(MAX_DEVICES),
        );
    }
    todo.sort();
    let upf = upf_of(now);
    let inch = upf / 12.0;
    let tol = inch / 64.0;
    let mut index = Walls::of(now, upf);
    let mut piece_memo: HashMap<(Handle, bool), Vec<Piece>> = HashMap::new();
    for h in todo {
        let Some(e) = now.model.get(h) else { continue };
        let Some(m0) = mesh_of(e) else { continue };
        let store = props::read(&e.common.xdata);
        let old_host = host_of(&store);
        let stored = normal_of(&store);
        let mut hint = stored;
        let mut mesh: Option<Mesh> = None;
        // Its wall's face moved under it: it moves with the face.
        if !moved.contains(&h)
            && let Some(w) = old_host
            && let Some((a, Some(b))) = walls.get(&w)
            && let (Some(ma), Some(mb)) = (mesh_of(a), mesh_of(b))
        {
            if let Some(r) = rigid(ma, mb, tol) {
                let mut m = m0.clone();
                for v in &mut m.vertices {
                    *v = r.apply(*v);
                }
                hint = hint.map(|v| r.turn(v));
                mesh = Some(m);
            } else if let Some(bd) = body(m0) {
                let old = piece_memo.entry((w, false)).or_insert_with(|| pieces(a, upf)).clone();
                let new = piece_memo.entry((w, true)).or_insert_with(|| pieces(b, upf));
                if let Some(sh) = face_shift(&old, new, &bd, inch, hint).filter(|s| s.len() > tol) {
                    let mut m = m0.clone();
                    for v in &mut m.vertices {
                        v.x += sh.x;
                        v.y += sh.y;
                    }
                    mesh = Some(m);
                }
            }
        }
        let followed = mesh.is_some();
        let now_mesh = mesh.as_ref().unwrap_or(m0);
        let Some(bd) = body(now_mesh) else { continue };
        let level = super::bspec::made_level(e);
        let at = index.host(&bd, level.as_deref(), old_host, hint, inch);
        // A wall device already on a wall's face (its back within an inch of it) is on its wall:
        // never set back, turned or re-hosted off it, its own wall first (Q6976).
        let on = if mesh.is_none() && on_a_wall(&store) { index.face_on(&bd, old_host, stored, inch) } else { None };
        // On its own wall's stored face, it keeps that wall and face, though another wall or the
        // other face would take it (a body deeper than half its wall stands mostly past the
        // centreline).
        let at = match (at, on) {
            (None, on) => on,
            (Some(a), Some(o)) if old_host == Some(o.0) && (a.0 != o.0 || stored.is_some_and(|v| v.dot(a.1) <= SAME_FACE_COS)) => Some(o),
            (a, _) => a,
        };
        let set_back = if at.is_none() && moved.contains(&h) && on_a_wall(&store) {
            index.face_to_set_on(&bd, level.as_deref(), SNAP_IN * inch, inch)
        } else {
            None
        };
        let mut reset: Option<Mesh> = None;
        let mut ps = store.clone();
        let mut changed = followed;
        match at {
            Some((w, n)) => {
                let same_host = old_host == Some(w);
                let same_face = stored.is_some_and(|v| v.dot(n) > SAME_FACE_COS);
                if !same_host || !same_face || followed {
                    let note = store.get(key::HOST_WALL).and_then(|p| p.note.clone()).unwrap_or_else(|| super::propfill::HOST_NOTE.to_string());
                    ps.set(key::HOST_WALL, Prop::new(w.hex(), Source::computed()).with_note(&note));
                    ps.set("face_normal", Prop::new(format!("{:.3},{:.3}", n.x, n.y), Source::computed()).with_note(FACE_NOTE));
                    if !same_host || !same_face {
                        // Its named face (room and side) was the old one's; bim.layout.rehost names it again.
                        ps.remove("host_face");
                        k.rehosted += 1;
                    }
                    let why = if followed { FOLLOWED } else { REHOSTED };
                    ps.set("placement", Prop::new(why, super::mepatoms::rule_source(RULE)));
                    changed = true;
                }
            }
            // Moved (or copied) off every wall by this command, a face in reach: set back on it.
            None if set_back.is_some() => {
                let Some((p, shift)) = set_back else { continue };
                let mut m = now_mesh.clone();
                for v in &mut m.vertices {
                    v.x += shift.x;
                    v.y += shift.y;
                }
                let out = p.n * -shift.dot(p.n).signum();
                let note = store.get(key::HOST_WALL).and_then(|q| q.note.clone()).unwrap_or_else(|| super::propfill::HOST_NOTE.to_string());
                ps.set(key::HOST_WALL, Prop::new(p.wall.hex(), Source::computed()).with_note(&note));
                ps.set("face_normal", Prop::new(format!("{:.3},{:.3}", out.x, out.y), Source::computed()).with_note(FACE_NOTE));
                ps.remove("host_face");
                let moved_in = shift.len() / inch;
                let rule = super::mepatoms::rule_source(super::propfill::ON_FACE_RULE);
                ps.set("placement", Prop::new(format!("{SET_BACK}, {} from where it was put", super::walltypes::frac(moved_in)), rule.clone()));
                ps.set(
                    "position_unsure",
                    Prop::new(
                        format!(
                            "a wall device, put {} off the nearest wall face: set back with its back on that face, at its height; where along the wall is unsure",
                            super::walltypes::frac(moved_in)
                        ),
                        rule,
                    ),
                );
                ps.set("moved_from_placed_in", Prop::new((moved_in * 100.0).round() / 100.0, Source::computed()).with_unit("in"));
                k.set_back += 1;
                reset = Some(m);
                changed = true;
            }
            None => {
                // Set in a wall by the build (or by this pass), or naming a wall that is gone: no
                // host now. A host a fill chose as the nearest wall stays while that wall does.
                let set_in = store.get(key::HOST_WALL).is_some_and(|p| p.note.as_deref() == Some(super::propfill::HOST_NOTE));
                let gone = old_host.is_some_and(|w| now.model.get(w).is_none_or(|x| !is(x, "wall")));
                if (old_host.is_some() || stored.is_some()) && (set_in || gone || old_host.is_none()) {
                    for key in [key::HOST_WALL, "host_face", "face_normal"] {
                        ps.remove(key);
                    }
                    ps.set("placement", Prop::new(UNHOSTED, super::mepatoms::rule_source(RULE)));
                    k.unhosted += 1;
                    changed = true;
                }
            }
        }
        // Where it stands now (its built place kept beside it when this pass moved it).
        let stacked = super::bspec::stacked_by(e);
        if let Some(loc) = location_text(reset.as_ref().unwrap_or(now_mesh), stacked, upf)
            && store.get("location").is_some_and(|p| p.text().trim() != loc)
        {
            if followed
                && ps.get("design:location").is_none()
                && let Some(was) = store.get("location")
            {
                ps.set("design:location", Prop::new(was.text(), Source::computed()).with_note("where it was built"));
            }
            let src = if followed { super::mepatoms::rule_source(RULE) } else { Source::computed() };
            ps.set("location", Prop::new(loc, src).with_unit("ft"));
            changed = true;
        }
        if followed {
            k.followed += 1;
        }
        if changed {
            out.push((h, reset.or(mesh), ps));
        }
    }
    (out, k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(a: [f64; 2], b: [f64; 2], half: f64) -> Piece {
        let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
        let len = (b - a).len();
        let u = (b - a) * (1.0 / len);
        Piece { wall: Handle(7), a, u, n: Vec2::new(-u.y, u.x), len, half, z0: 0.0, z1: 120.0 }
    }

    fn device(x0: f64, y0: f64, x1: f64, y1: f64) -> Body {
        let pts = vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        Body { c: Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0), pts, z: 18.0 }
    }

    #[test]
    fn a_box_in_a_wall_stands_to_the_side_of_its_front() {
        // A 6 in wall along x (centreline y 3), a 2 in deep box with its front on the y 6 face.
        let p = piece([0.0, 3.0], [240.0, 3.0], 3.0);
        let st = stand(&p, &device(58.0, 4.0, 62.0, 6.0), 1.0, None).expect("in the wall");
        assert_eq!(st.side, 1.0);
        assert_eq!(st.off, 0.0);
        // Out in the room: on no wall.
        assert!(stand(&p, &device(58.0, 52.0, 62.0, 54.0), 1.0, None).is_none());
        // Past the wall's end.
        assert!(stand(&p, &device(250.0, 4.0, 254.0, 6.0), 1.0, None).is_none());
        // Across the middle: the face it had.
        let st = stand(&p, &device(58.0, 2.0, 62.0, 4.0), 1.0, Some(Vec2::new(0.0, -1.0))).expect("in the wall");
        assert_eq!(st.side, -1.0);
    }

    #[test]
    fn a_thickened_wall_moves_the_face_its_device_stands_on() {
        let old = [piece([0.0, 3.0], [240.0, 3.0], 3.0)];
        let new = [piece([0.0, 3.75], [240.0, 3.75], 3.75)];
        let sh = face_shift(&old, &new, &device(58.0, 4.0, 62.0, 6.0), 1.0, None).expect("shift");
        assert!((sh.y - 1.5).abs() < 1e-9 && sh.x.abs() < 1e-9, "{sh:?}");
        // On the other face, that face did not move.
        let sh = face_shift(&old, &new, &device(58.0, 0.0, 62.0, 2.0), 1.0, None).expect("shift");
        assert!(sh.len() < 1e-9, "{sh:?}");
    }

    #[test]
    fn a_wall_moved_whole_is_rigid_one_reshaped_is_not() {
        let mut a = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut a, Vec2::new(0.0, 3.0), Vec2::new(240.0, 3.0), 6.0, 0.0, 120.0);
        let mut b = a.clone();
        for v in &mut b.vertices {
            v.y += 3.0;
        }
        let r = rigid(&a, &b, 1e-6).expect("rigid");
        assert!((r.apply(Vec3::new(60.0, 5.0, 18.0)).y - 8.0).abs() < 1e-9);
        for v in &mut b.vertices {
            v.y *= 1.25;
        }
        assert!(rigid(&a, &b, 1e-6).is_none());
    }

    fn wall_entity(a: [f64; 2], b: [f64; 2], t: f64) -> Entity {
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]), t, 0.0, 120.0);
        Entity::new(Handle(0x70), EntityKind::Mesh(m))
    }

    fn block(x0: f64, x1: f64, y0: f64, y1: f64) -> Mesh {
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, Vec2::new((x0 + x1) / 2.0, y0), Vec2::new((x0 + x1) / 2.0, y1), x1 - x0, 0.0, 96.0);
        m
    }

    fn xy_box(m: &Mesh) -> (f64, f64, f64, f64) {
        m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY), |(a, b, c, d), v| {
            (a.min(v.x), b.max(v.x), c.min(v.y), d.max(v.y))
        })
    }

    #[test]
    fn a_piece_on_a_wall_is_carried_with_its_face_its_middle_or_its_end() {
        // A 4 7/8" wall along y (x 0 to 4.875), 0 to 288 long.
        let old = wall_entity([2.4375, 0.0], [2.4375, 288.0], 4.875);
        let board = block(4.25, 4.875, 48.0, 96.0);
        let stud = block(0.625, 4.25, 100.0, 101.25);
        let end_stud = block(0.625, 4.25, 286.75, 288.0);
        // Moved 1" whole: everything 1" with it.
        let moved = wall_entity([3.4375, 0.0], [3.4375, 288.0], 4.875);
        let b = xy_box(&carried(&old, &moved, &board, 12.0).expect("moved"));
        assert!((b.0 - 5.25).abs() < 1e-9 && (b.2 - 48.0).abs() < 1e-9, "{b:?}");
        // Thickened to 5 1/2" about its x 0 face: the far face's board 5/8" out, the stud 5/16".
        let thick = wall_entity([2.75, 0.0], [2.75, 288.0], 5.5);
        let b = xy_box(&carried(&old, &thick, &board, 12.0).expect("far face moved"));
        assert!((b.1 - 5.5).abs() < 1e-9, "{b:?}");
        let b = xy_box(&carried(&old, &thick, &stud, 12.0).expect("centreline moved"));
        assert!((b.0 - 0.9375).abs() < 1e-9 && (b.2 - 100.0).abs() < 1e-9, "{b:?}");
        // Its north end pulled back 12": the end stud goes with it, a stud mid-wall stays.
        let short = wall_entity([2.4375, 0.0], [2.4375, 276.0], 4.875);
        let b = xy_box(&carried(&old, &short, &end_stud, 12.0).expect("end moved"));
        assert!((b.3 - 276.0).abs() < 1e-9 && (b.0 - 0.625).abs() < 1e-9, "{b:?}");
        assert!(carried(&old, &short, &stud, 12.0).is_none());
        // One set 3 1/4" past the end into the wall it meets goes with the end too.
        let set_in = block(0.625, 4.25, 289.75, 291.25);
        let b = xy_box(&carried(&old, &short, &set_in, 12.0).expect("set-in end stud"));
        assert!((b.3 - 279.25).abs() < 1e-9, "{b:?}");
        // A plate the whole wall long is laid again, not slid.
        assert!(carried(&old, &short, &block(0.625, 4.25, 0.0, 288.0), 12.0).is_none());
        // Off the wall: nothing to carry it with.
        assert!(carried(&old, &thick, &block(40.0, 41.0, 100.0, 101.0), 12.0).is_none());
    }
}
