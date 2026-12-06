//! A device moved by hand takes its box along (Q6725).
//!
//! The router and `bim.atoms.build` make each device's outlet box, plaster ring and the
//! raceway's drop where the device stands. A device a person moves afterwards (`3dmove`, `move`,
//! `element.move`, a grip, a turn onto another wall, `bim.props.batch`) used to leave all of that
//! behind: on a corrected model 188 boxes stood more than 6 in from their devices (up to 25 ft),
//! and 140 gang boxes held devices that now stood on different walls. After every command:
//!
//! - **The box, its ring and what is in the box follow the device**: moved the same, turned to
//!   the wall face the device was turned to (the device's own motion, a turn about the vertical
//!   and a shift).
//! - **A gang splits when its devices part**: devices whose moves differ by more than the box's
//!   width at their spots stand apart; each group gets a box of its own (the box the rules give
//!   that many gangs, centred on the group), the group that keeps the box's main device keeps
//!   the box and its raceway, the others are joined to it by a raceway laid square through the
//!   space the box's drop rises into (its conductors with it). Every split box and joining run is
//!   marked inferred with its basis.
//! - **The raceway's end is laid again to the moved box, no other run cut again** (Q6687): a
//!   drop keeps its height at the top and moves with the box, a square leg joins it to where it
//!   left the travel; a piece that enters the box sideways gets the leg at its end. Fittings on
//!   the drop (straps, bends) go with it. The piece's length, ends and a `relaid` note follow.
//! - **Nothing changes silently**: each box keeps where the router made it (`design:location`
//!   beside `location`) with the reason.
//!
//! A box the command moved itself (a person moved the box with the device) is left as the
//! command left it.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::{Vec2, Vec3};

use super::super::propfill::WithNote;
use super::build::tube;
use super::{ATOM_KEY, rules};
use crate::Session;

/// Most moved devices followed in one command, boxes looked at, pieces per box.
const MAX_DEVICES: usize = 50_000;
const MAX_BOXES: usize = 50_000;
const MAX_PIECES: usize = 400;
/// Most segments a piece's path may have to be laid again.
const MAX_SEGMENTS: usize = 2_000;
/// The rule every change here cites.
pub(crate) const RULE: &str =
    "a device's box, ring and drop move with the device; a gang splits when its devices move more than a box width apart (Q6725)";
/// The note on a piece whose end was laid again.
const RELAID: &str = "its end laid again to its box: the device was moved by hand";

/// Why the boxes followed their devices: the words their notes carry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Why {
    /// A box whose device moved.
    pub moved: &'static str,
    /// A gang box whose devices moved apart.
    pub apart: &'static str,
    /// A raceway's end laid again to its box.
    pub relaid: &'static str,
}

/// A person moved the devices.
pub(crate) const BY_HAND: Why = Why { moved: "its device was moved by hand", apart: "the devices it held were moved apart by hand", relaid: RELAID };

/// A device's move: a turn about the vertical through `pivot` (cos, sin) then a shift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Motion {
    pivot: Vec3,
    cos: f64,
    sin: f64,
    shift: Vec3,
}

impl Motion {
    const fn still() -> Self {
        Motion { pivot: Vec3 { x: 0.0, y: 0.0, z: 0.0 }, cos: 1.0, sin: 0.0, shift: Vec3 { x: 0.0, y: 0.0, z: 0.0 } }
    }
    /// Straight up (or down) by `dz`.
    pub(crate) const fn lift(dz: f64) -> Self {
        Motion { pivot: Vec3 { x: 0.0, y: 0.0, z: 0.0 }, cos: 1.0, sin: 0.0, shift: Vec3 { x: 0.0, y: 0.0, z: dz } }
    }
    /// Shifted by `v`, not turned (a wall box set onto its board, Q6962).
    pub(crate) const fn shift(v: Vec3) -> Self {
        Motion { pivot: Vec3 { x: 0.0, y: 0.0, z: 0.0 }, cos: 1.0, sin: 0.0, shift: v }
    }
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
    fn is_still(&self, tol: f64) -> bool {
        self.shift.len() <= tol && self.sin.abs() <= 1e-9 && self.cos > 0.0
    }
    /// How far the two moves take point `p` apart.
    fn apart_at(&self, other: &Motion, p: Vec3) -> f64 {
        (self.apply(p) - other.apply(p)).len()
    }
}

