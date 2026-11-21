//! Raceway supports beyond straps (Q6353): no drawing shows them, the field hangs every raceway.
//! Two or more raceways running side by side (a feeder bank, a group of homeruns, a riser stack)
//! go on strut: a trapeze (strut channel, a strut strap per raceway, two threaded rods up to the
//! structure, an anchor and the nuts on each rod) overhead, a wall strut (strut, a strut strap per
//! raceway, its anchors) on a riser stack. The supports keep the raceways' own code spacing (the
//! closest of those they carry) and stand at each end of the stretch the raceways share; the
//! straps they replace go. A raceway run alone stays on its own straps. A raceway rising through
//! a floor takes a riser clamp there. On a roof, or over any level with nothing built over it
//! (Q6685), nothing is overhead to hang from: a bank's strut rests on rooftop bases standing on
//! the roof surface and a raceway run alone has a base under each strap, never a rod up into
//! the air. Rules: `supports` in `mepatoms.json`.
//!
//! A trapeze's rods hang from the underside of the structure over the level (Q6747): the bottom
//! of the framing members built over it (a joist's bottom flange, a truss's bottom chord) where
//! there are some, each rod landing on a member (the trapeze set under a member running along its
//! strut, a rod slid along its strut to a member crossing it, the strut lengthened to reach),
//! else the floor assembly over the level as its documents give it, else the slab. A rod never
//! ends inside the members' depth, and raceways run inside that depth (through bored joists, a
//! truss's open web) get no trapeze at all: the members hold them, on their own straps.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use cadaddy_geom::{Vec2, Vec3};
use serde::Deserialize;

use super::{Atom, support_stations};

/// Most legs looked at, pair tests made, legs in one bank, supports made (hostile models).
const MAX_LEGS: usize = 400_000;
const MAX_PAIR_TESTS: usize = 40_000_000;
const MAX_BANK_LEGS: usize = 200_000;
const MAX_SUPPORTS: usize = 200_000;
/// Most raceways one support carries.
const MAX_ON_SUPPORT: usize = 64;

/// The rules data's `supports`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SupportRules {
    /// How many raceways side by side make a bank.
    pub bank_min_runs: usize,
    /// The widest clear gap (inches) between two raceways side by side that share a support.
    pub bank_gap_in: f64,
    /// The shortest stretch (feet) they run together to share one.
    pub bank_min_ft: f64,
    /// Raceways whose centres are this much (inches) more than half the larger's diameter apart
    /// in height lie on different tiers.
    pub tier_tol_in: f64,
    pub bank_source: String,
    pub strut_item: String,
    pub strut_size: String,
    pub strut_depth_in: f64,
    pub strut_overhang_in: f64,
    pub strut_source: String,
    pub strut_strap_item: String,
    pub strut_strap_source: String,
    pub rod_item: String,
    pub rod_size: String,
    pub rod_diameter_in: f64,
    pub rods_per_trapeze: usize,
    pub rod_default_ft: f64,
    pub rod_source: String,
    pub anchor_item: String,
    pub anchors_per_rod: usize,
    pub wall_anchor_item: String,
    pub wall_anchors: usize,
    pub anchor_source: String,
    pub nut_item: String,
    pub nuts_per_rod: usize,
    pub nut_source: String,
    pub riser_clamp_item: String,
    pub riser_source: String,
    /// What a support stands on where nothing is over the raceway (a roof): its item, how many
    /// under a bank's strut, its footprint (inches), why.
    pub roof_support_item: String,
    pub roof_supports_per_trapeze: usize,
    pub roof_support_block_in: f64,
    pub roof_support_source: String,
    /// How far (inches, in plan) a trapeze or one of its rods may move to land on a framing
    /// member over it (Q6747), the anchor that fixes a rod to a member, and why.
    pub rod_member_reach_in: f64,
    pub member_anchor_item: String,
    pub member_source: String,
}

/// A framing member over a level a rod may hang from (Q6747): its centreline in plan, half its
/// width, its bottom and top (sheet units), and what it is (`joist`, `truss`, `rim`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Member {
    pub a: Vec2,
    pub b: Vec2,
    pub half: f64,
    pub z0: f64,
    pub z1: f64,
    pub kind: &'static str,
}

/// Most members of one level looked at, and most plan cells one member fills.
const MAX_MEMBERS: usize = 400_000;
const MAX_MEMBER_CELLS: i64 = 4096;
/// The members' plan index cell, feet.
const MEMBER_CELL_FT: f64 = 4.0;
/// A member whose way is within this angle (degrees) of a strut's runs along it; else it
/// crosses it.
const ALONG_DEG: f64 = 30.0;

/// The framing members over one level, bucketed in plan.
#[derive(Debug, Default)]
pub(crate) struct Overhead {
    members: Vec<Member>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl Overhead {
    /// The level's members (sheet units; `upf` sheet units per foot). Members not finite are
    /// left out.
    pub(crate) fn new(members: Vec<Member>, upf: f64) -> Overhead {
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        let cell = MEMBER_CELL_FT * upf;
        let mut out = Overhead { members: Vec::new(), cell, grid: HashMap::new() };
        for m in members.into_iter().take(MAX_MEMBERS) {
            let ok = m.a.is_finite() && m.b.is_finite() && m.half.is_finite() && m.half >= 0.0 && m.z0.is_finite() && m.z1.is_finite();
            if !ok || m.a.dist(m.b) <= 1e-9 {
                continue;
            }
            let lo = m.a.min(m.b) - Vec2::new(m.half, m.half);
            let hi = m.a.max(m.b) + Vec2::new(m.half, m.half);
            let (x0, y0, x1, y1) = (out.c(lo.x), out.c(lo.y), out.c(hi.x), out.c(hi.y));
            let (w, h) = (x1.saturating_sub(x0).saturating_add(1), y1.saturating_sub(y0).saturating_add(1));
            if w <= 0 || h <= 0 || w.saturating_mul(h) > MAX_MEMBER_CELLS {
                continue;
            }
            let i = out.members.len();
            out.members.push(m);
            for x in x0..=x1 {
                for y in y0..=y1 {
                    out.grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        out
    }

    fn c(&self, v: f64) -> i64 {
        let k = (v / self.cell).floor();
        if k.is_finite() { k.clamp(-1e12, 1e12) as i64 } else { 0 }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// How many members, and their plan extent (for the report).
    pub(crate) fn summary(&self) -> (usize, Option<(Vec2, Vec2)>) {
        let ext = self.members.iter().fold(None, |e: Option<(Vec2, Vec2)>, m| {
            let (lo, hi) = (m.a.min(m.b), m.a.max(m.b));
            Some(e.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))))
        });
        (self.members.len(), ext)
    }

    /// The members within `r` of plan point `p` whose bottom is over `z` (each once).
    fn near(&self, p: Vec2, r: f64, z: f64) -> Vec<&Member> {
        let r = if r.is_finite() { r.max(0.0) } else { 0.0 };
        let (x0, y0, x1, y1) = (self.c(p.x - r), self.c(p.y - r), self.c(p.x + r), self.c(p.y + r));
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        if x1.saturating_sub(x0).saturating_mul(y1.saturating_sub(y0)) > MAX_MEMBER_CELLS {
            return Vec::new();
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.grid.get(&(x, y)).into_iter().flatten() {
                    seen.insert(i);
                }
            }
        }
        seen.into_iter().filter_map(|i| self.members.get(i)).filter(|m| m.z0 > z && seg_dist(p, m.a, m.b) <= r + m.half).collect()
    }
}

/// The distance from `p` to the segment `a`–`b`.
fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let l2 = d.len2();
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(a + d * t)
}

/// Where a rod stands along its strut, its top (None: the leg's structure), what it hangs from,
/// whether it slid along the strut to a member, and the bridge strut's ends (plan) when it hangs
/// from one.
#[derive(Clone, Copy, Debug)]
struct RodSpot {
    s: f64,
    top: Option<f64>,
    hang: Hang,
    slid: bool,
    bridge: Option<(Vec2, Vec2)>,
    /// Slid out of a wall the bank runs beside (Q6847): the strut ends short of the wall.
    off_wall: bool,
    /// No room for a rod between the raceways and the wall (Q6847): the strut's end is fastened
    /// to the wall's framing at its face instead.
    on_wall: bool,
}

impl RodSpot {
    fn new(s: f64, top: Option<f64>, hang: Hang, slid: bool) -> RodSpot {
        RodSpot { s, top, hang, slid, bridge: None, off_wall: false, on_wall: false }
    }
}

/// The plural of a member's kind (`joists`, `trusses`).
fn plural(k: &str) -> String {
    if k.ends_with('s') { format!("{k}es") } else { format!("{k}s") }
}

/// A strut across the bottoms of two members either side of plan point `p` (the first `m1`, the
/// other the nearest running along it on the far side, its centreline within `2 reach` of `p`),
/// square to them: its ends on their centrelines and the lower bottom of the two. None when no
/// member is on the far side.
fn bridge(o: &Overhead, p: Vec2, m1: &Member, reach: f64, z: f64) -> Option<(Vec2, Vec2, f64)> {
    let mu = (m1.b - m1.a).normalized();
    let nv = mu.perp();
    let off1 = (m1.a - p).dot(nv);
    let same = |m: &Member| m.a.dist(m1.a) <= 1e-9 && m.b.dist(m1.b) <= 1e-9;
    let m2 = o
        .near(p, 2.0 * reach, z)
        .into_iter()
        .filter(|m| !same(m) && runs_along(m, mu))
        .filter_map(|m| {
            let off2 = (m.a - p).dot(nv);
            // On the far side, its centreline passing p's spot (not ending short of it).
            let ok = off2 * off1 < 0.0 && seg_dist(p, m.a, m.b) <= off2.abs() + m.half + 1e-6;
            ok.then_some((off2, m))
        })
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
    let (a, b) = (p + nv * off1, p + nv * m2.0);
    let top = m1.z0.min(m2.1.z0);
    (a.is_finite() && b.is_finite() && top.is_finite()).then_some((a, b, top))
}

/// Whether member `m` runs along plan direction `dir` (a unit vector).
fn runs_along(m: &Member, dir: Vec2) -> bool {
    let u = (m.b - m.a).normalized();
    u.dot(dir).abs() >= ALONG_DEG.to_radians().cos()
}

