//! A wall device on the finished wall (Q6962, trade practice `E-WALL-DEVICE-FINISH`).
//!
//! The build seats a wall device with its front flush with its wall's built face, and the trades
//! then lay the wall's layers on that face: the board, and over it the finishes (paint coats,
//! tile, a panel finish, plaster, siding). Left there, every finish film covers the device: a
//! realistic view hides it and a tap on it lands on the paint. In the field the box is set flush
//! with the board, the wall is finished, and the device and its plate go on last, the plate on the
//! finished surface. So once the trades have laid the pieces (`bim.atoms.build`, `model.build`):
//!
//! - **The device's face is proud of the outermost finish** laid on its face where it stands, by
//!   the plate's depth. One found behind that is brought forward along its face's direction (no
//!   other move), where it was built kept beside it (`design:location`) with the rule. One found
//!   deeper than the rule's reach is left where it is and reported for review: it is not on that
//!   face.
//! - **Its box's front is flush with the board** (or sheathing) of that face. A box standing off
//!   the board's face by more than the rule's tolerance is moved onto it, its ring and what lands
//!   in it with it (the box follow of Q6725, every device of a gang box the same way); a box
//!   already there stays where it is when its device comes forward.
//!
//! What covers a face is read from the pieces the trades laid on the device's own wall, on its
//! side of the wall, across the device's width and height: a device where no finish was laid
//! (an unpainted face, a span another wall covers) is not moved. The numbers are rule data
//! (`tradepractice.json`); nothing here is a job's value. Nothing here panics; every scan is
//! capped.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, HashMap, HashSet};

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::BuildingSpec;
use serde::Deserialize;
use serde_json::{Value, json};

use super::mepatoms::follow::{self, Motion, Why};
use super::propfill::WithNote;

/// The trade practice this follows (rules data: `tradepractice.json`).
pub(crate) const RULE_ID: &str = "E-WALL-DEVICE-FINISH";
/// The rule every change here cites.
pub(crate) const RULE: &str = "a wall device's box is flush with the board of the face it serves and its plate is on the finished surface: its face proud of the outermost finish laid on that face by the plate's depth, never covered by it (Q6962, trade practice E-WALL-DEVICE-FINISH)";
/// Most elements looked at, devices set, pieces of one wall read.
const MAX_ELEMENTS: usize = 4_000_000;
const MAX_DEVICES: usize = 200_000;
const MAX_PIECES: usize = 4_000;
/// Most boxes (8 corners each) of one mesh read.
const MAX_BOXES: usize = 4_096;
/// A change smaller than this (inches) is none.
const SLACK_IN: f64 = 1.0 / 64.0;
/// How far round a device (inches, along its wall and up) a layer must reach to cover it: the
/// device's own extent less this, so a sheet's edge at the device's edge does not count.
const EDGE_IN: f64 = 1.0 / 32.0;

/// The notes on the boxes and raceway ends that moved onto the board.
const ONTO_BOARD: Why = Why {
    moved: "set with its front flush with the board of its device's wall face",
    apart: "the devices it held were set with their box on the board of their wall face",
    relaid: "its end laid again to its box: the box was set flush with the board of its wall face",
};

/// The numbers of [`RULE_ID`].
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default)]
pub(crate) struct Rule {
    /// The plate's depth off the finished surface, inches.
    pub plate_in: f64,
    /// The farthest a device found behind the finished face is brought forward, inches.
    pub reach_in: f64,
    /// How far a box's front may stand off the board's face and be left, inches.
    pub box_tol_in: f64,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { plate_in: 0.125, reach_in: 3.0, box_tol_in: 0.125 }
    }
}

impl Rule {
    /// The rule as its data has it (a number out of range: the default's).
    pub(crate) fn load() -> Self {
        let r: Rule = serde_json::from_value(super::provenance::rule_data(RULE_ID)).unwrap_or_default();
        let d = Rule::default();
        let ok = |v: f64, hi: f64| v.is_finite() && v >= 0.0 && v <= hi;
        Rule {
            plate_in: if ok(r.plate_in, 2.0) { r.plate_in } else { d.plate_in },
            reach_in: if ok(r.reach_in, 24.0) && r.reach_in > 0.0 { r.reach_in } else { d.reach_in },
            box_tol_in: if ok(r.box_tol_in, 2.0) { r.box_tol_in } else { d.box_tol_in },
        }
    }
}

/// What a wall piece is to a device in front of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cover {
    /// The board or sheathing: the box's front is flush with it.
    Board,
    /// A finish over it: the plate goes on it.
    Finish,
}