fn mesh_of(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

fn centroid(vs: &[Vec3]) -> Option<Vec3> {
    if vs.is_empty() {
        return None;
    }
    let n = vs.len() as f64;
    let s = vs.iter().fold(Vec3 { x: 0.0, y: 0.0, z: 0.0 }, |a, v| a + *v);
    let c = s * (1.0 / n);
    c.is_finite().then_some(c)
}

/// How element `a` became `b`: a turn about the vertical and a shift when every vertex of its
/// mesh went so, else the shift of its middle (a device reshaped as it moved). `None`: it did
/// not move (or isn't a mesh).
pub(crate) fn motion(a: &Entity, b: &Entity, tol: f64) -> Option<Motion> {
    let (ma, mb) = (mesh_of(a)?, mesh_of(b)?);
    let (ca, cb) = (centroid(&ma.vertices)?, centroid(&mb.vertices)?);
    let shift = cb - ca;
    let mut m = Motion { pivot: ca, cos: 1.0, sin: 0.0, shift };
    if ma.vertices.len() == mb.vertices.len() {
        // The turn that best takes one onto the other in plan (two dimensional Procrustes).
        let (mut sxx, mut sxy) = (0.0, 0.0);
        for (p, q) in ma.vertices.iter().zip(&mb.vertices) {
            let (px, py, qx, qy) = (p.x - ca.x, p.y - ca.y, q.x - cb.x, q.y - cb.y);
            sxx += px * qx + py * qy;
            sxy += px * qy - py * qx;
        }
        let r = (sxx * sxx + sxy * sxy).sqrt();
        if r > 1e-12 && r.is_finite() {
            let turned = Motion { pivot: ca, cos: sxx / r, sin: sxy / r, shift };
            if ma.vertices.iter().zip(&mb.vertices).all(|(p, q)| (turned.apply(*p) - *q).len() <= tol.max(1e-6)) {
                m = turned;
            }
        }
    }
    (!m.is_still(tol)).then_some(m)
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn handles(t: &str) -> Vec<Handle> {
    t.split([',', ' ']).filter_map(|x| Handle::parse_hex(x.trim())).take(64).collect()
}

fn hexes(hs: &[Handle]) -> String {
    hs.iter().map(|h| h.hex()).collect::<Vec<_>>().join(",")
}

/// The devices a box holds: its gang's (`devices`), else its own (`box_of`).
fn held(ps: &Props) -> Vec<Handle> {
    let list = handles(&text(ps, "devices"));
    if list.is_empty() { handles(&text(ps, key::BOX_OF)) } else { list }
}

fn atom_kind(ps: &Props) -> String {
    text(ps, ATOM_KEY)
}

/// A box's frame in plan: its middle, the unit along its width and its half extents along,
/// across and up (drawing units), from its body.
#[derive(Clone, Copy, Debug)]
struct Frame {
    c: Vec3,
    along: Vec2,
    half: [f64; 3],
}

fn frame(m: &Mesh) -> Option<Frame> {
    let c0 = centroid(&m.vertices)?;
    // The longer horizontal axis of its body (its width along the wall).
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for v in &m.vertices {
        let (dx, dy) = (v.x - c0.x, v.y - c0.y);
        xx += dx * dx;
        xy += dx * dy;
        yy += dy * dy;
    }
    let theta = 0.5 * (2.0 * xy).atan2(xx - yy);
    let along = Vec2::new(theta.cos(), theta.sin());
    let across = along.perp();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &m.vertices {
        let q = Vec2::new(v.x - c0.x, v.y - c0.y);
        for (k, x) in [q.dot(along), q.dot(across), v.z - c0.z].into_iter().enumerate() {
            if let (Some(l), Some(h)) = (lo.get_mut(k), hi.get_mut(k)) {
                *l = l.min(x);
                *h = h.max(x);
            }
        }
    }
    let mid = |k: usize| (lo.get(k).copied().unwrap_or(0.0) + hi.get(k).copied().unwrap_or(0.0)) / 2.0;
    let half = |k: usize| (hi.get(k).copied().unwrap_or(0.0) - lo.get(k).copied().unwrap_or(0.0)) / 2.0;
    let a = along * mid(0) + across * mid(1);
    let c = Vec3 { x: c0.x + a.x, y: c0.y + a.y, z: c0.z + mid(2) };
    let f = Frame { c, along, half: [half(0), half(1), half(2)] };
    (f.c.is_finite() && f.half.iter().all(|h| h.is_finite())).then_some(f)
}

/// How far point `p` stands outside the box of frame `f` grown by `grow`.
fn outside(f: &Frame, p: Vec3, grow: f64) -> f64 {
    let q = Vec2::new(p.x - f.c.x, p.y - f.c.y);
    let local = [q.dot(f.along), q.dot(f.along.perp()), p.z - f.c.z];
    local.iter().zip(f.half).map(|(x, h)| (x.abs() - h - grow).max(0.0)).map(|v| v * v).sum::<f64>().sqrt()
}

/// Where a box (and what is in it) goes: moved by `mo`, then (a gang split) scaled about its
/// middle `c` along its width `along` by `k` and slid along it by `slide`.
#[derive(Clone, Copy, Debug)]
struct Xform {
    mo: Motion,
    c: Vec2,
    along: Vec2,
    k: f64,
    slide: f64,
}

impl Xform {
    fn rigid(mo: Motion) -> Self {
        Xform { mo, c: Vec2::new(0.0, 0.0), along: Vec2::new(1.0, 0.0), k: 1.0, slide: 0.0 }
    }
    fn at(&self, p: Vec3) -> Vec3 {
        let q = self.mo.apply(p);
        let a = Vec2::new(q.x - self.c.x, q.y - self.c.y).dot(self.along);
        let d = self.along * (a * (self.k - 1.0) + self.slide);
        Vec3 { x: q.x + d.x, y: q.y + d.y, z: q.z }
    }
    /// Only in plan: the height kept.
    fn at_plan(&self, p: Vec3) -> Vec3 {
        Vec3 { z: p.z, ..self.at(p) }
    }
}

fn moved_mesh(m: &Mesh, x: &Xform) -> Mesh {
    let mut out = m.clone();
    for v in &mut out.vertices {
        *v = x.at(*v);
    }
    out
}

/// [`moved_mesh`] in plan only: the heights kept.
fn moved_mesh_plan(m: &Mesh, x: &Xform) -> Mesh {
    let mut out = m.clone();
    for v in &mut out.vertices {
        *v = x.at_plan(*v);
    }
    out
}

/// A piece's path as the tubes its body was made of: each segment's two ends, its radius and
/// the sides of its tubes. `None`: not a body of tubes.
pub(crate) fn segments(m: &Mesh) -> Option<(Vec<(Vec3, Vec3)>, f64, u32)> {
    let (v, f) = (m.vertices.len(), m.faces.len());
    // Each tube: 2 x sides vertices, sides + 2 faces.
    let den = (2 * f).checked_sub(v).filter(|d| *d > 0)?;
    let sides = (2 * v) / den;
    if !(3..=32).contains(&sides) || (2 * v) % den != 0 || v % (2 * sides) != 0 {
        return None;
    }
    let n = v / (2 * sides);
    if n == 0 || n > MAX_SEGMENTS {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut r = 0.0;
    for i in 0..n {
        let a = m.vertices.get(2 * sides * i..2 * sides * i + sides)?;
        let b = m.vertices.get(2 * sides * i + sides..2 * sides * (i + 1))?;
        let (ca, cb) = (centroid(a)?, centroid(b)?);
        r = a.first().map_or(r, |p| (*p - ca).len());
        out.push((ca, cb));
    }
    (r > 0.0 && r.is_finite()).then_some((out, r, u32::try_from(sides).unwrap_or(8)))
}

pub(crate) fn tubes(segs: &[(Vec3, Vec3)], r: f64, sides: u32) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    for (a, b) in segs {
        tube(&mut m, *a, *b, r, sides);
    }
    m
}

pub(crate) fn path_len(segs: &[(Vec3, Vec3)]) -> f64 {
    segs.iter().map(|(a, b)| (*b - *a).len()).sum()
}

/// The square leg from `p` to `q` (along x, then y, then up or down), the pieces of it longer
/// than `eps`.
pub(crate) fn square_leg(p: Vec3, q: Vec3, eps: f64) -> Vec<(Vec3, Vec3)> {
    let c1 = Vec3 { x: q.x, y: p.y, z: p.z };
    let c2 = Vec3 { x: q.x, y: q.y, z: p.z };
    [(p, c1), (c1, c2), (c2, q)].into_iter().filter(|(a, b)| (*b - *a).len() > eps).collect()
}

/// What one piece's end at a moved box becomes.
struct Relay {
    segs: Vec<(Vec3, Vec3)>,
    /// The drop's column: its old foot and top (fittings between them go with it).
    column: Option<(Vec3, Vec3)>,
    added: f64,
}

/// Piece path `segs` with its end nearest box frame `f` laid again as the box goes (`x`): a vertical end
/// segment (a drop) moves in plan, its top at its height, joined by a square leg to where it was;
/// any other end gets the leg from where it was to where the box took it.
fn relay(segs: &[(Vec3, Vec3)], f: &Frame, x: &Xform, reach: f64, eps: f64, at: Option<Vec3>) -> Option<Relay> {
    // The end in the box: the path's first or last point (a joint inside the path is no end),
    // within reach; the one at the box's connector it lands on (`at`), else the nearer.
    let mut best: Option<(usize, bool, f64)> = None;
    let last = segs.len().checked_sub(1)?;
    let to = at.unwrap_or(f.c);
    for (i, at_b) in [(0, false), (last, true)] {
        let Some((a, b)) = segs.get(i) else { continue };
        let p = if at_b { b } else { a };
        let near_at = at.is_none_or(|c| (*p - c).len() <= reach);
        if near_at && outside(f, *p, reach) <= 0.0 && best.is_none_or(|x| (*p - to).len() < x.2) {
            best = Some((i, at_b, (*p - to).len()));
        }
    }
    let (i, at_b, _) = best?;
    let (a, b) = *segs.get(i)?;
    let (end, other) = if at_b { (b, a) } else { (a, b) };
    let d = other - end;
    let vertical = d.len() > eps && d.z.abs() > 0.9 * d.len();
    let mut out: Vec<(Vec3, Vec3)> = Vec::with_capacity(segs.len() + 3);
    let before = path_len(segs);
    if vertical {
        // The drop: its foot with the box, its top in plan at its height; the leg at the top.
        let (foot, top) = (x.at(end), x.at_plan(other));
        let leg = square_leg(other, top, eps);
        for (k, s) in segs.iter().enumerate() {
            if k == i {
                if at_b {
                    out.extend(leg.iter().copied());
                    out.push((top, foot));
                } else {
                    out.push((foot, top));
                    out.extend(leg.iter().rev().map(|(p, q)| (*q, *p)));
                }
            } else {
                out.push(*s);
            }
        }
        let added = path_len(&out) - before;
        return Some(Relay { segs: out, column: Some((end, other)), added });
    }
    let to = x.at(end);
    let leg = square_leg(end, to, eps);
    if at_b {
        out.extend(segs.iter().take(i + 1).copied());
        out.extend(leg);
        out.extend(segs.iter().skip(i + 1).copied());
    } else {
        out.extend(segs.iter().take(i).copied());
        out.extend(leg.iter().rev().map(|(p, q)| (*q, *p)));
        out.extend(segs.iter().skip(i).copied());
    }
    let added = path_len(&out) - before;
    Some(Relay { segs: out, column: None, added })
}

/// Whether point `p` is on the drop column (`foot`–`top`), within `r`.
fn on_column(p: Vec3, col: (Vec3, Vec3), r: f64) -> bool {
    let (foot, top) = col;
    let (lo, hi) = (foot.z.min(top.z), foot.z.max(top.z));
    Vec2::new(p.x - foot.x, p.y - foot.y).len() <= r && p.z >= lo - r && p.z <= hi + r
}

/// One change to make to the model.
enum Change {
    /// The entity's body (and props) replaced.
    Body(Handle, Mesh, Props),
    /// Only the entity's props replaced.
    Props(Handle, Props),
    /// A new entity: a copy of `from` with this body and these props, inferred on this basis.
    New(Handle, Handle, Mesh, Props, String),
}

/// What the follow did, for the echo and the tests.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Followed {
    pub boxes: usize,
    pub split: usize,
    pub relaid: usize,
    pub joined: usize,
    /// Devices with no box whose raceway followed them.
    pub devices: usize,
}

/// After a command: each box whose device the command moved follows it (module doc).
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    let d = st.doc.clone();
    let (added, modified, _) = before.model.changes(&d.model);
    let upf = upf_of(&d);
    let tol = upf / 12.0 / 64.0;
    let mut moved: HashMap<Handle, Motion> = HashMap::new();
    // What the command made or changed itself (a build or a routing makes boxes where the
    // devices stand, and moves devices with their boxes): left as it is.
    let mut touched: HashSet<Handle> = added.iter().copied().collect();
    for h in modified.iter() {
        touched.insert(*h);
        if moved.len() >= MAX_DEVICES {
            continue;
        }
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        // A device; or a piece of equipment a run lands in (a built element that is no piece and
        // names what connects to it).
        let device = match super::super::wallgen::made_as(b).as_deref() {
            Some("device") => true,
            Some("mep") => !super::is_atom(b) && !super::connects_of(b).is_empty(),
            _ => false,
        };
        if !device {
            continue;
        }
        if let Some(m) = motion(a, b, tol) {
            moved.insert(*h, m);
        }
    }
    if moved.is_empty() {
        return;
    }
    let (changes, done) = plan(before, &d, &moved, &touched, upf, BY_HAND);
    if changes.is_empty() {
        return;
    }
    let Ok(dm) = s.doc_mut() else { return };
    apply(dm, changes);
    if done.split > 0 || done.boxes > 0 || done.devices > 0 {
        s.echo(format!(
            "{} box(es) followed their moved devices{}{}{}",
            done.boxes,
            if done.split > 0 { format!(", {} gang(s) split", done.split) } else { String::new() },
            if done.devices > 0 { format!(", {} device(s) with no box took their raceway along", done.devices) } else { String::new() },
            if done.relaid > 0 { format!(", {} raceway end(s) laid again", done.relaid) } else { String::new() }
        ));
    }
}