/// What a rod's top is fixed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hang {
    /// The bottom of a framing member over it.
    Member(&'static str),
    /// A strut fastened across the bottoms of the two members either side of it (the rod
    /// between two members, none over its spot).
    Bridge(&'static str),
    /// The bottom of the framing over the level, no member within reach (counted for review).
    BesideMember(&'static str),
    /// The level's structure without members: its documented framing or floor assembly, else
    /// the slab (as the leg's `top_from` says).
    Structure,
}

/// One straight piece of a raceway stick (sheet units).
#[derive(Clone, Debug, Default)]
pub(crate) struct Leg {
    /// The stick's atom.
    pub atom: usize,
    /// Its run (legs of one run never share a support with each other).
    pub run: usize,
    pub a: Vec3,
    pub b: Vec3,
    /// Its outside diameter, inches (the trade size).
    pub dia_in: f64,
    /// The longest span its own code allows between supports, feet.
    pub spacing_ft: f64,
    pub size: String,
    /// Its material (`EMT`).
    pub ty: String,
    /// The underside of the structure over it (sheet units), when known, and what gives it (the
    /// documented framing, the floor assembly, the slab).
    pub top_z: Option<f64>,
    pub top_from: &'static str,
    /// The framing members built over its level (Q6747): its trapezes' rods hang from them.
    pub over: Option<Arc<Overhead>>,
    /// The surface it runs over (sheet units) where nothing is built over it (a roof): its
    /// supports stand on that, never hang (Q6685).
    pub rests_on: Option<f64>,
    /// It runs inside a built wall's body (Q6847): the studs it is bored through hold it, on its
    /// own straps; never a trapeze or a rod in the wall.
    pub in_wall: bool,
    /// The floor of the storey over its level (sheet units): no rod passes it (Q6847).
    pub cap_z: Option<f64>,
    /// The built walls of its level (Q6847): no support stands where its raceways are inside one
    /// (a bank crossing a wall: the framing it passes through holds it there).
    pub walls: Option<Arc<WallBodies>>,
}

/// The built walls' bodies (Q6847): each piece's plan outline and the heights it spans, by
/// level, bucketed in plan. A raceway stretch inside one is held by the framing it passes
/// through; no support piece stands in one.
#[derive(Debug, Default)]
pub(crate) struct WallBodies {
    pieces: Vec<(String, Vec<Vec2>, [f64; 2])>,
    cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

/// Most wall pieces looked at; most plan cells one fills.
const MAX_WALL_PIECES: usize = 400_000;
const MAX_WALL_CELLS: i64 = 4096;
/// Points looked at along a leg (its ends left out: a box on the wall's face).
const WALL_SAMPLES: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];

impl WallBodies {
    /// The pieces (level, plan outline, heights spanned; sheet units, `upf` per foot). Pieces with
    /// fewer than three finite corners or no height are left out.
    pub(crate) fn new(pieces: impl IntoIterator<Item = (Option<String>, Vec<Vec2>, [f64; 2])>, upf: f64) -> WallBodies {
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        let mut out = WallBodies { pieces: Vec::new(), cell: MEMBER_CELL_FT * upf, grid: HashMap::new() };
        for (level, poly, zr) in pieces.into_iter().take(MAX_WALL_PIECES) {
            let poly: Vec<Vec2> = poly.into_iter().take(256).collect();
            if poly.len() < 3 || !poly.iter().all(|p| p.is_finite()) || !(zr[0].is_finite() && zr[1].is_finite() && zr[1] > zr[0]) {
                continue;
            }
            let lo = poly.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |a, p| a.min(*p));
            let hi = poly.iter().fold(Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| a.max(*p));
            let (x0, y0, x1, y1) = (out.c(lo.x), out.c(lo.y), out.c(hi.x), out.c(hi.y));
            let (w, h) = (x1.saturating_sub(x0).saturating_add(1), y1.saturating_sub(y0).saturating_add(1));
            if w <= 0 || h <= 0 || w.saturating_mul(h) > MAX_WALL_CELLS {
                continue;
            }
            let i = out.pieces.len();
            out.pieces.push((level.unwrap_or_default().to_ascii_lowercase(), poly, zr));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    out.grid.entry((x, y)).or_default().push(i);
                }
            }
        }
        out
    }

    fn c(&self, v: f64) -> i64 {
        let k = (v / self.cell).floor();
        if k.is_finite() { k.clamp(-1e12, 1e12) as i64 } else { 0 }
    }

    /// Whether point `p` lies inside a wall piece of `level` (any level for a piece that names
    /// none, or when `level` is empty).
    pub(crate) fn holds_point(&self, level: &str, p: Vec3) -> bool {
        if !p.is_finite() {
            return false;
        }
        let q = Vec2::new(p.x, p.y);
        self.grid.get(&(self.c(q.x), self.c(q.y))).into_iter().flatten().filter_map(|i| self.pieces.get(*i)).any(|(l, poly, zr)| {
            (l.is_empty() || level.is_empty() || l.eq_ignore_ascii_case(level))
                && p.z >= zr[0]
                && p.z <= zr[1]
                && cadaddy_geom::point_in_polygon(poly, q)
        })
    }

    /// Whether the straight piece `a`–`b` runs inside the walls of `level`: every point looked
    /// at along it (its ends left out) inside one.
    pub(crate) fn holds(&self, level: &str, a: Vec3, b: Vec3) -> bool {
        !self.pieces.is_empty() && WALL_SAMPLES.iter().all(|t| self.holds_point(level, a + (b - a) * *t))
    }

    /// Whether the box `lo`–`hi` lies inside the walls of `level`: its middle and its corners
    /// pulled in by a tenth.
    pub(crate) fn holds_box(&self, level: &str, lo: Vec3, hi: Vec3) -> bool {
        if self.pieces.is_empty() {
            return false;
        }
        let (a, b) = (lo + (hi - lo) * 0.1, lo + (hi - lo) * 0.9);
        let mid = (lo + hi) * 0.5;
        [mid, a, b, Vec3::new(a.x, b.y, mid.z), Vec3::new(b.x, a.y, mid.z)].into_iter().all(|p| self.holds_point(level, p))
    }
}

/// A raceway strap: its atom, the stick it holds, where it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strap {
    pub atom: usize,
    pub held: usize,
    pub at: Vec3,
}

/// A new piece: the atom, the existing atom whose context (level, run, circuit) it takes, and
/// whether it is shared by the bank (its run and circuit cleared) or a raceway's own.
#[derive(Clone, Debug)]
pub(crate) struct NewPiece {
    pub atom: Atom,
    pub ctx_of: usize,
    pub shared: bool,
}

/// What the supports pass makes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Planned {
    /// The new pieces; their `connects` are final indices (the list appended at `base`).
    pub pieces: Vec<NewPiece>,
    /// Existing atoms that connect to a new piece: (existing, new index).
    pub back: Vec<(usize, usize)>,
    /// The straps the supports replace.
    pub dropped: BTreeSet<usize>,
    pub trapezes: usize,
    pub wall_struts: usize,
    pub riser_clamps: usize,
    /// Bank supports standing on a roof (strut on bases), and every base made.
    pub roof_trapezes: usize,
    pub roof_bases: usize,
    pub banks: usize,
    pub strut_ft: f64,
    pub rod_ft: f64,
    /// Rods by what their top is fixed to (Q6747): a framing member over them; the framing's
    /// bottom with no member within reach; the structure where no member is built over the level.
    pub rods_on_member: usize,
    pub rods_beside_member: usize,
    /// Rods hung from a strut bridged across the bottoms of two members (none over its spot).
    pub rods_on_bridge: usize,
    pub rods_on_structure: usize,
    /// Trapezes moved along their bank to stand under a member, rods slid along a strut to one.
    pub trapezes_moved: usize,
    pub rods_slid: usize,
    /// Stretches of a bank run inside the framing's depth: on their own straps to the members,
    /// no trapeze.
    pub stretches_in_framing: usize,
    /// Stretches of a bank run inside a wall's body (Q6847): held by the studs they pass
    /// through, on their own straps, no trapeze or rod in the wall.
    pub stretches_in_wall: usize,
    /// Rods whose top would have passed the floor over their storey, ended under it (Q6847).
    pub rods_capped: usize,
    /// Support stations left out where the bank's raceways are inside a wall (crossing it): the
    /// wall's framing holds them there (Q6847).
    pub stations_in_wall: usize,
    /// Rods slid along their strut out of a wall the bank runs beside, and rods that could not
    /// clear it (the raceways tight to the wall: for review) (Q6847).
    pub rods_off_wall: usize,
    pub rods_in_wall: usize,
    /// Strut ends fastened to the wall's framing where the raceways run tight to it (Q6847).
    pub strut_ends_on_wall: usize,
}

/// A leg as the bank search sees it: its axis bucket, along coordinates and lateral position.
#[derive(Clone, Copy, Debug)]
struct Placed {
    leg: usize,
    bucket: i32,
    t0: f64,
    t1: f64,
    /// Horizontal: (across in plan, height); vertical: (x, y).
    lat: (f64, f64),
}

