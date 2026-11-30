//! The finished ceiling (Q6806): one height per ceiling, the underside of its last board layer as
//! the trades lay it (stacked under the framing over it, or hung at its height), and everything
//! hung from it at that height.
//!
//! - **The ceiling** takes the underside of its last layer: it is moved there, its `height` the
//!   finished one, the height it was built at kept beside as `design:height`, with the rule. Its
//!   boards' depth is kept on it (`boards_in`) for the rings through it.
//! - **Each device or light hung from it** (its top at the ceiling as it was built, or its
//!   mounting the ceiling) is set with its top flush with the finished face; its height kept
//!   beside as `design:mount_height`. One whose height another element sets (a fan's connection
//!   at its housing over the ceiling: trade practice `E-CEILING-HUNG`) keeps that height.
//! - **A ceiling's own boards** are the parts of the sheets that hang on it: a sheet bought for
//!   one ceiling has its offcuts hung on the next ceilings of its layer, each at its own height.
//! - **Its outlet box follows**: the ring goes up through the boards (as deep as they are), its
//!   face flush with the finished face; the box sits on the boards over it; the raceway's drop is
//!   laid again to it (the box follow of Q6725).
//! - **Edits follow too** (after every command): boards moved by hand (a `3dmove` of a ceiling's
//!   sheets) take the ceiling and what hangs from it along; a ceiling moved by hand takes its
//!   boards (every piece laid on it) and what hangs from it. Their boxes then follow the devices
//!   as after any device move. A ceiling moved by hand keeps the height it was given (Q6852):
//!   the pieces laid on it are laid again at its face, never the ceiling set back on its pieces,
//!   and pieces that were off it before the edit are reported, their offset not carried along.
//!   A ceiling follows its boards only where the command took its finished face (the boards
//!   nothing of it hangs under) away from it (Q6862): a board moved onto the ceiling closes a gap,
//!   and the membrane or channel of the assembly over a suspended ceiling is not its face; those
//!   ceilings stay where they are, and the command line says so.
//!
//! `bim.atoms.build` (and `model.build`'s trade pieces) runs [`settle`] once the boards are laid.
//! The rule is general: nothing here is a job's value. Nothing here panics; every scan is capped.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle};
use cadaddy_walk3d::BuildingSpec;
use serde_json::{Value, json};

use super::mepatoms::follow::{self, Motion, Why};
use super::propfill::WithNote;
use crate::Session;

/// The rule every change here cites.
pub(crate) const RULE: &str = "one finished ceiling per ceiling: the underside of its last board layer as laid; the ceiling, every device and light hung from it (top flush) and their boxes (the ring through the boards, its face flush) take that height and follow it (Q6806)";
/// The trade practice that says which devices hang from a ceiling (rules data: `tradepractice.json`).
pub(crate) const HUNG_RULE: &str = "E-CEILING-HUNG";
/// The property a ceiling keeps its boards' depth in (inches).
pub(crate) const BOARDS_KEY: &str = "boards_in";
/// Most elements looked at, ceilings settled, devices set.
const MAX_ELEMENTS: usize = 2_000_000;
const MAX_CEILINGS: usize = 100_000;
const MAX_DEVICES: usize = 200_000;
/// A device whose top is this close to its ceiling as built (inches) hangs from it.
const AT_CEILING_IN: f64 = 1.0;
/// One whose mounting is the ceiling, this close.
const MOUNTED_IN: f64 = 12.0;
/// A change smaller than this (inches) is none.
const SLACK_IN: f64 = 1.0 / 64.0;
/// A box this far from its device in plan (inches) is not over it (a wall box).
const BOX_REACH_IN: f64 = 12.0;
/// Most parts of one ceiling compared with one another for what hangs under what.
const MAX_STACK_PARTS: usize = 4_000;

/// The notes on the boxes and raceway ends that followed a device set flush with its ceiling.
const FOLLOWED: Why = Why {
    moved: "its device was set flush with the finished ceiling",
    apart: "the devices it held were set flush with their finished ceilings",
    relaid: "its end laid again to its box: the device was set flush with the finished ceiling",
};

/// The depth of the boards the trades laid on a ceiling, inches (its `boards_in`).
pub(crate) fn boards_in(e: &Entity) -> Option<f64> {
    let ps = props::read(&e.common.xdata);
    let p = ps.get(BOARDS_KEY)?;
    p.value.as_f64().or_else(|| p.text().trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0 && *v < 12.0)
}

/// One part of a board sheet laid on a ceiling: the ceiling it hangs on, its layer (1 next to the
/// framing), its underside and top, its plan area.
#[derive(Clone, Copy, Debug)]
struct Sheet {
    host: Handle,
    layer: u32,
    lo: f64,
    hi: f64,
    area: f64,
    /// Its plan extent.
    min: [f64; 2],
    max: [f64; 2],
}

impl Sheet {
    fn covers(&self, p: cadaddy_geom::Vec2) -> bool {
        p.x >= self.min[0] && p.x <= self.max[0] && p.y >= self.min[1] && p.y <= self.max[1]
    }