/// Outside a command (a build step that moved devices it did not make, Q6806): the boxes, rings
/// and raceway ends of the devices in `moved` follow them, each device's box moved by its
/// motion, as after a command; `before` is the drawing before the devices moved. What it did.
pub(crate) fn follow_moved(before: &Drawing, d: &mut Drawing, moved: &HashMap<Handle, Motion>, why: Why) -> Followed {
    follow_moved_except(before, d, moved, &HashSet::new(), why)
}

/// [`follow_moved`], leaving the elements in `touched` as they are (a box a person moved
/// themselves, put back by its override).
pub(crate) fn follow_moved_except(
    before: &Drawing,
    d: &mut Drawing,
    moved: &HashMap<Handle, Motion>,
    touched: &HashSet<Handle>,
    why: Why,
) -> Followed {
    if moved.is_empty() {
        return Followed::default();
    }
    let upf = upf_of(d);
    let (changes, done) = plan(before, d, moved, touched, upf, why);
    apply(d, changes);
    done
}

pub(crate) fn upf_of(d: &Drawing) -> f64 {
    d.building_spec
        .as_deref()
        .and_then(|j| cadaddy_walk3d::BuildingSpec::from_json(j).ok())
        .map(|sp| sp.units_per_foot)
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(12.0)
}

fn apply(d: &mut Drawing, changes: Vec<Change>) {
    for c in changes {
        match c {
            Change::Body(h, m, ps) => {
                let _ = d.modify_entity(h, |e| {
                    e.kind = EntityKind::Mesh(m);
                    let x = props::write(&e.common.xdata, &ps);
                    e.common.xdata = x.into();
                });
            }
            Change::Props(h, ps) => {
                let _ = d.modify_entity(h, |e| {
                    let x = props::write(&e.common.xdata, &ps);
                    e.common.xdata = x.into();
                });
            }
            Change::New(h, from, m, ps, basis) => {
                let Some(src) = d.model.get(from).map(|e| (**e).clone()) else { continue };
                if d.model.get(h).is_some() {
                    continue;
                }
                let mut e = src;
                e.handle = h;
                e.kind = EntityKind::Mesh(m);
                let x = props::write(&e.common.xdata, &ps);
                e.common.xdata = inferred(x, h, &basis).into();
                d.model.push(e);
                d.handseed = d.handseed.max(h.0.saturating_add(1));
            }
        }
    }
}