/// The axis of a bucket: horizontal ones by whole degrees 0..180, vertical 180.
fn axis(bucket: i32) -> (Vec3, Vec3) {
    if bucket >= 180 {
        return (Vec3::Z, Vec3::new(1.0, 0.0, 0.0));
    }
    let r = f64::from(bucket).to_radians();
    let u = Vec3::new(r.cos(), r.sin(), 0.0);
    (u, Vec3::new(-u.y, u.x, 0.0))
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn place(i: usize, l: &Leg) -> Option<Placed> {
    let d = l.b - l.a;
    let len = d.len();
    if !(len > 1e-9 && l.a.is_finite() && l.b.is_finite()) {
        return None;
    }
    let uz = d.z / len;
    let bucket = if uz.abs() > 0.9 {
        180
    } else if uz.abs() < 0.1 {
        let deg = d.y.atan2(d.x).to_degrees().rem_euclid(180.0);
        (deg.round() as i32).rem_euclid(180)
    } else {
        return None;
    };
    let (u, n) = axis(bucket);
    let (ta, tb) = (dot(l.a, u), dot(l.b, u));
    let mid = (l.a + l.b) * 0.5;
    let lat = if bucket >= 180 { (mid.x, mid.y) } else { (dot(mid, n), mid.z) };
    Some(Placed { leg: i, bucket, t0: ta.min(tb), t1: ta.max(tb), lat })
}

/// Whether two legs of one axis lie side by side close enough to share a support (not looking at
/// their lengths). `upf`: sheet units per foot.
fn beside(p: &Placed, q: &Placed, lp: &Leg, lq: &Leg, r: &SupportRules, upf: f64) -> bool {
    let inch = upf / 12.0;
    let half = (lp.dia_in + lq.dia_in) / 2.0 * inch;
    let gap = r.bank_gap_in.max(0.0) * inch;
    if p.bucket >= 180 {
        let d = ((p.lat.0 - q.lat.0).powi(2) + (p.lat.1 - q.lat.1).powi(2)).sqrt();
        return d - half <= gap;
    }
    let tier = (lp.dia_in.max(lq.dia_in) / 2.0 + r.tier_tol_in.max(0.0)) * inch;
    (p.lat.1 - q.lat.1).abs() <= tier && (p.lat.0 - q.lat.0).abs() - half <= gap
}

fn root(parent: &mut [usize], i: usize) -> usize {
    let mut r = i;
    let mut n = 0;
    while let Some(&p) = parent.get(r) {
        if p == r || n > parent.len() {
            break;
        }
        r = p;
        n += 1;
    }
    // Path compression: each node on the way points at the root.
    let mut j = i;
    for _ in 0..=n {
        if j == r {
            break;
        }
        let Some(x) = parent.get_mut(j) else { break };
        let up = *x;
        *x = r;
        j = up;
    }
    r
}

/// The point of leg `l` at along-coordinate `t` of axis `u`.
fn point_at(l: &Leg, u: Vec3, t: f64) -> Vec3 {
    let (ta, tb) = (dot(l.a, u), dot(l.b, u));
    let k = if (tb - ta).abs() > 1e-12 { ((t - ta) / (tb - ta)).clamp(0.0, 1.0) } else { 0.0 };
    l.a + (l.b - l.a) * k
}

/// The supports of a model's raceways: banks of `legs` running side by side get strut supports
/// in place of their `straps`; risers through `floors` (sheet-unit elevations, not the lowest
/// level's) get riser clamps. New pieces are numbered from `base`, at most `room` of them.
pub(crate) fn plan(legs: &[Leg], straps: &[Strap], floors: &[f64], r: &SupportRules, upf: f64, base: usize, room: usize) -> Planned {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let mut out = Planned::default();
    let legs = legs.get(..legs.len().min(MAX_LEGS)).unwrap_or_default();
    let placed: Vec<Placed> = legs.iter().enumerate().filter_map(|(i, l)| place(i, l)).collect();
    if r.bank_min_runs >= 2 {
        // A vertical bank is a riser stack (its raceways reach or pass a floor), never drops
        // side by side in a wall's cavity: those are strapped to the framing.
        let eps = 0.5 * upf / 12.0;
        let riser = |p: &Placed| floors.iter().any(|e| p.t0 <= e + eps && p.t1 >= e - eps);
        let bankable: Vec<Placed> = placed.iter().copied().filter(|p| p.bucket < 180 || riser(p)).collect();
        banks(legs, &bankable, straps, r, upf, base, room, &mut out);
    }
    risers(legs, &placed, floors, r, upf, base, room, &mut out);
    lone_on_roof(legs, straps, r, upf, base, room, &mut out);
    out
}

/// The surface a horizontal leg's supports stand on, when nothing is over it.
fn surface(l: &Leg) -> Option<f64> {
    l.rests_on.filter(|z| z.is_finite())
}

/// A rooftop base from the surface `floor` up to `top` under plan point `at` (sheet units).
fn roof_base(at: Vec3, floor: f64, top: f64, r: &SupportRules, upf: f64) -> Atom {
    let foot = Vec3::new(at.x, at.y, floor);
    let head = Vec3::new(at.x, at.y, top.max(floor));
    let mut a = Atom::fitting(
        "roof_support",
        r.roof_support_item.clone(),
        "support",
        &r.strut_size,
        foot,
        Vec3::Z,
        r.roof_support_block_in.max(1.0),
        &r.roof_support_source,
    );
    a.b = head;
    a.extra.push(("support", "rooftop base".into(), r.roof_support_source.clone()));
    a.extra.push(("height_in", format!("{:.1}", (head.z - foot.z) / upf * 12.0), "computed".into()));
    a
}

/// The straps of a raceway run alone over a roof hold it to a rooftop base each: nothing over
/// it to hang from, nothing under it but the roof (Q6685). Straps the bank supports replaced
/// are left out.
fn lone_on_roof(legs: &[Leg], straps: &[Strap], r: &SupportRules, upf: f64, base: usize, room: usize, out: &mut Planned) {
    if r.roof_support_item.is_empty() {
        return;
    }
    let inch = upf / 12.0;
    let mut by_atom: HashMap<usize, Vec<&Leg>> = HashMap::new();
    for l in legs.iter().filter(|l| surface(l).is_some()) {
        by_atom.entry(l.atom).or_default().push(l);
    }
    if by_atom.is_empty() {
        return;
    }
    for s in straps {
        if out.dropped.contains(&s.atom) || out.pieces.len() >= room || out.roof_bases >= MAX_SUPPORTS {
            continue;
        }
        // The leg of its stick the strap is on: horizontal, the nearest.
        let on = by_atom.get(&s.held).into_iter().flatten().filter(|l| (l.b.z - l.a.z).abs() <= inch).min_by(|p, q| {
            let d = |l: &Leg| {
                let u = l.b - l.a;
                let n = dot(u, u);
                let t = if n > 1e-12 { (dot(s.at - l.a, u) / n).clamp(0.0, 1.0) } else { 0.0 };
                (l.a + u * t - s.at).len()
            };
            d(p).total_cmp(&d(q))
        });
        let Some(l) = on else { continue };
        let Some(floor) = surface(l) else { continue };
        let k = base + out.pieces.len();
        let mut a = roof_base(s.at, floor, s.at.z - l.dia_in.max(0.1) / 2.0 * inch, r, upf);
        a.connects = vec![s.atom];
        out.back.push((s.atom, k));
        out.pieces.push(NewPiece { atom: a, ctx_of: l.atom, shared: true });
        out.roof_bases += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn banks(legs: &[Leg], placed: &[Placed], straps: &[Strap], r: &SupportRules, upf: f64, base: usize, room: usize, out: &mut Planned) {
    let inch = upf / 12.0;
    let widest = legs.iter().map(|l| l.dia_in).filter(|d| d.is_finite()).fold(1.0_f64, f64::max).min(8.0);
    let cell = ((r.bank_gap_in.max(0.0) + widest) * inch).max(1e-6);
    let key = |p: &Placed| -> (i32, i64, i64) {
        let c = |v: f64| {
            let k = (v / cell).floor();
            if k.is_finite() { k.clamp(-1e15, 1e15) as i64 } else { 0 }
        };
        (p.bucket, c(p.lat.0), c(p.lat.1))
    };
    let mut grid: HashMap<(i32, i64, i64), Vec<usize>> = HashMap::new();
    for (k, p) in placed.iter().enumerate() {
        grid.entry(key(p)).or_default().push(k);
    }
    // Pairs side by side over a stretch long enough, joined into banks.
    let min_overlap = r.bank_min_ft.max(0.0) * upf;
    let eps = 0.25 * inch;
    let mut parent: Vec<usize> = (0..placed.len()).collect();
    let mut tests = 0usize;
    let mut paired = vec![false; placed.len()];
    'outer: for (k, p) in placed.iter().enumerate() {
        let (b, cx, cy) = key(p);
        let Some(lp) = legs.get(p.leg) else { continue };
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(cands) = grid.get(&(b, cx + dx, cy + dy)) else { continue };
                for &j in cands {
                    if j <= k {
                        continue;
                    }
                    tests += 1;
                    if tests > MAX_PAIR_TESTS {
                        break 'outer;
                    }
                    let (Some(q), Some(lq)) = (placed.get(j), placed.get(j).and_then(|q| legs.get(q.leg))) else { continue };
                    let overlap = p.t1.min(q.t1) - p.t0.max(q.t0);
                    // One run's sticks end to end are one raceway along the bank: joined, not
                    // a pair.
                    let chained = lp.run == lq.run && overlap >= -eps && overlap <= eps;
                    if !chained && (lp.run == lq.run || overlap < min_overlap) || !beside(p, q, lp, lq, r, upf) {
                        continue;
                    }
                    let (ra, rb) = (root(&mut parent, k), root(&mut parent, j));
                    if let Some(x) = parent.get_mut(ra.max(rb)) {
                        *x = ra.min(rb);
                    }
                    if chained {
                        continue;
                    }
                    if let Some(x) = paired.get_mut(k) {
                        *x = true;
                    }
                    if let Some(x) = paired.get_mut(j) {
                        *x = true;
                    }
                }
            }
        }
    }
    // The banks: each set of legs joined, where at least two of them run side by side.
    let mut comps: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut with_pair: BTreeSet<usize> = BTreeSet::new();
    for k in 0..placed.len() {
        let rt = root(&mut parent, k);
        comps.entry(rt).or_default().push(k);
        if paired.get(k).copied().unwrap_or(false) {
            with_pair.insert(rt);
        }
    }
    comps.retain(|rt, _| with_pair.contains(rt));
    // Straps by the stick they hold.
    let mut straps_of: HashMap<usize, Vec<Strap>> = HashMap::new();
    for s in straps {
        straps_of.entry(s.held).or_default().push(*s);
    }
    for members in comps.values() {
        let mut members: Vec<&Placed> = members.iter().take(MAX_BANK_LEGS).filter_map(|k| placed.get(*k)).collect();
        members.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        let Some(bucket) = members.first().map(|p| p.bucket) else { continue };
        let (u, _) = axis(bucket);
        out.banks += 1;
        // The framing members built over a horizontal bank (Q6747). Where they run along its
        // struts, each trapeze moves to stand under the nearest one along the raceways (at most
        // half the gap between them, a whole gap inward at a stretch's end): the stations close up
        // by that gap so none stands farther apart than the code allows.
        let overhead: Option<Arc<Overhead>> =
            if bucket < 180 { members.iter().find_map(|p| legs.get(p.leg).and_then(|l| l.over.clone())).filter(|o| !o.is_empty()) } else { None };
        let reach = r.rod_member_reach_in.max(0.0) * inch;
        let gap =
            overhead.as_ref().and_then(|o| members.first().and_then(|p| legs.get(p.leg)).and_then(|l| member_gap(o, l, u, reach))).unwrap_or(0.0);
        let reach = reach.min(gap + 1e-6);
        // The stretches where the same raceways run side by side.
        let mut cuts: Vec<f64> = members.iter().flat_map(|p| [p.t0, p.t1]).collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() <= eps);
        // (runs) → (start, end, legs by run)
        let mut open: BTreeMap<Vec<usize>, (f64, f64, BTreeMap<usize, Vec<usize>>)> = BTreeMap::new();
        let mut done: Vec<(f64, f64, BTreeMap<usize, Vec<usize>>)> = Vec::new();
        // A sweep along the bank: the legs that started, less those that ended.
        let mut next = 0usize;
        let mut live: Vec<&Placed> = Vec::new();
        for w in cuts.windows(2) {
            let [e0, e1] = w else { continue };
            while let Some(p) = members.get(next).filter(|p| p.t0 <= e0 + eps) {
                live.push(p);
                next += 1;
            }
            live.retain(|p| p.t1 >= e1 - eps);
            if e1 - e0 <= eps {
                continue;
            }
            let active: Vec<&Placed> = live.iter().copied().take(MAX_ON_SUPPORT * 4).collect();
            // The active legs side by side, by single linkage.
            let mut par: Vec<usize> = (0..active.len()).collect();
            for i in 0..active.len() {
                for j in i + 1..active.len() {
                    let (Some(p), Some(q)) = (active.get(i), active.get(j)) else { continue };
                    let (Some(lp), Some(lq)) = (legs.get(p.leg), legs.get(q.leg)) else { continue };
                    if lp.run != lq.run && beside(p, q, lp, lq, r, upf) {
                        let (a, b) = (root(&mut par, i), root(&mut par, j));
                        if let Some(x) = par.get_mut(a.max(b)) {
                            *x = a.min(b);
                        }
                    }
                }
            }
            let mut clusters: BTreeMap<usize, BTreeMap<usize, Vec<usize>>> = BTreeMap::new();
            for (i, p) in active.iter().enumerate() {
                let Some(l) = legs.get(p.leg) else { continue };
                clusters.entry(root(&mut par, i)).or_default().entry(l.run).or_default().push(p.leg);
            }
            let mut seen: BTreeSet<Vec<usize>> = BTreeSet::new();
            for by_run in clusters.into_values().filter(|c| c.len() >= r.bank_min_runs) {
                let runs: Vec<usize> = by_run.keys().copied().collect();
                seen.insert(runs.clone());
                match open.get_mut(&runs) {
                    Some(s) if (s.1 - e0).abs() <= eps => {
                        s.1 = *e1;
                        for (run, ls) in by_run {
                            s.2.entry(run).or_default().extend(ls);
                        }
                    }
                    _ => {
                        if let Some(old) = open.insert(runs, (*e0, *e1, by_run)) {
                            done.push(old);
                        }
                    }
                }
            }
            let gone: Vec<Vec<usize>> = open.keys().filter(|k| !seen.contains(*k)).cloned().collect();
            for k in gone {
                if let Some(s) = open.remove(&k) {
                    done.push(s);
                }
            }
        }
        done.extend(open.into_values());
        // Supports along each stretch, merged where two stretches meet at one station.
        let mut stations: BTreeMap<i64, BTreeMap<usize, usize>> = BTreeMap::new();
        for (s0, s1, by_run) in &done {
            let len_ft = (s1 - s0) / upf;
            if len_ft + 1e-9 < r.bank_min_ft.max(0.0) {
                continue;
            }
            // Raceways run inside the framing's depth (through bored joists, a truss's open web)
            // are held by the members, strapped to them: no trapeze hangs there, no rod rises
            // through the floor above (Q6747). Their own straps stay.
            // Raceways run inside a framed wall (bored through its studs) are held by the framing
            // they pass through (NEC 358.30, 300.4(A)): no trapeze, no rod in the wall (Q6847).
            if by_run.values().flatten().filter_map(|i| legs.get(*i)).any(|l| l.in_wall) {
                out.stretches_in_wall += 1;
                continue;
            }
            if by_run.values().flatten().filter_map(|i| legs.get(*i)).any(|l| in_framing(l, r, upf)) {
                out.stretches_in_framing += 1;
                continue;
            }
            let spacing =
                by_run.values().flatten().filter_map(|i| legs.get(*i)).map(|l| l.spacing_ft).filter(|s| *s > 0.0).fold(f64::INFINITY, f64::min);
            if !spacing.is_finite() {
                continue;
            }
            let spacing = if gap > 0.0 { (spacing - gap / upf).max(spacing / 2.0) } else { spacing };
            for st in support_stations(len_ft, 0.0, spacing) {
                let t = s0 + st * upf;
                let q = (t / eps).round();
                let q = if q.is_finite() { q.clamp(-1e15, 1e15) as i64 } else { 0 };
                let at = stations.entry(q).or_default();
                for (run, ls) in by_run {
                    let on = ls.iter().copied().find(|i| {
                        legs.get(*i).is_some_and(|l| {
                            let (ta, tb) = (dot(l.a, u), dot(l.b, u));
                            t >= ta.min(tb) - eps && t <= ta.max(tb) + eps
                        })
                    });
                    if let Some(i) = on {
                        at.entry(*run).or_insert(i);
                    }
                }
            }
            // The straps of its raceways along the stretch go: the supports hold them there.
            for i in by_run.values().flatten() {
                let Some(l) = legs.get(*i) else { continue };
                for s in straps_of.get(&l.atom).into_iter().flatten() {
                    let t = dot(s.at, u);
                    let near = (point_at(l, u, t) - s.at).len() <= (l.dia_in + 1.0) * inch;
                    if near && t >= s0 - eps && t <= s1 + eps {
                        out.dropped.insert(s.atom);
                    }
                }
            }
        }
        for (q, on) in stations {
            if on.len() < r.bank_min_runs || out.trapezes + out.wall_struts >= MAX_SUPPORTS || out.pieces.len() >= room {
                continue;
            }
            let t = q as f64 * eps;
            let at_t = |t: f64| -> Vec<(usize, Vec3)> {
                on.values().take(MAX_ON_SUPPORT).filter_map(|i| legs.get(*i).map(|l| (*i, point_at(l, u, t)))).collect()
            };
            let mut held = at_t(t);
            // Under members running along its strut, the trapeze stands under one (Q6747).
            if let Some(o) = &overhead {
                let ranges: Vec<(f64, f64)> = on
                    .values()
                    .filter_map(|i| legs.get(*i))
                    .map(|l| {
                        let (ta, tb) = (dot(l.a, u), dot(l.b, u));
                        (ta.min(tb) - eps, ta.max(tb) + eps)
                    })
                    .collect();
                if let Some(d) = trapeze_shift(o, &held, u, &ranges, t, reach) {
                    held = at_t(t + d);
                    out.trapezes_moved += 1;
                }
            }
            // Where the raceways are inside a wall (the bank crossing it), the wall's framing
            // holds them: no trapeze or wall strut stands in its body (Q6847).
            let in_wall = held.iter().any(|(i, p)| legs.get(*i).and_then(|l| l.walls.as_deref()).is_some_and(|w| w.holds_point("", *p)));
            if in_wall {
                out.stations_in_wall += 1;
                continue;
            }
            support(legs, &held, bucket, r, upf, base, out);
        }
    }
}