    fn center(&self) -> cadaddy_geom::Vec2 {
        cadaddy_geom::Vec2::new((self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5)
    }
}

/// The parts of a board sheet laid on ceilings, each with the ceiling the sheet is laid for (its
/// `host`). One sheet bought is one piece, and its offcuts are hung on the next ceilings of its
/// layer (Q6778): each part is one plate of its body, at its own height.
fn sheet_of(e: &Entity) -> Vec<Sheet> {
    if super::bimlook::made_tag(e, "part") != Some("atom:sheet") {
        return Vec::new();
    }
    let EntityKind::Mesh(m) = &e.kind else { return Vec::new() };
    let ps = props::read(&e.common.xdata);
    if !ps.get("face").map(Prop::text).is_some_and(|f| f.trim().eq_ignore_ascii_case("ceiling")) {
        return Vec::new();
    }
    let Some(host) = ps.get(key::HOST).and_then(|p| Handle::parse_hex(p.text().trim())) else { return Vec::new() };
    let layer = ps.get("layer").map(Prop::text).and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(1).min(64);
    let n = m.vertices.len().min(100_000);
    // The plates: the vertices the faces join (a part's faces use only its own vertices).
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        let mut hops = 0;
        while let Some(&p) = parent.get(i) {
            if p == i || hops > 100_000 {
                break;
            }
            if let Some(gp) = parent.get(p).copied()
                && let Some(x) = parent.get_mut(i)
            {
                *x = gp;
            }
            i = p;
            hops += 1;
        }
        i
    }
    for f in m.faces.iter().take(400_000) {
        let mut vs = f.v.iter().filter_map(|v| usize::try_from(*v).ok()).filter(|v| *v < n);
        let Some(a) = vs.next() else { continue };
        for b in vs.take(64) {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            if ra != rb
                && let Some(x) = parent.get_mut(rb)
            {
                *x = ra;
            }
        }
    }
    let mut parts: BTreeMap<usize, Sheet> = BTreeMap::new();
    for (i, v) in m.vertices.iter().take(n).enumerate() {
        if !(v.x.is_finite() && v.y.is_finite() && v.z.is_finite()) || parts.len() >= 1_024 {
            continue;
        }
        let r = root(&mut parent, i);
        let s = parts.entry(r).or_insert(Sheet {
            host,
            layer,
            lo: f64::INFINITY,
            hi: f64::NEG_INFINITY,
            area: 0.0,
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        });
        s.lo = s.lo.min(v.z);
        s.hi = s.hi.max(v.z);
        s.min = [s.min[0].min(v.x), s.min[1].min(v.y)];
        s.max = [s.max[0].max(v.x), s.max[1].max(v.y)];
    }
    parts
        .into_values()
        .filter_map(|mut s| {
            s.area = ((s.max[0] - s.min[0]) * (s.max[1] - s.min[1])).max(0.0);
            (s.lo.is_finite() && s.hi >= s.lo && s.area.is_finite() && s.area > 0.0).then_some(s)
        })
        .collect()
}

/// The built ceilings (not their grids) by level, to find the one a board part hangs on.
struct Ceilings {
    built: Vec<super::propfill::BuiltCeiling>,
    /// Their indices by level (upper case); the ones of no level under "".
    by_level: HashMap<String, Vec<usize>>,
}

impl Ceilings {
    fn of(d: &Drawing) -> Ceilings {
        let built: Vec<super::propfill::BuiltCeiling> =
            super::propfill::built_ceilings(d).into_iter().filter(|c| !c.is_grid()).take(MAX_CEILINGS).collect();
        let mut by_level: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in built.iter().enumerate() {
            by_level.entry(c.level().unwrap_or_default().trim().to_ascii_uppercase()).or_default().push(i);
        }
        Ceilings { built, by_level }
    }

    /// The ceiling a part of a sheet laid for `host` on `level` hangs on: `host` where it is over
    /// the part, else the built ceiling over the part whose underside is nearest it (an offcut hung
    /// on the next ceiling of its layer, a zone's own ceiling); none where no ceiling is over it.
    fn own(&self, level: Option<&str>, s: &Sheet) -> Option<Handle> {
        let p = s.center();
        let key = level.unwrap_or_default().trim().to_ascii_uppercase();
        let over = self
            .by_level
            .get(&key)
            .into_iter()
            .chain(self.by_level.get("").filter(|_| !key.is_empty()))
            .flatten()
            .filter_map(|i| self.built.get(*i))
            .filter(|c| c.covers_at(p));
        let mut best: Option<(f64, Handle)> = None;
        for c in over.take(1_000) {
            if c.handle() == s.host {
                return Some(s.host);
            }
            let off = (c.z_and_area().0 - s.lo).abs();
            if best.is_none_or(|(b, _)| off < b) {
                best = Some((off, c.handle()));
            }
        }
        best.map(|b| b.1)
    }
}

/// The usual value of `vals` (value, weight), to `step`: the group of values within a step of one
/// another that weighs most (the lower on a tie), its mean.
fn usual(vals: &[(f64, f64)], step: f64) -> Option<f64> {
    if !(step.is_finite() && step > 0.0) {
        return None;
    }
    let mut groups: BTreeMap<i64, (f64, f64, usize)> = BTreeMap::new();
    for (v, w) in vals.iter().take(MAX_ELEMENTS) {
        let key = (v / step).round();
        if !key.is_finite() || key.abs() > 1e15 {
            continue;
        }
        let g = groups.entry(key as i64).or_insert((0.0, 0.0, 0));
        g.0 += w.max(1e-9);
        g.1 += v;
        g.2 += 1;
    }
    let mut best: Option<(f64, f64)> = None;
    for (w, sum, n) in groups.values() {
        if best.is_none_or(|(bw, _)| *w > bw * (1.0 + 1e-9)) {
            best = Some((*w, sum / (*n).max(1) as f64));
        }
    }
    best.map(|(_, v)| v)
}