/// The box rule for `k` devices of kind family `bk`, on cable or raceway.
fn rule_box(bk: &str, k: usize, on_cable: bool) -> Option<&'static super::BoxRule> {
    let rl = rules();
    if k > 1 { rl.gang_box(k, on_cable) } else { rl.box_for(bk, on_cable).map(|x| x.0) }
}

/// The box family of a device (its kind's).
fn family(e: &Entity) -> &'static str {
    let ps = props::read(&e.common.xdata);
    super::build::box_kind(&text(&ps, key::KIND), &e.common.layer).unwrap_or("device")
}

/// Props of a box made for `k` devices from rule `br` (its size, item, cubic inches).
fn sized(ps: &mut Props, br: &super::BoxRule, k: usize, members: &[Handle], main: Handle, why: &str) {
    let src = super::rule_source(&format!("{} — {RULE}", br.source));
    ps.set("item", Prop::new(br.item.clone(), src.clone()));
    ps.set("type", Prop::new(br.size.clone(), src.clone()));
    ps.set("size", Prop::new(br.size.clone(), src.clone()));
    ps.set("cubic_in", Prop::new(format!("{}", br.cubic_in), src.clone()));
    ps.set("depth_in", Prop::new(format!("{}", br.depth_in), src.clone()));
    ps.set("material", Prop::new(br.material.clone(), src.clone()));
    ps.set(key::BOX_OF, Prop::new(main.hex(), Source::computed()));
    if k > 1 {
        ps.set("gang", Prop::new(k.to_string(), super::rule_source(why)));
        ps.set("devices", Prop::new(hexes(members), Source::computed()));
    } else {
        ps.remove("gang");
        ps.remove("devices");
    }
    ps.remove("box_fill");
}

/// The location note: where the router made it, where it is now, why.
fn moved_note(ps: &mut Props, from: Vec3, to: Vec3, upf: f64, why: &str) {
    let ft = |p: Vec3| format!("{:.2}, {:.2}, {:.2}", p.x / upf, p.y / upf, p.z / upf);
    if ps.get("design:location").is_none() {
        ps.set("design:location", Prop::new(ft(from), Source::computed()));
    }
    ps.set("location", Prop::new(ft(to), super::rule_source(&format!("{why}: {RULE}"))));
}