/// Whether a horizontal leg runs inside the depth of the structure over its level (Q6747): beside
/// a framing member within the rule's reach whose depth its body overlaps, or (no member near)
/// above the underside of the structure its level knows.
fn in_framing(l: &Leg, r: &SupportRules, upf: f64) -> bool {
    let inch = upf / 12.0;
    if (l.b.z - l.a.z).abs() > inch || l.rests_on.is_some() {
        return false;
    }
    let half = l.dia_in.max(0.1) / 2.0 * inch;
    let (lo, hi) = (l.a.z.min(l.b.z) - half, l.a.z.max(l.b.z) + half);
    let reach = if r.rod_member_reach_in.is_finite() { r.rod_member_reach_in.max(0.0) * inch } else { 0.0 };
    if let Some(o) = l.over.as_deref().filter(|o| !o.is_empty()) {
        let (pa, pb) = (Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y));
        let near: Vec<&Member> = [pa, pa.mid(pb), pb].into_iter().flat_map(|p| o.near(p, reach, f64::NEG_INFINITY)).collect();
        if !near.is_empty() {
            return near.iter().any(|m| m.z0 < hi - 1e-9 && m.z1 > lo + 1e-9);
        }
    }
    l.top_z.is_some_and(|t| t.is_finite() && hi > t + 1e-9)
}

/// Along the bank's way `u` (a unit plan vector), the signed distance from plan point `c` to the
/// centreline of member `m` running across it; None when `m` runs along `u`.
fn offset_along(m: &Member, c: Vec2, u: Vec2) -> Option<f64> {
    let mu = (m.b - m.a).normalized();
    let den = u.cross(mu);
    if den.abs() < 1e-9 {
        return None;
    }
    let d = (m.a - c).cross(mu) / den;
    d.is_finite().then_some(d)
}

/// The widest gap (sheet units) along a bank's way `u` between the framing members over leg `l`
/// that run along its struts (across `u`), looked for within twice `reach` of its middle: the
/// farthest a trapeze moves to stand under one is half of it. None: no member runs along its
/// struts there.
fn member_gap(o: &Overhead, l: &Leg, u: Vec3, reach: f64) -> Option<f64> {
    if !(reach.is_finite() && reach > 0.0) {
        return None;
    }
    let mid = (l.a + l.b) * 0.5;
    let c = Vec2::new(mid.x, mid.y);
    let u2 = Vec2::new(u.x, u.y);
    let mut offs: Vec<f64> =
        o.near(c, 2.0 * reach, l.a.z.min(l.b.z)).into_iter().filter(|m| runs_along(m, u2.perp())).filter_map(|m| offset_along(m, c, u2)).collect();
    if offs.is_empty() {
        return None;
    }
    offs.sort_by(f64::total_cmp);
    offs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let widest = offs.windows(2).filter_map(|w| if let [a, b] = w { Some(b - a) } else { None }).reduce(f64::max);
    Some(widest.unwrap_or(2.0 * reach).min(2.0 * reach))
}

/// How far (sheet units, along the bank's way `u`) a trapeze holding `held` at along-coordinate
/// `t` moves to stand under a framing member running along its strut (Q6747): the nearest within
/// `max` that keeps it on every raceway it holds (`ranges`); a member crossing its strut there (a
/// rim board along the bank) takes a rod as well. None: no move (one is over it already, or none
/// is near).
fn trapeze_shift(o: &Overhead, held: &[(usize, Vec3)], u: Vec3, ranges: &[(f64, f64)], t: f64, max: f64) -> Option<f64> {
    if !(max.is_finite() && max > 0.0) || held.is_empty() {
        return None;
    }
    let n = held.len() as f64;
    let sum = held.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, h| a + h.1);
    let c = Vec2::new(sum.x / n, sum.y / n);
    let z = held.iter().map(|h| h.1.z).fold(f64::INFINITY, f64::min);
    let u2 = Vec2::new(u.x, u.y);
    let mut best: Option<f64> = None;
    for m in o.near(c, max, z).into_iter().filter(|m| runs_along(m, u2.perp())) {
        let Some(d) = offset_along(m, c, u2) else { continue };
        if d.abs() > max || seg_dist(c + u2 * d, m.a, m.b) > m.half + 1e-6 {
            continue;
        }
        if !ranges.iter().all(|(a, b)| t + d >= *a && t + d <= *b) {
            continue;
        }
        if best.is_none_or(|b| d.abs() < b.abs()) {
            best = Some(d);
        }
    }
    best.filter(|d| d.abs() > 1e-9)
}

/// Where each rod of a hung trapeze stands along its strut (from `p0` along `across`, the strut
/// from `lo` to `hi`, its top at `strut_top`) and what its top is fixed to (Q6747): a member
/// crossing the strut, the rod slid along the strut to it (the outer rods kept outside the
/// raceways, the strut lengthened to reach), at most the rule's reach; else the member over its
/// spot (the trapeze set under a member running along it); else the bottom of the nearest member
/// within reach; else the structure the leg knows (None: the leg's top). Each spot: (along, top,
/// what it hangs from, slid).
#[allow(clippy::too_many_arguments)]
fn rod_spots(legs: &[Leg], first: usize, p0: Vec3, across: Vec3, lo: f64, hi: f64, strut_top: f64, r: &SupportRules, upf: f64) -> Vec<RodSpot> {
    let inch = upf / 12.0;
    let over = r.strut_overhang_in.max(0.0) * inch;
    let n = r.rods_per_trapeze.min(8);
    let nominal = |k: usize| if n <= 1 { (lo + hi) / 2.0 } else { lo + over / 2.0 + (hi - lo - over) * k as f64 / (n - 1) as f64 };
    let Some(o) = legs.get(first).and_then(|l| l.over.as_deref()).filter(|o| !o.is_empty()) else {
        return (0..n).map(|k| RodSpot::new(nominal(k), None, Hang::Structure, false)).collect();
    };
    let reach = if r.rod_member_reach_in.is_finite() { r.rod_member_reach_in.max(0.0) * inch } else { 0.0 };
    let q0 = Vec2::new(p0.x, p0.y);
    let a2 = Vec2::new(across.x, across.y).normalized();
    let plan_at = |s: f64| q0 + a2 * s;
    // The members crossing the strut over it, by where each crosses its line.
    let mid = plan_at((lo + hi) / 2.0);
    let mut crossings: Vec<(f64, Member)> = o
        .near(mid, (hi - lo).abs() / 2.0 + reach, strut_top)
        .into_iter()
        .filter(|m| !runs_along(m, a2))
        .filter_map(|m| {
            let s = offset_along(m, q0, a2)?;
            (seg_dist(plan_at(s), m.a, m.b) <= m.half + 1e-6).then_some((s, *m))
        })
        .collect();
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    // The raceways lie between these on the strut: an outer rod stays outside them.
    let rod_r = r.rod_diameter_in.max(0.0) / 2.0 * inch;
    let band = (lo + over - rod_r, hi - over + rod_r);
    let mut used: Vec<f64> = Vec::new();
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let s0 = nominal(k);
        let (min_s, max_s) = if n <= 1 {
            (s0 - reach, s0 + reach)
        } else if k == 0 {
            (s0 - reach, band.0.max(s0))
        } else if k + 1 == n {
            (band.1.min(s0), s0 + reach)
        } else {
            (s0 - reach, s0 + reach)
        };
        // Already under a member (the trapeze set under one): there.
        let p = plan_at(s0);
        let on = o.near(p, 0.0, strut_top).into_iter().min_by(|a, b| a.z0.total_cmp(&b.z0));
        if let Some(m) = on {
            used.push(s0);
            out.push(RodSpot::new(s0, Some(m.z0), Hang::Member(m.kind), false));
            continue;
        }
        let pick = crossings
            .iter()
            .filter(|(s, _)| *s >= min_s && *s <= max_s && !used.iter().any(|u| (u - s).abs() < inch))
            .min_by(|a, b| (a.0 - s0).abs().total_cmp(&(b.0 - s0).abs()));
        if let Some((s, m)) = pick {
            used.push(*s);
            out.push(RodSpot::new(*s, Some(m.z0), Hang::Member(m.kind), (s - s0).abs() > inch / 16.0));
            continue;
        }
        let beside = o.near(p, reach, strut_top).into_iter().min_by(|a, b| seg_dist(p, a.a, a.b).total_cmp(&seg_dist(p, b.a, b.b)));
        // Between two members: a strut bridged across their bottoms holds it; one alone near it:
        // its bottom, counted for review.
        match beside {
            Some(m) => match bridge(o, p, m, reach, strut_top) {
                Some((a, b, top)) => out.push(RodSpot { bridge: Some((a, b)), ..RodSpot::new(s0, Some(top), Hang::Bridge(m.kind), false) }),
                None => out.push(RodSpot::new(s0, Some(m.z0), Hang::BesideMember(m.kind), false)),
            },
            None => out.push(RodSpot::new(s0, None, Hang::Structure, false)),
        }
    }
    out
}