/// The plan area two parts share (their extents').
fn overlap(a: &Sheet, b: &Sheet) -> f64 {
    let w = a.max[0].min(b.max[0]) - a.min[0].max(b.min[0]);
    let h = a.max[1].min(b.max[1]) - a.min[1].max(b.min[1]);
    if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
}

/// Which of a ceiling's sheet parts are its finished face (Q6862): the ones not mostly over other
/// parts of it, whatever layer number they carry (a board hung under a rated membrane is the face,
/// the membrane on the joists over it is not). Too many to compare: its last layer's.
fn exposed(sheets: &[Sheet], k: f64) -> Vec<bool> {
    if sheets.len() > MAX_STACK_PARTS {
        let last = sheets.iter().map(|s| s.layer).max().unwrap_or(1);
        return sheets.iter().map(|s| s.layer == last).collect();
    }
    let eps = k / 64.0;
    sheets
        .iter()
        .map(|s| {
            let own = ((s.max[0] - s.min[0]) * (s.max[1] - s.min[1])).max(0.0);
            let under: f64 = sheets.iter().filter(|t| t.hi <= s.lo + eps && t.lo < s.lo - eps).map(|t| overlap(s, t)).sum();
            under < 0.5 * own
        })
        .collect()
}

/// A ceiling's finished face from its sheets: the usual underside of the parts that are its face
/// ([`exposed`]), and the top of the stack laid over that face, layer on layer (drawing units).
fn face_of(sheets: &[Sheet], k: f64) -> Option<(f64, f64)> {
    let step = k / 32.0;
    let open = exposed(sheets, k);
    let faces: Vec<(f64, f64)> = sheets.iter().zip(&open).filter(|(_, o)| **o).map(|(s, _)| (s.lo, s.area)).collect();
    let face = usual(&faces, step)?;
    let his = |lo: f64| sheets.iter().filter(|s| (s.lo - lo).abs() <= step).map(|s| (s.hi, s.area)).collect::<Vec<_>>();
    let mut top = usual(&his(face), step)?;
    for _ in 0..64 {
        match usual(&his(top), step) {
            Some(t) if t > top + step => top = t,
            _ => break,
        }
    }
    (top > face).then_some((face, top))
}

/// The ceiling sheets' parts of the model, by the ceiling each hangs on (`only`: those ceilings).
/// A ceiling's face is taken from its own boards only, never from a part of a sheet bought for it
/// that is hung on another ceiling.
fn sheets_by_ceiling(d: &Drawing, only: Option<&BTreeSet<Handle>>) -> BTreeMap<Handle, Vec<Sheet>> {
    let mut out: BTreeMap<Handle, Vec<Sheet>> = BTreeMap::new();
    let mut ceilings: Option<Ceilings> = None;
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if !super::tradeatoms::is_trade_piece(e) {
            continue;
        }
        let parts = sheet_of(e);
        if parts.is_empty() {
            continue;
        }
        let cs = ceilings.get_or_insert_with(|| Ceilings::of(d));
        let level = super::bspec::made_level(e);
        for mut s in parts {
            let Some(host) = cs.own(level.as_deref(), &s) else { continue };
            s.host = host;
            if only.is_some_and(|o| !o.contains(&s.host)) {
                continue;
            }
            if out.len() >= MAX_CEILINGS && !out.contains_key(&s.host) {
                continue;
            }
            out.entry(s.host).or_default().push(s);
        }
    }
    out
}

/// A built ceiling (not a soffit or grid) and its underside.
fn ceiling_z(e: &Entity) -> Option<f64> {
    if super::wallgen::made_as(e).as_deref() != Some("ceiling") {
        return None;
    }
    let EntityKind::Mesh(m) = &e.kind else { return None };
    m.vertices.iter().take(1_000_000).map(|v| v.z).filter(|z| z.is_finite()).reduce(f64::min)
}