/// A trade piece's covering of a wall face, by its trade and kind (none: framing, insulation,
/// tape and the rest, inside the wall or not a layer of its face).
fn cover_of(e: &Entity) -> Option<Cover> {
    if !super::tradeatoms::is_trade_piece(e) {
        return None;
    }
    let kind = super::bimlook::made_tag(e, "part")?.strip_prefix("atom:")?.trim();
    let trade = super::bimlook::made_tag(e, "trade").unwrap_or("");
    match kind {
        "sheet" | "sheathing" => Some(Cover::Board),
        "paint" | "tile" | "plaster" | "siding" | "brick" | "cladding" => Some(Cover::Finish),
        // An interior panel finish (FRP), an exterior panel: not a framing panel.
        "panel" if matches!(trade, "finishes" | "cladding") => Some(Cover::Finish),
        _ => None,
    }
}

fn mesh_of(e: &Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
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

/// A body seen from a device: how far it stands along the face's direction (`lo`..`hi`), along
/// the wall (`a0`..`a1`) and up (`z0`..`z1`), from the device's middle.
#[derive(Clone, Copy, Debug)]
struct Span {
    lo: f64,
    hi: f64,
    a0: f64,
    a1: f64,
    z0: f64,
    z1: f64,
}

/// A device's frame: its middle, its face's direction and the wall's direction.
#[derive(Clone, Copy, Debug)]
struct Frame {
    c: Vec2,
    out: Vec2,
    along: Vec2,
}

impl Frame {
    fn span(&self, pts: &[Vec3]) -> Option<Span> {
        let mut s =
            Span { lo: f64::INFINITY, hi: f64::NEG_INFINITY, a0: f64::INFINITY, a1: f64::NEG_INFINITY, z0: f64::INFINITY, z1: f64::NEG_INFINITY };
        for v in pts.iter().filter(|v| v.is_finite()) {
            let q = Vec2::new(v.x, v.y) - self.c;
            let (n, a) = (q.dot(self.out), q.dot(self.along));
            s.lo = s.lo.min(n);
            s.hi = s.hi.max(n);
            s.a0 = s.a0.min(a);
            s.a1 = s.a1.max(a);
            s.z0 = s.z0.min(v.z);
            s.z1 = s.z1.max(v.z);
        }
        (s.lo <= s.hi && s.a0 <= s.a1 && s.z0 <= s.z1).then_some(s)
    }

    /// The boxes a mesh is made of (8 corners each: a wall's or a piece's blocks), each seen from
    /// the device; a mesh not made of such boxes is one.
    fn spans(&self, m: &Mesh) -> Vec<Span> {
        let v = &m.vertices;
        if !v.is_empty() && v.len().is_multiple_of(8) {
            v.chunks(8).take(MAX_BOXES).filter_map(|c| self.span(c)).collect()
        } else {
            self.span(v.get(..v.len().min(100_000)).unwrap_or(&[])).into_iter().collect()
        }
    }
}

/// Whether `s` overlaps the device's face at all (along its wall and up).
fn overlaps(s: &Span, dev: &Span, e: f64) -> bool {
    s.a0 < dev.a1 - e && s.a1 > dev.a0 + e && s.z0 < dev.z1 - e && s.z1 > dev.z0 + e
}

/// One wall device to set: where its face stands, the board's and the finish's faces in front of
/// it (along its face's direction from its middle).
#[derive(Clone, Copy, Debug)]
struct Seen {
    device: Handle,
    frame: Frame,
    front: f64,
    board: Option<f64>,
    finish: Option<f64>,
}

/// What a pass did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settled {
    /// Wall devices whose wall has layers laid across them.
    pub checked: usize,
    /// Devices brought forward onto the finished surface, by how far (inches, to 1/16).
    pub moved: usize,
    pub by_move_in: BTreeMap<String, usize>,
    /// Behind the finished face by more than the rule's reach: left, for review.
    pub too_deep: Vec<Handle>,
    /// Boxes set flush with the board, and the raceway ends laid again to them.
    pub boxes_to_board: usize,
    pub relaid: usize,
}

impl Settled {
    pub(crate) fn json(&self) -> Value {
        json!({
            "wallDevices": self.checked,
            "devicesOnFinish": self.moved,
            "byMoveIn": self.by_move_in,
            "tooDeep": self.too_deep.len(),
            "tooDeepDevices": self.too_deep.iter().take(20).map(|h| h.hex()).collect::<Vec<_>>(),
            "boxesToBoard": self.boxes_to_board,
            "racewayEndsRelaid": self.relaid,
            "rule": RULE,
        })
    }
}