/// One support across the raceways `held` (leg, point on it).
fn support(legs: &[Leg], held: &[(usize, Vec3)], bucket: i32, r: &SupportRules, upf: f64, base: usize, out: &mut Planned) {
    let inch = upf / 12.0;
    let Some(&(first, p0)) = held.first() else { return };
    let vertical = bucket >= 180;
    // The strut's way: across a horizontal bank in plan; along a riser stack's spread.
    let across = if vertical {
        let far = held.iter().map(|h| h.1).max_by(|a, b| {
            let da = (a.x - p0.x).hypot(a.y - p0.y);
            let db = (b.x - p0.x).hypot(b.y - p0.y);
            da.total_cmp(&db)
        });
        let d = far.map_or(Vec3::new(1.0, 0.0, 0.0), |f| Vec3::new(f.x - p0.x, f.y - p0.y, 0.0));
        if d.len() > 1e-9 { d * (1.0 / d.len()) } else { Vec3::new(1.0, 0.0, 0.0) }
    } else {
        axis(bucket).1
    };
    let dia = |i: usize| legs.get(i).map_or(1.0, |l| l.dia_in.max(0.1));
    let over = r.strut_overhang_in.max(0.0) * inch;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut bottom = f64::INFINITY;
    for (i, p) in held {
        let s = dot(*p - p0, across);
        let half = dia(*i) / 2.0 * inch;
        lo = lo.min(s - half);
        hi = hi.max(s + half);
        bottom = bottom.min(p.z - half);
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return;
    }
    let (mut lo, mut hi) = (lo - over, hi + over);
    let depth = r.strut_depth_in.max(0.5) * inch;
    // A trapeze under the bank; a wall strut at the riser stack's height, behind it.
    let z = if vertical { p0.z } else { bottom - depth / 2.0 };
    let at = |s: f64| {
        let q = p0 + across * s;
        Vec3::new(q.x, q.y, z)
    };
    // Nothing over it (a roof): the strut rests on bases standing on the surface (Q6685).
    let floor = held.iter().filter_map(|(i, _)| legs.get(*i).and_then(surface)).reduce(f64::max).filter(|_| !r.roof_support_item.is_empty());
    // A hung trapeze's rods, each where its top is fixed (Q6747); the strut reaches past each.
    let mut rods = if vertical || floor.is_some() { Vec::new() } else { rod_spots(legs, first, p0, across, lo, hi, z + depth / 2.0, r, upf) };
    // A rod that would rise inside a wall the bank runs beside slides along its strut toward the
    // raceways until it is clear of the wall's face (never in among them), the strut cut back
    // with it (Q6847); one that cannot is counted for review.
    if let Some(w) = legs.get(first).and_then(|l| l.walls.as_deref()) {
        let rod_r = r.rod_diameter_in.max(0.0) / 2.0 * inch;
        let (b0, b1) = (lo + over - rod_r, hi - over + rod_r);
        let mid = (lo + hi) / 2.0;
        let foot = |s: f64| {
            let q = at(s);
            Vec3::new(q.x, q.y, z + depth)
        };
        let step = inch / 4.0;
        for x in &mut rods {
            if !w.holds_point("", foot(x.s)) {
                continue;
            }
            let (dir, limit) = if x.s < mid { (1.0, b0) } else { (-1.0, b1) };
            let clear = (1..=400)
                .map(|k| x.s + dir * step * f64::from(k))
                .take_while(|s| if dir > 0.0 { *s <= limit + 1e-9 } else { *s >= limit - 1e-9 })
                .find(|s| !w.holds_point("", foot(*s)));
            match clear {
                Some(s) => {
                    // The strut's end: past the rod as far as the overhang, short of the wall.
                    let reach_out = (over / 2.0 / step).floor().clamp(0.0, 400.0) as i32;
                    let end = (0..=reach_out).map(|k| s - dir * step * f64::from(k)).take_while(|e| !w.holds_point("", foot(*e))).last().unwrap_or(s);
                    if dir > 0.0 {
                        lo = lo.max(end);
                    } else {
                        hi = hi.min(end);
                    }
                    x.s = s;
                    x.slid = true;
                    x.off_wall = true;
                    x.bridge = None;
                    if let Hang::Member(k) | Hang::Bridge(k) = x.hang {
                        x.hang = Hang::BesideMember(k);
                    }
                    out.rods_off_wall += 1;
                }
                None => {
                    // The raceways tight to the wall: the strut's end fastened to the wall at its
                    // face (the first point toward the raceways clear of it).
                    let face = (1..=400)
                        .map(|k| x.s + dir * step * f64::from(k))
                        .take_while(|s| if dir > 0.0 { *s <= mid } else { *s >= mid })
                        .find(|s| !w.holds_point("", foot(*s)));
                    match face {
                        Some(f) => {
                            if dir > 0.0 {
                                lo = lo.max(f);
                            } else {
                                hi = hi.min(f);
                            }
                            x.s = f;
                            x.off_wall = true;
                            x.on_wall = true;
                            x.bridge = None;
                            out.strut_ends_on_wall += 1;
                        }
                        None => out.rods_in_wall += 1,
                    }
                }
            }
        }
    }
    // The strut reaches past each rod (a rod slid off a wall: already cut short of it).
    for x in rods.iter().filter(|x| !x.off_wall) {
        lo = lo.min(x.s - over / 2.0);
        hi = hi.max(x.s + over / 2.0);
    }
    let (sa, sb) = (at(lo), at(hi));
    let strut_ft = (hi - lo) / upf;
    let si = base + out.pieces.len();
    let mut strut = Atom::fitting("strut", r.strut_item.clone(), "strut", &r.strut_size, sa, sb - sa, r.strut_depth_in.max(0.5), &r.strut_source);
    strut.b = sb;
    strut.length_ft = strut_ft;
    strut.extra.push(("support", (if vertical { "wall strut" } else { "trapeze" }).into(), r.bank_source.clone()));
    strut.extra.push(("raceways", held.len().to_string(), "computed".into()));
    out.strut_ft += strut_ft;
    out.pieces.push(NewPiece { atom: strut, ctx_of: legs.get(first).map_or(0, |l| l.atom), shared: true });
    // A strut strap on each raceway.
    for (i, p) in held {
        let Some(l) = legs.get(*i) else { continue };
        let k = base + out.pieces.len();
        let mut a =
            Atom::fitting("strut_strap", r.strut_strap_item.clone(), &l.ty, &l.size, *p, across, l.dia_in.max(0.1) * 1.3, &r.strut_strap_source);
        a.connects = vec![l.atom, si];
        out.back.push((l.atom, k));
        if let Some(s) = out.pieces.get_mut(si - base) {
            s.atom.connects.push(k);
        }
        out.pieces.push(NewPiece { atom: a, ctx_of: l.atom, shared: false });
    }
    let shared = legs.get(first).map_or(0, |l| l.atom);
    if vertical {
        out.wall_struts += 1;
        let n = r.wall_anchors.min(8);
        for k in 0..n {
            let s = if n <= 1 { (lo + hi) / 2.0 } else { lo + over / 2.0 + (hi - lo - over) * k as f64 / (n - 1) as f64 };
            let ai = base + out.pieces.len();
            let mut a = Atom::fitting("support_anchor", r.wall_anchor_item.clone(), "anchor", &r.rod_size, at(s), across, 0.5, &r.anchor_source);
            a.connects = vec![si];
            if let Some(x) = out.pieces.get_mut(si - base) {
                x.atom.connects.push(ai);
            }
            out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
        }
        return;
    }
    // Nothing over it (a roof): the strut rests on bases standing on the surface, never on rods
    // up into the air (Q6685).
    if let Some(floor) = floor {
        out.roof_trapezes += 1;
        let n = r.roof_supports_per_trapeze.clamp(1, 8);
        for k in 0..n {
            let s = if n <= 1 { (lo + hi) / 2.0 } else { lo + over / 2.0 + (hi - lo - over) * k as f64 / (n - 1) as f64 };
            let bi = base + out.pieces.len();
            let mut a = roof_base(at(s), floor, z - depth / 2.0, r, upf);
            a.connects = vec![si];
            if let Some(x) = out.pieces.get_mut(si - base) {
                x.atom.connects.push(bi);
            }
            out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
            out.roof_bases += 1;
        }
        return;
    }
    out.trapezes += 1;
    let structure = legs.get(first).and_then(|l| l.top_z).filter(|t| t.is_finite() && *t > z + inch);
    let top_from = legs.get(first).map_or("", |l| l.top_from);
    let fallback = structure.unwrap_or(z + r.rod_default_ft.max(0.0) * upf);
    // No rod passes the floor over its storey (Q6847): a top over it ends at the structure's
    // underside under that floor, else at the floor.
    let cap = legs.get(first).and_then(|l| l.cap_z).filter(|c| c.is_finite() && *c > z);
    for spot in &rods {
        if spot.on_wall {
            // Fastened to the wall's framing at its face: an anchor, no rod (Q6847).
            let ai = base + out.pieces.len();
            let mut a = Atom::fitting("support_anchor", r.wall_anchor_item.clone(), "anchor", &r.rod_size, at(spot.s), across, 0.5, &r.anchor_source);
            a.extra.push(("support", "strut end fastened to the wall's framing (raceways tight to the wall)".into(), r.bank_source.clone()));
            a.connects = vec![si];
            if let Some(x) = out.pieces.get_mut(si - base) {
                x.atom.connects.push(ai);
            }
            out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
            continue;
        }
        let (s, mut hang, slid) = (spot.s, spot.hang, spot.slid);
        let mut top = spot.top.unwrap_or(fallback);
        let mut at_floor = false;
        if let Some(c) = cap.filter(|c| top > c + inch / 4.0) {
            let under = structure.filter(|t| *t <= c);
            at_floor = under.is_none();
            top = under.unwrap_or(c);
            hang = Hang::Structure;
            out.rods_capped += 1;
        }
        let foot = at(s);
        let head = Vec3::new(foot.x, foot.y, top);
        let rod_ft = (top - z) / upf;
        let ri = base + out.pieces.len();
        let mut rod =
            Atom::fitting("rod", r.rod_item.clone(), "threaded rod", &r.rod_size, foot, head - foot, r.rod_diameter_in.max(0.1), &r.rod_source);
        rod.b = head;
        rod.length_ft = rod_ft;
        rod.connects = vec![si];
        // What its top is fixed to, and why there (Q6747).
        let (hangs, anchor_item, why) = match hang {
            Hang::Member(k) => {
                out.rods_on_member += 1;
                (format!("bottom of {k} over it"), &r.member_anchor_item, r.member_source.clone())
            }
            Hang::Bridge(k) => {
                out.rods_on_bridge += 1;
                (format!("strut bridged across the bottoms of two {}", plural(k)), &r.member_anchor_item, r.member_source.clone())
            }
            Hang::BesideMember(k) => {
                out.rods_beside_member += 1;
                (format!("bottom of the {} over the level (no {k} within reach)", plural(k)), &r.member_anchor_item, r.member_source.clone())
            }
            Hang::Structure => {
                out.rods_on_structure += 1;
                let what = if at_floor {
                    "the floor over its storey: no rod passes it"
                } else if structure.is_some() && !top_from.is_empty() {
                    top_from
                } else {
                    "structure not known: the rule's rod length"
                };
                (format!("underside of the structure ({what})"), &r.anchor_item, r.rod_source.clone())
            }
        };
        let anchor_item = if anchor_item.is_empty() { r.anchor_item.clone() } else { anchor_item.clone() };
        if slid {
            out.rods_slid += 1;
        }
        rod.extra.push(("hangs_from", hangs.clone(), why));
        if let Some(x) = out.pieces.get_mut(si - base) {
            x.atom.connects.push(ri);
        }
        out.rod_ft += rod_ft;
        out.pieces.push(NewPiece { atom: rod, ctx_of: shared, shared: true });
        if let (Hang::Bridge(_), Some((ba, bb))) = (hang, spot.bridge) {
            // The bridge: a strut square across the two members' bottoms, fixed to each by the
            // member's hanger; the rod through it, a nut and washer under and over it.
            let zc = top - depth / 2.0;
            let (pa, pb) = (Vec3::new(ba.x, ba.y, zc), Vec3::new(bb.x, bb.y, zc));
            let len_ft = (pb - pa).len() / upf;
            let bi = base + out.pieces.len();
            let mut br =
                Atom::fitting("strut", r.strut_item.clone(), "strut", &r.strut_size, pa, pb - pa, r.strut_depth_in.max(0.5), &r.strut_source);
            br.b = pb;
            br.length_ft = len_ft;
            br.extra.push(("support", "bridge strut".into(), r.member_source.clone()));
            br.connects = vec![ri];
            if let Some(x) = out.pieces.get_mut(ri - base) {
                x.atom.connects.push(bi);
            }
            out.strut_ft += len_ft;
            out.pieces.push(NewPiece { atom: br, ctx_of: shared, shared: true });
            for end in [ba, bb] {
                let ai = base + out.pieces.len();
                let mut a = Atom::fitting(
                    "support_anchor",
                    anchor_item.clone(),
                    "anchor",
                    &r.rod_size,
                    Vec3::new(end.x, end.y, top),
                    Vec3::Z,
                    0.6,
                    &r.anchor_source,
                );
                a.extra.push(("hangs_from", hangs.clone(), "computed".into()));
                a.connects = vec![bi];
                if let Some(x) = out.pieces.get_mut(bi - base) {
                    x.atom.connects.push(ai);
                }
                out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
            }
            for n in 0..r.nuts_per_rod.min(8) {
                let ni = base + out.pieces.len();
                let dz = if n % 2 == 0 { -depth } else { 0.0 };
                let mut a =
                    Atom::fitting("strut_nut", r.nut_item.clone(), "nut", &r.rod_size, head + Vec3::new(0.0, 0.0, dz), Vec3::Z, 0.6, &r.nut_source);
                a.connects = vec![ri];
                if let Some(x) = out.pieces.get_mut(ri - base) {
                    x.atom.connects.push(ni);
                }
                out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
            }
        } else {
            for _ in 0..r.anchors_per_rod.min(4) {
                let ai = base + out.pieces.len();
                let mut a = Atom::fitting("support_anchor", anchor_item.clone(), "anchor", &r.rod_size, head, Vec3::Z, 0.6, &r.anchor_source);
                a.extra.push(("hangs_from", hangs.clone(), "computed".into()));
                a.connects = vec![ri];
                if let Some(x) = out.pieces.get_mut(ri - base) {
                    x.atom.connects.push(ai);
                }
                out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
            }
        }
        for n in 0..r.nuts_per_rod.min(8) {
            let ni = base + out.pieces.len();
            let dz = if n % 2 == 0 { -depth / 2.0 } else { depth / 2.0 };
            let mut a =
                Atom::fitting("strut_nut", r.nut_item.clone(), "nut", &r.rod_size, foot + Vec3::new(0.0, 0.0, dz), Vec3::Z, 0.6, &r.nut_source);
            a.connects = vec![ri];
            if let Some(x) = out.pieces.get_mut(ri - base) {
                x.atom.connects.push(ni);
            }
            out.pieces.push(NewPiece { atom: a, ctx_of: shared, shared: true });
        }
    }
}