fn upf_of(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

/// A floor's elevation (drawing units) of an element's level.
fn floor_of(sp: &BuildingSpec, e: &Entity, upf: f64) -> f64 {
    super::bspec::made_level(e).and_then(|l| sp.level(&l)).map(|l| l.elevation_ft * upf).filter(|v| v.is_finite()).unwrap_or(0.0)
}

fn round(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (v * f).round() / f
}

/// One ceiling set at its finished face: the face it was at before (drawing units), the face now,
/// its boards' depth (inches).
#[derive(Clone, Debug)]
struct SetCeiling {
    handle: Handle,
    was: f64,
    face: f64,
    boards_in: f64,
    /// Its finished face's sheets ([`exposed`]): the face over a point is the one over it (a
    /// ceiling stepped under a beam or a lower member).
    last: Vec<Sheet>,
}

impl SetCeiling {
    /// The finished face over plan point `p`: the underside of the face's sheet over it, else the
    /// ceiling's.
    fn face_at(&self, p: cadaddy_geom::Vec2) -> f64 {
        self.last.iter().filter(|s| s.covers(p)).map(|s| s.lo).reduce(f64::min).unwrap_or(self.face)
    }
}

/// The ceilings with boards laid (`only`: those) set at the underside of their last layer; `was`:
/// where a ceiling stood before the command, where that differs from where it stands now; `keep`:
/// the ceilings a person moved, which keep the height they were given (their pieces are laid at
/// their face instead).
fn set_ceilings(
    d: &mut Drawing,
    sp: &BuildingSpec,
    only: Option<&BTreeSet<Handle>>,
    was: &HashMap<Handle, f64>,
    keep: &BTreeSet<Handle>,
) -> (Vec<SetCeiling>, usize) {
    let upf = upf_of(sp);
    let k = upf / 12.0;
    let slack = SLACK_IN * k;
    let mut out = Vec::new();
    let mut moved = 0usize;
    for (host, sheets) in sheets_by_ceiling(d, only) {
        let Some(e) = d.model.get(host) else { continue };
        let Some(z) = ceiling_z(e) else { continue };
        let Some((face, top)) = face_of(&sheets, k) else { continue };
        let boards = round((top - face) / k, 4);
        // A ceiling moved by hand is never set back onto its pieces.
        let dz = if keep.contains(&host) { 0.0 } else { face - z };
        let floor = floor_of(sp, e, upf);
        let mut ps = props::read(&e.common.xdata);
        let before_ps = ps.clone();
        let src = Source::from_doc(SourceKind::Rule, RULE);
        ps.set(BOARDS_KEY, Prop::new(boards, Source::computed()).with_unit("in").with_note("the depth of the board layers laid on it"));
        if dz.abs() > slack {
            if ps.get("design:height").is_none() {
                let design = ps.get("height").cloned().unwrap_or_else(|| {
                    Prop::new(round((z - floor) / upf, 4), Source::from_doc(SourceKind::Spec, "the height the ceiling was built at")).with_unit("ft")
                });
                ps.set("design:height", design);
            }
            let note = format!(
                "the underside of its last board layer as laid, {} in {} the height it was built at",
                round(dz.abs() / k, 2),
                if dz < 0.0 { "under" } else { "over" }
            );
            ps.set("height", Prop::new(round((face - floor) / upf, 4), src).with_unit("ft").with_note(&note));
        }
        if ps != before_ps || dz.abs() > slack {
            let x = props::write(&e.common.xdata, &ps);
            let lift = if dz.abs() > slack { dz } else { 0.0 };
            if d.modify_entity(host, |e| {
                if let EntityKind::Mesh(m) = &mut e.kind {
                    for v in &mut m.vertices {
                        v.z += lift;
                    }
                }
                e.common.xdata = x.into();
            })
            .is_ok()
                && lift != 0.0
            {
                moved += 1;
            }
        }
        let last: Vec<Sheet> = sheets.iter().zip(exposed(&sheets, k)).filter(|(_, o)| *o).map(|(s, _)| *s).collect();
        out.push(SetCeiling { handle: host, was: was.get(&host).copied().unwrap_or(z), face, boards_in: boards, last });
    }
    (out, moved)
}

/// A device or light set flush with its ceiling: the device, how far it moved, its ceiling.
#[derive(Clone, Debug)]
struct Lifted {
    device: Handle,
    dz: f64,
    ceiling: usize,
    /// The finished face over it.
    face: f64,
    /// Whether it moved (a device already flush is listed too: its box is seated all the same).
    moved: bool,
}

/// Whether a device's properties say it hangs from the ceiling.
fn ceiling_mounted(ps: &Props) -> bool {
    let says = |k: &str| ps.get(k).map(Prop::text).is_some_and(|t| t.trim().eq_ignore_ascii_case("ceiling"));
    says(key::MOUNTING) || says("mount_height_from")
}

/// The height sources (`mount_height_from`) that set a device at another element: it keeps that
/// element's height and is never hung from the ceiling ([`HUNG_RULE`]'s `placed_from`).
fn placed_from() -> Vec<String> {
    super::provenance::rule_data(HUNG_RULE)["placed_from"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .take(64)
        .collect()
}

/// Whether a device's height is set by another element it is placed at (`placed`: those sources).
fn placed_elsewhere(ps: &Props, placed: &[String]) -> bool {
    ps.get("mount_height_from").map(Prop::text).is_some_and(|t| placed.iter().any(|p| p.eq_ignore_ascii_case(t.trim())))
}

/// Whether a device stands on a wall (its host wall, its wall mounting).
fn on_wall(ps: &Props) -> bool {
    ps.get(key::HOST_WALL).is_some_and(Prop::has_value)
        || ps.get(key::MOUNTING).map(Prop::text).is_some_and(|t| t.to_ascii_lowercase().contains("wall"))
}

/// Each device and light hung from one of the `set` ceilings set with its top flush with its
/// finished face (`skip`: the ones a command moved itself, left as it left them).
fn lift_devices(d: &mut Drawing, sp: &BuildingSpec, set: &[SetCeiling], skip: &HashSet<Handle>) -> Vec<Lifted> {
    if set.is_empty() {
        return Vec::new();
    }
    let upf = upf_of(sp);
    let k = upf / 12.0;
    let index: HashMap<Handle, usize> = set.iter().enumerate().map(|(i, c)| (c.handle, i)).collect();
    let built = super::propfill::built_ceilings(d);
    let placed = placed_from();
    let mut todo: Vec<(Handle, f64, usize, f64, f64)> = Vec::new();
    for e in d.model.iter().take(MAX_ELEMENTS) {
        if todo.len() >= MAX_DEVICES {
            break;
        }
        if !matches!(super::wallgen::made_as(e).as_deref(), Some("device" | "light")) || skip.contains(&e.handle) {
            continue;
        }
        let Some((b, _, z1)) = super::propfill::extent(d, e) else { continue };
        let level = super::bspec::made_level(e);
        let p = b.center();
        // The ceiling over it: the smallest built one covering it (a soffit's is not one of these).
        let over = built
            .iter()
            .filter(|c| c.level().is_none_or(|l| level.as_deref().is_none_or(|m| l.eq_ignore_ascii_case(m))) && c.covers_at(p))
            .min_by(|a, b| a.z_and_area().1.total_cmp(&b.z_and_area().1));
        let Some(i) = over.and_then(|c| index.get(&c.handle()).copied()) else { continue };
        let Some(c) = set.get(i) else { continue };
        let ps = props::read(&e.common.xdata);
        // On a wall, or set at its equipment (a fan's connection at its housing over the ceiling):
        // its height is not the ceiling's.
        if on_wall(&ps) || placed_elsewhere(&ps, &placed) {
            continue;
        }
        let face = c.face_at(p);
        let off = (z1 - c.was).abs().min((z1 - face).abs());
        let hung = off <= AT_CEILING_IN * k + 1e-9 || (ceiling_mounted(&ps) && off <= MOUNTED_IN * k);
        if !hung {
            continue;
        }
        let dz = face - z1;
        if !dz.is_finite() {
            continue;
        }
        let dz = if dz.abs() <= SLACK_IN * k { 0.0 } else { dz };
        let floor = floor_of(sp, e, upf);
        todo.push((e.handle, dz, i, face, (face - floor) / upf * 12.0));
    }
    let why = format!("its top flush with the finished ceiling over it: {RULE}");
    let mut out = Vec::new();
    for (h, dz, i, face, inches) in todo {
        if dz == 0.0 {
            out.push(Lifted { device: h, dz, ceiling: i, face, moved: false });
        } else if super::propfill::lift_ceiling_device(d, h, dz, inches, upf, &why) {
            out.push(Lifted { device: h, dz, ceiling: i, face, moved: true });
        }
    }
    out
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

/// The rings joined to a box (its `connects`).
fn rings_of(d: &Drawing, bx: &Entity) -> Vec<Handle> {
    let ps = props::read(&bx.common.xdata);
    text(&ps, key::CONNECTS)
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|t| Handle::parse_hex(t.trim()))
        .filter(|h| d.model.get(*h).is_some_and(|e| text(&props::read(&e.common.xdata), super::mepatoms::ATOM_KEY) == "ring"))
        .take(8)
        .collect()
}

/// The boxes of the lifted devices set on the boards (their rings through them, flush with the
/// face), the raceways laid again to them; what was done.
fn seat_boxes(before: &Drawing, d: &mut Drawing, set: &[SetCeiling], lifted: &[Lifted], k: f64) -> (follow::Followed, usize) {
    let mut moved: HashMap<Handle, Motion> = HashMap::new();
    // Each ring: its ceiling's face and boards.
    let mut rings: BTreeMap<Handle, (f64, f64)> = BTreeMap::new();
    let mut box_lift: HashMap<Handle, f64> = HashMap::new();
    for l in lifted {
        let Some(c) = set.get(l.ceiling) else { continue };
        let Some(dev) = d.model.get(l.device) else { continue };
        let Some((db, _, _)) = super::propfill::extent(d, dev) else { continue };
        let ps = props::read(&dev.common.xdata);
        let bx = Handle::parse_hex(text(&ps, "box").trim()).and_then(|h| d.model.get(h));
        let Some(bx) = bx.filter(|b| text(&props::read(&b.common.xdata), super::mepatoms::ATOM_KEY) == "box") else {
            // No box: the raceway landing on it follows it.
            if l.moved {
                moved.insert(l.device, Motion::lift(l.dz));
            }
            continue;
        };
        let Some((bb, bz0, _)) = super::propfill::extent(d, bx) else { continue };
        if bb.center().dist(db.center()) > BOX_REACH_IN * k {
            continue;
        }
        let dz = *box_lift.entry(bx.handle).or_insert_with(|| {
            let rs = rings_of(d, bx);
            let ring_in = if rs.is_empty() { 0.0 } else { c.boards_in };
            for r in rs {
                rings.insert(r, (l.face, c.boards_in));
            }
            l.face + ring_in * k - bz0
        });
        if dz.abs() > SLACK_IN * k {
            moved.insert(l.device, Motion::lift(dz));
        }
    }
    let done = follow::follow_moved(before, d, &moved, FOLLOWED);
    // The rings through the boards: as deep as they are, their face flush with the finished face.
    let mut resized = 0usize;
    for (r, (face, boards)) in rings {
        let Some(e) = d.model.get(r) else { continue };
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let (lo, hi) =
            m.vertices.iter().map(|v| v.z).filter(|z| z.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), z| (l.min(z), h.max(z)));
        let top = face + boards * k;
        if !(lo.is_finite() && hi > lo) || ((lo - face).abs() <= SLACK_IN * k && (hi - top).abs() <= SLACK_IN * k) {
            continue;
        }
        let mut ps = props::read(&e.common.xdata);
        let src = Source::from_doc(SourceKind::Rule, RULE);
        let deep = super::walltypes::frac(boards);
        ps.set("depth_in", Prop::new(format!("{boards}"), src.clone()));
        let ty = text(&ps, "type");
        if !ty.trim().is_empty() {
            ps.set("size", Prop::new(format!("{ty}, {deep} deep"), src));
        }
        let x = props::write(&e.common.xdata, &ps);
        let scale = (top - face) / (hi - lo);
        if d.modify_entity(r, |e| {
            if let EntityKind::Mesh(m) = &mut e.kind {
                for v in &mut m.vertices {
                    v.z = face + (v.z - lo) * scale;
                }
            }
            e.common.xdata = x.into();
        })
        .is_ok()
        {
            resized += 1;
        }
    }
    (done, resized)
}

/// After the trades laid the boards (`bim.atoms.build`, `model.build`): every ceiling at the
/// underside of its last layer, what hangs from it flush with it, their boxes on the boards. The
/// report.
pub(crate) fn settle(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    let k = upf_of(sp) / 12.0;
    let before = d.clone();
    let (set, moved) = set_ceilings(d, sp, None, &HashMap::new(), &BTreeSet::new());
    if set.is_empty() {
        return Value::Null;
    }
    let lifted = lift_devices(d, sp, &set, &HashSet::new());
    let (followed, rings) = seat_boxes(&before, d, &set, &lifted, k);
    // The ceilings that moved, most first, for the report.
    let mut changed: Vec<&SetCeiling> = set.iter().filter(|c| (c.face - c.was).abs() > SLACK_IN * k).collect();
    changed.sort_by(|a, b| (b.face - b.was).abs().total_cmp(&(a.face - a.was).abs()));
    let mut by_change: BTreeMap<String, usize> = BTreeMap::new();
    for c in &changed {
        *by_change.entry(format!("{}", round((c.face - c.was) / k, 3))).or_default() += 1;
    }
    json!({
        "ceilings": set.len(),
        "ceilingsMoved": moved,
        "byChangeIn": by_change,
        "devicesFlush": lifted.len(),
        "devicesMoved": lifted.iter().filter(|l| l.moved).count(),
        "boxesFollowed": followed.boxes,
        "racewayEndsRelaid": followed.relaid,
        "ringsThroughBoards": rings,
        "rule": RULE,
    })
}

/// After every command: boards or a ceiling moved by hand take what hangs from them along (module
/// doc); the boxes follow their devices in the box follow pass after this one.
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
    // A command that laid pieces or built ceilings (a build, a lay-out) set them where they go
    // itself: only an edit of what was there is followed.
    if added.iter().take(MAX_ELEMENTS).filter_map(|h| d.model.get(*h)).any(|e| super::tradeatoms::is_trade_piece(e) || ceiling_z(e).is_some()) {
        return;
    }
    let Some(sp) = d.building_spec.as_deref().and_then(|j| BuildingSpec::from_json(j).ok()) else { return };
    let k = upf_of(&sp) / 12.0;
    let slack = SLACK_IN * k;
    // The sheet parts the command moved (the ceiling each hangs on, before, after), and the
    // ceilings it moved itself (how far).
    let mut parts_moved: Vec<(Handle, Sheet, Sheet)> = Vec::new();
    let mut ceilings_moved: BTreeMap<Handle, f64> = BTreeMap::new();
    let mut was: HashMap<Handle, f64> = HashMap::new();
    let mut ceilings: Option<Ceilings> = None;
    for h in modified.iter().take(MAX_ELEMENTS) {
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        if super::tradeatoms::is_trade_piece(b) {
            let (pa, pb) = (sheet_of(a), sheet_of(b));
            // The ceilings its moved parts hang on.
            for (sa, sb) in pa.iter().zip(pb.iter()) {
                if (sa.lo - sb.lo).abs() > slack || (sa.hi - sb.hi).abs() > slack {
                    let cs = ceilings.get_or_insert_with(|| Ceilings::of(&d));
                    if let Some(h) = cs.own(super::bspec::made_level(b).as_deref(), sb)
                        && parts_moved.len() < MAX_ELEMENTS
                    {
                        parts_moved.push((h, *sa, *sb));
                    }
                }
            }
            continue;
        }
        if let (Some(za), Some(zb)) = (ceiling_z(a), ceiling_z(b))
            && (za - zb).abs() > slack
        {
            ceilings_moved.insert(*h, zb - za);
            was.insert(*h, za);
        }
    }
    // A ceiling follows its boards where the command took its finished face away from it (the
    // person moved the ceiling by its board); a board moved onto it closes a gap, and a board
    // with the ceiling's face under it (the membrane on the joists over a suspended ceiling)
    // is not its face: those ceilings stay.
    let mut boards_moved: BTreeSet<Handle> = BTreeSet::new();
    let hosts_moved: BTreeSet<Handle> = parts_moved.iter().map(|p| p.0).collect();
    if !hosts_moved.is_empty() {
        let faces: HashMap<Handle, Vec<Sheet>> = sheets_by_ceiling(before, Some(&hosts_moved))
            .into_iter()
            .map(|(c, ss)| {
                let open = exposed(&ss, k);
                (c, ss.into_iter().zip(open).filter(|(_, o)| *o).map(|(s, _)| s).collect())
            })
            .collect();
        let same = |a: &Sheet, b: &Sheet| {
            [a.lo - b.lo, a.hi - b.hi, a.min[0] - b.min[0], a.min[1] - b.min[1], a.max[0] - b.max[0], a.max[1] - b.max[1]]
                .iter()
                .all(|v| v.abs() < 1e-9)
        };
        for (c, sa, sb) in &parts_moved {
            let Some(zc) = before.model.get(*c).and_then(|e| ceiling_z(e)) else { continue };
            let face = faces.get(c).is_some_and(|fs| fs.iter().any(|f| same(f, sa)));
            if face && (sb.lo - zc).abs() > (sa.lo - zc).abs() + slack {
                boards_moved.insert(*c);
            }
        }
    }
    let left: usize = hosts_moved.iter().filter(|c| !boards_moved.contains(*c) && !ceilings_moved.contains_key(*c)).count();
    let left_said = format!(
        "{left} ceiling(s) left where they are: the boards moved were not their finished face (the assembly's layers over them) or were moved onto it"
    );
    if boards_moved.is_empty() && ceilings_moved.is_empty() {
        if left > 0 {
            s.echo(left_said);
        }
        return;
    }
    for c in &boards_moved {
        if let Some(z) = before.model.get(*c).and_then(|e| ceiling_z(e)) {
            was.entry(*c).or_insert(z);
        }
    }
    let touched: HashSet<Handle> = modified.iter().copied().collect();
    let kept: BTreeSet<Handle> = ceilings_moved.keys().copied().collect();
    // The ceilings moved by hand whose boards were off them before the edit: how far (inches).
    let mut stale: Vec<f64> = Vec::new();
    for (c, sheets) in sheets_by_ceiling(before, Some(&kept)) {
        if let (Some((f, _)), Some(z)) = (face_of(&sheets, k), was.get(&c))
            && (f - z).abs() > slack
        {
            stale.push((f - z) / k);
        }
    }
    let Ok(dm) = s.doc_mut() else { return };
    // A ceiling moved by hand, its boards not: every piece laid on it goes with it.
    let mut along: HashSet<Handle> = HashSet::new();
    let alone: BTreeMap<Handle, f64> = ceilings_moved.iter().filter(|(c, _)| !boards_moved.contains(*c)).map(|(c, dz)| (*c, *dz)).collect();
    if !alone.is_empty() {
        let hexes: HashMap<String, Handle> = alone.keys().map(|h| (h.hex(), *h)).collect();
        let mut lifts: Vec<(Handle, f64)> = Vec::new();
        for e in dm.model.iter().take(MAX_ELEMENTS) {
            if touched.contains(&e.handle) || !super::tradeatoms::is_trade_piece(e) {
                continue;
            }
            let ps = props::read(&e.common.xdata);
            let Some(c) = ps.get(key::HOST).and_then(|p| hexes.get(p.text().trim()).copied()) else { continue };
            if let Some(dz) = alone.get(&c) {
                lifts.push((e.handle, *dz));
            }
        }
        for (h, dz) in lifts {
            if lift_mesh(dm, h, dz) {
                along.insert(h);
            }
        }
    }
    // Every ceiling moved by hand keeps the height it was given: where its pieces' face is not
    // at it (they were off it before the edit, or moved with it by another amount), every piece
    // laid on it is laid again at its face.
    if !kept.is_empty() {
        let mut fix: HashMap<String, f64> = HashMap::new();
        for (c, sheets) in sheets_by_ceiling(dm, Some(&kept)) {
            let (Some(z), Some((f, _))) = (dm.model.get(c).and_then(|e| ceiling_z(e)), face_of(&sheets, k)) else { continue };
            if (z - f).abs() > slack && (z - f).is_finite() {
                fix.insert(c.hex(), z - f);
            }
        }
        if !fix.is_empty() {
            let mut lifts: Vec<(Handle, f64)> = Vec::new();
            for e in dm.model.iter().take(MAX_ELEMENTS) {
                if !super::tradeatoms::is_trade_piece(e) {
                    continue;
                }
                let ps = props::read(&e.common.xdata);
                if let Some(dz) = ps.get(key::HOST).and_then(|p| fix.get(p.text().trim())) {
                    lifts.push((e.handle, *dz));
                }
            }
            for (h, dz) in lifts {
                if lift_mesh(dm, h, dz) {
                    along.insert(h);
                }
            }
        }
    }
    let hosts: BTreeSet<Handle> = boards_moved.iter().chain(ceilings_moved.keys()).copied().collect();
    let (set, moved) = set_ceilings(dm, &sp, Some(&hosts), &was, &kept);
    let lifted = lift_devices(dm, &sp, &set, &touched).into_iter().filter(|l| l.moved).count();
    if moved > 0 || lifted > 0 || !along.is_empty() || !stale.is_empty() || left > 0 {
        let mut said: Vec<String> = Vec::new();
        if !kept.is_empty() {
            said.push(format!(
                "{} ceiling(s) kept at the height they were moved to, the pieces laid on them at their face ({} piece(s) moved along)",
                kept.len(),
                along.len()
            ));
        }
        if moved > 0 {
            said.push(format!("{moved} ceiling(s) set at their boards' finished face"));
        }
        if !stale.is_empty() {
            let most = stale.iter().copied().fold(0.0f64, |m, v| if v.abs() > m.abs() { v } else { m });
            said.push(format!(
                "{} ceiling(s) had pieces off their ceiling before the edit (up to {} in {}): laid again at the ceiling's face, their offset not carried along",
                stale.len(),
                round(most.abs(), 2),
                if most < 0.0 { "under it" } else { "over it" }
            ));
        }
        said.push(format!("{lifted} device(s) set flush with them"));
        if left > 0 {
            said.push(left_said);
        }
        s.echo(said.join("; "));
    }
}