fn upf_of(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// The wall devices (of `walls`, when given) and what the trades laid in front of each (module
/// doc).
fn look(d: &Drawing, k: f64, walls: Option<&HashSet<Handle>>) -> Vec<Seen> {
    // The wall devices: a device or light with a host wall and a face.
    let mut devices: Vec<(Handle, Handle, Vec2)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if devices.len() >= MAX_DEVICES {
            break;
        }
        if !matches!(super::wallgen::made_as(e).as_deref(), Some("device" | "light")) || mesh_of(e).is_none() {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        let Some(host) = Handle::parse_hex(text(&ps, key::HOST_WALL).trim()) else { continue };
        if walls.is_some_and(|w| !w.contains(&host)) {
            continue;
        }
        let Some(out) = normal_of(&ps) else { continue };
        devices.push((e.handle, host, out));
    }
    if devices.is_empty() {
        return Vec::new();
    }
    // The layers the trades laid on those walls.
    let mut layers: HashMap<Handle, Vec<(Handle, Cover)>> = devices.iter().map(|x| (x.1, Vec::new())).collect();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        let Some(c) = cover_of(e) else { continue };
        let ps = props::read(&e.common.xdata);
        let Some(host) = Handle::parse_hex(text(&ps, key::HOST).trim()) else { continue };
        if let Some(list) = layers.get_mut(&host).filter(|l| l.len() < MAX_PIECES) {
            list.push((e.handle, c));
        }
    }
    let edge = EDGE_IN * k;
    let mut out = Vec::new();
    for (h, host, dir) in devices {
        let Some(list) = layers.get(&host).filter(|l| !l.is_empty()) else { continue };
        let (Some(dm), Some(wm)) = (d.model.get(h).and_then(|e| mesh_of(e)), d.model.get(host).and_then(|e| mesh_of(e))) else { continue };
        let pts = &dm.vertices;
        let (sx, sy, n) = pts.iter().filter(|v| v.is_finite()).fold((0.0, 0.0, 0usize), |(x, y, n), v| (x + v.x, y + v.y, n + 1));
        if n == 0 {
            continue;
        }
        let c = Vec2::new(sx / n as f64, sy / n as f64);
        let frame = Frame { c, out: dir, along: Vec2::new(-dir.y, dir.x) };
        let Some(dev) = frame.span(pts) else { continue };
        // The wall's middle where the device stands: the layers on its side of it are its face's.
        let wall: Vec<Span> = frame.spans(wm).into_iter().filter(|s| overlaps(s, &dev, edge)).collect();
        if wall.is_empty() {
            continue;
        }
        let mid = (wall.iter().map(|s| s.lo).fold(f64::INFINITY, f64::min) + wall.iter().map(|s| s.hi).fold(f64::NEG_INFINITY, f64::max)) / 2.0;
        let (mut board, mut finish): (Option<f64>, Option<f64>) = (None, None);
        for (ph, cover) in list {
            let Some(m) = d.model.get(*ph).and_then(|e| mesh_of(e)) else { continue };
            for s in frame.spans(m) {
                // On the device's side of the wall, across its face (a film laid with the
                // device's spot cut out of it only meets its edges: it does not cover it).
                if (s.lo + s.hi) / 2.0 <= mid || !overlaps(&s, &dev, edge) {
                    continue;
                }
                let slot = if *cover == Cover::Board { &mut board } else { &mut finish };
                *slot = Some(slot.map_or(s.hi, |v: f64| v.max(s.hi)));
            }
        }
        if board.is_none() && finish.is_none() {
            continue;
        }
        out.push(Seen { device: h, frame, front: dev.hi, board, finish });
    }
    out
}

/// A device brought forward by `by` (drawing units) along its face: its body, its location, and
/// where it was built kept beside it. Whether it moved.
fn bring_forward(d: &mut Drawing, h: Handle, shift: Vec2, by_in: f64, plate_in: f64, upf: f64) -> bool {
    let Some(e) = d.model.get(h) else { return false };
    let mut ps = props::read(&e.common.xdata);
    let src = Source::from_doc(SourceKind::Rule, RULE);
    if let Some(old) = ps.get("location").cloned() {
        if ps.get("design:location").is_none() {
            ps.set("design:location", old.clone());
        }
        let moved = old.text().split(',').map(|t| t.trim().parse::<f64>().ok()).collect::<Option<Vec<f64>>>().and_then(|v| match v.as_slice() {
            [x, y, z] => Some(format!("{:.2}, {:.2}, {:.2}", x + shift.x / upf, y + shift.y / upf, z)),
            _ => None,
        });
        if let Some(t) = moved {
            ps.set("location", Prop { value: json!(t), source: src.clone(), ..old });
        }
    }
    ps.set(
        "face_on_finish",
        Prop::new(format!("{} proud of the finished surface", super::walltypes::frac(plate_in)), src).with_note(&format!(
            "brought forward {} from its wall's built face: its plate on the finish laid over the board, never under it",
            super::walltypes::frac(by_in)
        )),
    );
    let x = props::write(&e.common.xdata, &ps);
    d.modify_entity(h, |e| {
        if let EntityKind::Mesh(m) = &mut e.kind {
            for v in &mut m.vertices {
                v.x += shift.x;
                v.y += shift.y;
            }
        }
        e.common.xdata = x.into();
    })
    .is_ok()
}