/// A riser clamp at each floor a vertical raceway passes: where it rises through the floor's
/// elevation, or reaches it from below (cut there, it runs on in the next level's piece).
#[allow(clippy::too_many_arguments)]
fn risers(legs: &[Leg], placed: &[Placed], floors: &[f64], r: &SupportRules, upf: f64, base: usize, room: usize, out: &mut Planned) {
    if r.riser_clamp_item.is_empty() {
        return;
    }
    let inch = upf / 12.0;
    let eps = 0.5 * inch;
    let mut done: BTreeSet<(i64, i64, usize)> = BTreeSet::new();
    for p in placed.iter().filter(|p| p.bucket >= 180) {
        let Some(l) = legs.get(p.leg) else { continue };
        for (fi, e) in floors.iter().enumerate() {
            if !(p.t0 < e - eps && p.t1 >= e - eps) {
                continue;
            }
            let q = |v: f64| {
                let k = (v / eps).round();
                if k.is_finite() { k.clamp(-1e15, 1e15) as i64 } else { 0 }
            };
            if !done.insert((q(p.lat.0), q(p.lat.1), fi)) || out.pieces.len() >= room {
                continue;
            }
            let at = Vec3::new(p.lat.0, p.lat.1, *e);
            let k = base + out.pieces.len();
            let mut a = Atom::fitting(
                "riser_clamp",
                r.riser_clamp_item.clone(),
                &l.ty,
                &l.size,
                at,
                Vec3::new(1.0, 0.0, 0.0),
                l.dia_in.max(0.1) * 2.0,
                &r.riser_source,
            );
            a.connects = vec![l.atom];
            out.back.push((l.atom, k));
            out.pieces.push(NewPiece { atom: a, ctx_of: l.atom, shared: false });
            out.riser_clamps += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> SupportRules {
        super::super::rules().supports.clone()
    }

    fn leg(atom: usize, run: usize, a: [f64; 3], b: [f64; 3], dia: f64) -> Leg {
        Leg {
            atom,
            run,
            a: Vec3::new(a[0], a[1], a[2]),
            b: Vec3::new(b[0], b[1], b[2]),
            dia_in: dia,
            spacing_ft: 10.0,
            size: "1\"".into(),
            ty: "EMT".into(),
            top_z: Some(12.0 * 12.0),
            top_from: "documented framing",
            rests_on: None,
            over: None,
            in_wall: false,
            cap_z: None,
            walls: None,
        }
    }

    fn kinds(p: &Planned) -> BTreeMap<&'static str, usize> {
        let mut m = BTreeMap::new();
        for x in &p.pieces {
            *m.entry(x.atom.kind).or_default() += 1;
        }
        m
    }

    #[test]
    fn the_rules_are_data_with_their_sources() {
        let r = rules();
        assert!(r.bank_min_runs >= 2 && r.bank_gap_in > 0.0 && r.bank_min_ft > 0.0, "{r:?}");
        for s in [
            &r.bank_source,
            &r.strut_source,
            &r.rod_source,
            &r.anchor_source,
            &r.riser_source,
            &r.strut_strap_source,
            &r.nut_source,
            &r.roof_support_source,
        ] {
            assert!(s.len() > 40, "each rule says why: {s}");
        }
        assert!(!r.strut_item.is_empty() && !r.rod_item.is_empty() && !r.riser_clamp_item.is_empty());
    }

    #[test]
    fn three_parallel_raceways_go_on_rod_hung_trapezes() {
        // Three 1" EMT runs, 4" apart centre to centre, 40 ft along x at 9 ft (inches as sheet
        // units), each with its own straps at its own stations.
        let upf = 12.0;
        let legs: Vec<Leg> = (0..3).map(|k| leg(k, k, [0.0, 4.0 * k as f64, 108.0], [480.0, 4.0 * k as f64, 108.0], 1.0)).collect();
        let mut straps = Vec::new();
        for (k, l) in legs.iter().enumerate() {
            for (n, s) in support_stations(40.0, 3.0, 10.0).into_iter().enumerate() {
                straps.push(Strap { atom: 100 + k * 10 + n, held: l.atom, at: Vec3::new(s * upf + k as f64, l.a.y, l.a.z) });
            }
        }
        let p = plan(&legs, &straps, &[], &rules(), upf, 1000, usize::MAX);
        // 40 ft at most 10 ft apart, one at each end: 5 trapezes.
        assert_eq!(p.trapezes, 5, "{p:?}");
        assert_eq!(p.wall_struts, 0);
        let k = kinds(&p);
        assert_eq!(k.get("strut"), Some(&5));
        assert_eq!(k.get("strut_strap"), Some(&15), "one per raceway per support");
        assert_eq!(k.get("rod"), Some(&10), "two rods per trapeze");
        assert_eq!(k.get("support_anchor"), Some(&10), "an anchor per rod");
        assert_eq!(k.get("strut_nut"), Some(&20), "two nuts per rod");
        assert_eq!(p.dropped.len(), straps.len(), "every strap along the shared stretch is replaced");
        // Each rod from the strut up to the structure at 12 ft.
        for x in p.pieces.iter().filter(|x| x.atom.kind == "rod") {
            assert!((x.atom.b.z - 144.0).abs() < 1e-6 && x.atom.a.z < 108.0, "{:?}", x.atom);
            assert!((x.atom.length_ft - (144.0 - x.atom.a.z) / upf).abs() < 1e-9);
        }
        // The strut spans the bank: 8" between the outer centres + 1" of conduit + 3" each side.
        let s = p.pieces.iter().find(|x| x.atom.kind == "strut").map(|x| x.atom.length_ft).unwrap_or(0.0);
        assert!((s - 15.0 / 12.0).abs() < 1e-6, "{s}");
        // Each strut strap holds its own stick and the strut; the sticks connect back.
        for x in p.pieces.iter().filter(|x| x.atom.kind == "strut_strap") {
            assert_eq!(x.atom.connects.len(), 2);
            assert!(x.atom.connects.first().is_some_and(|c| *c < 3));
            assert!(!x.shared);
        }
        assert_eq!(p.back.len(), 15);
    }

    /// Q6685: over a roof (nothing built over it) a bank's strut rests on rooftop bases standing
    /// on the roof surface and a raceway run alone gets a base under each strap; no rod, rod
    /// anchor or rod nut anywhere.
    #[test]
    fn raceway_on_a_roof_stands_on_bases_never_hangs() {
        let upf = 12.0;
        // The roof surface at 40 ft; three 1" runs side by side 7 in over it, one run alone.
        let roof = 480.0;
        let z = roof + 7.0;
        let on_roof = |mut l: Leg| {
            l.top_z = None;
            l.rests_on = Some(roof);
            l
        };
        let mut legs: Vec<Leg> = (0..3).map(|k| on_roof(leg(k, k, [0.0, 4.0 * k as f64, z], [480.0, 4.0 * k as f64, z], 1.0))).collect();
        legs.push(on_roof(leg(3, 3, [0.0, 600.0, z], [480.0, 600.0, z], 1.0)));
        let mut straps = Vec::new();
        for (k, l) in legs.iter().enumerate() {
            for (n, s) in support_stations(40.0, 3.0, 10.0).into_iter().enumerate() {
                straps.push(Strap { atom: 100 + k * 10 + n, held: l.atom, at: Vec3::new(s * upf, l.a.y, l.a.z) });
            }
        }
        let p = plan(&legs, &straps, &[], &rules(), upf, 1000, usize::MAX);
        let k = kinds(&p);
        assert_eq!(k.get("rod"), None, "nothing overhead to hang a rod from: {k:?}");
        assert_eq!(k.get("support_anchor"), None, "{k:?}");
        assert_eq!(k.get("strut_nut"), None, "{k:?}");
        assert_eq!(p.trapezes, 0);
        // The bank: five struts (40 ft, at most 10 ft apart) on two bases each.
        assert_eq!(p.roof_trapezes, 5, "{p:?}");
        assert_eq!(k.get("strut"), Some(&5));
        assert_eq!(k.get("strut_strap"), Some(&15));
        // The run alone: its five straps stay, each on a base of its own.
        let lone: Vec<&NewPiece> = p.pieces.iter().filter(|x| x.atom.kind == "roof_support" && x.atom.a.y > 500.0).collect();
        assert_eq!(lone.len(), 5, "{lone:?}");
        assert!(lone.iter().all(|x| x.atom.connects.first().is_some_and(|c| (130..140).contains(c))), "each holds its strap");
        assert_eq!(k.get("roof_support"), Some(&15), "ten under the struts, five under the lone run's straps");
        assert_eq!(p.roof_bases, 15);
        // Every base stands on the roof and reaches up to what it carries, never past the raceway.
        for x in p.pieces.iter().filter(|x| x.atom.kind == "roof_support") {
            assert!((x.atom.a.z - roof).abs() < 1e-9, "{:?}", x.atom);
            assert!(x.atom.b.z > roof && x.atom.b.z < z, "{:?}", x.atom);
            assert!(x.shared && !x.atom.item.is_empty() && x.atom.source.len() > 40);
        }
        // Nothing made reaches above the raceways.
        assert!(p.pieces.iter().all(|x| x.atom.a.z.max(x.atom.b.z) <= z + 2.0), "no piece rises into the air");
    }

    #[test]
    fn a_bank_of_runs_cut_into_sticks_is_one_bank() {
        // The same three runs, each four 10 ft sticks end to end: one bank, five trapezes, not
        // two at every joint.
        let mut legs = Vec::new();
        for k in 0..3 {
            for n in 0..4 {
                let (x0, x1) = (120.0 * n as f64, 120.0 * (n + 1) as f64);
                legs.push(leg(k * 4 + n, k, [x0, 4.0 * k as f64, 108.0], [x1, 4.0 * k as f64, 108.0], 1.0));
            }
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.banks, p.trapezes), (1, 5), "{p:?}");
        assert_eq!(kinds(&p).get("strut_strap"), Some(&15));
    }

    #[test]
    fn a_raceway_run_alone_keeps_its_straps() {
        let legs = vec![leg(0, 0, [0.0, 0.0, 108.0], [480.0, 0.0, 108.0], 1.0), leg(1, 1, [0.0, 60.0, 108.0], [480.0, 60.0, 108.0], 1.0)];
        let straps = vec![Strap { atom: 9, held: 0, at: Vec3::new(36.0, 0.0, 108.0) }];
        let p = plan(&legs, &straps, &[], &rules(), 12.0, 10, usize::MAX);
        assert_eq!(p.trapezes, 0, "5 ft apart is not a bank");
        assert!(p.pieces.is_empty() && p.dropped.is_empty());
        // Nor one run's own sticks side by side, nor a short stretch together.
        let legs = vec![leg(0, 0, [0.0, 0.0, 108.0], [480.0, 0.0, 108.0], 1.0), leg(1, 0, [0.0, 3.0, 108.0], [480.0, 3.0, 108.0], 1.0)];
        assert_eq!(plan(&legs, &[], &[], &rules(), 12.0, 10, usize::MAX).trapezes, 0);
        let legs = vec![leg(0, 0, [0.0, 0.0, 108.0], [480.0, 0.0, 108.0], 1.0), leg(1, 1, [440.0, 3.0, 108.0], [900.0, 3.0, 108.0], 1.0)];
        assert_eq!(plan(&legs, &[], &[], &rules(), 12.0, 10, usize::MAX).trapezes, 0, "3 ft together is under the shortest stretch");
        // Nor two raceways one over the other on different tiers.
        let legs = vec![leg(0, 0, [0.0, 0.0, 108.0], [480.0, 0.0, 108.0], 1.0), leg(1, 1, [0.0, 0.0, 96.0], [480.0, 0.0, 96.0], 1.0)];
        assert_eq!(plan(&legs, &[], &[], &rules(), 12.0, 10, usize::MAX).trapezes, 0);
    }

    #[test]
    fn supports_stand_where_a_raceway_joins_or_leaves_the_bank() {
        // Run 0 along 0..40 ft; run 1 between it and run 2 from 10 to 30 ft; run 2 beside run 0
        // (5" clear) along 0..40 ft.
        let upf = 12.0;
        let legs = vec![
            leg(0, 0, [0.0, 0.0, 108.0], [480.0, 0.0, 108.0], 1.0),
            leg(1, 1, [120.0, 3.0, 108.0], [360.0, 3.0, 108.0], 1.0),
            leg(2, 2, [0.0, 6.0, 108.0], [480.0, 6.0, 108.0], 1.0),
        ];
        let p = plan(&legs, &[], &[], &rules(), upf, 0, usize::MAX);
        let mut at: Vec<(f64, usize)> = p
            .pieces
            .iter()
            .filter(|x| x.atom.kind == "strut")
            .map(|x| {
                (
                    ((x.atom.a.x / upf) * 100.0).round() / 100.0,
                    x.atom.extra.iter().find(|e| e.0 == "raceways").map_or(0, |e| e.1.parse().unwrap_or(0)),
                )
            })
            .collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Supports at 0, 10 (run 1 joins), 20, 30 (it leaves), 40: never more than 10 ft apart.
        let xs: Vec<f64> = at.iter().map(|a| a.0).collect();
        assert_eq!(xs, vec![0.0, 10.0, 20.0, 30.0, 40.0], "{at:?}");
        assert!(xs.windows(2).all(|w| matches!(w, [a, b] if b - a <= 10.0 + 1e-9)));
        // At the stations where run 1 is there it is held too.
        assert_eq!(at.iter().map(|a| a.1).collect::<Vec<_>>(), vec![2, 3, 3, 3, 2], "{at:?}");
    }

    #[test]
    fn a_riser_stack_gets_wall_strut_and_a_clamp_at_each_floor() {
        // Two 2" risers 4" apart from 0 to 30 ft through floors at 10 and 20 ft.
        let upf = 12.0;
        let mut a = leg(0, 0, [0.0, 0.0, 0.0], [0.0, 0.0, 360.0], 2.0);
        let mut b = leg(1, 1, [4.0, 0.0, 0.0], [4.0, 0.0, 360.0], 2.0);
        a.size = "2\"".into();
        b.size = "2\"".into();
        let p = plan(&[a, b], &[], &[120.0, 240.0], &rules(), upf, 0, usize::MAX);
        assert_eq!(p.trapezes, 0);
        assert_eq!(p.wall_struts, 4, "30 ft at most 10 ft apart: {p:?}");
        let k = kinds(&p);
        assert_eq!(k.get("support_anchor"), Some(&8), "two anchors per wall strut");
        assert_eq!(k.get("rod"), None);
        assert_eq!(p.riser_clamps, 4, "each riser at each of two floors");
        // A riser cut at the floor (it reaches it from below, the next piece runs on above): one
        // clamp there, not two.
        let lo = leg(0, 0, [0.0, 0.0, 0.0], [0.0, 0.0, 120.0], 2.0);
        let hi = leg(1, 0, [0.0, 0.0, 120.0], [0.0, 0.0, 240.0], 2.0);
        let p = plan(&[lo, hi], &[], &[120.0], &rules(), upf, 0, usize::MAX);
        assert_eq!(p.riser_clamps, 1);
        // A drop that stops under the floor above gets none.
        let drop = leg(0, 0, [0.0, 0.0, 60.0], [0.0, 0.0, 110.0], 1.0);
        assert_eq!(plan(&[drop], &[], &[120.0], &rules(), upf, 0, usize::MAX).riser_clamps, 0);
    }

    #[test]
    fn drops_side_by_side_in_a_wall_are_no_riser_stack() {
        let a = leg(0, 0, [0.0, 0.0, 18.0], [0.0, 0.0, 110.0], 0.75);
        let b = leg(1, 1, [4.0, 0.0, 18.0], [4.0, 0.0, 110.0], 0.75);
        let p = plan(&[a, b], &[], &[120.0], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.wall_struts, p.riser_clamps), (0, 0), "{p:?}");
    }

    /// 16" I-joists at 16" with their bottom at 102.5 (sheet units, inches), along `dir` (x: along
    /// the bank; y: across it), the first at `first`.
    fn joists(along_x: bool, first: f64) -> Arc<Overhead> {
        let ms = (0..40)
            .map(|k| {
                let c = first + 16.0 * k as f64;
                let (a, b) = if along_x { (Vec2::new(-120.0, c), Vec2::new(600.0, c)) } else { (Vec2::new(c, -240.0), Vec2::new(c, 240.0)) };
                Member { a, b, half: 1.25, z0: 102.5, z1: 118.5, kind: "joist" }
            })
            .collect();
        Arc::new(Overhead::new(ms, 12.0))
    }

    fn bank_under(o: &Arc<Overhead>) -> Vec<Leg> {
        (0..3)
            .map(|k| {
                let mut l = leg(k, k, [0.0, 4.0 * k as f64, 96.0], [480.0, 4.0 * k as f64, 96.0], 1.0);
                l.top_z = Some(114.0);
                l.top_from = "the slab over it";
                l.over = Some(o.clone());
                l
            })
            .collect()
    }

    /// Q6747: joists running across the bank (along its struts): each trapeze stands under one,
    /// every rod's top at the joists' bottom, never 6" under the floor inside their depth; the
    /// supports stay within the code's spacing.
    #[test]
    fn a_trapeze_under_joists_along_its_strut_moves_under_one() {
        let o = joists(false, 5.0);
        let p = plan(&bank_under(&o), &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 5 && p.trapezes_moved > 0, "{p:?}");
        let rods: Vec<&Atom> = p.pieces.iter().filter(|x| x.atom.kind == "rod").map(|x| &x.atom).collect();
        assert_eq!(rods.len(), 2 * p.trapezes);
        for a in &rods {
            assert!((a.b.z - 102.5).abs() < 1e-9, "at the joist's bottom: {a:?}");
            let off = (a.a.x - 5.0).rem_euclid(16.0);
            assert!(off <= 1.25 + 1e-6 || off >= 16.0 - 1.25 - 1e-6, "under a joist: x {}", a.a.x);
            assert!(a.extra.iter().any(|e| e.0 == "hangs_from" && e.1.contains("joist")), "{a:?}");
        }
        assert_eq!((p.rods_on_member, p.rods_beside_member, p.rods_on_structure), (rods.len(), 0, 0));
        let mut xs: Vec<f64> = p.pieces.iter().filter(|x| x.atom.kind == "strut").map(|x| x.atom.a.x).collect();
        xs.sort_by(f64::total_cmp);
        assert!(xs.windows(2).all(|w| matches!(w, [a, b] if b - a <= 120.0 + 1e-6)), "within 10 ft: {xs:?}");
        assert!(xs.first().is_some_and(|x| *x >= -1e-6) && xs.last().is_some_and(|x| *x <= 480.0 + 1e-6), "on the raceways: {xs:?}");
        // Each rod's anchor is the member's hanger.
        let anchors: Vec<&Atom> = p.pieces.iter().filter(|x| x.atom.kind == "support_anchor").map(|x| &x.atom).collect();
        assert!(!anchors.is_empty() && anchors.iter().all(|a| a.item == rules().member_anchor_item), "{anchors:?}");
    }

    /// Q6747: joists running along the bank cross its struts: each outer rod slides along the
    /// strut to the nearest joist outside the raceways, the strut lengthened to reach it.
    #[test]
    fn rods_slide_along_the_strut_to_joists_crossing_it() {
        let o = joists(true, -12.0);
        let p = plan(&bank_under(&o), &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!(p.trapezes_moved, 0);
        assert!(p.trapezes >= 5 && p.rods_slid == 2 * p.trapezes, "{p:?}");
        for x in p.pieces.iter().filter(|x| x.atom.kind == "rod") {
            let y = x.atom.a.y;
            assert!((y + 12.0).abs() < 1e-6 || (y - 20.0).abs() < 1e-6, "outside the raceways, on a joist: {y}");
            assert!((x.atom.b.z - 102.5).abs() < 1e-9);
        }
        for x in p.pieces.iter().filter(|x| x.atom.kind == "strut") {
            let (lo, hi) = (x.atom.a.y.min(x.atom.b.y), x.atom.a.y.max(x.atom.b.y));
            assert!(lo <= -13.5 + 1e-6 && hi >= 21.5 - 1e-6, "reaches past both rods: {lo}..{hi}");
            assert!((x.atom.length_ft - (hi - lo) / 12.0).abs() < 1e-9);
        }
    }

    /// No member near: the rod keeps the structure the leg knows; one member near but none over
    /// its spot: that member's bottom, counted apart for review.
    #[test]
    fn a_rod_with_no_member_near_keeps_the_structure() {
        let far = Arc::new(Overhead::new(
            vec![Member { a: Vec2::new(5000.0, 0.0), b: Vec2::new(5000.0, 100.0), half: 1.0, z0: 100.0, z1: 116.0, kind: "joist" }],
            12.0,
        ));
        let p = plan(&bank_under(&far), &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 5 && p.rods_on_structure == 2 * p.trapezes, "{p:?}");
        assert!(p.pieces.iter().filter(|x| x.atom.kind == "rod").all(|x| (x.atom.b.z - 114.0).abs() < 1e-9));
        // One member along the bank, over its middle raceway: no rod may stand there, so the
        // rods take its bottom beside it (a member within reach), counted apart for review.
        let side = Arc::new(Overhead::new(
            vec![Member { a: Vec2::new(-100.0, 4.0), b: Vec2::new(600.0, 4.0), half: 1.0, z0: 100.0, z1: 116.0, kind: "joist" }],
            12.0,
        ));
        let p = plan(&bank_under(&side), &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 5 && p.rods_beside_member == 2 * p.trapezes, "{p:?}");
        assert!(p.pieces.iter().filter(|x| x.atom.kind == "rod").all(|x| (x.atom.b.z - 100.0).abs() < 1e-9));
    }

    /// Q6747: a bank run inside the joists' depth (through their webs) is held by the joists:
    /// no trapeze, no rod up through the floor above; its straps stay. Without members, a bank
    /// over the underside of the structure its level knows is the same; with nothing known it
    /// still hangs on the rule's rods.
    #[test]
    fn a_bank_inside_the_framing_depth_gets_no_trapeze() {
        let o = joists(false, 5.0);
        let mut legs = bank_under(&o);
        for l in &mut legs {
            l.a.z = 110.0;
            l.b.z = 110.0;
        }
        let straps: Vec<Strap> = legs.iter().map(|l| Strap { atom: 50 + l.atom, held: l.atom, at: Vec3::new(36.0, l.a.y, 110.0) }).collect();
        let p = plan(&legs, &straps, &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.trapezes, p.stretches_in_framing), (0, 1), "{p:?}");
        assert!(p.pieces.is_empty() && p.dropped.is_empty(), "{p:?}");
        // No members built: over the structure's underside (114) it is in the floor's depth.
        for l in &mut legs {
            l.over = None;
            l.a.z = 116.0;
            l.b.z = 116.0;
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.trapezes, p.stretches_in_framing), (0, 1), "{p:?}");
        // Nothing known over it: the rule's rods.
        for l in &mut legs {
            l.top_z = None;
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 5 && p.rods_on_structure == 2 * p.trapezes, "{p:?}");
    }

    /// Q6747: a rod between two members with none over its spot (members across a 4 ft bank 40"
    /// apart, the bank's start between them, the nearer member off its end): it hangs from a
    /// strut bridged square across the two members' bottoms, fixed to each, never from the air
    /// between them. The trapeze at the bank's other end moves under the member it reaches.
    #[test]
    fn a_rod_between_two_members_hangs_from_a_bridge_across_them() {
        let across = |x: f64| Member { a: Vec2::new(x, -240.0), b: Vec2::new(x, 240.0), half: 1.0, z0: 100.0, z1: 116.0, kind: "joist" };
        let o = Arc::new(Overhead::new(vec![across(-10.0), across(30.0), across(70.0)], 12.0));
        let mut legs = bank_under(&o);
        for l in &mut legs {
            l.b.x = 48.0;
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.trapezes, p.rods_on_bridge, p.rods_on_member, p.trapezes_moved), (2, 2, 2, 1), "{p:?}");
        let bridges: Vec<&Atom> =
            p.pieces.iter().map(|x| &x.atom).filter(|a| a.kind == "strut" && a.extra.iter().any(|e| e.1 == "bridge strut")).collect();
        assert_eq!(bridges.len(), 2);
        for b in &bridges {
            // Square across the joists, from one's centreline to the other's, its top at their bottom.
            let (x0, x1) = (b.a.x.min(b.b.x), b.a.x.max(b.b.x));
            assert!((x0 + 10.0).abs() < 1e-6 && (x1 - 30.0).abs() < 1e-6 && (b.a.y - b.b.y).abs() < 1e-6, "{b:?}");
            assert!((b.a.z + rules().strut_depth_in / 2.0 - 100.0).abs() < 1e-6, "{b:?}");
            assert!((b.length_ft - 40.0 / 12.0).abs() < 1e-9);
        }
        for x in p.pieces.iter().filter(|x| x.atom.kind == "rod") {
            assert!((x.atom.b.z - 100.0).abs() < 1e-9, "{:?}", x.atom);
            let on = (x.atom.a.x - 30.0).abs() < 1e-6;
            let bridged = x.atom.extra.iter().any(|e| e.1.contains("bridged across the bottoms of two joists"));
            assert!(on != bridged, "under the member or on a bridge: {:?}", x.atom);
        }
        // Each bridge fixed to both members; each rod under a member by its own hanger.
        assert_eq!(p.pieces.iter().filter(|x| x.atom.kind == "support_anchor").count(), 2 * 2 + 2);
    }

    /// Q6847: two raceways run side by side inside a stud wall's body (bored through its studs,
    /// 24" over the floor) are held by the studs: no trapeze, no rod up the cavity, their straps
    /// stay. The same two runs exposed hang on trapezes.
    #[test]
    fn a_bank_inside_a_wall_gets_no_trapeze() {
        let mut legs = vec![leg(0, 0, [0.0, -1.0, 24.0], [240.0, -1.0, 24.0], 0.7), leg(1, 1, [0.0, 1.0, 24.0], [240.0, 1.0, 24.0], 0.7)];
        let exposed = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(exposed.trapezes >= 2 && kinds(&exposed).get("rod").copied().unwrap_or(0) >= 4, "{exposed:?}");
        for l in &mut legs {
            l.in_wall = true;
        }
        let straps: Vec<Strap> = legs.iter().map(|l| Strap { atom: 50 + l.atom, held: l.atom, at: Vec3::new(120.0, l.a.y, 24.0) }).collect();
        let p = plan(&legs, &straps, &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!((p.trapezes, p.stretches_in_wall, p.wall_struts), (0, 1, 0), "{p:?}");
        assert!(p.pieces.is_empty() && p.dropped.is_empty(), "{p:?}");
    }

    /// Q6847: a bank crossing a wall square (through its studs) gets no support inside the
    /// wall's body: a station that would stand there is left out, the wall holds the raceways
    /// where they pass; the stations either side stand in the rooms.
    #[test]
    fn a_bank_crossing_a_wall_gets_no_support_in_it() {
        let mut legs = vec![leg(0, 0, [0.0, 0.0, 96.0], [240.0, 0.0, 96.0], 1.0), leg(1, 1, [0.0, 4.0, 96.0], [240.0, 4.0, 96.0], 1.0)];
        // A 6" wall across the bank at its far end (x 236 to 242: the run ends in it), full height.
        let wall = vec![Vec2::new(236.0, -100.0), Vec2::new(242.0, -100.0), Vec2::new(242.0, 100.0), Vec2::new(236.0, 100.0)];
        let w = Arc::new(WallBodies::new([(None, wall, [0.0, 120.0])], 12.0));
        let before = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        for l in &mut legs {
            l.walls = Some(w.clone());
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!(p.stations_in_wall, 1, "{p:?}");
        assert_eq!(p.trapezes + 1, before.trapezes, "{p:?}");
        let inside = |a: &Atom| (236.0..=242.0).contains(&a.a.x) || (236.0..=242.0).contains(&a.b.x);
        assert!(!p.pieces.iter().any(|x| x.atom.kind != "strut" && inside(&x.atom)), "{p:?}");
    }

    /// Q6847: a bank run along a wall, its outer raceway 1" off the wall's face: the strut's
    /// overhang would put that rod inside the wall; it slides along the strut to clear the face
    /// (still outside the raceways), the strut cut back with it.
    #[test]
    fn a_rod_beside_a_wall_slides_out_of_it() {
        let mut legs = vec![leg(0, 0, [0.0, 0.0, 96.0], [240.0, 0.0, 96.0], 1.0), leg(1, 1, [0.0, 4.0, 96.0], [240.0, 4.0, 96.0], 1.0)];
        // The wall's face 1" past the outer raceway's edge (y 5.5), 6" thick.
        let wall = vec![Vec2::new(-100.0, 5.5), Vec2::new(400.0, 5.5), Vec2::new(400.0, 11.5), Vec2::new(-100.0, 11.5)];
        let w = Arc::new(WallBodies::new([(None, wall, [0.0, 120.0])], 12.0));
        for l in &mut legs {
            l.walls = Some(w.clone());
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 2 && p.rods_off_wall == p.trapezes && p.rods_in_wall == 0, "{p:?}");
        for a in p.pieces.iter().map(|x| &x.atom) {
            assert!(a.a.y.max(a.b.y) <= 5.5 + 1e-9, "{a:?}");
            if a.kind == "rod" && a.a.y > 0.0 {
                assert!(a.a.y <= 5.5 + 1e-9 && a.a.y > 4.5, "outside the raceways, clear of the wall: {a:?}");
            }
        }
        // Tight to the wall (no room between the raceway and its face): counted for review.
        let wall = vec![Vec2::new(-100.0, 4.6), Vec2::new(400.0, 4.6), Vec2::new(400.0, 10.6), Vec2::new(-100.0, 10.6)];
        let w = Arc::new(WallBodies::new([(None, wall, [0.0, 120.0])], 12.0));
        for l in &mut legs {
            l.walls = Some(w.clone());
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.strut_ends_on_wall == p.trapezes && p.trapezes >= 2 && p.rods_in_wall == 0, "{p:?}");
        let rods: Vec<&Atom> = p.pieces.iter().map(|x| &x.atom).filter(|a| a.kind == "rod").collect();
        assert!(rods.len() == p.trapezes && rods.iter().all(|a| a.a.y < 0.0), "one rod each, on the room side: {rods:?}");
        let on_wall = p.pieces.iter().filter(|x| x.atom.kind == "support_anchor" && x.atom.item == rules().wall_anchor_item).count();
        assert_eq!(on_wall, p.trapezes, "{p:?}");
        // Nothing past the face but the wall anchors fastened into it (and the strut straps round
        // the raceway tight to it).
        let into = |a: &Atom| a.item == rules().wall_anchor_item || a.kind == "strut_strap";
        assert!(p.pieces.iter().all(|x| x.atom.a.y.max(x.atom.b.y) <= 4.6 + 1e-9 || into(&x.atom)), "{p:?}");
    }

    /// Q6847: no rod passes the floor over its storey. A bank 1 ft under the next floor with
    /// nothing known over it would take the rule's 2 ft rods up through that floor: they end
    /// under it, at the structure's underside where that is known, else at the floor.
    #[test]
    fn a_rod_never_passes_the_floor_over_its_storey() {
        let mut legs: Vec<Leg> = (0..3).map(|k| leg(k, k, [0.0, 4.0 * k as f64, 108.0], [480.0, 4.0 * k as f64, 108.0], 1.0)).collect();
        for l in &mut legs {
            l.top_z = None;
            l.cap_z = Some(120.0);
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        let rods: Vec<&Atom> = p.pieces.iter().map(|x| &x.atom).filter(|a| a.kind == "rod").collect();
        assert!(!rods.is_empty() && p.rods_capped == rods.len(), "{p:?}");
        assert!(rods.iter().all(|a| a.a.z.max(a.b.z) <= 120.0 + 1e-9), "{rods:?}");
        assert!(rods.iter().all(|a| a.extra.iter().any(|e| e.1.contains("the floor over its storey"))), "{rods:?}");
        // The structure's underside known under that floor: the rods end there.
        for l in &mut legs {
            l.top_z = Some(118.0);
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert_eq!(p.rods_capped, 0, "{p:?}");
        assert!(p.pieces.iter().filter(|x| x.atom.kind == "rod").all(|x| (x.atom.b.z - 118.0).abs() < 1e-9));
        // A member's bottom reported over the floor (a bad member): capped to the structure.
        let high = Arc::new(Overhead::new(
            vec![Member { a: Vec2::new(-100.0, 4.0), b: Vec2::new(600.0, 4.0), half: 1.0, z0: 150.0, z1: 160.0, kind: "joist" }],
            12.0,
        ));
        for l in &mut legs {
            l.over = Some(high.clone());
        }
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.rods_capped > 0, "{p:?}");
        assert!(p.pieces.iter().filter(|x| x.atom.kind == "rod").all(|x| x.atom.b.z <= 118.0 + 1e-9), "{p:?}");
    }

    /// Q6847: a wall's body holds a piece running along inside it (not one crossing it, not one
    /// over its top, not one on another level).
    #[test]
    fn wall_bodies_hold_what_runs_inside_them() {
        let poly = vec![Vec2::new(0.0, -3.375), Vec2::new(240.0, -3.375), Vec2::new(240.0, 3.375), Vec2::new(0.0, 3.375)];
        let w = WallBodies::new([(Some("2".to_string()), poly, [0.0, 108.0])], 12.0);
        assert!(w.holds("2", Vec3::new(0.0, 1.0, 24.0), Vec3::new(240.0, 1.0, 24.0)));
        assert!(!w.holds("3", Vec3::new(0.0, 1.0, 24.0), Vec3::new(240.0, 1.0, 24.0)));
        assert!(!w.holds("2", Vec3::new(120.0, -40.0, 24.0), Vec3::new(120.0, 40.0, 24.0)), "crossing it");
        assert!(!w.holds("2", Vec3::new(0.0, 1.0, 110.0), Vec3::new(240.0, 1.0, 110.0)), "over its top");
        assert!(w.holds("2", Vec3::new(60.0, 0.0, 30.0), Vec3::new(60.0, 0.0, 100.0)), "a rod up its cavity");
        assert!(w.holds_box("2", Vec3::new(10.0, -1.0, 20.0), Vec3::new(14.0, 1.0, 22.0)));
        assert!(!w.holds_box("2", Vec3::new(10.0, -1.0, 20.0), Vec3::new(14.0, 9.0, 22.0)), "sticking out of its face");
        let bad = WallBodies::new(
            [
                (None, vec![Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0)], [0.0, 1.0]),
                (None, vec![Vec2::new(-1e300, -1e300), Vec2::new(1e300, -1e300), Vec2::new(1e300, 1e300)], [0.0, 1.0]),
                (None, vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0)], [f64::INFINITY, 1.0]),
            ],
            f64::NAN,
        );
        assert!(bad.pieces.is_empty() && !bad.holds("", Vec3::new(0.5, 0.2, 0.5), Vec3::new(f64::NAN, 0.0, 0.0)));
    }

    #[test]
    fn hostile_members_are_bounded() {
        let bad = vec![
            Member { a: Vec2::new(f64::NAN, 0.0), b: Vec2::new(1.0, 0.0), half: 1.0, z0: 0.0, z1: 1.0, kind: "joist" },
            Member { a: Vec2::new(-1e300, -1e300), b: Vec2::new(1e300, 1e300), half: 1.0, z0: 0.0, z1: 1.0, kind: "joist" },
            Member { a: Vec2::new(0.0, 0.0), b: Vec2::new(0.0, 0.0), half: f64::INFINITY, z0: 0.0, z1: 1.0, kind: "joist" },
        ];
        let o = Overhead::new(bad, f64::NAN);
        assert!(o.is_empty());
        assert!(o.near(Vec2::new(0.0, 0.0), 1e300, f64::NEG_INFINITY).is_empty());
        let o = Arc::new(o);
        let p = plan(&bank_under(&o), &[], &[], &rules(), 12.0, 0, usize::MAX);
        assert!(p.trapezes >= 5);
    }

    #[test]
    fn hostile_input_is_bounded() {
        let mut l = leg(0, 0, [f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0);
        l.dia_in = f64::INFINITY;
        let p = plan(&[l.clone(), l], &[], &[f64::NAN], &rules(), f64::NAN, 0, usize::MAX);
        assert!(p.pieces.is_empty());
        let legs: Vec<Leg> = (0..50).map(|k| leg(k, k, [0.0, k as f64, 108.0], [480.0, k as f64, 108.0], 1.0)).collect();
        let p = plan(&legs, &[], &[], &rules(), 12.0, 0, 7);
        assert!(p.pieces.len() <= 7 + MAX_ON_SUPPORT * 3, "{}", p.pieces.len());
    }
}