/// Move a mesh element up by `dz` (drawing units); whether it moved.
fn lift_mesh(d: &mut Drawing, h: Handle, dz: f64) -> bool {
    d.modify_entity(h, |e| {
        if let EntityKind::Mesh(m) = &mut e.kind {
            for v in &mut m.vertices {
                v.z += dz;
            }
        }
    })
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_underside_is_the_one_most_board_lies_at() {
        // Three sheets at 100 (most area), one at 101 (a sliver): 100.
        let v = [(100.0, 32.0), (100.01, 32.0), (101.0, 2.0), (99.995, 32.0)];
        assert!((usual(&v, 1.0 / 32.0).unwrap() - 100.005).abs() < 0.01);
        // A tie: the first (lowest) group.
        assert!((usual(&[(10.0, 1.0), (20.0, 1.0)], 0.1).unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(usual(&[], 0.1), None);
        assert_eq!(usual(&[(f64::NAN, 1.0)], 0.1), None);
        assert_eq!(usual(&[(1.0, 1.0)], 0.0), None);
    }

    #[test]
    fn the_face_is_the_last_layers_underside_and_the_boards_go_up_to_the_firsts_top() {
        let s = |layer: u32, lo: f64, hi: f64| Sheet { host: Handle(1), layer, lo, hi, area: 10.0, min: [0.0; 2], max: [1.0; 2] };
        let sheets = [s(1, 100.0, 100.625), s(2, 99.375, 100.0), s(2, 99.375, 100.0), s(1, 100.0, 100.625)];
        let (face, top) = face_of(&sheets, 1.0).unwrap();
        assert!((face - 99.375).abs() < 1e-9 && (top - 100.625).abs() < 1e-9);
        assert_eq!(face_of(&[], 1.0), None);
    }

    #[test]
    fn the_face_is_the_board_nothing_hangs_under_whatever_its_layer_number() {
        // A rated membrane (layers 1 and 2, staggered) on the joists at 108, and the suspended
        // ceiling's own board numbered layer 1 at 95: the face is 95, the boards 5/8" deep.
        let s = |layer: u32, lo: f64, hi: f64, x0: f64, x1: f64| Sheet {
            host: Handle(1),
            layer,
            lo,
            hi,
            area: (x1 - x0) * 48.0,
            min: [x0, 0.0],
            max: [x1, 48.0],
        };
        let sheets =
            [s(1, 107.375, 108.0, 0.0, 96.0), s(2, 106.75, 107.375, 0.0, 48.0), s(2, 106.75, 107.375, 48.0, 96.0), s(1, 95.0, 95.625, 0.0, 96.0)];
        assert_eq!(exposed(&sheets, 1.0), vec![false, false, false, true]);
        let (face, top) = face_of(&sheets, 1.0).unwrap();
        assert!((face - 95.0).abs() < 1e-9 && (top - 95.625).abs() < 1e-9, "{face} {top}");
        // Side by side (a ceiling stepped under a beam): both faces.
        let step = [s(1, 100.0, 100.625, 0.0, 48.0), s(1, 90.0, 90.625, 48.0, 96.0)];
        assert_eq!(exposed(&step, 1.0), vec![true, true]);
    }

    #[test]
    fn a_device_set_at_its_equipment_keeps_its_height() {
        let placed = placed_from();
        assert!(placed.iter().any(|p| p == "equipment"), "the rule data names the equipment: {placed:?}");
        assert!(!placed.iter().any(|p| p == "ceiling"), "a ceiling height is the ceiling's: {placed:?}");
        let with = |from: &str| {
            let mut ps = Props::default();
            ps.set("mounting", Prop::new("ceiling", Source::computed()));
            ps.set("mount_height_from", Prop::new(from, Source::computed()));
            ps
        };
        assert!(placed_elsewhere(&with("equipment"), &placed));
        assert!(!placed_elsewhere(&with("ceiling"), &placed));
        assert!(ceiling_mounted(&with("equipment")), "its mounting alone says ceiling");
    }
}