/// After the trades laid the walls' pieces: every wall device's face proud of the finish on its
/// face, its box flush with the board (module doc). What it did.
pub(crate) fn settle(d: &mut Drawing, sp: &BuildingSpec) -> Settled {
    settle_on(d, sp, None)
}

/// [`settle`] for the devices hosted in `walls` only (the walls whose pieces were just laid
/// again); none: every wall device.
pub(crate) fn settle_on(d: &mut Drawing, sp: &BuildingSpec, walls: Option<&HashSet<Handle>>) -> Settled {
    let upf = upf_of(sp);
    let k = upf / 12.0;
    let rule = Rule::load();
    let seen = look(d, k, walls);
    let mut done = Settled { checked: seen.len(), ..Settled::default() };
    if seen.is_empty() {
        return done;
    }
    let before = d.clone();
    // Each device's box (its `box`), and every device each box holds.
    let box_of = |d: &Drawing, h: Handle| -> Option<Handle> {
        let e = d.model.get(h)?;
        let b = Handle::parse_hex(text(&props::read(&e.common.xdata), "box").trim())?;
        d.model.get(b).filter(|x| text(&props::read(&x.common.xdata), super::mepatoms::ATOM_KEY) == "box").map(|_| b)
    };
    let mut held: HashMap<Handle, Vec<Handle>> = HashMap::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if !matches!(super::wallgen::made_as(e).as_deref(), Some("device" | "light")) {
            continue;
        }
        let Some(b) = Handle::parse_hex(text(&props::read(&e.common.xdata), "box").trim()) else { continue };
        held.entry(b).or_default().push(e.handle);
    }
    // The devices brought forward; each box's move onto the board (none: it stays).
    let mut forward: Vec<(Handle, Vec2)> = Vec::new();
    let mut box_moves: HashMap<Handle, Option<Vec2>> = HashMap::new();
    for s in &seen {
        let outer = s.board.into_iter().chain(s.finish).fold(f64::NEG_INFINITY, f64::max);
        let need = outer + rule.plate_in * k - s.front;
        if need > rule.reach_in * k + 1e-9 {
            done.too_deep.push(s.device);
        } else if need > SLACK_IN * k {
            let by_in = need / k;
            if bring_forward(d, s.device, s.frame.out * need, by_in, rule.plate_in, upf) {
                done.moved += 1;
                *done.by_move_in.entry(format!("{}", (by_in * 16.0).round() / 16.0)).or_default() += 1;
                forward.push((s.device, s.frame.out * need));
            }
        }
        // Its box onto the board (its front along the device's face).
        let (Some(board), Some(b)) = (s.board, box_of(d, s.device)) else { continue };
        if box_moves.contains_key(&b) {
            continue;
        }
        let Some(bspan) = d.model.get(b).and_then(|e| mesh_of(e)).and_then(|m| s.frame.span(&m.vertices)) else { continue };
        let off = board - bspan.hi;
        let moves = off.abs() > rule.box_tol_in * k && off.abs() <= rule.reach_in * k;
        box_moves.insert(b, moves.then(|| s.frame.out * off));
    }
    // The boxes that move take their rings and raceway ends along, every device of the box the
    // same way (a gang is never split by it).
    let mut moved: HashMap<Handle, Motion> = HashMap::new();
    for (b, shift) in &box_moves {
        let Some(v) = shift else { continue };
        for h in held.get(b).into_iter().flatten() {
            moved.insert(*h, Motion::shift(Vec3::new(v.x, v.y, 0.0)));
        }
    }
    // A device with no box brought forward: its raceway's end follows it.
    for (h, v) in &forward {
        if box_of(d, *h).is_none() {
            moved.insert(*h, Motion::shift(Vec3::new(v.x, v.y, 0.0)));
        }
    }
    let f = follow::follow_moved(&before, d, &moved, ONTO_BOARD);
    done.boxes_to_board = box_moves.values().filter(|v| v.is_some()).count();
    done.relaid = f.relaid;
    // A box that stays while its device comes forward says so (and the box follow after the
    // command, which takes a box along with its moved device, leaves it where it is).
    let src = Source::from_doc(SourceKind::Rule, RULE);
    for (h, _) in &forward {
        let Some(b) = box_of(d, *h) else { continue };
        if box_moves.get(&b).is_some_and(Option::is_some) {
            continue;
        }
        let Some(e) = d.model.get(b) else { continue };
        let mut ps = props::read(&e.common.xdata);
        ps.set("front_at", Prop::new("flush with the board of its wall face", src.clone()).with_note("its device's plate is on the finish over it"));
        let x = props::write(&e.common.xdata, &ps);
        let _ = d.modify_entity(b, |e| e.common.xdata = x.into());
    }
    done
}