/// The changes for every box of the moved devices.
fn plan(before: &Drawing, d: &Drawing, moved: &HashMap<Handle, Motion>, touched: &HashSet<Handle>, upf: f64, words: Why) -> (Vec<Change>, Followed) {
    let mut out = Vec::new();
    let mut done = Followed::default();
    let eps = upf / 12.0 / 32.0;
    // Each moved device's box (its `box`, as the atoms build sets it); the ones with none.
    let mut boxes: BTreeSet<Handle> = BTreeSet::new();
    let mut unboxed: BTreeSet<Handle> = BTreeSet::new();
    for h in moved.keys() {
        let named = d.model.get(*h).and_then(|e| Handle::parse_hex(text(&props::read(&e.common.xdata), "box").trim()));
        match named.filter(|b| d.model.get(*b).is_some()) {
            Some(b) => {
                boxes.insert(b);
            }
            None => {
                unboxed.insert(*h);
            }
        }
    }
    let mut seen_pieces: HashSet<Handle> = HashSet::new();
    let mut wire_index: Option<HashMap<String, Vec<Handle>>> = None;
    let mut next = d.handseed.max(1);
    for bh in boxes.into_iter().take(MAX_BOXES) {
        // A box the command moved too: as the command left it.
        if touched.contains(&bh) {
            continue;
        }
        let Some(be) = d.model.get(bh) else { continue };
        let Some(bm) = mesh_of(be) else { continue };
        let Some(bf) = frame(bm) else { continue };
        let bps = props::read(&be.common.xdata);
        let mut members = held(&bps);
        if members.is_empty() {
            continue;
        }
        members.retain(|m| d.model.get(*m).is_some());
        let main = Handle::parse_hex(text(&bps, key::BOX_OF).trim()).filter(|h| members.contains(h)).or_else(|| members.first().copied());
        let Some(main) = main else { continue };
        let mo = |h: &Handle| moved.get(h).copied().unwrap_or(Motion::still());
        // Where each device stood before the command.
        let spot = |h: &Handle| before.model.get(*h).and_then(|e| mesh_of(e)).and_then(|m| centroid(&m.vertices)).unwrap_or(bf.c);
        // Groups: devices whose moves agree within the box's width at both their spots.
        let width = (bf.half[0] * 2.0).max(upf / 12.0);
        let n = members.len();
        let mut parent: Vec<usize> = (0..n).collect();
        for i in 0..n {
            for j in i + 1..n {
                let (Some(a), Some(b)) = (members.get(i), members.get(j)) else { continue };
                let (ma, mb) = (mo(a), mo(b));
                if ma.apart_at(&mb, spot(a)) <= width && ma.apart_at(&mb, spot(b)) <= width {
                    let (ri, rj) = (root(&parent, i), root(&parent, j));
                    if let Some(p) = parent.get_mut(rj) {
                        *p = ri;
                    }
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<Handle>> = BTreeMap::new();
        for (i, m) in members.iter().enumerate() {
            groups.entry(root(&parent, i)).or_default().push(*m);
        }
        let mut groups: Vec<Vec<Handle>> = groups.into_values().collect();
        // The group that keeps the box (and the raceway in it): one that stayed where it was,
        // else the one with the box's main device.
        let stayed = |g: &Vec<Handle>| g.iter().all(|h| mo(h).is_still(eps));
        groups.sort_by_key(|g| (!stayed(g), !g.contains(&main)));
        let Some(first) = groups.first() else { continue };
        let keep_main = if first.contains(&main) { main } else { first.first().copied().unwrap_or(main) };
        let keep_mo = mo(&keep_main);
        if groups.len() == 1 && keep_mo.is_still(eps) {
            continue;
        }
        // The family, the cable or raceway it is on, the box the rules give its gangs now.
        let fam = d.model.get(main).map_or("device", |e| family(e));
        let on_cable = rule_box(fam, n, true).is_some_and(|b| b.item == text(&bps, "item"))
            && rule_box(fam, n, false).is_none_or(|b| b.item != text(&bps, "item"));
        let ring_size_one =
            rules().box_choice(fam).map(|c| c.ring_size.trim().to_string()).filter(|r| !r.is_empty()).unwrap_or_else(|| rules().ring.size.clone());
        // What is joined to the box: rings, the fittings in it, the pieces landing in it.
        let near = near_of(d, be, &mut wire_index);
        let reach = upf / 12.0 * 2.0;
        // The group that keeps the box: moved (and sized again when the gang split).
        let k0 = first.len();
        let split = groups.len() > 1;
        let new_rule = if split { rule_box(fam, k0, on_cable) } else { None };
        // A box upsized for fill or a raceway's knockouts keeps its size for the group that keeps
        // its raceway.
        let old_cu = text(&bps, "cubic_in").parse::<f64>().unwrap_or(0.0);
        let base_n = rule_box(fam, n, on_cable).map_or(0.0, |b| b.cubic_in);
        let keep_size = old_cu > base_n + 1e-9;
        let place = |group: &[Handle], gm: &Motion, rule: Option<&super::BoxRule>| -> (Xform, Vec3) {
            // Width ratio and slide along the box to centre it on its group.
            let k = rule.map_or(1.0, |r| (r.dims_in[0].max(0.5) / 12.0 * upf) / (bf.half[0] * 2.0).max(1e-9));
            let c_new = gm.apply(bf.c);
            let along = gm.turn(bf.along);
            let mids: Vec<Vec3> = group.iter().map(|h| mo(h).apply(spot(h))).collect();
            let slide = if split { centroid(&mids).map_or(0.0, |m| Vec2::new(m.x - c_new.x, m.y - c_new.y).dot(along)) } else { 0.0 };
            let at = Vec3 { x: c_new.x + along.x * slide, y: c_new.y + along.y * slide, z: c_new.z };
            (Xform { mo: *gm, c: Vec2::new(c_new.x, c_new.y), along, k, slide }, at)
        };
        let why = if split { words.apart } else { words.moved };
        // The kept box.
        let rule0 = if split && !keep_size { new_rule } else { None };
        let (x0, at0) = place(first, &keep_mo, rule0);
        // The kept box stays as it is (its group stayed, its size kept): its raceway too.
        let x0_still = keep_mo.is_still(eps) && (x0.k - 1.0).abs() < 1e-9 && x0.slide.abs() <= eps;
        let mut ps0 = bps.clone();
        if split {
            match rule0 {
                Some(br) => sized(&mut ps0, br, k0, first, keep_main, RULE),
                None => {
                    ps0.set(key::BOX_OF, Prop::new(keep_main.hex(), Source::computed()));
                    if k0 > 1 {
                        ps0.set("gang", Prop::new(k0.to_string(), super::rule_source(RULE)));
                        ps0.set("devices", Prop::new(hexes(first), Source::computed()));
                    } else {
                        ps0.remove("gang");
                        ps0.remove("devices");
                    }
                }
            }
            let mut cn: Vec<Handle> = handles(&text(&ps0, key::CONNECTS));
            cn.retain(|h| !members.contains(h) || first.contains(h));
            ps0.set(key::CONNECTS, Prop::new(hexes(&cn), Source::computed()));
        }
        moved_note(&mut ps0, bf.c, at0, upf, why);
        out.push(Change::Body(bh, moved_mesh(bm, &x0), ps0));
        done.boxes += 1;
        // Its ring(s); the fittings in it and the pieces landing in it.
        let mut ring0: Option<(Handle, Props, &Mesh)> = None;
        for (h, ps, e) in near.iter().filter(|x| atom_kind(&x.1) == "ring") {
            let Some(m) = mesh_of(e) else { continue };
            if !seen_pieces.insert(*h) || touched.contains(h) {
                continue;
            }
            let mut p = ps.clone();
            if split && k0 != n {
                let size = if k0 > 1 { format!("{k0} gang") } else { ring_size_one.clone() };
                let deep = text(ps, "size").split_once(',').map(|(_, r)| r.to_string()).unwrap_or_default();
                p.set("type", Prop::new(size.clone(), super::rule_source(RULE)));
                p.set(
                    "size",
                    Prop::new(format!("{size}{}", if deep.is_empty() { String::new() } else { format!(",{deep}") }), super::rule_source(RULE)),
                );
            }
            out.push(Change::Body(*h, moved_mesh(m, &x0), p));
            if ring0.is_none() {
                ring0 = Some((*h, ps.clone(), m));
            }
        }
        let cx = Cx { d, touched, upf, eps, reach, relaid: words.relaid };
        let runs_in = follow_pieces(&cx, bh, &bf, &x0, x0_still, &near, &mut seen_pieces, &mut out, &mut done);
        if !split {
            continue;
        }
        done.split += 1;
        // The other groups: a box each, a ring, a run joining it to the kept box.
        let wires: Vec<(Handle, Props, Vec<(Vec3, Vec3)>, f64, u32)> = near
            .iter()
            .filter(|(_, ps, _)| atom_kind(ps) == "wire")
            .filter_map(|(h, ps, e)| {
                let (segs, r, s) = segments(mesh_of(e)?)?;
                Some((*h, ps.clone(), segs, r, s))
            })
            .collect();
        let top_of_drop = runs_in.iter().flat_map(|x| x.2.iter()).map(|(a, b)| a.z.max(b.z)).fold(f64::NEG_INFINITY, f64::max);
        for g in groups.iter().skip(1) {
            let Some(gmain) = g.first().copied() else { continue };
            let gmo = mo(&gmain);
            let rule = rule_box(fam, g.len(), on_cable);
            let (xg, at) = place(g, &gmo, rule);
            let nb = Handle(next);
            next += 1;
            let mut ps = bps.clone();
            match rule {
                Some(br) => sized(&mut ps, br, g.len(), g, gmain, RULE),
                None => {
                    ps.set(key::BOX_OF, Prop::new(gmain.hex(), Source::computed()));
                    ps.remove("gang");
                    ps.remove("devices");
                }
            }
            ps.set("split_from", Prop::new(bh.hex(), super::rule_source(RULE)).with_note("the gang box its devices were moved out of"));
            moved_note(&mut ps, bf.c, at, upf, why);
            let mut cn: Vec<Handle> = g.clone();
            // Its ring.
            if let Some((rh, rps, rm)) = &ring0 {
                let nr = Handle(next);
                next += 1;
                let mut p = rps.clone();
                let size = if g.len() > 1 { format!("{} gang", g.len()) } else { ring_size_one.clone() };
                let deep = text(rps, "size").split_once(',').map(|(_, r)| r.to_string()).unwrap_or_default();
                p.set("type", Prop::new(size.clone(), super::rule_source(RULE)));
                p.set(
                    "size",
                    Prop::new(format!("{size}{}", if deep.is_empty() { String::new() } else { format!(",{deep}") }), super::rule_source(RULE)),
                );
                p.set(key::CONNECTS, Prop::new(nb.hex(), Source::computed()));
                out.push(Change::New(nr, *rh, moved_mesh(rm, &xg), p, format!("{why}: {RULE}")));
                cn.push(nr);
            }
            // The box body: the original's moved by the group's motion, sized and centred.
            let body = moved_mesh(bm, &xg);
            // The joining run: from the kept box's top up to the drop's top (else the box's top
            // plus a foot), across square, down into the new box; its wires with it.
            if let Some((rh, rps, _, r, sides)) = runs_in.first() {
                let from = Vec3 { x: at0.x, y: at0.y, z: at0.z + bf.half[2] };
                let to = Vec3 { x: at.x, y: at.y, z: at.z + bf.half[2] };
                let up = if top_of_drop.is_finite() && top_of_drop > from.z { top_of_drop } else { from.z.max(to.z) + upf };
                let mut path = vec![(from, Vec3 { z: up, ..from })];
                path.extend(square_leg(Vec3 { z: up, ..from }, Vec3 { z: up, ..to }, eps));
                path.push((Vec3 { z: up, ..to }, to));
                path.retain(|(a, b)| (*b - *a).len() > eps);
                let len = path_len(&path);
                let nj = Handle(next);
                next += 1;
                let mut p = rps.clone();
                restate_ends(&mut p, &path, upf);
                p.set(
                    "length_ft",
                    Prop::new(format!("{:.4}", len / upf).trim_end_matches('0').trim_end_matches('.').to_string(), Source::computed())
                        .with_unit("ft"),
                );
                p.set(key::CONNECTS, Prop::new(hexes(&[bh, nb]), Source::computed()));
                p.remove("relaid");
                out.push(Change::New(nj, *rh, tubes(&path, *r, *sides), p, format!("joins the box split off its gang to the box it left: {RULE}")));
                cn.push(nj);
                done.joined += 1;
                for (wh, wps, _, wr, ws) in wires.iter().take(16) {
                    let nw = Handle(next);
                    next += 1;
                    let mut p = wps.clone();
                    p.set(
                        "length_ft",
                        Prop::new(format!("{:.4}", len / upf).trim_end_matches('0').trim_end_matches('.').to_string(), Source::computed())
                            .with_unit("ft"),
                    );
                    p.set(key::CONNECTS, Prop::new(hexes(&[bh, nb]), Source::computed()));
                    p.remove("relaid");
                    out.push(Change::New(nw, *wh, tubes(&path, *wr, *ws), p, format!("in the run joining the split box: {RULE}")));
                }
            }
            ps.set(key::CONNECTS, Prop::new(hexes(&cn), Source::computed()));
            out.push(Change::New(nb, bh, body, ps, format!("{why}: {RULE}")));
            // The devices of the group: in their box now.
            for dv in g {
                let Some(de) = d.model.get(*dv) else { continue };
                let mut p = props::read(&de.common.xdata);
                p.set("box", Prop::new(nb.hex(), Source::computed()).with_note("the box it is set in"));
                out.push(Change::Props(*dv, p));
            }
        }
    }
    // A moved device or piece of equipment with no box whose raceway lands in it (fed in its own
    // compartment, a device a run ends in): the pieces follow it the same.
    for dh in unboxed.iter().take(MAX_DEVICES) {
        let (Some(was), Some(now), Some(m)) = (before.model.get(*dh), d.model.get(*dh), moved.get(dh)) else { continue };
        let Some(bf) = mesh_of(was).and_then(frame) else { continue };
        if super::connects_of(now).is_empty() {
            continue;
        }
        let near = near_of(d, now, &mut wire_index);
        if near.is_empty() {
            continue;
        }
        let cx = Cx { d, touched, upf, eps, reach: upf / 12.0 * 2.0, relaid: words.relaid };
        let before_n = out.len();
        let _ = follow_pieces(&cx, *dh, &bf, &Xform::rigid(*m), false, &near, &mut seen_pieces, &mut out, &mut done);
        done.devices += usize::from(out.len() > before_n);
    }
    (out, done)
}

/// What a follow needs of the model.
struct Cx<'a> {
    d: &'a Drawing,
    touched: &'a HashSet<Handle>,
    upf: f64,
    eps: f64,
    reach: f64,
    /// The note on a raceway end laid again.
    relaid: &'static str,
}

/// A piece landing in a holder: its handle, props, path, radius and sides.
type RunIn = (Handle, Props, Vec<(Vec3, Vec3)>, f64, u32);

/// The fittings in holder `bh` (a box, or a device with no box: frame `bf`, going as `x0` takes
/// it) and the pieces landing in it (`near`): with it, their ends laid again to it. The pieces
/// that land in it (not the wires), as they are now.
#[allow(clippy::too_many_arguments)]
fn follow_pieces<'a>(
    cx: &Cx<'a>,
    bh: Handle,
    bf: &Frame,
    x0: &Xform,
    x0_still: bool,
    near: &[(Handle, Props, &'a Entity)],
    seen_pieces: &mut HashSet<Handle>,
    out: &mut Vec<Change>,
    done: &mut Followed,
) -> Vec<RunIn> {
    let (d, touched, upf, eps, reach) = (cx.d, cx.touched, cx.upf, cx.eps, cx.reach);
    let mut runs_in: Vec<RunIn> = Vec::new();
    // The connectors on this box (a piece lands in it at one of them).
    let box_conns: HashMap<Handle, Vec3> = near
        .iter()
        .filter(|(_, ps, _)| atom_kind(ps) == "connector" && handles(&text(ps, key::CONNECTS)).contains(&bh))
        .filter_map(|(h, _, e)| Some((*h, centroid(&mesh_of(e)?.vertices)?)))
        .collect();
    for (h, ps, e) in near {
        if !seen_pieces.insert(*h) || touched.contains(h) {
            continue;
        }
        let Some(m) = mesh_of(e) else { continue };
        let k = atom_kind(ps);
        match k.as_str() {
            "ring" => {}
            "conduit" | "cable" | "wire" => {
                let Some((segs, r, sides)) = segments(m) else { continue };
                // Where it lands in this box: its connectors on it. Both ends on it (a loop
                // between its devices): it goes as the box does.
                let links = handles(&text(ps, key::CONNECTS));
                let mine: Vec<Vec3> = links.iter().filter_map(|c| box_conns.get(c)).copied().collect();
                // Both its ends in this box and none on another box's connector: a loop too.
                let geo_in =
                    segs.first().map(|s| s.0).into_iter().chain(segs.last().map(|s| s.1)).filter(|p| outside(bf, *p, reach) <= 0.0).count() >= 2;
                let on_other_box = || {
                    links.iter().filter(|c| !box_conns.contains_key(c)).filter_map(|c| d.model.get(*c)).any(|c| {
                        let cp = props::read(&c.common.xdata);
                        atom_kind(&cp) == "connector"
                            && handles(&text(&cp, key::CONNECTS))
                                .iter()
                                .any(|x| *x != bh && d.model.get(*x).is_some_and(|b| atom_kind(&props::read(&b.common.xdata)) == "box"))
                    })
                };
                // A piece joined to another by a coupling (a short stub between the box and the
                // run's next stick) is laid again at its end, never moved whole.
                let coupled = || links.iter().filter_map(|c| d.model.get(*c)).any(|c| atom_kind(&props::read(&c.common.xdata)) == "coupling");
                let ends_in = if mine.len() < 2 && geo_in && !coupled() && !on_other_box() { 2 } else { mine.len() };
                if x0_still {
                    if k != "wire" {
                        runs_in.push((*h, ps.clone(), segs, r, sides));
                    }
                    continue;
                }
                if ends_in >= 2 {
                    let segs2: Vec<(Vec3, Vec3)> = segs.iter().map(|(a, b)| (x0.at(*a), x0.at(*b))).collect();
                    let mut p = ps.clone();
                    restate_ends(&mut p, &segs2, upf);
                    out.push(Change::Body(*h, tubes(&segs2, r, sides), p));
                    // Its fittings with it (a coupling to another piece stays with that one),
                    // and the connectors at its ends in the box (their locknuts too).
                    for f in fittings(d, e) {
                        if atom_kind(&f.1) != "coupling" && seen_pieces.insert(f.0) && !touched.contains(&f.0) {
                            out.push(Change::Body(f.0, moved_mesh(f.2, x0), f.1));
                        }
                    }
                    for c in &links {
                        let Some(ce) = d.model.get(*c) else { continue };
                        let cp = props::read(&ce.common.xdata);
                        let Some(cm) = mesh_of(ce) else { continue };
                        if atom_kind(&cp) != "connector" || centroid(&cm.vertices).is_none_or(|p| outside(bf, p, reach) > 0.0) {
                            continue;
                        }
                        let nuts: Vec<Handle> = handles(&text(&cp, key::CONNECTS));
                        if seen_pieces.insert(*c) && !touched.contains(c) {
                            out.push(Change::Body(*c, moved_mesh(cm, x0), cp));
                        }
                        for n in nuts {
                            let Some(ne) = d.model.get(n) else { continue };
                            let np = props::read(&ne.common.xdata);
                            if !matches!(atom_kind(&np).as_str(), "locknut" | "bushing") {
                                continue;
                            }
                            if let Some(nm) = mesh_of(ne)
                                && seen_pieces.insert(n)
                                && !touched.contains(&n)
                            {
                                out.push(Change::Body(n, moved_mesh(nm, x0), np));
                            }
                        }
                    }
                    continue;
                }
                let Some(rl) = relay(&segs, bf, x0, reach, eps, mine.first().copied()) else { continue };
                let mut p = ps.clone();
                restate_ends(&mut p, &rl.segs, upf);
                if let Some(l) = p.get("length_ft").map(Prop::text).and_then(|t| t.parse::<f64>().ok()) {
                    let ft = (l + rl.added / upf).max(0.0);
                    p.set(
                        "length_ft",
                        Prop::new(format!("{ft:.4}").trim_end_matches('0').trim_end_matches('.').to_string(), Source::computed()).with_unit("ft"),
                    );
                }
                p.set("relaid", Prop::new(format!("{} ({:.1} in added)", cx.relaid, rl.added / upf * 12.0), super::rule_source(RULE)));
                out.push(Change::Body(*h, tubes(&rl.segs, r, sides), p));
                done.relaid += 1;
                // The fittings on the drop go with it (in plan; their heights kept); a coupling
                // at its top joins the next piece, where it stays.
                if let Some(col) = rl.column {
                    let top_z = col.1.z;
                    for f in fittings(d, e) {
                        let Some(c) = centroid(&f.2.vertices) else { continue };
                        let joint = atom_kind(&f.1) == "coupling" && (c.z - top_z).abs() <= r * 3.0 + upf / 12.0;
                        if on_column(c, col, r * 3.0 + upf / 12.0)
                            && !joint
                            && outside(bf, c, reach) > 0.0
                            && seen_pieces.insert(f.0)
                            && !touched.contains(&f.0)
                        {
                            out.push(Change::Body(f.0, moved_mesh_plan(f.2, x0), f.1));
                        }
                    }
                }
                if k != "wire" {
                    runs_in.push((*h, ps.clone(), rl.segs, r, sides));
                }
            }
            // What is in the box: with it.
            _ => {
                if !x0_still && centroid(&m.vertices).is_some_and(|c| outside(bf, c, reach) <= 0.0) {
                    out.push(Change::Body(*h, moved_mesh(m, x0), ps.clone()));
                }
            }
        }
    }
    runs_in
}

/// What is joined to holder `be` (a box or a device): its rings and fittings, the pieces landing
/// in it through its connectors, and their conductors.
fn near_of<'a>(d: &'a Drawing, be: &Entity, wire_index: &mut Option<HashMap<String, Vec<Handle>>>) -> Vec<(Handle, Props, &'a Entity)> {
    let bh = be.handle;
    let mut list = Vec::new();
    let mut frontier: Vec<Handle> = super::connects_of(be);
    let mut seen: HashSet<Handle> = HashSet::from([bh]);
    let mut depth = 0;
    while !frontier.is_empty() && depth < 2 && list.len() < MAX_PIECES {
        let mut next_f = Vec::new();
        for h in frontier {
            if !seen.insert(h) || list.len() >= MAX_PIECES {
                continue;
            }
            let Some(e) = d.model.get(h) else { continue };
            if !super::is_atom(e) {
                continue;
            }
            let ps = props::read(&e.common.xdata);
            let k = atom_kind(&ps);
            // The pieces' own fittings are reached from the pieces below.
            if depth == 0 || matches!(k.as_str(), "locknut" | "bushing" | "conduit" | "cable" | "wire") {
                if depth == 0 && k == "connector" {
                    next_f.extend(super::connects_of(e));
                }
                list.push((h, ps, e.as_ref()));
            }
        }
        frontier = next_f;
        depth += 1;
    }
    // The conductors: they name the connectors they land on (not the other way round),
    // found by their run among the model's wires (one look over the model per command).
    let connectors: HashSet<Handle> = list.iter().filter(|x| atom_kind(&x.1) == "connector").map(|x| x.0).collect();
    let runs: BTreeSet<String> = list.iter().filter_map(|x| run_of(x.2)).collect();
    if !connectors.is_empty() && !runs.is_empty() {
        let ix = wire_index.get_or_insert_with(|| wires_by_run(d));
        for r in &runs {
            for h in ix.get(r).into_iter().flatten() {
                if list.len() >= MAX_PIECES || list.iter().any(|x| x.0 == *h) {
                    continue;
                }
                let Some(e) = d.model.get(*h) else { continue };
                let ps = props::read(&e.common.xdata);
                if handles(&text(&ps, key::CONNECTS)).iter().any(|c| connectors.contains(c)) {
                    list.push((*h, ps, e.as_ref()));
                }
            }
        }
    }
    list
}

/// The run a piece was cut from (its build id before `/`).
fn run_of(e: &Entity) -> Option<String> {
    super::super::bimlook::made_tag(e, key::MEPID).and_then(|id| id.rsplit_once('/')).map(|(r, _)| r.to_string()).filter(|r| !r.is_empty())
}

/// The model's conductors by the run they were cut with.
fn wires_by_run(d: &Drawing) -> HashMap<String, Vec<Handle>> {
    let mut out: HashMap<String, Vec<Handle>> = HashMap::new();
    for e in d.model.iter() {
        if super::super::bimlook::made_tag(e, "part") != Some("atom:wire") {
            continue;
        }
        if let Some(r) = run_of(e) {
            out.entry(r).or_default().push(e.handle);
        }
    }
    out
}

/// The group of `i` (union-find, at most `p.len()` steps).
fn root(p: &[usize], mut i: usize) -> usize {
    for _ in 0..p.len() {
        match p.get(i) {
            Some(&q) if q != i => i = q,
            _ => break,
        }
    }
    i
}

/// A piece's other fittings (bends, offsets, straps, couplings: what its `connects` names that
/// is not a connector at an end), with their props and bodies.
fn fittings<'a>(d: &'a Drawing, e: &Entity) -> Vec<(Handle, Props, &'a Mesh)> {
    super::connects_of(e)
        .into_iter()
        .filter_map(|h| {
            let f = d.model.get(h)?;
            let ps = props::read(&f.common.xdata);
            let k = atom_kind(&ps);
            if !matches!(k.as_str(), "bend" | "offset" | "strap" | "coupling" | "elbow") {
                return None;
            }
            Some((h, ps, mesh_of(f)?))
        })
        .collect()
}

/// A conduit's `start` and `end` as its path now runs.
pub(crate) fn restate_ends(ps: &mut Props, segs: &[(Vec3, Vec3)], _upf: f64) {
    if ps.get("start").is_none() {
        return;
    }
    let (Some(a), Some(b)) = (segs.first().map(|s| s.0), segs.last().map(|s| s.1)) else { return };
    let f = |p: Vec3| format!("{:.4},{:.4},{:.4}", p.x, p.y, p.z);
    ps.set("start", Prop::new(f(a), Source::computed()));
    ps.set("end", Prop::new(f(b), Source::computed()));
}

/// Build tags `x` of a piece made here (handle `h`): its own build id (the source's with its
/// handle: the count index keys pieces by it) and its provenance, inferred on `basis`.
pub(crate) fn inferred(mut x: Vec<cadaddy_doc::RawTag>, h: Handle, basis: &str) -> Vec<cadaddy_doc::RawTag> {
    use super::super::provenance::{BASIS_TAG, STATUS_TAG};
    let app = super::super::wallgen::APP;
    let Some(at) = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(app)) else { return x };
    let end = x.iter().skip(at + 1).position(|t| t.code == 1001).map_or(x.len(), |k| at + 1 + k);
    let (status, base) = (format!("{STATUS_TAG}:"), format!("{BASIS_TAG}:"));
    let mut block: Vec<cadaddy_doc::RawTag> = x
        .drain(at + 1..end)
        .filter(|t| !(t.code == 1000 && (t.value.starts_with(&status) || t.value.starts_with(&base))))
        .map(|mut t| {
            if t.code == 1000 && t.value.starts_with("mepid:") {
                t.value = format!("{}+{}", t.value, h.hex()).chars().take(250).collect();
            }
            t
        })
        .collect();
    block.extend(super::super::provenance::tags(cadaddy_walk3d::Made::Inferred, basis));
    let tail = x.split_off(at + 1);
    x.extend(block);
    x.extend(tail);
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_mesh(c: Vec3, w: f64, t: f64, h: f64) -> Mesh {
        let mut m = super::super::super::wallgen::empty_mesh();
        super::super::super::wallgen::add_box(&mut m, Vec2::new(c.x - w / 2.0, c.y), Vec2::new(c.x + w / 2.0, c.y), t, c.z - h / 2.0, c.z + h / 2.0);
        m
    }

    #[test]
    fn a_turn_and_a_shift_are_found_from_the_body() {
        let a = block_mesh(Vec3 { x: 10.0, y: 5.0, z: 48.0 }, 4.0, 2.0, 4.0);
        let mo = Motion { pivot: Vec3 { x: 10.0, y: 5.0, z: 48.0 }, cos: 0.0, sin: -1.0, shift: Vec3 { x: 30.0, y: 7.0, z: 0.0 } };
        let mut b = a.clone();
        b.vertices.iter_mut().for_each(|v| *v = mo.apply(*v));
        let ea = Entity { handle: Handle(1), common: Default::default(), kind: EntityKind::Mesh(a) };
        let eb = Entity { handle: Handle(1), common: Default::default(), kind: EntityKind::Mesh(b) };
        let got = motion(&ea, &eb, 1e-6).expect("moved");
        assert!((got.sin + 1.0).abs() < 1e-9 && got.cos.abs() < 1e-9, "{got:?}");
        let p = Vec3 { x: 12.0, y: 6.0, z: 50.0 };
        assert!((got.apply(p) - mo.apply(p)).len() < 1e-9);
        assert!(motion(&ea, &ea, 1e-6).is_none(), "still: no motion");
    }

    #[test]
    fn a_drop_moves_with_its_box_and_a_square_leg_joins_its_top() {
        let f = frame(&block_mesh(Vec3 { x: 0.0, y: 0.0, z: 48.0 }, 4.0, 2.0, 4.0)).expect("frame");
        // Down the wall from 108" into the box's top (50"), from a travel along -x.
        let segs = vec![
            (Vec3 { x: -60.0, y: 0.0, z: 108.0 }, Vec3 { x: 0.0, y: 0.0, z: 108.0 }),
            (Vec3 { x: 0.0, y: 0.0, z: 108.0 }, Vec3 { x: 0.0, y: 0.0, z: 50.0 }),
        ];
        let mo = Motion { pivot: Vec3 { x: 0.0, y: 0.0, z: 48.0 }, cos: 1.0, sin: 0.0, shift: Vec3 { x: 48.0, y: 0.0, z: 0.0 } };
        let r = relay(&segs, &f, &Xform::rigid(mo), 2.0, 0.01, None).expect("relaid");
        assert!((r.added - 48.0).abs() < 1e-9, "{}", r.added);
        let last = r.segs.last().expect("seg");
        assert!((last.1 - Vec3 { x: 48.0, y: 0.0, z: 50.0 }).len() < 1e-9, "{last:?}");
        assert!((last.0 - Vec3 { x: 48.0, y: 0.0, z: 108.0 }).len() < 1e-9, "the drop's top at its height: {last:?}");
        // The path stays joined end to end.
        for w in r.segs.windows(2) {
            if let [p, q] = w {
                assert!((p.1 - q.0).len() < 1e-9, "{:?}", r.segs);
            }
        }
    }

    #[test]
    fn a_tube_body_reads_back_as_its_segments() {
        let segs = vec![
            (Vec3 { x: 0.0, y: 0.0, z: 0.0 }, Vec3 { x: 10.0, y: 0.0, z: 0.0 }),
            (Vec3 { x: 10.0, y: 0.0, z: 0.0 }, Vec3 { x: 10.0, y: 0.0, z: 30.0 }),
        ];
        for sides in [3, 6, 8] {
            let m = tubes(&segs, 0.4, sides);
            let (got, r, s) = segments(&m).expect("tubes");
            assert_eq!((got.len(), s), (2, sides));
            assert!((r - 0.4).abs() < 1e-9);
            assert!(got.iter().zip(&segs).all(|(g, e)| (g.0 - e.0).len() < 1e-9 && (g.1 - e.1).len() < 1e-9));
        }
    }
}
