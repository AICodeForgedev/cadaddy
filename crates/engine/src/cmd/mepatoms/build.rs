//! The atoms in the model (`model.build`): the electrical runs of the spec stitched end to end,
//! each cut into its pieces, the boxes at the devices, and every piece one element with its
//! properties, its 3D body and what it connects to; then the count index.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, EntityKind, Handle, Mesh, MeshFace, RawTag, Space};
use cadaddy_geom::{Bounds2, Vec2, Vec3};
use cadaddy_walk3d::{BuildingSpec, Made, MepKind, MepRun};
use serde_json::{Value, json};

use super::super::propfill::WithNote;
use super::{
    Atom, BoxRule, Pieces, WireOpts, X3, bury, cable_pieces, large_conductors, raceway_pieces, raceway_pieces_ending, rule_source, rules, trade_size,
    wires_with,
};

/// Most runs, devices and atoms the build makes (hostile specs).
const MAX_RUNS: usize = 50_000;
const MAX_DEVICES: usize = 100_000;
const MAX_ATOMS: usize = 1_500_000;
/// Most levels the supports pass looks at.
const MAX_LEVELS_LOOKED: usize = 500;
/// Most floor elements read for the structure over a level (Q6747).
const MAX_FLOORS_LOOKED: usize = 20_000;
/// Sides of a stick's or a cable's tube.
pub(crate) const SIDES: u32 = 8;

/// A device's box in the making: where it is, which way its face looks, and its device.
/// A device the build gives no box: where a run enters it.
struct Bare {
    device: Handle,
    level: String,
    circuit: String,
    entry: Vec3,
    /// A wall device's back (its body's middle on the side of its wall, at its entry's height):
    /// its run comes to it in the wall behind it (Q6867) and through the back into it.
    back: Option<Vec3>,
    /// A luminaire whose type carries its own junction box: its leads are spliced in it (Q6349).
    leads: bool,
}

/// The boxless device a run's end at `p` is at: within `touch` of its entry (or its back), on
/// its level, of the run's circuit (`circuit`; `None`: any circuit, a routed run's end), the
/// nearest.
fn touched_bare(bare: &[Bare], level: &str, p: Vec3, touch: f64, circuit: Option<&str>) -> Option<Handle> {
    touched_bare_at(bare, level, p, touch, circuit).map(|b| b.device)
}

fn touched_bare_at<'a>(bare: &'a [Bare], level: &str, p: Vec3, touch: f64, circuit: Option<&str>) -> Option<&'a Bare> {
    bare.iter()
        .filter(|b| b.level.eq_ignore_ascii_case(level) && circuit.is_none_or(|c| !c.is_empty() && on_circuit(&b.circuit, c)))
        .map(|b| (b, super::dist(b.entry, p).min(b.back.map_or(f64::INFINITY, |q| super::dist(q, p)))))
        .filter(|(_, d)| *d <= touch)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(b, _)| b)
}

/// A wall device's back at height `z` (Q6867): its plan box's middle moved back along `out` (its
/// face's outward direction) by half its depth across the face.
fn back_of(plan: &Bounds2, out: Option<Vec2>, z: f64) -> Option<Vec3> {
    let o = out.filter(|o| o.is_finite() && o.len() > 1e-9)?;
    let o = o * (1.0 / o.len());
    let c = plan.center();
    let depth = (plan.max - plan.min).dot(Vec2::new(o.x.abs(), o.y.abs()));
    let b = c - o * (depth / 2.0);
    (b.is_finite() && z.is_finite()).then(|| Vec3::new(b.x, b.y, z))
}

/// A routed run's end at a wall device it was routed to in the wall behind it (Q6867): on through
/// the device's back (`back`) at the end's height, square out of the wall into it.
fn into_back(pts: &mut Vec<Vec3>, end: usize, back: Option<Vec3>, upf: f64) {
    let Some(b) = back else { return };
    let tiny = upf / 192.0;
    let Some(p) = (if end == 0 { pts.first() } else { pts.last() }).copied() else { return };
    let q = Vec3::new(b.x, b.y, p.z);
    if Vec2::new(p.x, p.y).dist(Vec2::new(q.x, q.y)) <= tiny || !q.is_finite() {
        return;
    }
    if end == 0 {
        pts.insert(0, q);
    } else {
        pts.push(q);
    }
}

struct DevBox {
    device: Handle,
    level: String,
    circuit: String,
    /// The point a run enters it at (its top centre; a floor box's: its centre).
    entry: Vec3,
    /// Its top's long way (plan unit vector), width there and height (sheet units): where the
    /// knockouts of the runs entering it stand side by side (Q6552).
    along: Vec2,
    width: f64,
    height: f64,
    atom: usize,
    /// The device's own top centre: where the router ends the device's runs (a gang box sits
    /// at its first device; the others' runs end at their own device).
    at: Vec3,
    /// Where the documents draw the device when an earlier build moved it for the field (Q6252):
    /// a route read or laid before the move still ends there.
    drawn: Option<Vec3>,
    /// What kind of box it takes (`receptacle`, `switch`, `luminaire`…, [`box_kind`]): what
    /// its conductors are spliced to (Q6349).
    family: &'static str,
}

/// A device's pigtail (Q6243): its size and count, the circuit conductor it is spliced to, why.
struct Pigtail {
    size: String,
    landing: String,
    count: u32,
    why: String,
}

/// Equipment fed in its own wiring compartment (no box of ours): where its runs end in it.
struct DirectDev {
    device: Handle,
    level: String,
    circuit: String,
    at: Vec3,
    /// A wall-hung one's back (Q6867, as [`Bare::back`]).
    back: Option<Vec3>,
}

/// A gear element (a panel) a home run can end at.
struct Gear {
    handle: Handle,
    level: String,
    tag: String,
    /// Its kind (`panel`, `condensing unit`): distribution gear takes no whip (Q6748).
    kind: String,
    plan: Bounds2,
    /// Its can's height, feet (a conductor's makeup down it to the breaker).
    height_ft: Option<f64>,
    /// Its can's bottom and top (sheet units), when its body is a mesh.
    z: Option<(f64, f64)>,
}

/// A run's 3D path (sheet units) and what it is.
#[derive(Clone, Debug)]
struct Path3 {
    pts: Vec<Vec3>,
    run: usize,
}

/// One stitched run: its path, its runs, and the nodes at its ends.
struct Chain {
    pts: Vec<Vec3>,
    runs: Vec<usize>,
    ends: [usize; 2],
}

/// A run's group: the runs that may join end to end (one system, level and circuit).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GroupKey {
    system: String,
    level: String,
    circuit_tag: String,
    cable: bool,
    /// Below the slab or in the earth: its own raceway (the underground method), not the one
    /// above the floor.
    buried: bool,
    /// Its callout asks for steel elbows and risers.
    steel: bool,
    /// Buried work called for as several conduits on one route (`TWO (2) …`): each copy is its
    /// own raceway, not runs meeting in a box.
    copy: usize,
}

/// What a group's runs are: raceway material or cable kind, circuit, conductors, and sources.
#[derive(Clone, Default)]
struct Method {
    cable: bool,
    /// `EMT`… or `NM`…
    name: String,
    source: Source,
    circuit: String,
    panel: String,
    conductors: String,
    conductors_source: Source,
    /// The circuits a homerun or a shared raceway holds, each its own label (its tag's
    /// `circuits`, `LP-1,3, LP-5`), when it holds more than one: `circuit` is then the panel
    /// and every number in one label, which names none of them.
    circuits: String,
    estimated: bool,
    /// Routed by [`super::super::conduitroute`]: its ends land on their boxes' entries.
    routed: bool,
    /// A low-voltage pathway's outlets (its own, and the one it joins): its ends land in their
    /// boxes only, whatever circuit a box is on.
    devices: Vec<Handle>,
    /// A feeder's run (`mep.feeders` index): its conductors are the feeder's, landing on gear.
    feeder: Option<usize>,
    /// Below the slab or in the earth ([`GroupKey::buried`]).
    buried: bool,
}

/// Whether a box on circuit `boxc` is on a run's `circuit`: the same, or one of a homerun's list
/// (`LP1-1,3,5` holds `LP1-3`).
fn on_circuit(boxc: &str, circuit: &str) -> bool {
    if boxc == circuit {
        return true;
    }
    let split = |c: &str| -> Option<(String, Vec<String>)> {
        let (p, n) = c.trim().split_once('-')?;
        let nums: Vec<String> = n.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(64).collect();
        (!p.trim().is_empty() && !nums.is_empty()).then(|| (p.trim().to_ascii_uppercase(), nums))
    };
    match (split(boxc), split(circuit)) {
        (Some((pb, nb)), Some((pc, nc))) => pb == pc && nb.iter().all(|n| nc.contains(n)),
        _ => false,
    }
}

/// A wall device that may share a box with its neighbours (rules `gang`): its level, its
/// family, its wall face's direction, its plan centre and its height (sheet units).
pub(crate) struct GangSpot {
    pub level: String,
    pub family: String,
    pub normal: Vec2,
    pub at: Vec2,
    pub z: f64,
}

/// Most neighbour pairs looked at when ganging (hostile specs).
const MAX_GANG_PAIRS: usize = 4_000_000;
/// Most devices one gang keynote joins on a level, and most sets (rooms) each looks through.
const MAX_KEYED: usize = 20_000;
const MAX_HEADS: usize = 64;

/// The union-find root of `i` (path halving, bounded).
fn gang_root(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..64 {
        let Some(&p) = parent.get(i) else { break };
        if p == i {
            break;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = gp;
        }
        i = gp;
    }
    i
}

/// The devices that share a box: groups (indices into `spots`) of two or more of one family on
/// one level and one wall face, each within `reach` along the wall of a neighbour, `height` of
/// its mounting height and `face` across the face, and that `may_share` lets share one (Q6746:
/// not across a wall between them, a device placed by hand only side by side); a group longer
/// than `max` is cut into boxes of `max` in order along the wall.
pub(crate) fn gang_groups(
    spots: &[GangSpot],
    reach: f64,
    height: f64,
    face: f64,
    max: usize,
    may_share: &dyn Fn(usize, usize) -> bool,
) -> Vec<Vec<usize>> {
    if max < 2 || !(reach.is_finite() && reach > 0.0) {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..spots.len()).collect();
    let mut buckets: BTreeMap<(String, &str), Vec<usize>> = BTreeMap::new();
    for (i, sp) in spots.iter().enumerate() {
        if sp.at.x.is_finite() && sp.at.y.is_finite() && sp.z.is_finite() && sp.normal.len() > 1e-9 {
            buckets.entry((sp.level.to_ascii_lowercase(), sp.family.as_str())).or_default().push(i);
        }
    }
    let x_of = |i: &usize| spots.get(*i).map_or(0.0, |s| s.at.x);
    let mut pairs = 0usize;
    for list in buckets.values_mut() {
        list.sort_by(|a, b| x_of(a).total_cmp(&x_of(b)));
        for (k, &i) in list.iter().enumerate() {
            let Some(a) = spots.get(i) else { continue };
            for &j in list.iter().skip(k + 1) {
                let Some(b) = spots.get(j) else { continue };
                if b.at.x - a.at.x > reach || pairs >= MAX_GANG_PAIRS {
                    break;
                }
                pairs += 1;
                let (na, nb) = (a.normal * (1.0 / a.normal.len()), b.normal * (1.0 / b.normal.len()));
                let d = b.at - a.at;
                if na.dot(nb) > 0.9 && (b.z - a.z).abs() <= height && d.dot(na.perp()).abs() <= reach && d.dot(na).abs() <= face && may_share(i, j) {
                    let (ra, rb) = (gang_root(&mut parent, i), gang_root(&mut parent, j));
                    if ra != rb
                        && let Some(x) = parent.get_mut(ra.max(rb))
                    {
                        *x = ra.min(rb);
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..spots.len() {
        let r = gang_root(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut out = Vec::new();
    for (_, mut g) in groups.into_iter().filter(|(_, g)| g.len() >= 2) {
        let along = g.first().and_then(|i| spots.get(*i)).map_or(Vec2::new(1.0, 0.0), |s| (s.normal * (1.0 / s.normal.len())).perp());
        let at = |i: &usize| spots.get(*i).map_or(0.0, |s| s.at.dot(along));
        g.sort_by(|a, b| at(a).total_cmp(&at(b)));
        out.extend(g.chunks(max).filter(|c| c.len() >= 2).map(<[usize]>::to_vec));
    }
    out
}

/// The groups of [`gang_groups`] joined by the keynotes that say to gang devices: devices of one
/// level sharing a key (`keys`, parallel to `spots`; empty: none) are one box however far apart,
/// when their families may share one (the same family, or both of `power`: power and low voltage
/// never share one) and `may_share` lets them (Q6746: never across a wall between them, so one
/// key in every room of a level gangs each room's own devices); cut into boxes of `max` along
/// the wall as before. Each group with the key that joined it (none: ganged by distance alone).
pub(crate) fn keyed_groups(
    spots: &[GangSpot],
    keys: &[String],
    groups: Vec<Vec<usize>>,
    power: &[String],
    max: usize,
    may_share: &dyn Fn(usize, usize) -> bool,
) -> Vec<(Vec<usize>, Option<String>)> {
    let keyed = |i: usize| keys.get(i).filter(|k| !k.trim().is_empty());
    if max < 2 || !(0..spots.len()).any(|i| keyed(i).is_some()) {
        return groups.into_iter().map(|g| (g, None)).collect();
    }
    let mut parent: Vec<usize> = (0..spots.len()).collect();
    let join = |parent: &mut [usize], a: usize, b: usize| {
        let (ra, rb) = (gang_root(parent, a), gang_root(parent, b));
        if ra != rb
            && let Some(x) = parent.get_mut(ra.max(rb))
        {
            *x = ra.min(rb);
        }
    };
    for g in &groups {
        for w in g.windows(2) {
            if let [a, b] = w {
                join(&mut parent, *a, *b);
            }
        }
    }
    let mixes = |a: &str, b: &str| a == b || (power.iter().any(|p| p == a) && power.iter().any(|p| p == b));
    let mut by_key: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for i in 0..spots.len() {
        if let (Some(k), Some(sp)) = (keyed(i), spots.get(i)) {
            by_key.entry((sp.level.to_ascii_lowercase(), k.clone())).or_default().push(i);
        }
    }
    let mut joined_by: BTreeMap<usize, String> = BTreeMap::new();
    let mut looked = 0usize;
    for ((_, k), list) in by_key.iter().take(MAX_GANG_PAIRS) {
        // The first device of each set the key joins (one a room); each next device joins the
        // first set it may share a box with, else starts one.
        let mut heads: Vec<usize> = Vec::new();
        for &j in list.iter().take(MAX_KEYED) {
            let Some(b) = spots.get(j) else { continue };
            let head = heads.iter().take(MAX_HEADS).copied().find(|&h| {
                looked += 1;
                looked <= MAX_GANG_PAIRS && spots.get(h).is_some_and(|a| mixes(&a.family, &b.family)) && may_share(h, j)
            });
            match head {
                Some(h) => {
                    join(&mut parent, h, j);
                    joined_by.insert(h, k.clone());
                }
                None => heads.push(j),
            }
        }
    }
    let mut out_groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..spots.len() {
        let r = gang_root(&mut parent, i);
        out_groups.entry(r).or_default().push(i);
    }
    let mut out = Vec::new();
    for (_, mut g) in out_groups.into_iter().filter(|(_, g)| g.len() >= 2) {
        let key = g.iter().find_map(|i| joined_by.get(i)).cloned();
        let along = g.first().and_then(|i| spots.get(*i)).map_or(Vec2::new(1.0, 0.0), |s| (s.normal * (1.0 / s.normal.len().max(1e-9))).perp());
        let at = |i: &usize| spots.get(*i).map_or(0.0, |s| s.at.dot(along));
        g.sort_by(|a, b| at(a).total_cmp(&at(b)));
        out.extend(g.chunks(max).filter(|c| c.len() >= 2).map(|c| (c.to_vec(), key.clone())));
    }
    out
}

/// A wall device's face direction (`face_normal`, older models' `host_face`), unit length.
fn face_of(ps: &Props) -> Option<Vec2> {
    ["face_normal", "host_face"].iter().find_map(|k| {
        let t = ps.get(k).map(Prop::text)?;
        let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y] if x.is_finite() && y.is_finite() && x.hypot(y) > 1e-9 => Some(Vec2::new(x, y) * (1.0 / x.hypot(y))),
            _ => None,
        }
    })
}

/// Whether segment `p`-`q` runs into the polygon `poly` (crosses or touches an edge, or lies
/// inside it).
fn segment_crosses(poly: &[Vec2], p: Vec2, q: Vec2) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let on = |a: Vec2, b: Vec2, c: Vec2| c.x >= a.x.min(b.x) && c.x <= a.x.max(b.x) && c.y >= a.y.min(b.y) && c.y <= a.y.max(b.y);
    let meets = |a: Vec2, b: Vec2| {
        let (d1, d2, d3, d4) = (cross(a, b, p), cross(a, b, q), cross(p, q, a), cross(p, q, b));
        ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
            || (d1 == 0.0 && on(a, b, p))
            || (d2 == 0.0 && on(a, b, q))
            || (d3 == 0.0 && on(p, q, a))
            || (d4 == 0.0 && on(p, q, b))
    };
    if (0..n).any(|i| match (poly.get(i), poly.get((i + 1) % n)) {
        (Some(a), Some(b)) => meets(*a, *b),
        _ => false,
    }) {
        return true;
    }
    // Wholly inside: its middle is (even-odd).
    let m = (p + q) * 0.5;
    let mut inside = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a.y > m.y) != (b.y > m.y) && m.x < (b.x - a.x) * (m.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// The 3D path of a run: its plan points at their segments' heights (a change of height is a
/// vertical leg at the corner); a riser straight up from its bottom to its top.
pub(crate) fn run_path(r: &MepRun, base_z: f64, upf: f64) -> Vec<Vec3> {
    let z = |i: usize| base_z + r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0) * upf;
    if let Some(top) = r.top_ft {
        let Some(p) = r.points.first() else { return Vec::new() };
        let bot = r.bottoms_ft.first().copied().unwrap_or(0.0);
        if !(top.is_finite() && bot.is_finite() && top > bot) {
            return Vec::new();
        }
        return vec![Vec3::new(p[0], p[1], base_z + bot * upf), Vec3::new(p[0], p[1], base_z + top * upf)];
    }
    let mut out: Vec<Vec3> = Vec::new();
    for (i, w) in r.points.windows(2).enumerate().take(super::MAX_PIECES) {
        if let [a, b] = w {
            let zi = z(i);
            // A zero-length segment (a riser between the heights around it) adds no point of
            // its own: the path's end is the box's top, not that point twice.
            for q in [Vec3::new(a[0], a[1], zi), Vec3::new(b[0], b[1], zi)] {
                if out.last().is_none_or(|l| super::dist(*l, q) > 1e-9) {
                    out.push(q);
                }
            }
        }
    }
    out.retain(|p| p.is_finite());
    out
}

/// End points within `tol` of each other are one node.
struct Nodes {
    tol: f64,
    grid: HashMap<(i64, i64, i64), Vec<usize>>,
    at: Vec<Vec3>,
    members: Vec<Vec<(usize, usize)>>,
}

impl Nodes {
    fn new(tol: f64) -> Self {
        Nodes { tol: tol.max(1e-9), grid: HashMap::new(), at: Vec::new(), members: Vec::new() }
    }
    fn cell(&self, p: Vec3) -> (i64, i64, i64) {
        let c = |v: f64| (v / self.tol).floor().clamp(-1e15, 1e15) as i64;
        (c(p.x), c(p.y), c(p.z))
    }
    fn node(&mut self, p: Vec3, member: (usize, usize)) -> usize {
        let (cx, cy, cz) = self.cell(p);
        let mut found = None;
        'look: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for &n in self.grid.get(&(cx + dx, cy + dy, cz + dz)).into_iter().flatten() {
                        if self.at.get(n).is_some_and(|q| super::dist(*q, p) <= self.tol) {
                            found = Some(n);
                            break 'look;
                        }
                    }
                }
            }
        }
        let n = found.unwrap_or_else(|| {
            let n = self.at.len();
            self.at.push(p);
            self.members.push(Vec::new());
            self.grid.entry((cx, cy, cz)).or_default().push(n);
            n
        });
        if let Some(m) = self.members.get_mut(n) {
            m.push(member);
        }
        n
    }
    fn degree(&self, n: usize) -> usize {
        self.members.get(n).map_or(0, Vec::len)
    }
}

/// Most segment pairs one group's raceway is compared over when it is laid once (hostile specs).
const MAX_ONCE_PAIRS: usize = 4_000_000;
/// Two pieces of raceway this close to parallel (the sine of the angle between them) lie on one
/// line when they are also within the joint tolerance of it.
const ONCE_PARALLEL: f64 = 0.01;

/// What laying a group's raceway once took out: the stretches another of its runs already ran,
/// their length (sheet units), and the runs split where another leaves them (a junction there).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Once {
    stretches: usize,
    removed: f64,
    tees: usize,
}

/// What laying one group's raceway once left: its pieces, what went, and where its cut runs
/// ended as routed (another group's run ending at one of them still meets this group there).
struct Laid {
    paths: Vec<Path3>,
    once: Once,
    cut_ends: Vec<Vec3>,
}

/// The distance from `p` to the piece `a`–`b`, and where along it (0 at `a`, its length at `b`).
fn along(p: Vec3, a: Vec3, b: Vec3) -> (f64, f64) {
    let l = super::dist(a, b);
    if !(l.is_finite() && l > 1e-12) {
        return (super::dist(p, a), 0.0);
    }
    let d = (b - a) * (1.0 / l);
    let t = (p - a).dot(d).clamp(0.0, l);
    (super::dist(p, a + d * t), t)
}

/// One circuit's raceway laid once along each route (Q6245): the conductors of a circuit that
/// run one way together are in one raceway (NEC 300.3(B)), so where a later run of the group
/// runs a stretch an earlier one already runs (two legs of the circuit's tree leaving one box the
/// same way, the same leg routed twice) that stretch goes from the later run, and the runs are
/// split where one leaves another (three ends meet there: the junction box [`stitch`] finds).
/// The paths in order (each cut into the pieces left of it), what went, and the cut runs' ends.
fn lay_once(paths: Vec<Path3>, tol: f64) -> Laid {
    let tol = if tol.is_finite() && tol > 0.0 { tol } else { 1e-6 };
    let mut kept: Vec<(Vec3, Vec3)> = Vec::new();
    let mut out: Vec<Path3> = Vec::new();
    let mut once = Once::default();
    // Where the cut runs end (as drawn, and their new ends): another run passing one is split.
    let mut ends: Vec<Vec3> = Vec::new();
    let mut cut_ends: Vec<Vec3> = Vec::new();
    let mut pairs = 0usize;
    for p in paths {
        // Each piece of it: what of it no earlier run runs (its free stretches, along it), and
        // what went.
        let mut segs: Vec<(Vec3, Vec3, f64, Vec<(f64, f64)>, usize)> = Vec::new();
        for w in p.pts.windows(2) {
            let &[a, b] = w else { continue };
            let l = super::dist(a, b);
            if !(l.is_finite() && l > 1e-9) {
                // (A point twice: kept as the run has it.)
                segs.push((a, b, 0.0, Vec::new(), 0));
                continue;
            }
            let d = (b - a) * (1.0 / l);
            // The stretches of this piece an earlier run runs.
            let mut cover: Vec<(f64, f64)> = Vec::new();
            for &(ka, kb) in &kept {
                pairs += 1;
                if pairs > MAX_ONCE_PAIRS {
                    break;
                }
                let kl = super::dist(ka, kb);
                if !(kl.is_finite() && kl > 1e-9) {
                    continue;
                }
                let e = (kb - ka) * (1.0 / kl);
                if d.cross(e).len() > ONCE_PARALLEL {
                    continue;
                }
                // On one line: both ends of the earlier piece within the tolerance of this one's line.
                let off = |q: Vec3| {
                    let t = (q - a).dot(d);
                    (super::dist(q, a + d * t), t)
                };
                let ((da, ta), (db, tb)) = (off(ka), off(kb));
                if da > tol || db > tol {
                    continue;
                }
                let (lo, hi) = (ta.min(tb).max(0.0), ta.max(tb).min(l));
                if hi - lo > tol {
                    cover.push((lo, hi));
                }
            }
            cover.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut merged: Vec<(f64, f64)> = Vec::new();
            for (lo, hi) in cover {
                match merged.last_mut() {
                    Some(m) if lo <= m.1 + tol => m.1 = m.1.max(hi),
                    _ => merged.push((lo, hi)),
                }
            }
            // What is left of it: the stretches between, longer than the tolerance (no stub).
            let mut free: Vec<(f64, f64)> = Vec::new();
            let mut at = 0.0;
            for &(lo, hi) in &merged {
                if lo - at > tol {
                    free.push((at, lo));
                }
                at = at.max(hi);
            }
            if l - at > tol {
                free.push((at, l));
            }
            segs.push((a, b, l, free, merged.len()));
        }
        // A rise out of a box or a drop into one is each raceway's own (one conduit in, one out
        // of a box, each in its own knockout), unless the run goes on along the other beyond it:
        // then the two leave the box as one.
        let vertical = |a: Vec3, b: Vec3| Vec2::new(a.x - b.x, a.y - b.y).len() <= tol && (a.z - b.z).abs() > tol;
        let whole =
            |seg: &(Vec3, Vec3, f64, Vec<(f64, f64)>, usize)| seg.3.len() == 1 && seg.3.first().is_some_and(|f| f.0 <= tol && f.1 >= seg.2 - tol);
        let starts_covered = |seg: &(Vec3, Vec3, f64, Vec<(f64, f64)>, usize)| seg.2 > 0.0 && seg.3.first().is_none_or(|f| f.0 > tol);
        let ends_covered = |seg: &(Vec3, Vec3, f64, Vec<(f64, f64)>, usize)| seg.2 > 0.0 && seg.3.last().is_none_or(|f| f.1 < seg.2 - tol);
        let carried: Vec<bool> = (0..segs.len())
            .map(|i| {
                let Some(seg) = segs.get(i) else { return true };
                if seg.2 <= 0.0 || whole(seg) || !vertical(seg.0, seg.1) {
                    return true;
                }
                // The next piece of length after it, and the one before it.
                let next = segs.iter().skip(i + 1).find(|x| x.2 > 0.0);
                let prev = segs.iter().take(i).rev().find(|x| x.2 > 0.0);
                next.is_some_and(|x| !vertical(x.0, x.1) && starts_covered(x)) || prev.is_some_and(|x| !vertical(x.0, x.1) && ends_covered(x))
            })
            .collect();
        for (seg, keep_cut) in segs.iter_mut().zip(&carried) {
            if !keep_cut {
                seg.3 = vec![(0.0, seg.2)];
            }
        }
        let mut cut = false;
        let mut cur: Vec<Vec3> = p.pts.first().copied().into_iter().collect();
        let mut pieces: Vec<Vec<Vec3>> = Vec::new();
        for (a, b, l, free, stretches) in segs {
            if l <= 0.0 {
                if cur.last().is_some_and(|q| super::dist(*q, a) <= 1e-9) {
                    cur.push(b);
                }
                continue;
            }
            let d = (b - a) * (1.0 / l);
            let gone = l - free.iter().map(|(x, y)| y - x).sum::<f64>();
            if gone > tol {
                once.stretches += stretches.max(1);
                once.removed += gone;
                cut = true;
            }
            let mut free_to = 0.0;
            for (n, (lo, hi)) in free.iter().copied().enumerate() {
                let (pa, pb) = if lo <= 0.0 && hi >= l { (a, b) } else { (a + d * lo, a + d * hi) };
                if n > 0 || lo > tol || cur.is_empty() {
                    // A stretch went before this one: the piece so far ends, a new one starts.
                    if cur.len() >= 2 {
                        pieces.push(std::mem::take(&mut cur));
                    }
                    cur = vec![pa];
                }
                cur.push(pb);
                kept.push((pa, pb));
                free_to = hi;
            }
            if free.is_empty() || l - free_to > tol {
                // It ends in a stretch another run runs: the next piece starts at its end.
                if cur.len() >= 2 {
                    pieces.push(std::mem::take(&mut cur));
                }
                cur = vec![b];
            }
        }
        if !cut {
            // Nothing of it run twice: the run as it is, point for point.
            out.push(p);
            continue;
        }
        if cur.len() >= 2 {
            pieces.push(cur);
        }
        ends.extend(p.pts.first().copied());
        ends.extend(p.pts.last().copied());
        cut_ends.extend(p.pts.first().copied());
        cut_ends.extend(p.pts.last().copied());
        for pc in &pieces {
            ends.extend(pc.first().copied());
            ends.extend(pc.last().copied());
        }
        out.extend(pieces.into_iter().map(|pts| Path3 { pts, run: p.run }));
    }
    if ends.is_empty() {
        return Laid { paths: out, once, cut_ends };
    }
    // A run another's cut end lies on (not at its own ends) is split there.
    let mut split: Vec<Path3> = Vec::with_capacity(out.len());
    for p in out {
        let last = p.pts.len().saturating_sub(1);
        let (first_pt, last_pt) = (p.pts.first().copied(), p.pts.last().copied());
        // At one of its own ends (a point twice there included): no split.
        let own_end = |q: Vec3| [first_pt, last_pt].iter().flatten().any(|e| super::dist(*e, q) <= tol);
        // Where a cut run's end lies on it (inside a piece, or on a corner that isn't its end).
        let splits_at = |i: usize, a: Vec3, b: Vec3| -> Vec<f64> {
            let l = super::dist(a, b);
            if !(l.is_finite() && l > tol) {
                return Vec::new();
            }
            let mut at: Vec<f64> = ends
                .iter()
                .filter(|q| !own_end(**q))
                .filter_map(|q| {
                    let (dd, t) = along(*q, a, b);
                    let inner = t > tol && t < l - tol || t >= l - tol && i + 1 < last;
                    (dd <= tol && inner).then_some(t)
                })
                .collect();
            at.sort_by(f64::total_cmp);
            at.dedup_by(|x, y| (*x - *y).abs() <= tol);
            at
        };
        if !p.pts.windows(2).enumerate().any(|(i, w)| matches!(w, &[a, b] if !splits_at(i, a, b).is_empty())) {
            split.push(p);
            continue;
        }
        let mut cur: Vec<Vec3> = Vec::new();
        let mut parts: Vec<Vec<Vec3>> = Vec::new();
        for (i, w) in p.pts.windows(2).enumerate() {
            let &[a, b] = w else { continue };
            if cur.is_empty() {
                cur.push(a);
            }
            let l = super::dist(a, b);
            let at = splits_at(i, a, b);
            let d = if l > 1e-9 { (b - a) * (1.0 / l) } else { Vec3::new(0.0, 0.0, 0.0) };
            for &t in &at {
                let q = if t >= l - tol { b } else { a + d * t };
                cur.push(q);
                if cur.len() >= 2 {
                    parts.push(std::mem::take(&mut cur));
                    once.tees += 1;
                }
                cur.push(q);
            }
            if at.is_empty() || cur.last().is_none_or(|q| super::dist(*q, b) > 1e-9) {
                cur.push(b);
            }
        }
        if cur.len() >= 2 {
            parts.push(cur);
        }
        split.extend(parts.into_iter().map(|pts| Path3 { pts, run: p.run }));
    }
    Laid { paths: split, once, cut_ends }
}

/// Runs joined where exactly two ends meet: each chain goes from a free end, a junction (three
/// or more ends), a box (`breaks`: a device's box at the node, which the runs end in) or itself
/// (a loop) to the next.
fn stitch(paths: &[Path3], tol: f64, breaks: &dyn Fn(Vec3, usize, bool) -> bool) -> (Vec<Chain>, Nodes, Vec<bool>) {
    let mut nodes = Nodes::new(tol);
    let mut ends: Vec<[usize; 2]> = Vec::with_capacity(paths.len());
    for (i, p) in paths.iter().enumerate() {
        let (Some(a), Some(b)) = (p.pts.first().copied(), p.pts.last().copied()) else {
            ends.push([usize::MAX, usize::MAX]);
            continue;
        };
        let na = nodes.node(a, (i, 0));
        let nb = nodes.node(b, (i, 1));
        ends.push([na, nb]);
    }
    // Whether a run leaves the node straight up or down (a drop).
    let vertical = |n: usize| {
        nodes.members.get(n).into_iter().flatten().any(|&(i, e)| {
            let Some(p) = paths.get(i) else { return false };
            let k = p.pts.len();
            let (a, b) = if e == 0 { (p.pts.first(), p.pts.get(1)) } else { (p.pts.get(k.wrapping_sub(2)), p.pts.last()) };
            a.zip(b).is_some_and(|(a, b)| Vec2::new(a.x - b.x, a.y - b.y).len() <= tol && (a.z - b.z).abs() > tol)
        })
    };
    let brk: Vec<bool> = nodes.at.iter().enumerate().map(|(n, p)| breaks(*p, nodes.degree(n), vertical(n))).collect();
    let passes = |n: usize| nodes.degree(n) == 2 && !brk.get(n).copied().unwrap_or(false);
    let mut used = vec![false; paths.len()];
    let mut chains = Vec::new();
    let walk = |start: usize, from_end: usize, used: &mut Vec<bool>| -> Option<Chain> {
        let p = paths.get(start)?;
        let e = *ends.get(start)?;
        let mut pts = p.pts.clone();
        if from_end == 1 {
            pts.reverse();
        }
        let first = if from_end == 0 { e[0] } else { e[1] };
        let mut last = if from_end == 0 { e[1] } else { e[0] };
        if let Some(u) = used.get_mut(start) {
            *u = true;
        }
        let mut runs = vec![p.run];
        let mut guard = 0;
        while passes(last) && last != first && guard < paths.len() {
            guard += 1;
            let Some(m) = nodes.members.get(last) else { break };
            let Some(&(q, qe)) = m.iter().find(|(q, _)| !used.get(*q).copied().unwrap_or(true)) else { break };
            let (Some(qp), Some(qends)) = (paths.get(q), ends.get(q)) else { break };
            let mut more = qp.pts.clone();
            if qe == 1 {
                more.reverse();
            }
            pts.extend(more.into_iter().skip(1));
            last = if qe == 0 { qends[1] } else { qends[0] };
            runs.push(qp.run);
            if let Some(u) = used.get_mut(q) {
                *u = true;
            }
        }
        Some(Chain { pts, runs, ends: [first, last] })
    };
    // From every end that doesn't pass straight on, then what is left (loops).
    for i in 0..paths.len() {
        for end in 0..2 {
            if used.get(i).copied().unwrap_or(true) {
                break;
            }
            let n = ends.get(i).map_or(usize::MAX, |e| if end == 0 { e[0] } else { e[1] });
            if n != usize::MAX && !passes(n) {
                chains.extend(walk(i, end, &mut used));
            }
        }
    }
    for i in 0..paths.len() {
        if !used.get(i).copied().unwrap_or(true) && ends.get(i).is_some_and(|e| e[0] != usize::MAX) {
            chains.extend(walk(i, 0, &mut used));
        }
    }
    (chains, nodes, brk)
}

// ─── Bodies ──────────────────────────────────────────────────────────────────

/// A tube from `a` to `b` of radius `r` (any direction), with end caps.
pub(crate) fn tube(m: &mut Mesh, a: Vec3, b: Vec3, r: f64, sides: u32) {
    let d = b - a;
    let len = d.len();
    if !(len > 1e-9 && r > 1e-9 && a.is_finite() && b.is_finite()) {
        return;
    }
    let u = d * (1.0 / len);
    let helper = if u.z.abs() < 0.9 { Vec3::Z } else { X3 };
    let n1 = u.cross(helper);
    let n1 = n1 * (1.0 / n1.len().max(1e-12));
    let n2 = u.cross(n1);
    let sides = sides.clamp(3, 32);
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for end in [a, b] {
        for k in 0..sides {
            let t = f64::from(k) * std::f64::consts::TAU / f64::from(sides);
            m.vertices.push(end + n1 * (r * t.cos()) + n2 * (r * t.sin()));
        }
    }
    for k in 0..sides {
        let j = (k + 1) % sides;
        m.faces.push(MeshFace { v: vec![base + k, base + j, base + sides + j, base + sides + k], hidden: 0 });
    }
    m.faces.push(MeshFace { v: (0..sides).rev().map(|k| base + k).collect(), hidden: 0 });
    m.faces.push(MeshFace { v: (0..sides).map(|k| base + sides + k).collect(), hidden: 0 });
}

/// A box centred at `c`: `w` along `along` (horizontal), `t` across it, `h` high.
fn block(m: &mut Mesh, c: Vec3, along: Vec2, w: f64, t: f64, h: f64) {
    let along = if along.len() > 1e-9 { along * (1.0 / along.len()) } else { Vec2::new(1.0, 0.0) };
    let half = along * (w / 2.0);
    let p = Vec2::new(c.x, c.y);
    super::super::wallgen::add_box(m, p - half, p + half, t, c.z - h / 2.0, c.z + h / 2.0);
}

/// A piece's body (sheet units).
pub(crate) fn body(a: &Atom, upf: f64) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    let r = (a.body_in.max(0.1) / 24.0) * upf;
    let dir3 = a.b - a.a;
    let dir = if dir3.len() > 1e-12 { dir3 * (1.0 / dir3.len()) } else { X3 };
    let plan = Vec2::new(dir.x, dir.y);
    match a.kind {
        "conduit" if a.path.len() < 2 => tube(&mut m, a.a, a.b, r, SIDES),
        "conduit" | "cable" | "wire" => {
            for w in a.path.windows(2).take(super::MAX_PIECES) {
                if let [p, q] = w {
                    tube(
                        &mut m,
                        *p,
                        *q,
                        r,
                        match a.kind {
                            "wire" => 3,
                            "cable" => 6,
                            _ => SIDES,
                        },
                    );
                }
            }
        }
        "coupling" | "connector" | "locknut" | "bushing" => {
            let half = (if a.kind == "coupling" { 1.0 } else { 0.4 }) / 12.0 * upf;
            tube(&mut m, a.a - dir * half, a.a + dir * half, r, SIDES);
        }
        "strap" => block(&mut m, a.a, plan, 0.75 / 12.0 * upf, r * 2.4, r * 2.4),
        // Raceway supports (Q6353): a strut channel from end to end, a rod, the small pieces.
        "strut" => {
            let s = a.body_in.max(0.5) / 12.0 * upf;
            block(&mut m, (a.a + a.b) * 0.5, plan, dir3.len(), s, s);
        }
        "rod" => tube(&mut m, a.a, a.b, r, 6),
        "strut_strap" | "riser_clamp" | "support_anchor" | "strut_nut" => {
            let s = a.body_in.max(0.1) / 12.0 * upf;
            block(&mut m, a.a, plan, s * 0.5, s, s);
        }
        // A rooftop base (Q6685): from the roof surface up to what it carries.
        "roof_support" => {
            let s = a.body_in.max(0.1) / 12.0 * upf;
            let (lo, hi) = (a.a.z.min(a.b.z), a.a.z.max(a.b.z));
            let h = (hi - lo).max(0.5 / 12.0 * upf);
            block(&mut m, Vec3::new(a.a.x, a.a.y, lo + h / 2.0), Vec2::new(1.0, 0.0), s, s, h);
        }
        "elbow" | "offset" => tube(&mut m, a.a - dir * (r * 1.5), a.a + dir * (r * 1.5), r * 1.15, SIDES),
        // A field bend is part of its stick: a thin band marks it.
        "bend" => tube(&mut m, a.a - dir * (r * 0.3), a.a + dir * (r * 0.3), r * 1.05, SIDES),
        // A value engineering scenario's own boxes, brackets, plates and fittings (Q6202).
        "box" | "bracket" | "nail_plate" | "fitting" | "firestop" => {
            let s = a.body_in.max(0.1) / 12.0 * upf;
            block(&mut m, a.a, plan, s, s * 0.5, s);
        }
        _ => {}
    }
    m
}

// ─── The build ───────────────────────────────────────────────────────────────

/// A stick's two ends as stored (`start`, `end` properties).
pub(crate) fn stick_ends(ps: &Props) -> Option<(Vec3, Vec3)> {
    let p = |k: &str| {
        let t = ps.get(k)?.text();
        let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse::<f64>().ok()).collect();
        match v[..] {
            [x, y, z] if x.is_finite() && y.is_finite() && z.is_finite() => Some(Vec3::new(x, y, z)),
            _ => None,
        }
    };
    Some((p("start")?, p("end")?))
}

/// The diameter a piece is drawn with (`body_in`), inches.
pub(crate) fn body_of(ps: &Props) -> f64 {
    ps.get("body_in").map(Prop::text).and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0 && *v < 100.0).unwrap_or(1.0)
}

/// What kind of box a device takes (none: a plumbing fixture, equipment).
pub(crate) fn box_kind(kind: &str, layer: &str) -> Option<&'static str> {
    let k = kind.replace('_', " ").to_ascii_lowercase();
    let layer = layer.to_ascii_uppercase();
    if layer.contains("PLUMB") || k.contains("plumbing") || k.contains("sprinkler") {
        return None;
    }
    Some(if k.contains("receptacle") || k.contains("outlet") && !k.contains("data") && !k.contains("voltage") {
        "receptacle"
    } else if k.contains("switch") || k.contains("dimmer") || k.contains("occupancy") {
        "switch"
    } else if k.contains("fan") {
        "fan"
    } else if k.contains("luminaire") || k.contains("light") || k.contains("fixture") || layer.contains("LIGHT") || layer.contains("LTG") {
        "luminaire"
    } else if k.contains("fire alarm") || k.contains("smoke") || k.contains("horn") || k.contains("strobe") || k.contains("pull station") {
        "fire alarm device"
    } else if k.contains("thermostat") {
        "thermostat"
    } else if k.contains("data") || k.contains("voltage") || k.contains("tel") || k.contains("tv") || k.contains("catv") {
        "low voltage outlet"
    } else if k.contains("junction") {
        "junction box"
    } else if k.contains("disconnect") {
        // A disconnect is its own enclosure: no outlet box.
        "disconnect"
    } else if k.contains("connection") {
        "equipment connection"
    } else if k == "device" {
        "device"
    } else {
        return None;
    })
}

/// The room holding a plan point on a level.
struct Rooms {
    by_level: HashMap<String, Vec<(Bounds2, Vec<Vec2>, String)>>,
}

impl Rooms {
    fn of(d: &Drawing) -> Self {
        let mut by_level: HashMap<String, Vec<(Bounds2, Vec<Vec2>, String)>> = HashMap::new();
        for r in super::super::bspec::room_elements(d).into_iter().filter(|r| r.outline.len() >= 3) {
            let label = r.number.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| r.name.trim().to_string());
            by_level.entry(r.level.to_ascii_lowercase()).or_default().push((Bounds2::from_points(r.outline.iter().copied()), r.outline, label));
        }
        Rooms { by_level }
    }
    fn at(&self, level: &str, p: Vec2) -> String {
        self.by_level
            .get(&level.to_ascii_lowercase())
            .and_then(|rs| rs.iter().find(|(b, o, _)| b.contains(p) && cadaddy_geom::point_in_polygon(o, p)))
            .map(|(_, _, l)| l.clone())
            .unwrap_or_default()
    }
}

/// The project's wiring method for branch circuits, when one is set (not the built-in).
fn wiring_method(d: &Drawing) -> Option<(String, Source)> {
    let r = d.project_rules.get(cadaddy_doc::projrules::RuleDomain::WiringMethod, "general")?;
    let v = r.active.value.trim().to_string();
    (!v.is_empty()).then(|| (v.clone(), Source::from_doc(SourceKind::Rule, &format!("project rule wiring_method/general: {v}"))))
}

/// The remedy for boxes back to back in a rated wall (Q6488): the project rule's (rules
/// `rule_domain`/`rule_key`), else the one the job's specifications or notes name, else the
/// rules' default; the source that says so and whether anything named it.
pub(crate) fn rated_box_remedy(d: &Drawing, b: &super::boxclear::BackToBack) -> (super::boxclear::Remedy, String, bool) {
    use super::boxclear::Remedy;
    let rule = cadaddy_doc::projrules::RuleDomain::parse(&b.rule_domain).and_then(|dom| d.project_rules.get(dom, b.rule_key.trim()));
    if let Some(r) = rule
        && let Some(m) = b.remedy_named(&r.active.value)
    {
        let src = format!("project rule {}/{}: {} ({})", b.rule_domain.trim(), b.rule_key.trim(), r.active.value.trim(), r.active.source.trim());
        return (m, src, true);
    }
    // Documents that forbid back-to-back devices leave the pads no choice (Q6553).
    if let Some((src, _)) = back_to_back_forbid(d, b) {
        return (Remedy::Separate, src, true);
    }
    let methods = super::super::conduitroute::Methods::stored(d);
    if let Some(m) = b.remedy_named(&methods.rated_box_remedy).filter(|_| !methods.rated_box_remedy.trim().is_empty()) {
        return (m, methods.rated_box_remedy_source.clone(), true);
    }
    let m = b.remedy_named(&b.remedy).unwrap_or(Remedy::Separate);
    (m, b.remedy_source.clone(), false)
}

/// Where back-to-back devices are forbidden (Q6553): the project rule's (rules `rule_domain`/
/// `forbid_rule_key`; one allowing them overrides the documents), else the job's documents' (a
/// general note, a keynote, a specification); the source that says so, and whether only in
/// fire-rated walls.
pub(crate) fn back_to_back_forbid(d: &Drawing, b: &super::boxclear::BackToBack) -> Option<(String, bool)> {
    let rule = cadaddy_doc::projrules::RuleDomain::parse(&b.rule_domain).and_then(|dom| d.project_rules.get(dom, b.forbid_rule_key.trim()));
    if let Some(r) = rule
        && let Some(said) = b.forbid_value(&r.active.value)
    {
        let src =
            format!("project rule {}/{}: {} ({})", b.rule_domain.trim(), b.forbid_rule_key.trim(), r.active.value.trim(), r.active.source.trim());
        return said.map(|rated_only| (src, rated_only));
    }
    let methods = super::super::conduitroute::Methods::stored(d);
    let src = methods.back_to_back_forbidden.trim();
    (!src.is_empty()).then(|| (src.to_string(), methods.back_to_back_forbidden_rated_only))
}

/// The devices an earlier build moved off a back-to-back partner (their location's correction
/// is the back-to-back rule's), put back where the documents draw them: the project's remedy
/// is now the putty pads at the drawn spots (Q6488). How many.
fn replace_back_to_back_moves(d: &mut Drawing, b2b_rules: &[&str], upf: f64) -> usize {
    let rules: Vec<&str> = b2b_rules.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    if rules.is_empty() {
        return 0;
    }
    let moved: Vec<(Handle, Vec2)> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device"))
        // A device placed or moved by hand stands where it was put (Q6722).
        .filter(|e| !super::super::overrides::hand_edited(e))
        .take(MAX_DEVICES)
        .filter_map(|e| {
            let ps = props::read(&e.common.xdata);
            let why = ps.get("correction:location").map(Prop::text)?;
            rules.iter().any(|r| why.starts_with(r)).then_some(())?;
            Some((e.handle, moved_for_field(&ps, upf)?))
        })
        .collect();
    let mut n = 0usize;
    for (h, m) in moved {
        let back = Vec3::new(-m.x, -m.y, 0.0);
        let ok = d.modify_entity(h, |e| {
            if let EntityKind::Mesh(mesh) = &mut e.kind {
                for v in mesh.vertices.iter_mut().take(100_000) {
                    *v = *v + back;
                }
            }
            let mut ps = props::read(&e.common.xdata);
            let nums =
                |p: Option<&Prop>| -> Vec<f64> { p.map(Prop::text).unwrap_or_default().split(',').filter_map(|x| x.trim().parse().ok()).collect() };
            let (design, now) = (nums(ps.get("design:location")), nums(ps.get("location")));
            if let ([x, y, dz], [_, _, z]) = (&design[..], &now[..]) {
                let src = ps.get("design:location").map(|p| p.source.clone());
                let level = (dz - z).abs() < 1e-6;
                if let Some(src) = src {
                    let mut p = Prop::new(format!("{x:.2}, {y:.2}, {z:.2}"), src);
                    p.note = None;
                    ps.set("location", p);
                }
                if level {
                    ps.remove("design:location");
                    ps.remove("correction:location");
                } else if let Some(g) = ps.get("correction:mount_height").cloned() {
                    // Still at its gang's height: that correction is the one left.
                    ps.set("correction:location", g);
                }
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
        n += usize::from(ok.is_ok());
    }
    n
}

/// The lowest and highest z of a mesh's vertices (none for an empty or non-finite one).
pub(crate) fn z_range(m: &Mesh) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in m.vertices.iter().take(1_000_000) {
        if v.z.is_finite() {
            lo = lo.min(v.z);
            hi = hi.max(v.z);
        }
    }
    (lo.is_finite() && hi.is_finite() && hi >= lo).then_some((lo, hi))
}

/// What a piece's built body says of its height (Q6592), above its level's floor `floor` (in
/// drawing units, `upf` a foot): `elevation` its bottom, and for a vertical piece (a drop, a
/// riser) or one that rises a foot or more `elevation_top` its top too. Measured off its own geometry, so a re-route that cuts
/// the piece again writes it again; `src` says where the height came from (computed for a piece
/// the router cut, the run's height source for a duct or pipe whose height was assumed).
pub(crate) fn elevation_props(z0: f64, z1: f64, floor: f64, upf: f64, vertical: bool, src: &Source) -> Vec<(&'static str, Prop)> {
    if !(z0.is_finite() && z1.is_finite() && floor.is_finite() && upf.is_finite() && upf > 0.0) {
        return Vec::new();
    }
    let ft = |z: f64| ((z - floor) / upf * 100.0).round() / 100.0;
    let mut out = vec![("elevation", Prop::new(ft(z0), src.clone()).with_unit("ft").with_note("bottom, above the level"))];
    // A drop or a rise (straight, or a bent piece with a leg up or down): its top too.
    if vertical || z1 - z0 >= upf {
        out.push(("elevation_top", Prop::new(ft(z1), src.clone()).with_unit("ft").with_note("top, above the level")));
    }
    out
}

/// The tags that make an atom a built MEP element (its level, source, system, kind and part).
pub(crate) fn mep_tags(level: &str, source: Handle, system: &str, kind: &str, size: &str, item: &str, mepid: &str) -> Vec<RawTag> {
    let t = |code: i32, v: String| RawTag { code, value: v.chars().take(250).collect() };
    let mk = if kind == "cable" { "cable" } else { "conduit" };
    vec![
        t(1001, super::super::wallgen::APP.into()),
        t(1000, "mep".into()),
        t(1000, level.to_string()),
        t(1000, source.hex()),
        t(1000, format!("system:{system}")),
        t(1000, format!("kind:{mk}")),
        t(1000, format!("part:atom:{kind}")),
        t(1000, format!("size:{size}")),
        t(1000, format!("type:{item}")),
        t(1000, format!("mepid:{mepid}")),
    ]
}

/// The atoms of the spec's electrical runs and its devices' boxes, into the model; the counts.
/// Where a ceiling box's ring takes its depth from when the ceiling's boards are known.
const CEILING_RING: &str = "the ceiling's board layers as laid: the ring goes through them, its face flush with the finished ceiling (Q6806)";

pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    build_named(d, sp, &[])
}

/// [`build`] of a spec whose runs were moved out of the frame the spec stores them in (each
/// level's stacking move): `names` holds each run's name as the spec has it (its
/// [`super::super::mep::run_base`] before the move, by index), so its pieces carry the name every
/// report and edit finds the run by. A run past the list is named by its own points.
pub(crate) fn build_named(d: &mut Drawing, sp: &BuildingSpec, names: &[String]) -> Value {
    let started = web_time::Instant::now();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rl = rules();
    let rooms = Rooms::of(d);
    let wiring = wiring_method(d);
    let circuits: HashMap<&str, &cadaddy_walk3d::tags::ElementTag> =
        sp.tags.iter().filter(|t| t.kind == "circuit").map(|t| (t.id.as_str(), t)).collect();
    // The low-voltage pathways' tags (Q6203): each outlet's method and its bracket.
    let lv = super::super::conduitroute::lv::TAG_KIND;
    let pathways: HashMap<&str, &cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| t.kind == lv).map(|t| (t.id.as_str(), t)).collect();
    let field = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| {
        t.fields.get(k).map(|f| (f.value.trim().to_string(), f.source.clone())).filter(|(v, _)| !v.is_empty())
    };
    let src_of = |kind: &str, what: &str| {
        let k = match kind {
            "plan" | "schedule" | "note" | "legend" | "spec" => SourceKind::Print,
            "user" => SourceKind::User,
            "default" => SourceKind::Default,
            _ => SourceKind::Rule,
        };
        Source::from_doc(k, what)
    };

    // -- What each run is: raceway or cable, its material, circuit and conductors. --
    // Below the slab or in the earth: the spec's underground method (its wiring-methods table),
    // else the rules' underground raceway; never the method above the floor.
    let below_doc = super::super::ugplan::below_app(d).and_then(|a| {
        let (k, _) = a.methods.iter().find_map(|m| rl.raceway_named(m))?;
        let what = format!("spec {} {}: {}: {}", a.section.trim(), a.item.trim(), a.application.trim(), a.methods.join(", "));
        Some((k.to_string(), Source::from_doc(SourceKind::Print, &what)))
    });
    let below_rule = rl
        .raceways
        .get_key_value(rl.underground_raceway.as_str())
        .map(|(k, _)| (k.clone(), Source::from_doc(SourceKind::Default, &rl.underground_raceway_source)));
    let ve_feeders = super::super::valueeng::approved_feeders(d);
    // The feeders that are branch circuits of their panel (Q6749): their pieces carry the circuit.
    let branch_feeders = super::super::branchfeed::labels(sp);
    let mut paths: BTreeMap<GroupKey, (Method, Vec<Path3>)> = BTreeMap::new();
    let mut cable_circuits: BTreeSet<String> = BTreeSet::new();
    // The buried runs seen so far by their route: the next identical one is another conduit.
    let mut copies: HashMap<String, usize> = HashMap::new();
    for (i, r) in sp.mep.runs.iter().enumerate().take(MAX_RUNS) {
        let Some(sy) = sp.mep.systems.iter().find(|s| s.name == r.system).filter(|s| s.show) else { continue };
        if !matches!(sy.kind, MepKind::Conduit | MepKind::Cable) {
            continue;
        }
        // The fire alarm circuits' legs are cut on their own, end to end between the elements
        // their tags name (Q6503).
        if super::super::conduitroute::fa::is_system(&r.system) {
            continue;
        }
        let Some(level) = sp.level(&r.level) else { continue };
        let pts = run_path(r, level.elevation_ft * upf, upf);
        if pts.len() < 2 {
            continue;
        }
        let pathway = (r.system == super::super::conduitroute::lv::LV_SYSTEM)
            .then(|| r.id.split('#').next().and_then(|id| pathways.get(id)).copied())
            .flatten();
        // A feeder's run: its feeder's conductors (its schedule's), grouped by its route.
        let feeder = super::super::ugplan::is_feeder_run(r).then(|| feeder_of_run(sp, r)).flatten();
        let ctag = match (pathway, feeder) {
            // Each outlet's pathway is its own group (its own method).
            (Some(t), _) => t.id.clone(),
            (None, Some(_)) => r.source_sheet.clone(),
            (None, None) => super::super::printcond::circuit_of_run(r).unwrap_or_default().to_string(),
        };
        let tag = circuits.get(ctag.as_str()).copied();
        let estimated = r.height_source == super::super::printcond::ESTIMATED || r.system == super::super::printcond::CIRCUIT_SYSTEM;
        // A routed run (Q6152) ends at its box's top: moved onto the box's entry like an estimate.
        let routed = r.height_source == super::super::conduitroute::ROUTED;
        let (circuit, panel) = tag.map_or_else(Default::default, |t| {
            (field(t, key::CIRCUIT).map(|v| v.0).unwrap_or_default(), field(t, key::PANEL).map(|v| v.0).unwrap_or_default())
        });
        let circuits = tag
            .and_then(|t| field(t, "circuits"))
            .map(|v| super::circuit_list(&v.0))
            .filter(|l| l.len() > 1)
            .map(|l| l.join(", "))
            .unwrap_or_default();
        let (conductors, csrc) = tag.and_then(|t| field(t, key::CONDUCTORS)).map_or_else(
            || {
                (
                    super::super::printcond::DEFAULT_CONDUCTORS.to_string(),
                    Source::from_doc(SourceKind::Default, "a branch circuit's conductors where the plan prints none"),
                )
            },
            |(v, s)| {
                let what = format!("circuit {circuit}: {v}");
                (v, src_of(&s, &what))
            },
        );
        // The raceway the documents name (the circuit's, the system's), else the project's wiring
        // method, else the default; a cable system or a cable wiring method is cable.
        let named = tag.and_then(|t| field(t, "conduit")).filter(|(_, s)| s != "default");
        // A low-voltage pathway's method, as its tag says (the documents' or the rules' default).
        let named = named.or_else(|| {
            let (v, s) = field(pathway?, "conduit")?;
            Some((v, if s == "default" { "rule".to_string() } else { s }))
        });
        let from_named = named.as_ref().and_then(|(v, s)| {
            let src = || match pathway.and_then(|t| t.fields.get("method_source")) {
                Some(f) => src_of(s, &format!("low-voltage pathway: {v} ({})", f.value)),
                None => src_of(s, &format!("circuit {circuit}: {v}")),
            };
            rl.raceway_named(v).map(|(k, _)| (false, k.to_string(), src())).or_else(|| rl.cable_named(v).map(|(k, _)| (true, k.to_string(), src())))
        });
        let from_system = || {
            let words = format!("{} {}", sy.name, sy.layer);
            match sy.kind {
                MepKind::Cable => Some(rl.cable_named(&words).map_or_else(
                    || (true, "MC".to_string(), Source::from_doc(SourceKind::Default, "a homerun's cable where the documents name no other: MC")),
                    |(k, _)| (true, k.to_string(), Source::from_doc(SourceKind::Rule, &format!("system {}", sy.name))),
                )),
                _ => {
                    rl.raceway_named(&words).map(|(k, _)| (false, k.to_string(), Source::from_doc(SourceKind::Rule, &format!("system {}", sy.name))))
                }
            }
        };
        // The project's wiring method decides only what the drawings leave to it: an estimated
        // route (a drawn conduit run is conduit).
        let from_rule = || {
            let (v, s) = wiring.as_ref().filter(|_| estimated)?;
            if let Some((k, _)) = rl.cable_named(v).filter(|_| rl.raceway_named(v).is_none()) {
                return Some((true, k.to_string(), s.clone()));
            }
            rl.raceway_named(v).map(|(k, _)| (false, k.to_string(), s.clone()))
        };
        let buried = matches!(sy.kind, MepKind::Conduit) && (super::super::ugplan::ug_system(&r.system) || super::super::ugplan::below_slab(sp, r));
        let steel = buried && r.height_source.contains(super::super::ugplan::STEEL_ELLS);
        let copy = if buried && feeder.is_none() && copies.len() < MAX_RUNS {
            let n = copies.entry(format!("{}|{}|{:?}|{:?}|{:?}|{:?}", r.system, r.level, r.points, r.bottoms_ft, r.top_ft, r.size_in)).or_default();
            *n += 1;
            *n - 1
        } else {
            0
        };
        // Buried: the spec's underground method, else the raceway its buried system's own name
        // or layer says, else the rules'. A circuit's label names its raceway above the floor:
        // where it differs it is kept beside the material built, with the reason.
        let below = buried
            .then(|| {
                let (k, s) =
                    below_doc.clone().or_else(|| from_system().filter(|(c, _, _)| !c).map(|(_, k, s)| (k, s))).or_else(|| below_rule.clone())?;
                let s = match from_named.as_ref().filter(|(c, n, _)| *c || *n != k) {
                    Some((_, n, ns)) => Source::from_doc(
                        s.kind,
                        &format!(
                            "{} (below the slab; the circuit names {n}: {}, kept for above the floor)",
                            s.doc.clone().unwrap_or_default(),
                            ns.doc.clone().unwrap_or_default()
                        ),
                    ),
                    None => s,
                };
                Some((false, k, s))
            })
            .flatten();
        let (cable, name, source) = below
            .or(from_named)
            .or_else(from_system)
            .or_else(from_rule)
            .unwrap_or_else(|| (false, rl.default_raceway.clone(), Source::from_doc(SourceKind::Default, &rl.default_raceway_source)));
        if cable && !circuit.is_empty() {
            cable_circuits.insert(circuit.clone());
        }
        // A feeder an approved value engineering alternative changed: its cable, its own chain.
        let ve = (r.system == super::super::gearbuild::FEEDER_SYSTEM).then(|| ve_feeders.get(&r.source_sheet)).flatten().and_then(|(cable, why)| {
            let f = sp.mep.feeders.iter().find(|f| r.source_sheet.starts_with(&format!("feeder {} {}→", f.tag, f.from)))?;
            rl.cables.contains_key(cable).then(|| (cable.clone(), why.clone(), super::super::valueeng::feeder_makeup(f)))
        });
        let (cable, name, source, conductors, csrc, ctag) = match ve {
            Some((c, why, makeup)) => {
                let src = Source::from_doc(SourceKind::Rule, &why);
                (true, c, src.clone(), makeup, src, r.source_sheet.clone())
            }
            None => match feeder.and_then(|fi| sp.mep.feeders.get(fi)) {
                Some(f) => {
                    let doc = if f.source.is_empty() { format!("feeder {}", f.tag) } else { format!("feeder {}: {}", f.tag, f.source) };
                    // A feeder the documents leave unsized and that was sized by code or practice
                    // (Q6359) is an assumption, never print-read.
                    let kind = if f.source.trim_start().starts_with("inferred") { SourceKind::Rule } else { SourceKind::Print };
                    (cable, name, source, feeder_makeup(f), Source::from_doc(kind, &doc), ctag)
                }
                None => (cable, name, source, conductors, csrc, ctag),
            },
        };
        let panel = match feeder.and_then(|fi| sp.mep.feeders.get(fi)) {
            Some(f) => f.from.clone(),
            None => panel,
        };
        let circuit = match feeder.and_then(|fi| branch_feeders.get(&fi)) {
            Some(b) => b.label.clone(),
            None => circuit,
        };
        let key = GroupKey { system: r.system.clone(), level: level.name.clone(), circuit_tag: ctag, cable, buried, steel, copy };
        let devices: Vec<Handle> = pathway
            .map(|t| {
                ["device", "joins"]
                    .iter()
                    .filter_map(|k| t.fields.get(*k).and_then(|f| u64::from_str_radix(f.value.trim(), 16).ok()).map(Handle))
                    .collect()
            })
            .unwrap_or_default();
        let m =
            Method { cable, name, source, circuit, panel, conductors, conductors_source: csrc, circuits, estimated, routed, devices, feeder, buried };
        paths.entry(key).or_insert_with(|| (m, Vec::new())).1.push(Path3 { pts, run: i });
    }
    // The raceway the model lays for a circuit (routed or estimated), laid once along each route
    // (Q6245). Drawn conduit stays as drawn; buried copies of one route, a feeder's sets, cable
    // (each cable its own) and a low-voltage outlet's pathway are each their own.
    let joint = rl.joint_tol_in.max(0.01) / 12.0 * upf;
    let mut laid = Once::default();
    // Where a shared raceway's runs end, by level (Q6206: the homeruns' open ends meet it there
    // in a junction box).
    let mut shared_ends: BTreeMap<String, Vec<(Vec3, usize)>> = BTreeMap::new();
    for (gi, (key, (_, ps))) in paths.iter().enumerate() {
        for p in ps.iter().take(MAX_RUNS).filter(|p| sp.mep.runs.get(p.run).is_some_and(|r| r.id.contains(":shared-"))) {
            let at = shared_ends.entry(key.level.clone()).or_default();
            at.extend(p.pts.first().map(|q| (*q, gi)));
            at.extend(p.pts.last().map(|q| (*q, gi)));
        }
    }
    // Where a group's cut run ended at a shared raceway's end: the group's chain still ends
    // there, so it meets the shared raceway in its junction as it did.
    let mut meets: BTreeMap<GroupKey, Vec<Vec3>> = BTreeMap::new();
    for (gi, (key, (m, ps))) in paths.iter_mut().enumerate() {
        if key.cable || key.buried || key.copy > 0 || m.feeder.is_some() || !m.devices.is_empty() || !(m.routed || m.estimated) {
            continue;
        }
        let got = lay_once(std::mem::take(ps), joint);
        *ps = got.paths;
        laid.stretches += got.once.stretches;
        laid.removed += got.once.removed;
        laid.tees += got.once.tees;
        let others = shared_ends.get(key.level.as_str());
        let at: Vec<Vec3> =
            got.cut_ends.into_iter().filter(|q| others.is_some_and(|o| o.iter().any(|(p, g)| *g != gi && super::dist(*p, *q) <= joint))).collect();
        if !at.is_empty() {
            meets.insert(key.clone(), at);
        }
    }

    // -- The gear (panels) home runs end at. --
    let gear: Vec<Gear> = d
        .model
        .iter()
        .filter(|e| super::super::bimlook::made_tag(e, "part").is_some_and(|p| p.to_ascii_lowercase().starts_with("equipment")))
        .filter_map(|e| {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            let z = match &e.kind {
                EntityKind::Mesh(m) => {
                    let (lo, hi) = m
                        .vertices
                        .iter()
                        .take(100_000)
                        .filter(|p| p.z.is_finite())
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
                    (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi))
                }
                _ => None,
            };
            let height_ft = z.map(|(lo, hi)| (hi - lo) / upf);
            (!b.is_empty()).then(|| Gear {
                handle: e.handle,
                level: super::super::bspec::made_level(e).unwrap_or_default(),
                tag: super::super::bimlook::made_tag(e, "tag").unwrap_or_default().to_string(),
                kind: super::super::bimlook::made_tag(e, "part")
                    .and_then(|p| p.split_once(':'))
                    .map(|(_, k)| k.replace('_', " "))
                    .unwrap_or_default(),
                plan: Bounds2::from_points([b.min, b.max]),
                height_ft,
                z,
            })
        })
        .take(MAX_DEVICES)
        .collect();

    // -- The atoms: one list for the whole build, their connections by index. --
    let mut atoms: Vec<(Atom, AtomCtx)> = Vec::new();
    let mut external: Vec<(usize, Handle)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    // -- A box at each device, a ring on a wall box. --
    let mut boxes: Vec<DevBox> = Vec::new();
    // The conductors the routing brings into each device's box (its report's box fill), the
    // volume they need.
    let box_fill_src = super::super::conduitroute::rules().box_fill.source.clone();
    let box_need: HashMap<Handle, f64> = super::super::conduitroute::stored_report(d)
        .and_then(|r| r["box_fill"]["pending"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .take(MAX_DEVICES)
        .filter_map(|p| {
            let h = Handle(u64::from_str_radix(p["device"].as_str()?, 16).ok()?);
            let conds: Vec<(u32, String)> = p[key::CONDUCTORS]
                .as_array()?
                .iter()
                .take(200)
                .filter_map(|c| Some((u32::try_from(c.get(0)?.as_u64()?).ok()?, c.get(1)?.as_str()?.to_string())))
                .collect();
            let rl = super::super::conduitroute::rules();
            Some((h, super::super::conduitroute::box_volume(&conds, true, p["yoke"].as_bool().unwrap_or(false), rl)))
        })
        .collect();
    // The devices whose circuit conductors are larger than their terminals take: the pigtail
    // the routing gave each (Q6243).
    let pigtails: HashMap<Handle, Pigtail> = super::super::conduitroute::stored_report(d)
        .and_then(|r| r["box_fill"]["pending"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .take(MAX_DEVICES)
        .filter_map(|p| {
            let h = Handle(u64::from_str_radix(p["device"].as_str()?, 16).ok()?);
            let pg = p.get("pigtail")?;
            let text = |k: &str| pg[k].as_str().map(str::to_string);
            let count = pg["count"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
            Some((h, Pigtail { size: text("size")?, landing: text("landing")?, count, why: text("why").unwrap_or_default() }))
        })
        .collect();
    let mut boxes_upsized = 0usize;
    // Each box atom's stock (its knockouts), and the largest raceway landing in it (Q6243).
    let mut box_rule_at: HashMap<usize, BoxRule> = HashMap::new();
    let mut box_raceway: HashMap<usize, f64> = HashMap::new();
    // The remedy for boxes back to back in a rated wall (Q6488); pads put back what an earlier
    // build moved for the other remedy.
    let (remedy, remedy_src, remedy_named) = rated_box_remedy(d, &rl.box_clear.back_to_back);
    let pads_first = remedy == super::boxclear::Remedy::Putty;
    // The documents forbid back-to-back devices (Q6553; a project rule choosing the pads over them
    // is the project's answer): every pair in the walls they name is separated.
    let forbid = back_to_back_forbid(d, &rl.box_clear.back_to_back).filter(|_| !pads_first);
    let replaced = if pads_first {
        replace_back_to_back_moves(d, &[&rl.box_clear.back_to_back.source, &rl.box_clear.back_to_back.forbid_source], upf)
    } else {
        0
    };
    let devices: Vec<(Handle, String, Props, String, Bounds2, f64, f64)> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device"))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let (z0, z1) = m
                .vertices
                .iter()
                .take(100_000)
                .filter(|p| p.z.is_finite())
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.z), b.max(p.z)));
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            let ps = props::read(&e.common.xdata);
            // Site work's luminaires (pole lights) are wired in their poles, fed by their buried
            // runs: no outlet box.
            if ps.get(super::super::sitework::MARK).is_some() {
                return None;
            }
            (z0 <= z1 && !b.is_empty()).then(|| {
                (
                    e.handle,
                    super::super::bspec::made_level(e).unwrap_or_default(),
                    ps,
                    e.common.layer.to_string(),
                    Bounds2::from_points([b.min, b.max]),
                    z0,
                    z1,
                )
            })
        })
        .take(MAX_DEVICES)
        .collect();
    // The devices placed or moved by hand (a copy, `element.add`, a move or other override, by a
    // person or an agent, Q6722): the boxes are laid to them where they stand; no clearance,
    // jamb or gang height moves them (what it would have done is a review).
    let pinned: BTreeSet<Handle> =
        devices.iter().filter(|x| d.model.get(x.0).is_some_and(|e| super::super::overrides::hand_edited(e))).map(|x| x.0).collect();
    // The devices' spots each rule left as they stand: (device, what it would have done).
    let mut hand_kept: Vec<(Handle, String)> = Vec::new();
    // The built walls' faces, for a wall box: its front on the face of its wall.
    // The face's direction is `face_normal` (older models kept it in `host_face`, now the face's name).
    let walls = if devices.iter().any(|d| d.2.get("face_normal").or_else(|| d.2.get("host_face")).is_some()) {
        super::super::propfill::wall_footprints(d)
    } else {
        Vec::new()
    };
    // The face each wall device stands on (Q6746): its recorded face, unless it stands on the
    // wall's other face (moved across its wall by hand: a move keeps the face it was given). Its
    // box is built on the face it stands on, and the device records that face.
    let face_now: HashMap<Handle, Vec2> = devices
        .iter()
        .filter_map(|(h, level, ps, _, plan, z0, z1)| {
            let o = face_of(ps)?;
            let c = plan.center();
            let f = super::super::propfill::wall_face(&walls, level, c, super::super::propfill::HOST_SNAP_FT * upf, Some((z0 + z1) / 2.0))?;
            (f.out.dot(o) < -0.5 && (c - f.at).dot(f.out) > -f.thick / 2.0).then_some((*h, f.out))
        })
        .collect();
    let face_at = |h: &Handle, ps: &Props| face_now.get(h).copied().or_else(|| face_of(ps));
    // Another trade's devices (Q6167): a box and ring only where the documents make them ours.
    let scope = super::super::scope::decisions(d);
    let sr = super::super::scope::rules();
    // The low-voltage outlets that take a bracket, by device handle: the source that says so.
    let brackets: HashMap<Handle, String> = pathways
        .values()
        .filter(|t| t.fields.get("bracket").is_some_and(|f| f.value == "yes"))
        .filter_map(|t| {
            let h = t.fields.get("device").and_then(|f| u64::from_str_radix(f.value.trim(), 16).ok())?;
            let src = t.fields.get("bracket_source").map(|f| f.value.clone()).filter(|v| !v.is_empty());
            Some((Handle(h), src.unwrap_or_else(|| super::super::conduitroute::lv::rules().bracket.source.clone())))
        })
        .collect();
    // Luminaires by type: (with a box, without, why).
    let mut lum_boxes: BTreeMap<String, (usize, usize, BTreeSet<String>)> = BTreeMap::new();
    // The devices that take no box (a luminaire wired in its own compartment): where a run enters
    // one (its top), its level and circuit. A run ends in it as in a box.
    let mut bare: Vec<Bare> = Vec::new();
    // A switch's or sensor's box with no circuit of its own is on the circuit of what it
    // controls (the router joins it to that circuit: its switch leg lands in it).
    let circuit_of: HashMap<Handle, String> =
        devices.iter().filter_map(|(h, _, ps, ..)| Some((*h, ps.get(key::CIRCUIT).map(Prop::text).filter(|c| !c.trim().is_empty())?))).collect();
    // Devices side by side in one wall share a box (rules `gang`): by device, its group.
    let ceiling_of = |level: &str| sp.level(level).map(|l| (l.elevation_ft + if l.ceiling_ft > 0.0 { l.ceiling_ft } else { l.height_ft }) * upf);
    let mut spot_devs: Vec<Handle> = Vec::new();
    let mut spots: Vec<GangSpot> = Vec::new();
    // The key a keynote saying to gang them gives the devices it points at.
    let mut spot_keys: Vec<String> = Vec::new();
    // Each spot's device's width along its wall.
    let mut spot_width: Vec<f64> = Vec::new();
    for (h, level, ps, layer, plan, z0, z1) in &devices {
        let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
        let Some(family) = box_kind(&kind, layer).and_then(|bk| rl.gang_family(bk)) else { continue };
        let theirs_no_box =
            sr.class_of(&kind, "").and_then(|c| scope.iter().find(|x| x.class == c.class)).filter(|x| x.by_others()).is_some_and(|x| {
                let fa = ps.get("fa_kind").map(Prop::text).unwrap_or_default();
                !x.ours_for(&kind, &fa).iter().any(|i| i.item == "box")
            });
        let at_ceiling = ceiling_of(level).is_some_and(|c| *z1 >= c - upf);
        let wall = face_at(h, ps).filter(|_| !theirs_no_box && !at_ceiling && ps.get(key::MISPLACED).is_none() && !brackets.contains_key(h));
        let Some(normal) = wall else { continue };
        spot_devs.push(*h);
        // A device placed by hand stands where it was put: a keynote never gangs it with others
        // away from it (Q6746); side by side it still gangs.
        spot_keys.push(if pinned.contains(h) { String::new() } else { ps.get(key::GANG_WITH).map(Prop::text).unwrap_or_default() });
        spot_width.push((plan.max - plan.min).dot(Vec2::new(normal.y.abs(), normal.x.abs())));
        // A device the build moved for the field (Q6252) gangs as where the documents draw it:
        // symbols drawn together gang, a device moved beside another doesn't.
        // One placed by hand gangs where it stands (its earlier correction is not its spot now).
        let at = if pinned.contains(h) { plan.center() } else { plan.center() - moved_for_field(ps, upf).unwrap_or(Vec2::new(0.0, 0.0)) };
        spots.push(GangSpot { level: level.clone(), family: family.to_string(), normal, at, z: (z0 + z1) / 2.0 });
    }
    let inch = upf / 12.0;
    let mut gang_of: HashMap<Handle, usize> = HashMap::new();
    let mut gangs: Vec<Vec<Handle>> = Vec::new();
    // The keynote that ganged a group, by group (none: its devices' distance did).
    let mut gang_note: HashMap<usize, String> = HashMap::new();
    // Devices share a box only in one room (Q6746): no wall stands between them in front of their
    // faces. A device placed by hand shares one only side by side with the next (at most the
    // rules' gap between them, at one height): a person set it where it is.
    let room_walls: Vec<(&str, Bounds2, &[Vec2], [f64; 2])> = walls
        .iter()
        .filter_map(|(l, _, poly, zr)| {
            let bb = Bounds2::from_points(poly.iter().copied());
            (!bb.is_empty() && poly.len() >= 3).then_some((l.as_deref().unwrap_or(""), bb, poly.as_slice(), *zr))
        })
        .collect();
    let probe = rl.gang.room_probe_in.max(0.0) * inch;
    let may_share = |i: usize, j: usize| -> bool {
        let (Some(a), Some(b)) = (spots.get(i), spots.get(j)) else { return false };
        let hand = [i, j].iter().any(|k| spot_devs.get(*k).is_some_and(|h| pinned.contains(h)));
        if hand {
            let along = a.normal.perp() * (1.0 / a.normal.len().max(1e-9));
            let widths = spot_width.get(i).copied().unwrap_or(0.0) + spot_width.get(j).copied().unwrap_or(0.0);
            let gap = (b.at - a.at).dot(along).abs() - widths / 2.0;
            if gap > rl.gang.placed_gap_in * inch + 1e-9 || (a.z - b.z).abs() > rl.gang.placed_height_in * inch + 1e-9 {
                return false;
            }
        }
        let unit = |n: Vec2| n * (1.0 / n.len().max(1e-9));
        let (p, q) = (a.at + unit(a.normal) * probe, b.at + unit(b.normal) * probe);
        let z = (a.z + b.z) / 2.0;
        !room_walls.iter().any(|(l, bb, poly, zr)| {
            (l.is_empty() || l.eq_ignore_ascii_case(&a.level))
                && (!zr[0].is_finite() || (zr[0] <= z && z <= zr[1]))
                && p.x.max(q.x) >= bb.min.x
                && p.x.min(q.x) <= bb.max.x
                && p.y.max(q.y) >= bb.min.y
                && p.y.min(q.y) <= bb.max.y
                && segment_crosses(poly, p, q)
        })
    };
    let by_distance = gang_groups(&spots, rl.gang.reach_in * inch, rl.gang.height_in * inch, rl.gang.face_in * inch, rl.gang.max, &may_share);
    for (g, key) in keyed_groups(&spots, &spot_keys, by_distance, &rl.gang.power_families, rl.gang.max, &may_share) {
        let hs: Vec<Handle> = g.iter().filter_map(|i| spot_devs.get(*i).copied()).collect();
        if let Some(k) = key {
            // The keynote by the devices (their `keynotes`), else the key's own words.
            let note = g
                .iter()
                .filter_map(|i| spot_devs.get(*i))
                .filter_map(|h| devices.iter().find(|(dh, ..)| dh == h))
                .filter_map(|(_, _, ps, ..)| ps.get("keynotes").map(Prop::text))
                .flat_map(|t| t.split(" | ").map(str::to_string).collect::<Vec<_>>())
                .find(|c| super::super::keynotes::device_requirements(super::super::keynotes::cited_text(c)).is_some_and(|q| q.ganged))
                .unwrap_or(k);
            gang_note.insert(gangs.len(), note);
        }
        for h in &hs {
            gang_of.insert(*h, gangs.len());
        }
        gangs.push(hs);
    }
    // Each ganged group's box once made: its atom and the point its runs enter it.
    let mut gang_box: HashMap<usize, (usize, Vec3, Vec2, f64, f64)> = HashMap::new();
    let centre_of: HashMap<Handle, (Vec2, f64)> = devices.iter().map(|(h, _, _, _, plan, z0, z1)| (*h, (plan.center(), (z0 + z1) / 2.0))).collect();
    // The boxes made, by why (the device's kind, ganged or alone), and the devices in a shared one.
    let mut box_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut no_box: BTreeMap<String, usize> = BTreeMap::new();
    let mut direct: Vec<DirectDev> = Vec::new();
    let mut ganged_devices = 0usize;
    // Each box as the clearance sees it (Q6252), and what moves with it: its atom, its ring, its
    // devices.
    let mut clear_boxes: Vec<super::boxclear::ClearBox> = Vec::new();
    let mut clear_of: Vec<(usize, Option<usize>, Vec<Handle>)> = Vec::new();
    // A ganged device set at its box's one height (Q6335): how far up or down, why, the rule.
    let mut gang_height: HashMap<Handle, (f64, String, String)> = HashMap::new();
    // Each device's provenance: its box's (Q6216).
    let device_made: HashMap<Handle, (Made, String)> =
        devices.iter().filter_map(|(h, ..)| Some((*h, d.entity(*h).and_then(|e| super::super::provenance::of_element(e))?))).collect();
    // The ceilings over the devices and the depth of the boards the trades laid on each (Q6806):
    // a ceiling box's ring goes through them.
    let over_devices: Vec<(super::super::propfill::BuiltCeiling, Option<f64>)> = super::super::propfill::built_ceilings(d)
        .into_iter()
        .map(|c| {
            let boards = d.model.get(c.handle()).and_then(|e| super::super::ceilfinish::boards_in(e));
            (c, boards)
        })
        .collect();
    let ceiling_boards = |level: &str, p: Vec2| -> Option<f64> {
        over_devices
            .iter()
            .filter(|(c, _)| c.level().is_none_or(|l| l.eq_ignore_ascii_case(level)) && c.covers_at(p))
            .min_by(|a, b| a.0.z_and_area().1.total_cmp(&b.0.z_and_area().1))
            .and_then(|(_, b)| *b)
    };
    for (h, level, ps, layer, plan, z0, z1) in &devices {
        let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
        let Some(bk) = box_kind(&kind, layer) else {
            // A device of a kind that takes no box, on a circuit: its run ends in it.
            let circuit = ps.get(key::CIRCUIT).map(Prop::text).filter(|c| !c.trim().is_empty());
            if let Some(circuit) = circuit
                && ps.get(key::MISPLACED).is_none()
                && bare.len() < MAX_DEVICES
            {
                let c = plan.center();
                let back = back_of(plan, face_at(h, ps), *z1);
                bare.push(Bare { device: *h, level: level.clone(), circuit, entry: Vec3::new(c.x, c.y, *z1), back, leads: false });
            }
            continue;
        };
        let theirs = sr.class_of(&kind, "").and_then(|c| scope.iter().find(|x| x.class == c.class)).filter(|x| x.by_others()).map(|x| {
            let fa = ps.get("fa_kind").map(Prop::text).unwrap_or_default();
            let ours = x.ours_for(&kind, &fa);
            (ours.iter().any(|i| i.item == "box"), ours.iter().any(|i| i.item == "ring"))
        });
        if theirs.is_some_and(|(b, _)| !b) {
            continue;
        }
        // A device placed outside its level's footprint is flagged for review: no box with it.
        if ps.get(key::MISPLACED).is_some() {
            continue;
        }
        // A luminaire takes an outlet box only when its type needs one: what its schedule and
        // its submittal say of it (rules `luminaire_box`).
        let lum_box = (bk == "luminaire").then(|| luminaire_box(ps, &sp.mep.fixture_schedule));
        if let Some(dec) = &lum_box {
            let mark = ps.get(key::TYPE_MARK).map(Prop::text).filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "(no type)".into());
            let row = lum_boxes.entry(mark).or_insert_with(|| (0, 0, BTreeSet::new()));
            if dec.takes_box {
                row.0 += 1;
            } else {
                row.1 += 1;
            }
            row.2.insert(why_box(dec));
            if !dec.takes_box {
                *no_box.entry("luminaire: its type carries its own junction box".into()).or_default() += 1;
                let circuit = ps.get(key::CIRCUIT).map(Prop::text).filter(|c| !c.trim().is_empty()).unwrap_or_default();
                let c = plan.center();
                if bare.len() < MAX_DEVICES {
                    let back = back_of(plan, face_at(h, ps), *z1);
                    bare.push(Bare { device: *h, level: level.clone(), circuit, entry: Vec3::new(c.x, c.y, *z1), back, leads: true });
                }
                continue;
            }
        }
        // A device of no known kind at the ceiling takes a ceiling box.
        let bk = if matches!(bk, "device" | "low voltage outlet") && ceiling_of(level).is_some_and(|c| *z1 >= c - upf) { "luminaire" } else { bk };
        let circuit = ps
            .get(key::CIRCUIT)
            .map(Prop::text)
            .filter(|c| !c.trim().is_empty())
            .or_else(|| super::super::conduitroute::controlled_circuit(&super::super::conduitroute::controls_of(ps), &circuit_of))
            .unwrap_or_default();
        let on_cable = cable_circuits.contains(&circuit);
        // A device of no known kind that no circuit feeds isn't known to be wired: no box.
        if bk == "device" && circuit.trim().is_empty() {
            *no_box.entry("device of no known kind on no circuit (a review question)".into()).or_default() += 1;
            continue;
        }
        let Some((br, ring)) = rl.box_for(bk, on_cable) else {
            // Equipment fed in its own wiring compartment: its runs end in it, no box of ours.
            if rl.box_choice(bk).is_some() {
                let c = plan.center();
                let back = back_of(plan, face_at(h, ps), *z1);
                direct.push(DirectDev { device: *h, level: level.clone(), circuit: circuit.clone(), at: Vec3::new(c.x, c.y, *z1), back });
                *no_box.entry(format!("{bk}: fed in its own wiring compartment")).or_default() += 1;
            } else {
                *no_box.entry(format!("{bk}: its own enclosure")).or_default() += 1;
            }
            continue;
        };
        let ring_size = rl.box_choice(bk).map(|c| c.ring_size.trim().to_string()).filter(|r| !r.is_empty());
        // A device ganged with its neighbours: in their one box, once it is made.
        let gang = gang_of.get(h).copied();
        let members: &[Handle] = gang.and_then(|g| gangs.get(g)).map_or(&[], Vec::as_slice);
        if let Some((bi, entry, along, width, height)) = gang.and_then(|g| gang_box.get(&g)).copied() {
            external.push((bi, *h));
            let c = plan.center();
            boxes.push(DevBox {
                device: *h,
                level: level.clone(),
                circuit,
                entry,
                along,
                width,
                height,
                atom: bi,
                at: Vec3::new(c.x, c.y, *z1),
                drawn: moved_for_field(ps, upf).map(|m| Vec3::new(c.x - m.x, c.y - m.y, *z1)),
                family: bk,
            });
            ganged_devices += 1;
            continue;
        }
        let n_gang = members.len().max(1);
        let br = if n_gang > 1 { rl.gang_box(n_gang, on_cable).unwrap_or(br) } else { br };
        // A box that holds what the routing brings into it (NEC 314.16, Q6206): the smallest
        // steel box of the trade's table that does, else the largest with a review item.
        let need = if n_gang > 1 {
            members.iter().map(|m| box_need.get(m).copied().unwrap_or(0.0)).sum::<f64>()
        } else {
            box_need.get(h).copied().unwrap_or(0.0)
        };
        let mut fill_note: Option<(&'static str, String, String)> = None;
        let br = if need > br.cubic_in + 1e-9 && br.material == "steel" {
            match rl.bigger_box(br, need, n_gang) {
                Some(b) => {
                    boxes_upsized += 1;
                    fill_note = Some(if b.cubic_in + 1e-9 >= need {
                        ("box_fill", format!("{need:.1} cu in needed by the conductors entering it"), box_fill_src.clone())
                    } else {
                        (
                            "review",
                            format!(
                                "{need:.1} cu in of conductors: more than the largest box ({} cu in) holds; a deeper box, an extension ring or a junction box above",
                                b.cubic_in
                            ),
                            box_fill_src.clone(),
                        )
                    });
                    b
                }
                None => br,
            }
        } else {
            br
        };
        let ring = ring && theirs.is_none_or(|(_, r)| r);
        // A low-voltage outlet the documents give a bracket (or mud ring) instead of a box.
        let bracketed = brackets.get(h);
        let lv_bracket = bracketed.map(|src| BoxRule {
            item: super::super::conduitroute::lv::rules().bracket.item.clone(),
            size: super::super::conduitroute::lv::rules().bracket.size.clone(),
            depth_in: 0.5,
            dims_in: [2.25, 3.75, 0.5],
            cubic_in: 0.0,
            material: "steel".into(),
            gangs: 1,
            // A bracket (a mud ring): no knockouts, the raceway ends at it.
            max_raceway_in: 0.0,
            source: src.clone(),
        });
        let (br, ring) = match &lv_bracket {
            Some(b) => (b, false),
            None => (br, ring),
        };
        // A ganged box stands at the middle of its devices, at one height: the one of its
        // devices whose height the documents give first (Q6335; the lower on a tie). The others
        // move to it, their own height kept beside.
        let (c, zmid) = if n_gang > 1 {
            let pts: Vec<(Vec2, f64)> = members.iter().filter_map(|m| centre_of.get(m).copied()).collect();
            let k = pts.len().max(1) as f64;
            let rank = |m: &Handle| {
                let from = devices.iter().find(|x| x.0 == *m).and_then(|x| x.2.get("mount_height_from").map(Prop::text)).unwrap_or_default();
                super::super::propfill::HEIGHT_FROM_ORDER.iter().position(|f| from.trim().eq_ignore_ascii_case(f)).unwrap_or(usize::MAX)
            };
            // Only a gang its devices' heights already make one (within the rules' reach): a box
            // a keynote gangs across far heights is not set at one of them.
            let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), (_, z)| (l.min(*z), h.max(*z)));
            let one = members
                .iter()
                .filter_map(|m| Some((m, rank(m), centre_of.get(m)?.1)))
                .filter(|x| x.2.is_finite())
                .filter(|_| hi - lo <= rl.gang.height_in * inch + 1e-9)
                // One placed by hand sets its gang's height (Q6722): it is never moved to another's.
                .min_by(|a, b| (!pinned.contains(a.0)).cmp(&!pinned.contains(b.0)).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
            let z = one.map_or_else(|| pts.iter().map(|(_, z)| *z).sum::<f64>() / k, |x| x.2);
            if let Some((by, ..)) = one {
                for m in members {
                    let Some(dz) = centre_of.get(m).map(|x| z - x.1).filter(|dz| dz.abs() >= 0.125 * inch) else { continue };
                    if pinned.contains(m) {
                        hand_kept.push((
                            *m,
                            format!(
                                "placed by hand {} in off its gang's height: left as it stands (a review: set the plate at one height, or split the gang)",
                                super::super::walltypes::frac(dz.abs() / inch)
                            ),
                        ));
                        continue;
                    }
                    let words = |h: &Handle| {
                        let ps = devices.iter().find(|x| x.0 == *h).map(|x| &x.2);
                        let kind = ps.and_then(|p| p.get(key::KIND).map(Prop::text)).unwrap_or_else(|| "device".into());
                        let from = ps.and_then(|p| p.get("mount_height_from").map(Prop::text)).unwrap_or_else(|| "no source".into());
                        (format!("{} {}", kind.replace('_', " "), h.hex()), from)
                    };
                    let ((_, mine), (them, theirs)) = (words(m), words(by));
                    let why = format!(
                        "ganged in one box with {them}: set at its height ({theirs}, {} in up or down from its own {mine})",
                        super::super::walltypes::frac(dz.abs() / inch)
                    );
                    gang_height.insert(*m, (dz, why, format!("{} ({})", rl.gang.source, rl.gang.height_source)));
                }
            }
            (pts.iter().fold(Vec2::new(0.0, 0.0), |a, (p, _)| a + *p) * (1.0 / k), z)
        } else {
            (plan.center(), (z0 + z1) / 2.0)
        };
        let out = face_at(h, ps);
        let [bw, bh, bd] = br.dims_in.map(|v| v.max(0.5) / 12.0 * upf);
        let floor = sp.level(level).map_or(0.0, |l| l.elevation_ft * upf);
        let mut wall_of_box: Option<Handle> = None;
        // A luminaire set in a wall's face (a sconce): its outlet box is in the wall behind it, as
        // any wall device's (Q6252), not over it.
        let wall_luminaire =
            bk == "luminaire" && out.is_some() && ps.get(key::MOUNTING).map(Prop::text).is_none_or(|m| !m.eq_ignore_ascii_case("ceiling"));
        // A ceiling box (a luminaire's, a fan's) is over the device, its ring through the
        // ceiling's boards (Q6806): the ring's face flush with the finished ceiling (the device's
        // top), the box on the ring, its depth up. The ring is as deep as the ceiling's boards
        // where they are known (a ceiling the trades laid: `boards_in`), else the rules' ring.
        let ceiling_box = matches!(bk, "luminaire" | "fan") && !wall_luminaire;
        let ring_depth: Option<(f64, String)> = (ring && !on_cable).then(|| {
            let mud = ps.get(key::MUD_RING).map(Prop::text).and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0 && *v < 6.0);
            match mud {
                Some(v) => (v, "the box's wall type: the board on its face (partition legend)".to_string()),
                None => ceiling_box
                    .then(|| ceiling_boards(level, plan.center()))
                    .flatten()
                    .map_or_else(|| (rl.ring.depth_in, rl.ring.source.clone()), |v| (v, CEILING_RING.to_string())),
            }
        });
        let (centre, entry, along, across) = match (bk, out) {
            ("luminaire" | "fan", _) if !wall_luminaire => {
                let up = ring_depth.as_ref().map_or(0.0, |(v, _)| v / 12.0 * upf);
                let ctr = Vec3::new(c.x, c.y, z1 + up + bd / 2.0);
                (ctr, Vec3::new(c.x, c.y, z1 + up + bd), Vec2::new(1.0, 0.0), bh)
            }
            ("floor", _) => (Vec3::new(c.x, c.y, floor - bd / 2.0), Vec3::new(c.x, c.y, floor - bd), Vec2::new(1.0, 0.0), bw),
            (_, Some(o)) => {
                // In its wall, its front on the wall's face (where the device's is: on the face,
                // or flush in it); with no face found, behind the device.
                let depth_plan = (plan.max - plan.min).dot(Vec2::new(o.x.abs(), o.y.abs()));
                // Only a wall standing at the box's height hosts it (Q6500): a device above or
                // below a wall (on the roof over it) whose plan point is on it is not in it.
                let found = super::super::propfill::wall_face(&walls, level, c, super::super::propfill::HOST_SNAP_FT * upf, Some(zmid))
                    .filter(|f| f.out.dot(o) > 0.5);
                wall_of_box = found.as_ref().map(|f| f.wall);
                let face = found.map_or_else(|| c - o * (depth_plan / 2.0), |f| c + o * ((f.at - c).dot(o)));
                let mid = face - o * (bd / 2.0);
                (Vec3::new(mid.x, mid.y, zmid), Vec3::new(mid.x, mid.y, zmid + bh / 2.0), o.perp(), bd)
            }
            _ => (Vec3::new(c.x, c.y, zmid), Vec3::new(c.x, c.y, zmid + bh / 2.0), Vec2::new(1.0, 0.0), bd),
        };
        let keynoted = gang.and_then(|g| gang_note.get(&g));
        let gang_words = match keynoted {
            Some(note) if n_gang > 1 => format!(" — ganged by its keynote ({note}): {}", super::super::keynotes::device_rules().gang_source),
            _ if n_gang > 1 => format!(" — {}", rl.gang.source),
            _ => String::new(),
        };
        let ctx = AtomCtx {
            level: level.clone(),
            system: String::new(),
            circuit: circuit.clone(),
            circuits: String::new(),
            panel: ps.get(key::PANEL).map(Prop::text).unwrap_or_default(),
            run: String::new(),
            feeder: String::new(),
            estimated: false,
            source: *h,
            // A ceiling box's depth is up, its width and height in plan.
            body: Some((centre, along, bw, across, if ceiling_box { bd } else { bh })),
            src: rule_source(&format!("{} — {}{gang_words}", rl.box_source, br.source)),
            made: device_made.get(h).map_or(Made::Drawn, |m| m.0),
            basis: device_made.get(h).map(|m| m.1.clone()).unwrap_or_default(),
        };
        let mut a = Atom { kind: "box", item: br.item.clone(), ty: br.size.clone(), size: br.size.clone(), a: centre, b: centre, ..Atom::default() };
        a.extra.push(("cubic_in", format!("{}", br.cubic_in), br.source.clone()));
        if let Some(n) = fill_note.take() {
            a.extra.push(n);
        }
        a.extra.push(("depth_in", format!("{}", br.depth_in), br.source.clone()));
        a.extra.push(("material", br.material.clone(), br.source.clone()));
        a.extra.push((key::BOX_OF, h.hex(), "computed".into()));
        if let Some(dec) = &lum_box {
            a.extra.push(("box_needed", why_box(dec), dec.source.clone()));
        }
        if n_gang > 1 {
            let why = keynoted.map_or_else(
                || format!("{} — {}", rl.gang.source, rl.gang.placed_source),
                |note| format!("{note}: {} — {}", super::super::keynotes::device_rules().gang_source, rl.gang.placed_source),
            );
            a.extra.push(("gang", n_gang.to_string(), why));
            a.extra.push(("devices", members.iter().map(|m| m.hex()).collect::<Vec<_>>().join(","), "computed".into()));
        }
        let bi = atoms.len();
        box_rule_at.insert(bi, br.clone());
        atoms.push((a, ctx.clone()));
        external.push((bi, *h));
        if let Some(g) = gang {
            gang_box.insert(g, (bi, entry, along, bw, bh));
            ganged_devices += 1;
        }
        let why = if lv_bracket.is_some() {
            "low voltage bracket".to_string()
        } else if n_gang > 1 {
            format!("{bk}, {n_gang} gang")
        } else {
            bk.to_string()
        };
        *box_reasons.entry(why).or_default() += 1;
        // A wall box's ring on its face; a ceiling box's (a luminaire's) under it.
        let mut ring_of_box: Option<usize> = None;
        let ring_face = if ceiling_box { Some(Vec3::new(0.0, 0.0, -1.0)) } else { out.map(|o| Vec3::new(o.x, o.y, 0.0)) };
        if let Some((depth, src)) = ring_depth.clone()
            && let Some(dir) = ring_face
        {
            let src = if ceiling_box { format!("{src} — {}", rl.box_source) } else { src };
            let reach_out = bd / 2.0;
            let face = Vec3::new(centre.x, centre.y, centre.z) + dir * (reach_out + depth / 24.0 * upf);
            let ring_size = if n_gang > 1 { format!("{n_gang} gang") } else { ring_size.clone().unwrap_or_else(|| rl.ring.size.clone()) };
            let mut rg = Atom {
                kind: "ring",
                item: rl.ring.item.clone(),
                ty: ring_size.clone(),
                size: format!("{ring_size}, {} deep", super::super::walltypes::frac(depth)),
                a: face,
                b: face,
                connects: vec![bi],
                ..Atom::default()
            };
            rg.extra.push(("depth_in", format!("{depth}"), src.clone()));
            let mut rctx = ctx.clone();
            rctx.body = Some(if ceiling_box {
                (face, Vec2::new(1.0, 0.0), bw * 0.9, bw * 0.9, depth / 12.0 * upf)
            } else {
                (face, Vec2::new(dir.x, dir.y).perp(), bw * 0.9, depth / 12.0 * upf, bh * 0.9)
            });
            rctx.src = rule_source(&src);
            let ri = atoms.len();
            atoms.push((rg, rctx));
            if let Some(b) = atoms.get_mut(bi) {
                b.0.connects.push(ri);
            }
            ring_of_box = Some(ri);
        }
        // A wall box may move along its face to clear another; a ceiling or floor box stays.
        let wall_box = !ceiling_box && bk != "floor" && out.is_some();
        clear_boxes.push(super::boxclear::ClearBox {
            level: level.clone(),
            centre,
            along: if wall_box { along } else { Vec2::new(1.0, 0.0) },
            out: if wall_box { out.unwrap_or(Vec2::new(0.0, 1.0)) } else { Vec2::new(0.0, 1.0) },
            w: bw,
            t: across,
            h: bh,
            wall: wall_of_box.filter(|_| wall_box),
            movable: wall_box && wall_of_box.is_some(),
            rated: false,
            keep: rl.box_clear.back_to_back.keep_kinds.iter().any(|k| k.trim().eq_ignore_ascii_case(bk)),
            pinned: if n_gang > 1 { members.iter().any(|m| pinned.contains(m)) } else { pinned.contains(h) },
        });
        clear_of.push((bi, ring_of_box, if n_gang > 1 { members.to_vec() } else { vec![*h] }));
        boxes.push(DevBox {
            device: *h,
            level: level.clone(),
            circuit,
            entry,
            along,
            width: bw,
            height: bh,
            atom: bi,
            at: Vec3::new(c.x, c.y, *z1),
            drawn: moved_for_field(ps, upf).map(|m| Vec3::new(c.x - m.x, c.y - m.y, *z1)),
            family: bk,
        });
    }

    // -- Boxes never share space (Q6252): a wall box over another moves along its face clear of
    // it; boxes back to back in one rated wall end up the code's distance apart (else putty
    // pads). Its devices move with it; the design spot is kept beside the corrected one. --
    let mut cr_rule = rl.box_clear.clone();
    cr_rule.back_to_back.pads = pads_first;
    cr_rule.back_to_back.forbidden = forbid.is_some();
    let cr = &cr_rule;
    let fire_walls: BTreeSet<Handle> =
        clear_boxes.iter().filter_map(|b| b.wall).filter(|w| d.model.get(*w).is_some_and(|e| wall_rated(e, sp))).collect();
    // Where the documents forbid back-to-back devices in any wall, the rule is every wall's.
    let every_wall = forbid.as_ref().is_some_and(|(_, rated_only)| !rated_only) || !cr.back_to_back.rated_only;
    let rated_walls: BTreeSet<Handle> = clear_boxes.iter().filter_map(|b| b.wall).filter(|w| every_wall || fire_walls.contains(w)).collect();
    let forbid_src = forbid.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
    for b in &mut clear_boxes {
        b.rated = b.wall.is_some_and(|w| rated_walls.contains(&w));
    }
    let fire_rated = |i: usize| clear_boxes.get(i).and_then(|b| b.wall).is_some_and(|w| fire_walls.contains(&w));
    // The wall pieces near each box that can move (its own and any meeting it), once: a move
    // looks only at them.
    let reach = (cr.max_move_in.max(0.0) + 24.0) * inch;
    let near_walls: Vec<Vec<super::super::propfill::WallPiece>> = clear_boxes
        .iter()
        .map(|b| {
            if !b.movable {
                return Vec::new();
            }
            let c = Vec2::new(b.centre.x, b.centre.y);
            walls
                .iter()
                .filter(|(l, ..)| l.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(&b.level)))
                .filter(|(_, _, poly, _)| {
                    let bb = Bounds2::from_points(poly.iter().copied());
                    !bb.is_empty() && c.x >= bb.min.x - reach && c.x <= bb.max.x + reach && c.y >= bb.min.y - reach && c.y <= bb.max.y + reach
                })
                .cloned()
                .collect()
        })
        .collect();
    let fits = |i: usize, p: Vec3| -> bool {
        let Some(b) = clear_boxes.get(i) else { return false };
        let Some(wall) = b.wall else { return false };
        let near = near_walls.get(i).map_or(&[][..], Vec::as_slice);
        // Both ends of its front on its own wall's face, at its height (a door or window opening
        // has no wall there), and just in front of them no other wall (one that meets its own:
        // past it is another room).
        let front = Vec2::new(p.x, p.y) + b.out * (b.t / 2.0);
        [-1.0, 1.0].iter().all(|k| {
            let q = front + b.along * (k * b.w / 2.0);
            let ahead = q + b.out * (0.5 * inch);
            super::super::propfill::wall_face(near, &b.level, q, 0.75 * inch, Some(p.z)).is_some_and(|f| f.wall == wall && f.out.dot(b.out) > 0.5)
                && !near.iter().any(|(_, h, poly, zr)| {
                    *h != wall && (!zr[0].is_finite() || (zr[0] <= p.z && p.z <= zr[1])) && cadaddy_geom::point_in_polygon(poly, ahead)
                })
        })
    };
    // Fixed furniture (FURNISH's): a box never lands behind a piece standing against its face at
    // its height, unless the documents put it there.
    let furniture = furniture_bodies(d);
    let behind = |b: &super::boxclear::ClearBox, p: Vec3| -> bool {
        let front = Vec2::new(p.x, p.y) + b.out * (b.t / 2.0 + 2.0 * inch);
        let (lo, hi) = (p.z - b.h / 2.0, p.z + b.h / 2.0);
        furniture
            .iter()
            .any(|(bb, z0, z1)| *z0 < hi && *z1 > lo && front.x >= bb.min.x && front.x <= bb.max.x && front.y >= bb.min.y && front.y <= bb.max.y)
    };
    let lands = |i: usize, p: Vec3| -> bool { clear_boxes.get(i).is_some_and(|b| !behind(b, p) || behind(b, b.centre)) };
    // A wall box never stands in an opening's jamb studs (Q6623): the king stud stays where the
    // opening needs it, and the electrician sets the box against its far face, in the bay. The
    // jambs are where the trades' stud layout puts them (its wall type's framing and rules).
    let jamb_walls: BTreeSet<Handle> = clear_boxes.iter().filter(|b| b.movable).filter_map(|b| b.wall).collect();
    let (jambs, jamb_src) = super::super::tradeatoms::jambs_of(d, sp, &jamb_walls);
    let mut off_jamb: Vec<(usize, Vec2)> = Vec::new();
    let mut in_jamb_left = 0usize;
    for (i, b) in clear_boxes.iter().enumerate() {
        let Some(js) = b.wall.filter(|_| b.movable).and_then(|w| jambs.get(&w)) else { continue };
        let Some(first) = js.first() else { continue };
        let hw = b.along.dot(first.u).abs() * b.w / 2.0 + b.out.dot(first.u).abs() * b.t / 2.0;
        let Some(shift) = super::super::tradeatoms::off_jambs(b.centre, hw, b.h / 2.0, js) else { continue };
        if b.pinned {
            for h in clear_of.get(i).map(|x| x.2.as_slice()).unwrap_or_default() {
                hand_kept.push((
                    *h,
                    format!(
                        "placed by hand with its box in the jamb studs of the opening beside it ({} along its wall would clear them): left as it stands",
                        super::super::walltypes::frac(shift.len() / inch)
                    ),
                ));
            }
            continue;
        }
        let p = b.centre + Vec3::new(shift.x, shift.y, 0.0);
        if super::super::tradeatoms::off_jambs(p, hw, b.h / 2.0, js).is_none() && fits(i, p) && lands(i, p) {
            off_jamb.push((i, shift));
        } else {
            in_jamb_left += 1;
        }
    }
    // The other boxes are cleared from where these stand now.
    let mut from_jambs = clear_boxes.clone();
    for (i, shift) in &off_jamb {
        if let Some(b) = from_jambs.get_mut(*i) {
            b.centre = b.centre + Vec3::new(shift.x, shift.y, 0.0);
        }
    }
    let cleared = super::boxclear::clear(&from_jambs, cr, inch, &fits, &lands);
    let mut device_moves: HashMap<Handle, (Vec3, String, String)> = HashMap::new();
    let mut box_moves: BTreeMap<usize, (Vec3, Vec<String>, String)> = BTreeMap::new();
    for (i, shift) in &off_jamb {
        let Some((bi, _, _)) = clear_of.get(*i) else { continue };
        let why = format!(
            "moved {} along its wall: it stood in the jamb studs of the opening beside it; set against the jamb's far face, in the bay",
            super::super::walltypes::frac(shift.len() / inch)
        );
        let e = box_moves.entry(*bi).or_insert_with(|| (Vec3::new(0.0, 0.0, 0.0), Vec::new(), jamb_src.clone()));
        e.0 = e.0 + Vec3::new(shift.x, shift.y, 0.0);
        e.1.push(why);
    }
    let (mut moved_overlap, mut moved_back) = (0usize, 0usize);
    // The remedy each back-to-back box took and why (Q6553): kept on the box.
    let mut remedy_of: BTreeMap<usize, (String, String)> = BTreeMap::new();
    let describe = |i: usize| -> String {
        clear_of
            .get(i)
            .and_then(|(_, _, ds)| ds.first())
            .map(|h| {
                let kind = devices.iter().find(|x| x.0 == *h).and_then(|x| x.2.get(key::KIND).map(Prop::text)).unwrap_or_else(|| "device".into());
                format!("the box of {kind} {}", h.hex())
            })
            .unwrap_or_else(|| "another box".into())
    };
    for m in &cleared.moved {
        let Some((bi, _, _)) = clear_of.get(m.index) else { continue };
        let inches = m.shift.len() / inch;
        let (why, rule) = match m.why {
            super::boxclear::Why::Overlap => {
                moved_overlap += 1;
                (format!("moved {} along its wall: it overlapped {}", super::super::walltypes::frac(inches), describe(m.from)), cr.source.clone())
            }
            super::boxclear::Why::BackToBack => {
                moved_back += 1;
                for k in [m.index, m.from] {
                    if let Some((b, _, _)) = clear_of.get(k) {
                        remedy_of.insert(*b, (super::boxclear::Remedy::Separate.as_str().to_string(), remedy_src.clone()));
                    }
                }
                // A fire-rated wall's pair is the code's; any other wall's is the documents'.
                let (wall, rule) = if fire_rated(m.index) {
                    ("its fire-rated wall", cr.back_to_back.source.clone())
                } else {
                    ("its wall", cr.back_to_back.forbid_source.clone())
                };
                (
                    format!(
                        "moved {} along its wall: back to back with {} on the other face of {wall}, closer than {} apart{}",
                        super::super::walltypes::frac(inches),
                        describe(m.from),
                        super::super::walltypes::frac(cr.back_to_back.min_apart_in),
                        if forbid.is_some() { format!(" (the documents forbid back-to-back devices: {forbid_src})") } else { String::new() }
                    ),
                    rule,
                )
            }
        };
        let e = box_moves.entry(*bi).or_insert_with(|| (Vec3::new(0.0, 0.0, 0.0), Vec::new(), rule.clone()));
        e.0 = e.0 + Vec3::new(m.shift.x, m.shift.y, 0.0);
        e.1.push(why);
        if m.why == super::boxclear::Why::BackToBack {
            e.2 = rule;
        }
    }
    let loc = |p: Vec3| format!("{:.2}, {:.2}, {:.2}", p.x / upf, p.y / upf, p.z / upf);
    for (i, (bi, ring, devs)) in clear_of.iter().enumerate() {
        let Some((shift, why, rule)) = box_moves.get(bi) else { continue };
        let design = clear_boxes.get(i).map(|b| b.centre).unwrap_or_default();
        let reason = why.join("; ");
        if let Some((a, ctx)) = atoms.get_mut(*bi) {
            a.a = a.a + *shift;
            a.b = a.b + *shift;
            if let Some(body) = ctx.body.as_mut() {
                body.0 = body.0 + *shift;
            }
            a.extra.push(("design:location", loc(design), "computed: at its device as the documents place it".into()));
            a.extra.push(("location", loc(design + *shift), rule.clone()));
            a.extra.push(("correction:location", format!("{rule}: {reason}"), rule.clone()));
        }
        if let Some((a, ctx)) = ring.and_then(|r| atoms.get_mut(r)) {
            a.a = a.a + *shift;
            a.b = a.b + *shift;
            if let Some(body) = ctx.body.as_mut() {
                body.0 = body.0 + *shift;
            }
        }
        for b in boxes.iter_mut().filter(|b| b.atom == *bi) {
            // The run lands in the box where it now is; the router's end (at the device as
            // drawn) still finds it.
            b.entry = b.entry + *shift;
        }
        for h in devs {
            device_moves.insert(*h, (*shift, reason.clone(), rule.clone()));
        }
    }
    // A ganged device set at its box's height: up or down, with any move along the wall.
    for (h, (dz, why, rule)) in &gang_height {
        let e = device_moves.entry(*h).or_insert_with(|| (Vec3::new(0.0, 0.0, 0.0), String::new(), rule.clone()));
        e.0 = e.0 + Vec3::new(0.0, 0.0, *dz);
        e.1 = if e.1.is_empty() { why.clone() } else { format!("{}; {why}", e.1) };
    }
    let mut putty_pads = 0usize;
    // One pad a box, whatever pairs it stands in.
    let mut padded: BTreeSet<usize> = BTreeSet::new();
    // Pairs the documents forbid that no move clears (Q6553): a review; in a fire-rated wall the
    // pads stay as the code's protection.
    let left_pads: Vec<(usize, usize)> = cleared.unseparated.iter().copied().filter(|(i, _)| fire_rated(*i)).collect();
    for (i, j) in &cleared.unseparated {
        let padded_too = fire_rated(*i);
        for k in [*i, *j] {
            if let Some((b, _, _)) = clear_of.get(k) {
                let what = if padded_too { "review: back to back, putty pads" } else { "review: back to back" };
                remedy_of.insert(*b, (what.to_string(), format!("{}; {forbid_src}", cr.back_to_back.forbid_source)));
            }
        }
    }
    for (i, j) in cleared.putty.iter().chain(&left_pads) {
        let forbidden_left = cleared.unseparated.contains(&(*i, *j));
        for k in [*i, *j] {
            let Some((bi, _, _)) = clear_of.get(k) else { continue };
            if !forbidden_left {
                remedy_of.insert(*bi, (super::boxclear::Remedy::Putty.as_str().to_string(), remedy_src.clone()));
            }
            if !padded.insert(*bi) {
                continue;
            }
            let Some((at, mut ctx)) = atoms.get(*bi).map(|(a, c)| (a.a, c.clone())) else { continue };
            let other = describe(if k == *i { *j } else { *i });
            let kept = [*i, *j].iter().filter_map(|x| clear_boxes.get(*x)).any(|b| b.keep);
            let why = if forbidden_left {
                format!(
                    "back to back with {other} on the other face of its fire-rated wall: the documents forbid back-to-back devices ({forbid_src}) but no spot within {} along an unbroken stretch of its wall clears it, for either box: listed putty pads as the code's protection, and a review",
                    super::super::walltypes::frac(cr.max_move_in)
                )
            } else if pads_first {
                format!(
                    "back to back with {other} on the other face of its fire-rated wall, closer than {} apart: listed putty pads on both boxes, the devices where the documents put them ({}; {remedy_src})",
                    super::super::walltypes::frac(cr.back_to_back.min_apart_in),
                    cr.back_to_back.putty_choice_source
                )
            } else {
                format!(
                    "back to back with {other} on the other face of its fire-rated wall{} and no spot within {} along an unbroken stretch of its wall clears it ({})",
                    if kept { format!(", a box that keeps its spot ({})", cr.back_to_back.keep_source) } else { String::new() },
                    super::super::walltypes::frac(if cr.back_to_back.max_move_in > 0.0 { cr.back_to_back.max_move_in } else { cr.max_move_in }),
                    cr.stud_bay_source
                )
            };
            if let Some(b) = atoms.get_mut(*bi) {
                b.0.extra.push(("design:firestop", "none".into(), "computed: the box as placed".into()));
                b.0.extra.push(("firestop", cr.back_to_back.putty_item.clone(), cr.back_to_back.putty_source.clone()));
                b.0.extra.push(("correction:firestop", format!("{}: {why}", cr.back_to_back.putty_source), cr.back_to_back.putty_source.clone()));
            }
            // The pad wraps the box's back and sides: its body just round the box's (an element
            // of its own, so the takeoff counts it; without a body it was never made).
            let pad_in = 0.125 * inch;
            ctx.body = ctx.body.map(|(c, along, w, t, h)| (c, along, w + 2.0 * pad_in, t + pad_in, h + 2.0 * pad_in));
            ctx.src = rule_source(&cr.back_to_back.putty_source);
            let mut pad = Atom::fitting(
                "firestop",
                cr.back_to_back.putty_item.clone(),
                "putty pad",
                "",
                at,
                Vec3::new(0.0, 0.0, 0.01 * upf),
                0.4,
                &cr.back_to_back.putty_source,
            );
            pad.connects = vec![*bi];
            pad.extra.push(("putty_pad_of", clear_of.get(k).and_then(|x| x.2.first()).map(|h| h.hex()).unwrap_or_default(), "computed".into()));
            atoms.push((pad, ctx));
            putty_pads += 1;
        }
    }
    if (!off_jamb.is_empty() || in_jamb_left > 0) && notes.len() < 200 {
        notes.push(format!(
            "{} wall box(es) moved along their walls off the jamb studs of the opening beside them{} ({jamb_src})",
            off_jamb.len(),
            if in_jamb_left > 0 {
                format!("; {in_jamb_left} with no spot along their wall's face clear of the jambs: a review")
            } else {
                String::new()
            }
        ));
    }
    // Which remedy the pairs took, and why (Q6488).
    let pairs = moved_back + cleared.putty.len() + cleared.unseparated.len();
    for (bi, (what, src)) in remedy_of {
        if let Some((a, _)) = atoms.get_mut(bi) {
            a.extra.push(("back_to_back_remedy", what, src));
        }
    }
    if let Some((_, rated_only)) = forbid.as_ref().filter(|_| pairs > 0 && notes.len() < 200) {
        notes.push(format!(
            "back-to-back devices are forbidden by the documents ({forbid_src}) in {}: {moved_back} pair(s) separated, one box moved along its wall ({} past the next stud bays or the box that would keep its spot){}",
            if *rated_only { "fire-rated walls" } else { "every wall" },
            cleared.moved_farther,
            if cleared.unseparated.is_empty() {
                String::new()
            } else {
                format!(
                    "; {} pair(s) no move along their walls clears: a review ({} in fire-rated walls keep listed putty pads as the code's protection)",
                    cleared.unseparated.len(),
                    left_pads.len()
                )
            }
        ));
    } else if (pairs > 0 || replaced > 0) && notes.len() < 200 {
        notes.push(if pads_first {
            format!(
                "rated-wall boxes back to back: {} pair(s) take putty pads at the drawn positions ({remedy_src}){}; the alternative, separating the boxes by distance, is project rule {}/{}: separate",
                cleared.putty.len(),
                if replaced > 0 { format!("; {replaced} device(s) an earlier build moved put back where the documents draw them") } else { String::new() },
                cr.back_to_back.rule_domain,
                cr.back_to_back.rule_key
            )
        } else {
            format!(
                "rated-wall boxes back to back: {moved_back} pair(s) separated by distance, one box moved to the next stud bays{} ({}{remedy_src})",
                if cleared.putty.is_empty() { String::new() } else { format!(", {} pair(s) with nowhere to move take putty pads", cleared.putty.len()) },
                if remedy_named { "" } else { "nothing names the remedy: " }
            )
        });
    }
    if !cleared.stuck.is_empty() && notes.len() < 200 {
        notes.push(format!(
            "{} pair(s) of boxes overlap and neither is a wall box that can move (ceiling boxes over each other: two luminaires read at one spot?): a review",
            cleared.stuck.len()
        ));
    }
    // The clearance conflicts a box of a device placed by hand stands in (Q6722): left as they
    // are, each a review.
    let left_pairs = cleared
        .stuck
        .iter()
        .map(|p| (p, "its box overlaps"))
        .chain(cleared.putty.iter().map(|p| (p, "its box is back to back (putty pads) with")))
        .chain(cleared.unseparated.iter().map(|p| (p, "its box is back to back, unseparated, with")));
    for ((i, j), what) in left_pairs {
        for (k, other) in [(*i, *j), (*j, *i)] {
            if !clear_boxes.get(k).is_some_and(|b| b.pinned) {
                continue;
            }
            for h in clear_of.get(k).map(|x| x.2.as_slice()).unwrap_or_default() {
                hand_kept.push((*h, format!("placed by hand: {what} {}: left as it stands", describe(other))));
            }
        }
    }
    // Whatever a rule above did, a device placed by hand never moves.
    device_moves.retain(|h, _| !pinned.contains(h));
    hand_kept.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    hand_kept.dedup();
    if !hand_kept.is_empty() && notes.len() < 200 {
        notes.push(format!(
            "{} device(s) placed or moved by hand kept where they stand ({} clearance, jamb or gang-height conflict(s) left as reviews)",
            pinned.len(),
            hand_kept.len()
        ));
    }

    // -- A pigtail where a circuit's conductor is larger than its device's terminals take
    // (Q6243): spliced in the device's box, its design size kept beside the one it lands. --
    let terms = &super::super::conduitroute::rules().terminals;
    let mut pigtailed = 0usize;
    for bx in &boxes {
        let Some(pg) = pigtails.get(&bx.device) else { continue };
        let Some((at, mut ctx)) = atoms.get(bx.atom).map(|(a, c)| (a.a, c.clone())) else { continue };
        pigtailed += 1;
        if let Some(b) = atoms.get_mut(bx.atom) {
            let rule = terms.source.clone();
            b.0.extra.push(("design_value", format!("#{} on the device's terminals", pg.landing), "computed: the circuit's conductors".into()));
            b.0.extra.push((
                "corrected_value",
                format!("{} #{} pigtail(s) to the device, spliced to the #{} in its box", pg.count, pg.size, pg.landing),
                rule.clone(),
            ));
            b.0.extra.push(("correction_reason", pg.why.clone(), rule.clone()));
            b.0.extra.push(("correction_rule", rule.clone(), rule));
        }
        ctx.body = None;
        ctx.src = rule_source(&terms.source);
        let ft = terms.pigtail_in.clamp(6.0, 36.0) / 12.0;
        let up = Vec3::new(0.0, 0.0, ft * upf);
        // Each conductor the device lands, and its ground (their splices: the box's, below).
        for ground in (0..pg.count.clamp(1, 6)).map(|_| false).chain([true]) {
            let (item, ty) = if ground {
                ("Copper ground, green".to_string(), "bare or green".to_string())
            } else {
                ("THHN copper".to_string(), rl.insulation.clone())
            };
            let mut w = Atom {
                kind: "wire",
                item,
                ty,
                size: super::wire_size(&pg.size),
                body_in: 0.1,
                length_ft: ft,
                a: at,
                b: at + up,
                connects: vec![bx.atom],
                ..Atom::default()
            };
            w.path = vec![w.a, w.b];
            w.extra.push(("conductor", if ground { "ground pigtail".into() } else { "pigtail".into() }, "computed".into()));
            w.extra.push(("pigtail_of", bx.device.hex(), "computed".into()));
            w.source = terms.source.clone();
            atoms.push((w, ctx.clone()));
        }
    }

    // -- Each group's runs stitched end to end, then cut into their pieces. --
    let tol = rl.joint_tol_in.max(0.01) / 12.0 * upf;
    let reach = rl.box_reach_ft.max(0.0) * upf;
    // Each level's stacking move: a riser's end on another storey's panel.
    let moves = super::super::conduitroute::level_moves(d, sp);
    let routed_touch = if rl.routed_touch_in.is_finite() { rl.routed_touch_in.max(0.01) } else { 6.0 } / 12.0 * upf;
    // Routed run ends: on a panel, in a box, on neither (left to the nearness search).
    let (mut routed_on_gear, mut routed_on_box, mut routed_on_device, mut routed_off) = (0usize, 0usize, 0usize, 0usize);
    let panel_reach = rl.panel_reach_ft.max(0.0) * upf;
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let mut taken_direct: BTreeSet<usize> = BTreeSet::new();
    // Each box's knockouts taken (by its atom): the runs entering one box come in side by side,
    // each by its own (Q6552), never down one line.
    let mut knocked: HashMap<usize, Vec<i64>> = HashMap::new();
    let spacing = rl.knockout_spacing_in.max(0.0) / 12.0 * upf;
    let keep = super::super::conduitroute::rules().clearance_in("conduit") / 12.0 * upf;
    // Every routed run's end in a box, its knockout chosen with the others' coming into it.
    // A drop into a knockout never stands in a framing member over the level (Q6631: a knockout
    // moved off the box's centre went down through a joist's depth): its column from the run's
    // height down to the box clear of every joist, rim and truss, as the router keeps its rises.
    let frame_cols: std::cell::OnceCell<FrameCols> = std::cell::OnceCell::new();
    let drop_r = (spacing - keep).max(0.0) / 2.0;
    let dr: &Drawing = d;
    let col_clear = |b: &DevBox, at: Vec3, top: f64| frame_cols.get_or_init(|| FrameCols::of(dr, sp, &moves, upf)).clear(&b.level, at, top, drop_r);
    let mut planned = plan_knockouts(&paths, &boxes, &gear, &moves, routed_touch, spacing, keep, upf, &col_clear, &mut knocked);
    let (mut chains_n, mut junctions, mut to_boxes, mut to_gear, mut open_ends, mut entry_gaps) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    // The run names given so far (each chain's pieces carry their own).
    let mut run_names: BTreeSet<String> = BTreeSet::new();
    let mut over_bends = 0usize;
    // Buried raceway that comes up into the raceway above the floor: the project's wiring method
    // there, else the default.
    let mut transitions = 0usize;
    // Feeder risers' pieces joined where the model cut them at a floor or a stub-up (Q6347).
    let mut floor_joints = 0usize;
    let above = wiring.as_ref().and_then(|(v, _)| rl.raceway_named(v)).map_or_else(|| rl.default_raceway.clone(), |(k, _)| k.to_string());
    let mut to_equipment = 0usize;
    let (mut feeder_chains, mut feeder_wire_ft) = (0usize, 0.0_f64);
    // Run ends that land in nothing: where two or more meet (a homerun joining a raceway shared
    // with others, Q6206) they meet in a junction box.
    let mut open_at: Vec<(usize, Vec3, AtomCtx, bool)> = Vec::new();
    let mut landing_ft = 0.0_f64;
    let mut bend_notes: Vec<(usize, [Option<usize>; 2], String, String)> = Vec::new();
    // The box a run end at `p` lands in: on its level, within reach of the box's entry; a box
    // of its own circuit first, else the nearest one no other circuit took.
    // `own_only`: a box of its own circuit at any height under or over it (a route the readers
    // gave no drop to it).
    // `not`: the box the chain's other end landed in (a run never comes back into the box it left).
    let box_near =
        |boxes: &[DevBox], taken: &BTreeSet<usize>, level: &str, circuit: &str, p: Vec3, own_only: bool, not: Option<usize>| -> Option<usize> {
            let pp = Vec2::new(p.x, p.y);
            boxes
                .iter()
                .enumerate()
                .filter(|(bi, _)| Some(*bi) != not)
                .filter(|(bi, b)| b.level.eq_ignore_ascii_case(level) && (on_circuit(&b.circuit, circuit) || !own_only && !taken.contains(bi)))
                .map(|(bi, b)| (bi, on_circuit(&b.circuit, circuit), Vec2::new(b.entry.x, b.entry.y).dist(pp), (b.entry.z - p.z).abs()))
                .filter(|(_, own, dp, dz)| *dp <= reach && (*dz <= 3.0 * upf || own_only && *own))
                .min_by(|a, b| (!a.1, a.2 + a.3).partial_cmp(&(!b.1, b.2 + b.3)).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(bi, _, _, _)| bi)
        };
    // The box a routed run's end at `p` was routed to: on its level, the nearest in plan within
    // the rules' landing distance (a box of its own circuit wins a tie within an inch), never
    // `other` (the box its other end is in).
    let land_reach = rl.routed_land_ft.max(0.0) * upf;
    let box_at = |boxes: &[DevBox], level: &str, circuit: &str, p: Vec3, other: Option<usize>| -> Option<usize> {
        let pp = Vec2::new(p.x, p.y);
        boxes
            .iter()
            .enumerate()
            .filter(|(bi, b)| Some(*bi) != other && b.level.eq_ignore_ascii_case(level))
            .map(|(bi, b)| {
                (
                    bi,
                    Vec2::new(b.entry.x, b.entry.y).dist(pp) + if on_circuit(&b.circuit, circuit) { 0.0 } else { upf / 12.0 },
                    (b.entry.z - p.z).abs(),
                )
            })
            .filter(|(_, dp, dz)| *dp <= land_reach + upf / 12.0 && *dz <= 3.0 * upf)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(bi, _, _)| bi)
    };
    // -- The raceway by where it runs and each equipment's whip (Q6748). --
    let place_rl = &rl.place;
    let places = super::super::conduitroute::Methods::stored(d).places;
    let wh = super::place::Where::of(d, sp, upf);
    let in_room = |level: &str, p: Vec2| !rooms.at(level, p).is_empty();
    let outdoor = super::place::pick(&places.outdoor, &places.outdoor_source, &place_rl.outdoor_raceway, &place_rl.outdoor_source, rl);
    let whip_dry = super::place::pick(&places.whip_dry, &places.whip_source, &place_rl.whip.dry, &place_rl.whip.source, rl);
    let whip_wet = super::place::pick(&places.whip_wet, &places.whip_source, &place_rl.whip.wet, &place_rl.whip.source, rl);
    let whip_max = places.whip_max_ft.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(place_rl.whip.max_ft).max(0.0);
    let whip_len = place_rl.whip.length_ft.max(0.0).min(whip_max);
    let whip_len_src = if places.whip_max_ft.is_some() { places.whip_max_source.clone() } else { place_rl.whip.length_source.clone() };
    // A raceway a run names that stays as named outdoors.
    let outdoor_ok =
        |name: &str| places.outdoor.iter().chain(&place_rl.outdoor_ok).any(|k| k == name) || outdoor.as_ref().is_some_and(|o| o.0 == name);
    // Gear that distributes power (a panel, a switchboard, the source of a feeder): a run ending
    // on it takes no whip; equipment a feeder ends at (a large unit) does.
    let gear_words: Vec<String> = super::super::conduitroute::rules().gear.kinds.iter().map(|w| w.to_ascii_lowercase()).collect();
    let distribution = |g: &Gear| {
        let k = g.kind.to_ascii_lowercase();
        gear_words.iter().any(|w| k.contains(w.as_str()))
            || sp.mep.panel_schedules.iter().any(|s| is_panel(&g.tag, &s.panel))
            || sp.mep.feeders.iter().any(|f| f.from.trim().eq_ignore_ascii_case(g.tag.trim()))
    };
    // The devices that are a piece of equipment's connection (its disconnect, Q6624), by the
    // equipment: where each stands (plan, middle height), and whether apart from its housing
    // (the router's whip goes on from it to the housing; the run into it is rigid).
    // One at the housing's face (within a foot) is at it: the run into it is the whip.
    let mut serving: HashMap<Handle, Vec<(Handle, String, Vec3)>> = HashMap::new();
    let mut served_apart: BTreeSet<Handle> = BTreeSet::new();
    let mut serves_of: HashMap<Handle, Handle> = HashMap::new();
    for (h, level, ps, _, plan, z0, z1) in &devices {
        let Some(eq) = ps.get(super::super::equipdisc::SERVES_HANDLE).and_then(|p| Handle::parse_hex(p.text().trim())) else { continue };
        let c = plan.center();
        serving.entry(eq).or_default().push((*h, level.clone(), Vec3::new(c.x, c.y, (z0 + z1) / 2.0)));
        serves_of.insert(*h, eq);
        if gear.iter().find(|g| g.handle == eq).is_some_and(|g| !g.plan.expand(upf).contains(c)) {
            served_apart.insert(*h);
        }
    }
    let direct_devices: BTreeSet<Handle> = direct.iter().map(|x| x.device).collect();
    // The equipment (its connection or itself) given its whip: one each; a circuit passing on
    // through a connection to other loads is rigid on its way out.
    let mut whipped: BTreeSet<Handle> = BTreeSet::new();
    let (mut outdoor_pieces, mut outdoor_ft, mut whips_n, mut whip_ft) = (0usize, 0.0_f64, 0usize, 0.0_f64);
    let mut outdoor_by: BTreeMap<String, f64> = BTreeMap::new();
    let mut whip_by: BTreeMap<String, usize> = BTreeMap::new();
    let mut place_joints = 0usize;
    for (key, (m, ps)) in &paths {
        // A run passing a box of its own circuit ends in it (and the next leaves it).
        // A run passing a box of its own circuit ends in it (and the next leaves it): one at its
        // height, or one under or over it when no drop leaves the node for it.
        // So does one passing equipment of its own circuit fed in its own compartment, and one
        // that dips into a device the build gives no box.
        let meet = meets.get(key).map_or(&[][..], Vec::as_slice);
        let breaks = |p: Vec3, degree: usize, drop_here: bool| {
            let pp = Vec2::new(p.x, p.y);
            if degree >= 2 && meet.iter().any(|q| super::dist(*q, p) <= tol) {
                return true;
            }
            degree >= 2
                && !m.circuit.is_empty()
                && (box_near(&boxes, &taken, &key.level, &m.circuit, p, true, None)
                    .and_then(|bi| boxes.get(bi))
                    .is_some_and(|b| (b.entry.z - p.z).abs() <= 3.0 * upf || !drop_here)
                    || m.feeder.is_none()
                        && m.devices.is_empty()
                        && direct.iter().any(|x| {
                            x.level.eq_ignore_ascii_case(&key.level)
                                && on_circuit(&x.circuit, &m.circuit)
                                && Vec2::new(x.at.x, x.at.y).dist(pp) <= reach
                                && ((x.at.z - p.z).abs() <= 3.0 * upf || !drop_here)
                        })
                    || touched_bare(&bare, &key.level, p, routed_touch, Some(&m.circuit)).is_some())
        };
        let (mut chains, nodes, brk) = stitch(ps, tol, &breaks);
        // Junction boxes where three or more runs meet.
        let mut junction_at: HashMap<usize, usize> = HashMap::new();
        for c in &chains {
            for n in c.ends {
                if m.feeder.is_none()
                    && nodes.degree(n) >= 3
                    && !brk.get(n).copied().unwrap_or(false)
                    && !junction_at.contains_key(&n)
                    && atoms.len() < MAX_ATOMS
                {
                    let Some(at) = nodes.at.get(n).copied() else { continue };
                    let Some(br) = rl.boxes.get("junction") else { continue };
                    let [bw, bh, bd] = br.dims_in.map(|v| v.max(0.5) / 12.0 * upf);
                    let mut a =
                        Atom { kind: "box", item: br.item.clone(), ty: br.size.clone(), size: br.size.clone(), a: at, b: at, ..Atom::default() };
                    a.extra.push(("cubic_in", format!("{}", br.cubic_in), br.source.clone()));
                    a.extra.push(("junction", nodes.degree(n).to_string(), "computed: the runs that meet there".into()));
                    let ctx = AtomCtx {
                        level: key.level.clone(),
                        system: key.system.clone(),
                        circuit: m.circuit.clone(),
                        circuits: m.circuits.clone(),
                        panel: m.panel.clone(),
                        run: String::new(),
                        feeder: String::new(),
                        estimated: m.estimated,
                        source: Handle(0),
                        body: Some((at, Vec2::new(1.0, 0.0), bw, bh, bd)),
                        src: rule_source(&br.source),
                        made: chain_made(sp, &c.runs).0,
                        basis: chain_made(sp, &c.runs).1,
                    };
                    junction_at.insert(n, atoms.len());
                    box_rule_at.insert(atoms.len(), br.clone());
                    atoms.push((a, ctx));
                    junctions += 1;
                }
            }
        }
        let mut gaps: Vec<(usize, usize, f64)> = Vec::new();
        for (ci, c) in chains.iter_mut().enumerate() {
            if atoms.len() >= MAX_ATOMS {
                notes.push("the model holds the most pieces it can: the rest of the runs were not cut into pieces".into());
                break;
            }
            chains_n += 1;
            // What each free end lands in: a device's box (an estimated route moves onto it), a
            // panel, else nothing (an open end).
            let mut lands: [Option<Land>; 2] = [None, None];
            // The box each end landed in: the other end never lands in the same one (that
            // would close the run on itself with a chord back to its start).
            let mut landed: [Option<usize>; 2] = [None, None];
            // A feeder's riser's ends where the model cut it (Q6347) run on in its next piece:
            // they land in nothing, however near its gear.
            let cut: [Option<Cut>; 2] = if m.feeder.is_some() && !m.cable {
                [0, 1].map(|end| feeder_cut(sp, &key.level, key.buried, &c.pts, end, tol, upf))
            } else {
                [None, None]
            };
            for (end, land) in lands.iter_mut().enumerate() {
                if cut.get(end).copied().flatten().is_some() {
                    continue;
                }
                let n = c.ends.get(end).copied().unwrap_or(usize::MAX);
                if let Some(&j) = junction_at.get(&n) {
                    *land = Some(Land::Atom(j));
                    continue;
                }
                let at_box = brk.get(n).copied().unwrap_or(false);
                if nodes.degree(n) != 1 && !at_box {
                    continue;
                }
                let Some(p) = (if end == 0 { c.pts.first() } else { c.pts.last() }).copied() else { continue };
                let pp = Vec2::new(p.x, p.y);
                // A low-voltage pathway lands only in its outlets' boxes (by device); a feeder on
                // gear, never in a device's box.
                let own_outlet = || {
                    boxes
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| m.devices.contains(&b.device) && b.level.eq_ignore_ascii_case(&key.level))
                        .map(|(bi, b)| (bi, Vec2::new(b.entry.x, b.entry.y).dist(pp), (b.entry.z - p.z).abs()))
                        .filter(|(_, dp, dz)| *dp <= reach && *dz <= 3.0 * upf)
                        .min_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)))
                        .map(|(bi, _, _)| bi)
                };
                let other = landed.get(1 - end).copied().flatten();
                // A routed branch run (Q6152) ends on what its route serves: the panel its end is
                // on (the top of its can), else the box whose entry it is at, whatever circuit
                // that box is on (a homerun group's taps meet in its lead's box). Never a nearer
                // box of its own circuit label elsewhere (its own start, the next unit's).
                if m.routed && m.devices.is_empty() && m.feeder.is_none() {
                    let at_equipment = direct
                        .iter()
                        .enumerate()
                        .filter(|(_, x)| x.level.eq_ignore_ascii_case(&key.level))
                        .map(|(xi, x)| (xi, x.device, super::dist(x.at, p).min(x.back.map_or(f64::INFINITY, |q| super::dist(q, p)))))
                        .filter(|(.., d)| *d <= routed_touch)
                        .min_by(|a, b| a.2.total_cmp(&b.2));
                    // Equipment fed in its own wiring compartment is fed at its connection: an end
                    // at a connection lands in it, never on the unit around it (the unit's body
                    // holds its connection), whatever circuit the connection is on (a homerun
                    // group's taps meet at its lead's, as in its lead's box); only the run's own
                    // panel comes first.
                    let on_gear = touched_gear(&gear, &key.level, &m.panel, p, routed_touch, &moves)
                        .filter(|g| at_equipment.is_none() || gear.iter().any(|x| x.handle == *g && is_panel(&x.tag, &m.panel)));
                    if let Some(g) = on_gear {
                        *land = Some(Land::Gear(g));
                        routed_on_gear += 1;
                        continue;
                    }
                    if let Some(bi) = touched_box(&boxes, &key.level, p, routed_touch, other)
                        && let Some(b) = boxes.get(bi)
                    {
                        taken.insert(bi);
                        let before = super::path_ft(&c.pts, upf);
                        let came = came_from(&c.pts, end, upf);
                        let top = drop_top(&c.pts, end, upf);
                        let entry = planned_entry(&mut planned, b.atom, p, came)
                            .unwrap_or_else(|| knockout(b, knocked.entry(b.atom).or_default(), came, spacing, keep, &|q: Vec3| col_clear(b, q, top)));
                        land_on(&mut c.pts, end, entry, upf);
                        landing_ft += super::path_ft(&c.pts, upf) - before;
                        if let Some(l) = landed.get_mut(end) {
                            *l = Some(bi);
                        }
                        *land = Some(Land::Atom(b.atom));
                        routed_on_box += 1;
                        continue;
                    }
                    if let Some((xi, dv, _)) = at_equipment {
                        taken_direct.insert(xi);
                        into_back(&mut c.pts, end, direct.get(xi).and_then(|x| x.back), upf);
                        *land = Some(Land::Device(dv));
                        routed_on_device += 1;
                        continue;
                    }
                    if let Some(b) = touched_bare_at(&bare, &key.level, p, routed_touch, None) {
                        into_back(&mut c.pts, end, b.back, upf);
                        *land = Some(Land::Device(b.device));
                        routed_on_device += 1;
                        continue;
                    }
                    routed_off += 1;
                } else if m.devices.is_empty()
                    && m.feeder.is_none()
                    && let Some(h) = touched_bare(&bare, &key.level, p, routed_touch, Some(&m.circuit))
                {
                    *land = Some(Land::Device(h));
                    continue;
                }
                // Else a routed run ends in the box it was routed to (the nearest within the
                // rules' landing distance), never a box of its circuit farther off; an estimated
                // or unrouted one by nearness.
                let near = if !m.devices.is_empty() {
                    own_outlet()
                } else if m.routed && !m.estimated {
                    box_at(&boxes, &key.level, &m.circuit, p, other)
                } else {
                    box_near(&boxes, &taken, &key.level, &m.circuit, p, at_box, other)
                };
                let near_box = near.filter(|bi| m.feeder.is_none() && Some(*bi) != other).and_then(|bi| boxes.get(bi).map(|b| (bi, b, b.atom)));
                if let Some((bi, b, atom)) = near_box {
                    let entry = if m.estimated || m.routed {
                        let came = came_from(&c.pts, end, upf);
                        let top = drop_top(&c.pts, end, upf);
                        planned_entry(&mut planned, atom, p, came)
                            .unwrap_or_else(|| knockout(b, knocked.entry(atom).or_default(), came, spacing, keep, &|q: Vec3| col_clear(b, q, top)))
                    } else {
                        b.entry
                    };
                    taken.insert(bi);
                    if let Some(l) = landed.get_mut(end) {
                        *l = Some(bi);
                    }
                    let gap = (entry.z - p.z).abs();
                    if gap > 3.0 * upf {
                        // Not moved: the route gives no drop to it; the gap is said for review.
                        gaps.push((ci, end, gap / upf));
                    } else if m.estimated || m.routed {
                        let before = super::path_ft(&c.pts, upf);
                        land_on(&mut c.pts, end, entry, upf);
                        landing_ft += super::path_ft(&c.pts, upf) - before;
                    }
                    *land = Some(Land::Atom(atom));
                    continue;
                }
                // Equipment fed in its own wiring compartment, as a box is found: of its own
                // circuit first, else the nearest one no other run took; the run ends in it.
                let equipment = direct
                    .iter()
                    .enumerate()
                    .filter(|_| m.feeder.is_none() && m.devices.is_empty())
                    .filter(|(xi, x)| {
                        x.level.eq_ignore_ascii_case(&key.level) && (on_circuit(&x.circuit, &m.circuit) || !at_box && !taken_direct.contains(xi))
                    })
                    .map(|(xi, x)| (xi, x.device, x.at, on_circuit(&x.circuit, &m.circuit), Vec2::new(x.at.x, x.at.y).dist(pp), (x.at.z - p.z).abs()))
                    .filter(|(.., own, dp, dz)| *dp <= reach && (*dz <= 3.0 * upf || at_box && *own))
                    .min_by(|a, b| (!a.3, a.4 + a.5).partial_cmp(&(!b.3, b.4 + b.5)).unwrap_or(std::cmp::Ordering::Equal));
                if let Some((xi, dv, at, ..)) = equipment {
                    taken_direct.insert(xi);
                    if (at.z - p.z).abs() <= 3.0 * upf && (m.estimated || m.routed) {
                        let before = super::path_ft(&c.pts, upf);
                        land_on(&mut c.pts, end, at, upf);
                        landing_ft += super::path_ft(&c.pts, upf) - before;
                    }
                    *land = Some(Land::Device(dv));
                    continue;
                }
                // A low-voltage pathway ends only in a telecom room's gear (its rack), never a panel.
                let feeder_gear = |g: &Gear| m.feeder.and_then(|fi| sp.mep.feeders.get(fi)).is_none_or(|f| feeder_lands_on(f, &g.tag));
                let g = gear
                    .iter()
                    .filter(|g| g.level.eq_ignore_ascii_case(&key.level) && g.plan.expand(panel_reach).contains(pp) && feeder_gear(g))
                    .filter(|g| m.devices.is_empty() || super::super::conduitroute::lv::telecom_gear(&g.tag))
                    .min_by(|a, b| {
                        let pa = if !m.panel.is_empty() && a.tag.eq_ignore_ascii_case(&m.panel) { 0.0 } else { 1.0 };
                        let pb = if !m.panel.is_empty() && b.tag.eq_ignore_ascii_case(&m.panel) { 0.0 } else { 1.0 };
                        (pa, a.plan.center().dist(pp)).partial_cmp(&(pb, b.plan.center().dist(pp))).unwrap_or(std::cmp::Ordering::Equal)
                    });
                if let Some(g) = g {
                    *land = Some(Land::Gear(g.handle));
                }
            }
            // Its name: the spec's name of its first run (in the frame the spec stores it) and
            // its place among the group's chains, the next free place where another group's
            // chain from the same spot took it (two feeder legs out of one panel): one name, one
            // run.
            let base = c
                .runs
                .first()
                .and_then(|i| names.get(*i).filter(|n| !n.is_empty()).cloned().or_else(|| sp.mep.runs.get(*i).map(super::super::mep::run_base)))
                .unwrap_or_default();
            let run_id = (ci..ci.saturating_add(MAX_ATOMS))
                .map(|k| format!("{base}#{k}"))
                .find(|n| !run_names.contains(n))
                .unwrap_or_else(|| format!("{base}#{ci}"));
            run_names.insert(run_id.clone());
            let source = c
                .runs
                .first()
                .and_then(|i| sp.mep.runs.get(*i))
                .and_then(|r| r.objects.iter().find_map(|o| u64::from_str_radix(o, 16).ok()))
                .map_or(Handle(0), Handle);
            let size_in = c.runs.first().and_then(|i| sp.mep.runs.get(*i)).map_or(0.75, |r| r.size_in[0]);
            // A low-voltage pathway's end in no box (a stub into the ceiling space) takes a bushing.
            let lv_run = key.system == super::super::conduitroute::lv::LV_SYSTEM;
            let open = [lv_run && lands[0].is_none(), lv_run && lands[1].is_none()];
            // Each stretch by where it runs, and each equipment end's whip (Q6748).
            let stretches: Vec<super::place::Stretch> = if m.cable || m.buried || !rl.raceways.contains_key(&m.name) {
                Vec::new()
            } else {
                let at = |p: Vec3| wh.at(&key.level, p, &in_room);
                let mut st: Vec<super::place::Stretch> = super::place::by_place(&c.pts, &at)
                    .into_iter()
                    .map(|(pts, pl)| {
                        let (name, source) = match (&outdoor, pl) {
                            (Some(o), super::place::Place::Outdoors) if !outdoor_ok(&m.name) => o.clone(),
                            _ => (m.name.clone(), m.source.clone()),
                        };
                        super::place::Stretch { pts, name, source, place: pl, whip: String::new(), at_device: false }
                    })
                    .collect();
                // A branch circuit's end at a piece of equipment: its connection in its own
                // compartment (not one the whip goes on from), or the equipment itself.
                let whip_end = |end: usize| -> (String, Option<f64>) {
                    // A low-voltage pathway takes none; a feeder only where it ends on equipment.
                    if !m.devices.is_empty() {
                        return (String::new(), None);
                    }
                    match lands.get(end) {
                        Some(Some(Land::Device(dv) | Land::Gear(dv))) if whipped.contains(dv) => (String::new(), None),
                        Some(Some(Land::Device(dv))) if m.feeder.is_none() && direct_devices.contains(dv) && !served_apart.contains(dv) => {
                            let ps = devices.iter().find(|x| x.0 == *dv).map(|x| &x.2);
                            let words = ps
                                .map(|p| {
                                    [key::SERVES, "feeds", key::KIND, "type"]
                                        .iter()
                                        .filter_map(|k| p.get(k))
                                        .map(Prop::text)
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                })
                                .unwrap_or_default();
                            if place_rl.whip.none_for(&words) {
                                return (String::new(), None);
                            }
                            let what = ps
                                .and_then(|p| p.get(key::SERVES).or_else(|| p.get("feeds")).or_else(|| p.get(key::KIND)))
                                .map(|p| p.text().split_whitespace().next().unwrap_or_default().to_string())
                                .filter(|t| !t.is_empty())
                                .unwrap_or_else(|| dv.hex());
                            (what, None)
                        }
                        Some(Some(Land::Gear(g))) => match gear
                            .iter()
                            .find(|x| x.handle == *g)
                            .filter(|x| !distribution(x) && !place_rl.whip.none_for(&format!("{} {}", x.kind, x.tag)))
                        {
                            Some(x) => {
                                let at = serving
                                    .get(g)
                                    .into_iter()
                                    .flatten()
                                    .filter(|(_, l, _)| l.eq_ignore_ascii_case(&key.level))
                                    .filter_map(|(_, _, q)| super::place::station_from_end(&c.pts, end, *q, routed_touch.max(upf / 2.0), upf))
                                    .reduce(f64::min);
                                (if x.tag.trim().is_empty() { g.hex() } else { x.tag.clone() }, at)
                            }
                            None => (String::new(), None),
                        },
                        _ => (String::new(), None),
                    }
                };
                let mut ends = [whip_end(0), whip_end(1)];
                // Both ends at one piece of equipment: one whip.
                if let (Some(Some(Land::Device(a) | Land::Gear(a))), Some(Some(Land::Device(b) | Land::Gear(b)))) = (lands.first(), lands.get(1))
                    && a == b
                    && !ends[0].0.is_empty()
                {
                    ends[1] = (String::new(), None);
                }
                // The equipment and its connections at it: one whip among them.
                for (e, (what, _)) in ends.iter().enumerate() {
                    if let Some(Some(Land::Device(h) | Land::Gear(h))) = lands.get(e).filter(|_| !what.is_empty()) {
                        whipped.insert(*h);
                        whipped.extend(serves_of.get(h).copied());
                        whipped.extend(serving.get(h).into_iter().flatten().filter(|x| !served_apart.contains(&x.0)).map(|x| x.0));
                    }
                }
                if let (Some(dry), Some(wet)) = (&whip_dry, &whip_wet)
                    && ends.iter().any(|e| !e.0.is_empty())
                {
                    let raceway = |pl: super::place::Place| if pl == super::place::Place::Outdoors { wet.clone() } else { dry.clone() };
                    st = super::place::whips(st, &ends, upf, whip_len, whip_max, &raceway);
                }
                st
            };
            let plain = stretches.len() <= 1 && stretches.first().is_none_or(|s| s.name == m.name && s.whip.is_empty());
            let mut stretch_of: Vec<usize> = Vec::new();
            let mut pieces: Pieces = if m.cable {
                let Some(cr) = rl.cables.get(&m.name) else { continue };
                cable_pieces(&c.pts, upf, &m.name, cr, &m.conductors, rl)
            } else if plain {
                let Some(rw) = rl.raceways.get(&m.name) else { continue };
                raceway_pieces_ending(&c.pts, upf, size_in, &m.name, rw, large_conductors(&m.conductors, rl.bushing_min_awg), open, rl)
            } else {
                let (p, of) = super::place::lay(&stretches, upf, size_in, large_conductors(&m.conductors, rl.bushing_min_awg), open, rl);
                stretch_of = of;
                place_joints += stretches.windows(2).filter(|w| w.first().is_some_and(|s| !s.at_device)).count();
                p
            };
            // Buried: no straps in the ground, the callout's steel elbows, and a transition where
            // it comes up into the raceway above the floor.
            if m.buried && !m.cable {
                let floor = sp.level(&key.level).map_or(0.0, |l| l.elevation_ft * upf);
                transitions += bury(&mut pieces, floor, tol, key.steel, [lands[0].is_none(), lands[1].is_none()], &above, &m.name, rl);
            }
            // A feeder's riser cut at a floor (Q6347) runs on in the next level's piece: one
            // coupling at the floor; where it rises out of its buried stub-up the transition
            // there joins them.
            if let Some(rw) = rl.raceways.get(&m.name).filter(|_| !m.cable) {
                floor_joints += feeder_joints(cut, &mut pieces, rw, rl);
            }
            // More bends between its ends than the code allows between pull points.
            let max_bends = if m.cable { 0.0 } else { rl.raceways.get(&m.name).map_or(0.0, |r| r.max_bends_deg) };
            let over = max_bends > 0.0 && pieces.bend_deg > max_bends + 1.0;
            let base = atoms.len();
            if over {
                over_bends += 1;
                let cite = rl.raceways.get(&m.name).map(|r| r.max_bends_source.clone()).unwrap_or_default();
                bend_notes.push((base, pieces.ends, format!("{:.0}", pieces.bend_deg), cite));
            }
            let ctx = AtomCtx {
                level: key.level.clone(),
                system: key.system.clone(),
                circuit: m.circuit.clone(),
                circuits: m.circuits.clone(),
                panel: m.panel.clone(),
                run: run_id.clone(),
                // The leg its first run is of (also one that matches no schedule row: a route
                // laid against the feed data still says which leg it is).
                feeder: c
                    .runs
                    .first()
                    .and_then(|i| sp.mep.runs.get(*i))
                    .filter(|r| super::super::ugplan::is_feeder_run(r) && r.source_sheet.starts_with("feeder "))
                    .map(|r| r.source_sheet.clone())
                    .unwrap_or_default(),
                estimated: m.estimated,
                source,
                body: None,
                src: m.source.clone(),
                made: chain_made(sp, &c.runs).0,
                basis: chain_made(sp, &c.runs).1,
            };
            // Its conductors' makeup at a panel it ends in: to the breaker, not a box's.
            let at_panel: Vec<Option<f64>> = lands
                .iter()
                .filter_map(|l| match l {
                    Some(Land::Gear(g)) => Some(gear.iter().find(|x| x.handle == *g).and_then(|x| x.height_ft)),
                    _ => None,
                })
                .collect();
            // A buried run's steel elbows and risers are the callout's material, not the group's.
            let called = c.runs.first().and_then(|i| sp.mep.runs.get(*i)).map(|r| r.height_source.clone()).unwrap_or_default();
            for (ai, mut a) in pieces.atoms.into_iter().enumerate() {
                for x in &mut a.connects {
                    *x += base;
                }
                if a.kind == "cable" {
                    panel_makeup(&mut a, &at_panel, rl);
                }
                let mut actx = ctx.clone();
                if key.steel && !m.cable && a.ty != m.name {
                    actx.src = Source::from_doc(SourceKind::Print, &format!("{} ({called})", rl.steel_elbow_source));
                }
                // Its stretch's place and raceway, the reason with it (Q6748).
                if let Some(st) = stretch_of.get(ai).and_then(|k| stretches.get(*k)) {
                    let why = st.source.doc.clone().unwrap_or_default();
                    if st.place == super::place::Place::Outdoors {
                        a.extra.push(("location", "outdoors".into(), place_rl.roof_source.clone()));
                        if a.kind == "conduit" && st.whip.is_empty() {
                            outdoor_pieces += 1;
                            outdoor_ft += a.length_ft;
                            *outdoor_by.entry(st.name.clone()).or_default() += a.length_ft;
                        }
                    }
                    if !st.whip.is_empty() {
                        a.extra.push(("whip", st.whip.clone(), why.clone()));
                        a.extra.push(("whip_length_basis", whip_len_src.clone(), whip_len_src.clone()));
                        if a.kind == "conduit" {
                            whip_ft += a.length_ft;
                        }
                    }
                    if st.name != m.name {
                        a.extra.push(("raceway_basis", why.clone(), why.clone()));
                        // A raceway the documents named for the run is kept beside the one built.
                        if m.source.kind == SourceKind::Print {
                            a.extra.push(("design:type", m.name.clone(), m.source.doc.clone().unwrap_or_default()));
                            a.extra.push(("correction:type", format!("{}: {why}", st.name), why.clone()));
                        }
                        actx.src = st.source.clone();
                    }
                }
                atoms.push((a, actx));
            }
            for st in stretches.iter().filter(|s| !s.whip.is_empty() && !plain) {
                whips_n += 1;
                *whip_by.entry(st.name.clone()).or_default() += 1;
            }
            // Wires in a raceway with a circuit.
            if !m.cable && !m.circuit.is_empty() {
                let nums: Vec<u32> = super::super::printcond::parse_circuit_list(&m.circuit)
                    .map(|(_, n)| n.split(',').filter_map(|x| x.trim().parse().ok()).collect())
                    .unwrap_or_default();
                let voltage = gear_voltage(sp, &m.panel).unwrap_or_else(|| rl.default_voltage.clone());
                let ends: Vec<usize> = pieces.ends.iter().flatten().map(|e| e + base).collect();
                // The circuits' phases by their panel's own phase count (a single-phase panel
                // has no phase C).
                let mk = rl.makeup_ft.max(0.0);
                let opts = WireOpts { kind: None, makeup_ft: [mk, mk], makeup_source: &rl.makeup_source, phases: panel_phases(sp, &m.panel) };
                for mut w in wires_with(&c.pts, upf, &m.conductors, &nums, &voltage, rl, &opts) {
                    w.connects = ends.clone();
                    panel_makeup(&mut w, &at_panel, rl);
                    w.extra.push(("conductors_of_circuit", m.conductors.clone(), m.conductors_source.doc.clone().unwrap_or_default()));
                    let mut wctx = ctx.clone();
                    wctx.src = Source::from_doc(
                        m.conductors_source.kind,
                        &format!("{} — {}", m.conductors_source.doc.clone().unwrap_or_default(), rl.insulation_source),
                    );
                    atoms.push((w, wctx));
                }
            }
            // A feeder's conductors in each of its raceways (its sets shared among them), with
            // the makeup at each end that lands on gear.
            if let Some(f) = m.feeder.filter(|_| !m.cable).and_then(|fi| sp.mep.feeders.get(fi)) {
                let per = f.sets.max(1).div_ceil(f.conduits.max(1)).clamp(1, 12);
                let phases: Vec<u32> = [1u32, 3, 5].into_iter().take(f.phases.clamp(1, 3) as usize).collect();
                let voltage = gear_voltage(sp, &f.to).or_else(|| gear_voltage(sp, &f.from)).unwrap_or_else(|| rl.default_voltage.clone());
                let mk = if rl.feeder_makeup_ft.is_finite() { rl.feeder_makeup_ft.max(0.0) } else { 0.0 };
                let mut ends_mk = [0usize, 1].map(|end| if matches!(lands.get(end), Some(Some(Land::Gear(_)))) { mk } else { 0.0 });
                // Both ends by one piece of gear: one termination, at the end nearer its middle;
                // a riser on into the floor above (a feed-through) ends in the gear up there too.
                if let [Some(Land::Gear(g0)), Some(Land::Gear(g1))] = &lands
                    && g0 == g1
                {
                    let (a, b) = (c.pts.first().copied().unwrap_or(Vec3::ZERO), c.pts.last().copied().unwrap_or(Vec3::ZERO));
                    let top = sp.level(&key.level).map_or(f64::INFINITY, |l| (l.elevation_ft + l.height_ft) * upf);
                    let riser_up = Vec2::new(a.x, a.y).dist(Vec2::new(b.x, b.y)) < tol && a.z.max(b.z) >= top - tol;
                    if !riser_up {
                        let mid = gear.iter().find(|g| g.handle == *g0).map_or(Vec2::new(a.x, a.y), |g| g.plan.center());
                        let far = if Vec2::new(a.x, a.y).dist(mid) <= Vec2::new(b.x, b.y).dist(mid) { 1 } else { 0 };
                        if let Some(x) = ends_mk.get_mut(far) {
                            *x = 0.0;
                        }
                    }
                }
                let material = f.material.trim().to_ascii_lowercase();
                let kind = rl.feeder_conductors.get(&material).or_else(|| rl.feeder_conductors.get("cu"));
                let opts = WireOpts {
                    kind: kind.map(|k| (k, rl.feeder_conductors_source.as_str())),
                    makeup_ft: ends_mk,
                    makeup_source: &rl.feeder_makeup_source,
                    // Its phase conductors are counted (`phases`): 1, 3, 5 give them A, B, C.
                    phases: 3,
                };
                let ends: Vec<usize> = pieces.ends.iter().flatten().map(|e| e + base).collect();
                let doc = m.conductors_source.doc.clone().unwrap_or_default();
                for _ in 0..per {
                    for mut w in wires_with(&c.pts, upf, &m.conductors, &phases, &voltage, rl, &opts) {
                        w.connects = ends.clone();
                        w.extra.push(("conductors_of_feeder", format!("{} per set", m.conductors), doc.clone()));
                        feeder_wire_ft += w.length_ft;
                        let mut wctx = ctx.clone();
                        wctx.src = Source::from_doc(m.conductors_source.kind, &format!("{doc} — {}", rl.feeder_conductors_source));
                        atoms.push((w, wctx));
                    }
                }
                feeder_chains += 1;
            }
            for &(_, end, ft) in gaps.iter().filter(|g| g.0 == ci) {
                if let Some(a) = pieces.ends.get(end).copied().flatten().and_then(|e| atoms.get_mut(e + base)) {
                    a.0.extra.push((
                        "entry_gap_ft",
                        format!("{ft:.2}"),
                        "computed: the route ends this far above or below the box it serves (no drop was routed to it)".into(),
                    ));
                }
                entry_gaps += 1;
            }
            for (end, land) in lands.iter().enumerate() {
                let Some(e) = pieces.ends.get(end).copied().flatten().map(|e| e + base) else { continue };
                match land {
                    Some(Land::Atom(j)) => {
                        if !m.cable && size_in.is_finite() {
                            let at = box_raceway.entry(*j).or_insert(0.0);
                            *at = at.max(size_in);
                        }
                        if let Some(a) = atoms.get_mut(e) {
                            a.0.connects.push(*j);
                        }
                        if let Some(b) = atoms.get_mut(*j) {
                            b.0.connects.push(e);
                        }
                        if boxes.iter().any(|b| b.atom == *j) {
                            to_boxes += 1;
                        }
                    }
                    Some(Land::Gear(g)) => {
                        external.push((e, *g));
                        to_gear += 1;
                    }
                    Some(Land::Device(dv)) => {
                        external.push((e, *dv));
                        to_equipment += 1;
                    }
                    None => {
                        open_ends += 1;
                        let p = if end == 0 { c.pts.first() } else { c.pts.last() };
                        if let Some(p) = p.copied()
                            && open_at.len() < MAX_ATOMS
                        {
                            open_at.push((e, p, ctx.clone(), run_id.contains(":shared-")));
                        }
                    }
                }
            }
        }
    }

    // -- Open ends that meet: one junction box for them. --
    if let Some(br) = rl.boxes.get("junction") {
        let mut used = vec![false; open_at.len()];
        for i in 0..open_at.len().min(20_000) {
            if used.get(i).copied().unwrap_or(true) || atoms.len() >= MAX_ATOMS {
                continue;
            }
            let Some((_, p, ctx, _)) = open_at.get(i).cloned() else { continue };
            let near: Vec<usize> = (i..open_at.len().min(20_000))
                .filter(|j| !used.get(*j).copied().unwrap_or(true))
                .filter(|j| open_at.get(*j).is_some_and(|(_, q, c, _)| c.level.eq_ignore_ascii_case(&ctx.level) && (*q - p).len() <= tol))
                .collect();
            // Only where a shared raceway's run ends (Q6206): the homeruns join it there.
            if near.len() < 2 || !near.iter().any(|j| open_at.get(*j).is_some_and(|o| o.3)) {
                continue;
            }
            let [bw, bh, bd] = br.dims_in.map(|v| v.max(0.5) / 12.0 * upf);
            let mut a = Atom { kind: "box", item: br.item.clone(), ty: br.size.clone(), size: br.size.clone(), a: p, b: p, ..Atom::default() };
            a.extra.push(("cubic_in", format!("{}", br.cubic_in), br.source.clone()));
            a.extra.push(("junction", near.len().to_string(), "computed: the runs that meet there (a homerun joining a shared raceway)".into()));
            let mut jctx = ctx.clone();
            jctx.run = String::new();
            jctx.feeder = String::new();
            jctx.source = Handle(0);
            jctx.body = Some((p, Vec2::new(1.0, 0.0), bw, bh, bd));
            jctx.src = rule_source(&br.source);
            let ji = atoms.len();
            atoms.push((a, jctx));
            junctions += 1;
            for j in near {
                if let Some(u) = used.get_mut(j) {
                    *u = true;
                }
                let Some(e) = open_at.get(j).map(|o| o.0) else { continue };
                if let Some(x) = atoms.get_mut(e) {
                    x.0.connects.push(ji);
                }
                if let Some(b) = atoms.get_mut(ji) {
                    b.0.connects.push(e);
                }
                open_ends = open_ends.saturating_sub(1);
            }
        }
    }
    // -- Junction boxes over a hard ceiling (Q6562, NEC 314.29): an access panel under each. --
    let (mut access_panels, mut access_unknown) = (0usize, 0usize);
    let junction_boxes: Vec<usize> =
        atoms.iter().enumerate().filter(|(_, (a, _))| a.kind == "box" && a.extra.iter().any(|x| x.0 == "junction")).map(|(i, _)| i).collect();
    if !junction_boxes.is_empty() {
        let jx = super::jboxaccess::Rule::load();
        let built = super::super::propfill::built_ceilings_with_grids_on_plans(d);
        for bi in junction_boxes {
            if atoms.len() >= MAX_ATOMS {
                break;
            }
            let Some((at, ctx)) = atoms.get(bi).map(|(a, c)| (a.a, c.clone())) else { continue };
            let under = super::jboxaccess::under(sp, &built, &ctx.level, Vec2::new(at.x, at.y), upf);
            if under == super::jboxaccess::Under::Unknown {
                access_unknown += 1;
            }
            let Some(hard) = super::jboxaccess::over_hard(&under, at.z) else { continue };
            let why = format!(
                "the junction box where the runs meet is above {}, where nothing reaches it (NEC 314.29 keeps every box accessible): {} in the ceiling under it",
                hard.what, jx.panel_item
            );
            if let Some(b) = atoms.get_mut(bi) {
                b.0.extra.push(("design:access", format!("none: above {}", hard.what), "computed: the box as placed".into()));
                b.0.extra.push(("access", format!("{} in the ceiling under it", jx.panel_item), jx.basis.clone()));
                b.0.extra.push(("correction:access", format!("{}: {why}", super::jboxaccess::RULE), jx.basis.clone()));
            }
            // The panel is flush with the ceiling's underside: an element of its own (the takeoff
            // counts it), connected to the box it serves.
            let side = jx.panel_in / 12.0 * upf;
            let thick = 0.75 / 12.0 * upf;
            let mut pctx = ctx.clone();
            pctx.body = Some((Vec3::new(at.x, at.y, hard.z + thick / 2.0), Vec2::new(1.0, 0.0), side, side, thick));
            pctx.src = rule_source(&jx.basis);
            pctx.made = Made::Inferred;
            pctx.basis = jx.basis.clone();
            let mut panel = Atom::fitting(
                "access_panel",
                jx.panel_item.clone(),
                "access panel",
                &jx.panel_size,
                Vec3::new(at.x, at.y, hard.z),
                Vec3::new(0.0, 0.0, 0.01 * upf),
                jx.panel_in,
                &jx.basis,
            );
            panel.connects = vec![bi];
            panel.extra.push(("access_to", "the junction box over it".into(), "computed".into()));
            panel.extra.push(("ceiling", hard.what.clone(), "computed: the ceiling under the box".into()));
            // The box's own `connects` stay its runs' ends (its splices are read from them).
            atoms.push((panel, pctx));
            access_panels += 1;
        }
    }
    if access_panels > 0 && notes.len() < 200 {
        notes.push(format!(
            "{access_panels} junction box(es) above a gypsum ceiling: an access panel in the ceiling under each ({})",
            super::jboxaccess::RULE
        ));
    }
    for (base, ends, deg, cite) in bend_notes {
        for e in ends.iter().flatten() {
            if let Some(a) = atoms.get_mut(base + e) {
                a.0.extra.push(("bends_deg", deg.clone(), cite.clone()));
                a.0.extra.push(("review", format!("{deg}° of bends between this run's ends: a pull point is needed"), cite.clone()));
            }
        }
    }
    // -- Feeders where they enter their gear: each raceway's pieces and one set's conductors,
    // landing on the gear. --
    // A feeder routed gear to gear has its raceway into each gear in its route: no stub of its own.
    let routed_feeders: BTreeSet<usize> =
        sp.mep.runs.iter().take(MAX_RUNS).filter(|r| super::super::ugplan::is_feeder_run(r)).filter_map(|r| feeder_of_run(sp, r)).collect();
    let mut feeder_stubs = 0usize;
    for st in super::super::mep::feeder_stubs(sp, &d.bim_types, upf) {
        if atoms.len() >= MAX_ATOMS {
            break;
        }
        if routed_feeders.contains(&st.index) {
            continue;
        }
        let Some(f) = sp.mep.feeders.get(st.index) else { continue };
        let Some((rname, rw)) = rl.raceways.get_key_value(rl.default_raceway.as_str()) else { break };
        let (lo, hi) = (Vec3::new(st.at.x, st.at.y, st.z0), Vec3::new(st.at.x, st.at.y, st.z1));
        let path = if st.gear_end_low { vec![lo, hi] } else { vec![hi, lo] };
        let makeup = feeder_makeup(f);
        let pieces = raceway_pieces(&path, upf, st.trade_in, rname, rw, large_conductors(&makeup, rl.bushing_min_awg), rl);
        let base = atoms.len();
        let ctx = AtomCtx {
            level: st.level.clone(),
            system: st.feeder.clone(),
            circuit: String::new(),
            circuits: String::new(),
            panel: f.from.clone(),
            run: format!("feeder:{}@{}", st.feeder, st.gear),
            feeder: String::new(),
            estimated: false,
            source: Handle(0),
            body: None,
            src: Source::from_doc(
                SourceKind::Default,
                &format!(
                    "feeder {}: the schedule's {} raceway, {} where it names no material",
                    f.tag,
                    trade_size(f.conduit_in),
                    rl.default_raceway_source
                ),
            ),
            // The feeder's own: its way into the gear's entry plate goes with the feeder's route.
            made: Made::Drawn,
            basis: String::new(),
        };
        for mut a in pieces.atoms {
            for x in &mut a.connects {
                *x += base;
            }
            atoms.push((a, ctx.clone()));
        }
        let phases: Vec<u32> = [1u32, 3, 5].into_iter().take(f.phases.clamp(1, 3) as usize).collect();
        let voltage = gear_voltage(sp, &f.to).unwrap_or_else(|| rl.default_voltage.clone());
        let ends: Vec<usize> = pieces.ends.iter().flatten().map(|e| e + base).collect();
        let material = f.material.trim().to_ascii_lowercase();
        let kind = rl.feeder_conductors.get(&material).or_else(|| rl.feeder_conductors.get("cu"));
        let m = rl.makeup_ft.max(0.0);
        let opts = WireOpts {
            kind: kind.map(|k| (k, rl.feeder_conductors_source.as_str())),
            makeup_ft: [m, m],
            makeup_source: &rl.makeup_source,
            phases: 3,
        };
        for mut w in wires_with(&path, upf, &makeup, &phases, &voltage, rl, &opts) {
            w.connects = ends.clone();
            let mut wctx = ctx.clone();
            wctx.src = Source::from_doc(SourceKind::Print, &format!("feeder schedule {}: {makeup} per set", f.tag));
            atoms.push((w, wctx));
        }
        // The end at the gear lands on it.
        if let (Some(e), Some(g)) = (pieces.ends.first().copied().flatten(), gear.iter().find(|g| g.tag.eq_ignore_ascii_case(&st.gear))) {
            external.push((e + base, g.handle));
        }
        feeder_stubs += 1;
    }

    // -- A box takes the raceways that land in it (Q6243): where its knockouts don't take the
    // largest, a box whose do, the design's box kept beside it. --
    let mut boxes_for_raceway = 0usize;
    let mut raceway_reviews = 0usize;
    let inch = super::super::walltypes::frac;
    for (j, size_in) in &box_raceway {
        let (Some(br), Some(b)) = (box_rule_at.get(j), atoms.get_mut(*j)) else { continue };
        if br.max_raceway_in <= 0.0 || *size_in <= br.max_raceway_in + 1e-9 {
            continue;
        }
        let why = format!("a {} raceway lands in it; a {} takes {} at most", inch(*size_in), br.size, inch(br.max_raceway_in));
        // A correction already on it (a pigtail): this one beside it.
        let mut put = |k: &'static str, v: String, src: &str| match b.0.extra.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 = format!("{}; {v}", x.1),
            None => b.0.extra.push((k, v, src.to_string())),
        };
        match rl.box_for_raceway(br, *size_in) {
            Some(nb) => {
                boxes_for_raceway += 1;
                put("design_value", br.item.clone(), "computed: the trade's box for the device");
                put("corrected_value", nb.item.clone(), &rl.box_raceway_source);
                put("correction_reason", why, &rl.box_raceway_source);
                put("correction_rule", rl.box_raceway_source.clone(), &rl.box_raceway_source);
                b.0.item = nb.item.clone();
                b.0.ty = nb.size.clone();
                b.0.size = nb.size.clone();
                b.0.extra.push(("cubic_in", format!("{}", nb.cubic_in), nb.source.clone()));
                b.0.extra.push(("depth_in", format!("{}", nb.depth_in), nb.source.clone()));
            }
            None => {
                raceway_reviews += 1;
                put("review", format!("{why}, and no box of the table does: a pull box (NEC 314.28)"), &rl.box_raceway_source);
            }
        }
    }

    // -- The fire alarm circuits' cable (Q6503), each leg from the element it leaves to the one
    // it reaches. --
    let fa_report = fa_atoms(sp, upf, &boxes, &mut atoms, &mut external);

    // -- The splices in each box (Q6349) and the connectors they take. --
    let splice_report = splice_atoms(&mut atoms, &boxes, &bare, &external, &box_rule_at, &pigtails, upf);

    // -- The raceways' supports beyond their straps (Q6353): banks on strut, risers clamped at
    // each floor. --
    let framing_over = |level: &str| frame_cols.get_or_init(|| FrameCols::of(dr, sp, &moves, upf)).overhead(level, upf);
    let (support_report, dropped) = support_atoms(dr, sp, &mut atoms, upf, tol, &framing_over);

    // -- Into the model: each atom an element; then what it connects to, by handle. --
    let mut handles: Vec<Option<Handle>> = Vec::with_capacity(atoms.len());
    // Each piece's body from its bottom to its top (Q6592): its elevation, read off its own
    // geometry as it is cut.
    let mut heights: Vec<Option<(f64, f64)>> = Vec::with_capacity(atoms.len());
    let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
    for (ai, (a, ctx)) in atoms.iter().enumerate() {
        // A strap a strut support took the place of (Q6353).
        if dropped.contains(&ai) {
            handles.push(None);
            heights.push(None);
            continue;
        }
        let mesh = match ctx.body {
            Some((c, along, w, t, h)) if !matches!(a.kind, "conduit" | "cable" | "wire") => {
                let mut m = super::super::wallgen::empty_mesh();
                block(&mut m, c, along, w, t, h);
                m
            }
            _ => body(a, upf),
        };
        if mesh.faces.is_empty() {
            handles.push(None);
            heights.push(None);
            continue;
        }
        heights.push(z_range(&mesh));
        let system = if ctx.system.is_empty() { "ELECTRICAL BOXES".to_string() } else { ctx.system.clone() };
        let layer = super::super::mep::mep_layer_name(&system, &ctx.level);
        if d.layer(&layer).is_none() {
            d.layers.push(cadaddy_doc::Layer {
                name: layer.as_str().into(),
                color: cadaddy_doc::color::Color::Index(if a.kind == "box" || a.kind == "ring" { 40 } else { 6 }),
                ..cadaddy_doc::Layer::default()
            });
        }
        let mut xdata = mep_tags(&ctx.level, ctx.source, &system, a.kind, &a.size, &a.item, &format!("{}/{}{}", ctx.run, a.kind, handles.len()));
        // Its provenance (Q6216): its run's or its device's; a piece on an estimated route is inferred.
        let (made, basis) = if ctx.estimated && ctx.made.is_drawn() {
            (Made::Inferred, super::super::provenance::rule("E-ESTIMATED").basis_for(""))
        } else {
            (ctx.made, ctx.basis.clone())
        };
        xdata.extend(super::super::provenance::tags(made, &basis));
        match d.add(&Space::Model, Common { layer: layer.into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(mesh)) {
            Ok(h) => {
                *by_kind.entry(a.kind).or_default() += 1;
                handles.push(Some(h));
            }
            Err(_) => handles.push(None),
        }
    }
    let mut outside: HashMap<usize, Vec<Handle>> = HashMap::new();
    for (i, h) in &external {
        outside.entry(*i).or_default().push(*h);
    }
    // The devices' and the gear's side of each connection.
    let mut back: HashMap<Handle, Vec<Handle>> = HashMap::new();
    for (i, (a, ctx)) in atoms.iter().enumerate() {
        let Some(h) = handles.get(i).copied().flatten() else { continue };
        let mut cn: Vec<Handle> = a.connects.iter().filter_map(|j| handles.get(*j).copied().flatten()).collect();
        for x in outside.get(&i).into_iter().flatten() {
            cn.push(*x);
            back.entry(*x).or_default().push(h);
        }
        cn.sort_unstable();
        cn.dedup();
        let mid = (a.a + a.b) * 0.5;
        let room = rooms.at(&ctx.level, Vec2::new(mid.x, mid.y));
        let mut ps = Props::default();
        let computed = Source::computed;
        ps.set(super::ATOM_KEY, Prop::new(a.kind, computed()));
        ps.set("item", Prop::new(a.item.clone(), ctx.src.clone()));
        ps.set("type", Prop::new(a.ty.clone(), ctx.src.clone()));
        if !a.size.is_empty() {
            ps.set("size", Prop::new(a.size.clone(), ctx.src.clone()));
        }
        if matches!(a.kind, "conduit" | "cable" | "wire" | "offset" | "strut" | "rod") {
            ps.set(
                "length_ft",
                Prop::new(format!("{:.4}", a.length_ft).trim_end_matches('0').trim_end_matches('.').to_string(), computed()).with_unit("ft"),
            );
        }
        if a.kind == "conduit" {
            ps.set("cut", Prop::new(if a.cut { "true" } else { "false" }, computed()));
            ps.set("start", Prop::new(format!("{:.4},{:.4},{:.4}", a.a.x, a.a.y, a.a.z), computed()));
            ps.set("end", Prop::new(format!("{:.4},{:.4},{:.4}", a.b.x, a.b.y, a.b.z), computed()));
            ps.set("stock_ft", Prop::new(rl.raceways.get(&a.ty).map_or(0.0, |r| r.stock_ft), rule_source(&a.source)).with_unit("ft"));
        }
        if a.body_in > 0.0 {
            ps.set("body_in", Prop::new(format!("{}", a.body_in), computed()).with_unit("in"));
        }
        // Straight up or down (a drop in a wall's cavity, its fittings).
        let dir = a.b - a.a;
        let vertical = a.path.is_empty() && dir.len() > 1e-9 && dir.z.abs() > 0.9 * dir.len();
        if vertical {
            ps.set("vertical", Prop::new("true", computed()));
        }
        if let Some((z0, z1)) = heights.get(i).copied().flatten() {
            let floor = sp.level(&ctx.level).map_or(0.0, |l| l.elevation_ft * upf);
            for (key, p) in elevation_props(z0, z1, floor, upf, vertical, &computed()) {
                ps.set(key, p);
            }
        }
        if a.angle_deg > 0.0 {
            ps.set("angle_deg", Prop::new(format!("{}", a.angle_deg), computed()).with_unit("deg"));
        }
        if !ctx.run.is_empty() {
            ps.set("run", Prop::new(ctx.run.clone(), computed()));
        }
        if !ctx.feeder.is_empty() {
            ps.set("feeder", Prop::new(ctx.feeder.clone(), computed()).with_note("the feeder leg it is part of, as the routing names it"));
        }
        if !ctx.circuit.is_empty() {
            ps.set(key::CIRCUIT, Prop::new(ctx.circuit.clone(), computed()));
        }
        // A homerun's or shared raceway's pieces: each circuit they hold, so a circuit's raceway
        // is found by its own label (`bim.props.find` reads the list as the piece's circuits).
        if !ctx.circuits.is_empty() {
            ps.set("circuits", Prop::new(ctx.circuits.clone(), computed()).with_note("the circuits it holds, each its own label"));
        }
        if !ctx.panel.is_empty() {
            ps.set(key::PANEL, Prop::new(ctx.panel.clone(), computed()));
        }
        ps.set(key::SYSTEM, Prop::new(ctx.system.clone(), computed()));
        if !room.is_empty() {
            ps.set(key::ROOM, Prop::new(room, computed()));
        }
        if ctx.estimated {
            let mut p = Prop::new("true", Source::from_doc(SourceKind::Default, super::super::printcond::ESTIMATED));
            p.note = Some("on a circuit's estimated route: placed by rule until a router lays it out".into());
            ps.set("estimated", p);
        }
        if !a.source.is_empty() {
            ps.set("source_rule", Prop::new(a.source.clone(), rule_source(&a.source)));
        }
        for (k, v, s) in &a.extra {
            ps.set(k, Prop::new(v.clone(), if s == "computed" || s.starts_with("computed") { computed() } else { rule_source(s) }));
        }
        if !cn.is_empty() {
            ps.set(key::CONNECTS, Prop::new(cn.iter().map(|h| h.hex()).collect::<Vec<_>>().join(","), computed()));
        }
        let _ = d.modify_entity(h, |e| {
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    // Devices: their box and what feeds it; gear: what lands on it and the feeders between.
    let box_of_device: HashMap<Handle, Handle> = boxes.iter().filter_map(|b| Some((b.device, handles.get(b.atom).copied().flatten()?))).collect();
    let feeds_box = |bx: Handle| -> Vec<Handle> {
        let Some(e) = d.model.get(bx) else { return Vec::new() };
        super::connects_of(e)
            .into_iter()
            .filter(|h| {
                d.model.get(*h).is_some_and(|n| {
                    let k = props::read(&n.common.xdata).get(super::ATOM_KEY).map(Prop::text).unwrap_or_default();
                    matches!(k.as_str(), "connector" | "cable")
                })
            })
            .collect()
    };
    let mut device_links: Vec<(Handle, Handle, Vec<Handle>)> = Vec::new();
    for (dev, bx) in &box_of_device {
        device_links.push((*dev, *bx, feeds_box(*bx)));
    }
    let mut fed_devices = 0usize;
    for (dev, bx, fed) in device_links {
        fed_devices += usize::from(!fed.is_empty());
        let moved = device_moves.get(&dev);
        let _ = d.modify_entity(dev, |e| {
            let mut ps = props::read(&e.common.xdata);
            // Its box moved (Q6252): the device with it, its design location kept beside.
            if let Some((shift, reason, rule)) = moved {
                if let EntityKind::Mesh(m) = &mut e.kind {
                    for v in m.vertices.iter_mut().take(100_000) {
                        *v = *v + *shift;
                    }
                }
                if let Some(old) = ps.get("location").cloned() {
                    let v: Vec<f64> = old.text().split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if let [x, y, z] = v[..] {
                        let c = super::super::provenance::Correction {
                            key: "location".into(),
                            design: old.text(),
                            corrected: format!("{:.2}, {:.2}, {:.2}", x + shift.x / upf, y + shift.y / upf, z + shift.z / upf),
                            reason: reason.clone(),
                            rule: rule.clone(),
                        };
                        super::super::provenance::correct(&mut ps, &c, old.source.clone());
                    }
                }
                // Set at its gang's height: its mounting height too.
                if shift.z.abs() > 1e-9
                    && let Some(old) = ps.get(key::MOUNT_HEIGHT).cloned()
                    && let Ok(v) = old.text().trim().parse::<f64>()
                {
                    let c = super::super::provenance::Correction {
                        key: key::MOUNT_HEIGHT.into(),
                        design: old.text(),
                        corrected: format!("{}", ((v + shift.z * 12.0 / upf) * 100.0).round() / 100.0),
                        reason: reason.clone(),
                        rule: rule.clone(),
                    };
                    super::super::provenance::correct(&mut ps, &c, old.source.clone());
                }
            }
            // It stands on its wall's other face (moved across by hand): the face it is on now.
            if let Some(n) = face_now.get(&dev) {
                ps.set(
                    "face_normal",
                    Prop::new(format!("{:.3},{:.3}", n.x, n.y), Source::computed())
                        .with_note("the face it stands on (moved across its wall): its box is on this face"),
                );
            }
            ps.set("box", Prop::new(bx.hex(), Source::computed()).with_note("the box it is set in"));
            ps.set(key::CONNECTS, Prop::new(bx.hex(), Source::computed()));
            if fed.is_empty() {
                ps.remove("fed_by");
            } else {
                ps.set(
                    "fed_by",
                    Prop::new(fed.iter().map(|h| h.hex()).collect::<Vec<_>>().join(","), Source::computed())
                        .with_note("the raceway or cable ends at its box"),
                );
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    // Feeders between gear: the upstream end is what feeds it.
    let tag_of: HashMap<String, Handle> = gear.iter().filter(|g| !g.tag.is_empty()).map(|g| (g.tag.to_ascii_uppercase(), g.handle)).collect();
    let mut feeders = 0usize;
    let mut fed_from: HashMap<Handle, Handle> = HashMap::new();
    for f in sp.mep.feeders.iter().take(MAX_DEVICES) {
        let (Some(a), Some(b)) = (tag_of.get(&f.from.trim().to_ascii_uppercase()), tag_of.get(&f.to.trim().to_ascii_uppercase())) else { continue };
        if a == b {
            continue;
        }
        fed_from.insert(*b, *a);
        back.entry(*a).or_default().push(*b);
        back.entry(*b).or_default().push(*a);
        feeders += 1;
    }
    // Equipment fed in its own wiring compartment: fed by the pieces that end in it, as a boxed
    // device by those that end at its box.
    let fed_in_own: BTreeSet<Handle> = direct.iter().map(|x| x.device).collect();
    for (g, hs) in &back {
        let up = fed_from.get(g).copied();
        let feeder = up.and_then(|u| {
            sp.mep
                .feeders
                .iter()
                .find(|f| tag_of.get(&f.to.trim().to_ascii_uppercase()) == Some(g) && tag_of.get(&f.from.trim().to_ascii_uppercase()) == Some(&u))
        });
        let _ = d.modify_entity(*g, |e| {
            let mut ps = props::read(&e.common.xdata);
            let mut all: Vec<Handle> = hs.clone();
            all.sort_unstable();
            all.dedup();
            ps.set(key::CONNECTS, Prop::new(all.iter().take(2000).map(|h| h.hex()).collect::<Vec<_>>().join(","), Source::computed()));
            if fed_in_own.contains(g) {
                ps.set(
                    "fed_by",
                    Prop::new(all.iter().take(2000).map(|h| h.hex()).collect::<Vec<_>>().join(","), Source::computed())
                        .with_note("the raceway or cable ends in its own wiring compartment"),
                );
            }
            if let Some(u) = up {
                let mut p = Prop::new(u.hex(), Source::from_doc(SourceKind::Print, "the feeder schedule"));
                if let Some(f) = feeder {
                    p.note = Some(format!("feeder {}: {} to {}", f.tag, f.from, f.to));
                }
                ps.set(key::FED_FROM, p);
            }
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
    fa_links(d, sp);
    let rows = super::reindex(d);
    let total: usize = by_kind.values().sum();
    for (why, n) in &no_box {
        let src = if why.starts_with("device of no known kind") {
            rl.no_circuit_source.clone()
        } else {
            why.split_once(':').and_then(|(bk, _)| rl.box_choice(bk)).map(|c| c.source.clone()).unwrap_or_default()
        };
        if !src.is_empty() && notes.len() < 200 {
            notes.push(format!("{n} without a box ({why}): {src}"));
        }
    }
    if open_ends > 0 {
        notes.push(format!("{open_ends} run end(s) land in no box or panel (an open end): see bim.chain"));
    }
    if junctions > 0 {
        box_reasons.insert("junction (three or more runs meet)".into(), junctions);
    }
    if laid.stretches > 0 && notes.len() < 200 {
        notes.push(format!(
            "{} stretch(es) of a circuit's raceway the routing laid twice laid once ({:.1} ft; {} run(s) split where another leaves them): {}",
            laid.stretches,
            laid.removed / upf,
            laid.tees,
            rl.one_raceway_source
        ));
    }
    // Where the documents forbid back-to-back devices (Q6553): what the build did about it.
    let b2b_forbidden = forbid.as_ref().map_or(Value::Null, |(src, rated_only)| {
        json!({"source": src, "ratedOnly": rated_only, "movedFarther": cleared.moved_farther, "unseparated": cleared.unseparated.len(), "padsLeft": left_pads.len()})
    });
    // Its supports stand where its sticks are (Q6819): the follow looks only at what changes.
    super::supportfollow::mark_built(d);
    json!({
        "atoms": total,
        "atomsByKind": by_kind,
        "atomChains": chains_n,
        "junctionBoxes": junctions,
        // Junction boxes over a gypsum ceiling and the access panels under them (Q6562); boxes
        // over no ceiling the documents type are left as they are and counted.
        "junctionAccess": {"accessPanels": access_panels, "ceilingNotKnown": access_unknown, "rule": super::jboxaccess::RULE},
        "deviceBoxes": boxes.len(),
        "boxesMade": box_reasons.values().sum::<usize>(),
        "boxesByReason": box_reasons,
        "gangedDevices": ganged_devices,
        "gangBoxes": gang_box.len(),
        "devicesFed": fed_devices,
        "endsAtBoxes": to_boxes,
        "endsAtPanels": to_gear,
        "endsAtEquipment": to_equipment,
        "routedEnds": {"onPanel": routed_on_gear, "inBox": routed_on_box, "onDevice": routed_on_device, "byNearness": routed_off},
        "noBox": no_box,
        "openEnds": open_ends,
        "boxesSizedForFill": boxes_upsized,
        "devicesPigtailed": pigtailed,
        "boxClearance": {
            "movedOffOverlap": moved_overlap,
            "movedOffJambs": off_jamb.len(),
            "inJambsReview": in_jamb_left,
            "movedOffBackToBack": moved_back,
            "devicesMoved": device_moves.len(),
            "puttyPads": putty_pads,
            "keptSpots": cleared.kept,
            "devicesSetAtGangHeight": gang_height.len(),
            "overlapReview": cleared.stuck.len(),
            // Devices placed or moved by hand: kept, their conflicts reviews (Q6722).
            "handPlaced": pinned.len(),
            "handPlacedReview": hand_kept.len(),
            "handPlacedList": hand_kept.iter().take(200).map(|(h, why)| json!({"device": h.hex(), "why": why})).collect::<Vec<_>>(),
            "source": cr.source,
            "backToBackSource": cr.back_to_back.source,
            "ratedWallRemedy": remedy.as_str(),
            "ratedWallRemedySource": remedy_src,
            "devicesPutBack": replaced,
            "backToBackForbidden": b2b_forbidden,
        },
        "boxesSizedForRaceway": boxes_for_raceway,
        "boxesRacewayReview": raceway_reviews,
        "endsWithNoDrop": entry_gaps,
        "runsOverBendLimit": over_bends,
        "buriedTransitions": transitions,
        // The raceway by where it runs (Q6748): outdoor sticks and their raceway, each
        // equipment's flexible whip, the joints where the material changes.
        "racewayByPlace": {
            "outdoorSticks": outdoor_pieces,
            "outdoorFt": (outdoor_ft * 10.0).round() / 10.0,
            "outdoorFtByRaceway": outdoor_by.iter().map(|(k, v)| (k.clone(), json!((v * 10.0).round() / 10.0))).collect::<serde_json::Map<String, Value>>(),
            "outdoorRaceway": outdoor.as_ref().map(|o| json!({"raceway": o.0, "source": o.1.doc})),
            "whips": whips_n,
            "whipsByRaceway": whip_by,
            "whipFt": (whip_ft * 10.0).round() / 10.0,
            "whipRaceways": json!({"dry": whip_dry.as_ref().map(|w| w.0.clone()), "wet": whip_wet.as_ref().map(|w| w.0.clone()), "source": whip_dry.as_ref().and_then(|w| w.1.doc.clone())}),
            "whipLengthFt": whip_len,
            "whipMaxFt": whip_max,
            "joints": place_joints,
        },
        "feederFloorJoints": floor_joints,
        "landingFt": (landing_ft * 10.0).round() / 10.0,
        "racewayLaidOnce": {"stretches": laid.stretches, "ft": (laid.removed / upf * 10.0).round() / 10.0, "tees": laid.tees, "source": rl.one_raceway_source},
        "feedersLinked": feeders,
        "feederRaceways": feeder_stubs,
        "feederRunsWired": feeder_chains,
        "luminaireBoxes": lum_boxes
            .iter()
            .take(500)
            .map(|(m, (with, without, why))| json!({"type": m, "boxes": with, "no_box": without, "why": why.iter().take(4).collect::<Vec<_>>()}))
            .collect::<Vec<_>>(),
        "feederWireFt": (feeder_wire_ft * 10.0).round() / 10.0,
        "atomIndexRows": rows,
        "atomsMs": (started.elapsed().as_secs_f64() * 1000.0).round(),
        "atomNotes": notes,
        "fireAlarm": fa_report,
        "splices": splice_report,
        "supports": support_report,
    })
}

/// Whether nothing is built over a level: a roof (or a parapet's top). Raceway there has no
/// structure overhead to hang from (Q6685).
fn open_above(level: &str) -> bool {
    use cadaddy_walk3d::levels::{DatumKind, canonical_level};
    canonical_level(level).is_some_and(|(_, k)| matches!(k, DatumKind::Roof | DatumKind::Parapet))
}

/// The raceways' supports beyond straps (Q6353, [`super::supports`]): the legs of every raceway
/// stick above its floor, the straps on them, the floors over the lowest; the new pieces join
/// `atoms`, and the straps they replace are returned so the build leaves them out. A trapeze's
/// rods hang from the framing members `framing` gives over a level (Q6747), else from the
/// structure over it ([`structure_top`]).
fn support_atoms(
    d: &Drawing,
    sp: &BuildingSpec,
    atoms: &mut Vec<(Atom, AtomCtx)>,
    upf: f64,
    tol: f64,
    framing: &dyn Fn(&str) -> Option<std::sync::Arc<super::supports::Overhead>>,
) -> (Value, BTreeSet<usize>) {
    use super::supports::{Leg, Overhead, Strap, plan};
    let rl = rules();
    let sr = &rl.supports;
    let heights = super::super::ceilheight::Rule::load();
    // Each level's floor, the structure over it and what gives it, whether nothing is built over
    // it (a roof or a parapet's top: its raceways stand on the surface, Q6685), and the framing
    // members over it (Q6747).
    type FloorOf = (f64, Option<f64>, &'static str, bool, Option<std::sync::Arc<Overhead>>);
    let mut floor_of: HashMap<String, FloorOf> = HashMap::new();
    let wants = atoms.iter().any(|(a, _)| a.kind == "conduit");
    let mut framing_over: BTreeMap<String, Value> = BTreeMap::new();
    let floors = if wants { framed_floors(d) } else { HashMap::new() };
    for l in sp.levels.iter().take(MAX_LEVELS_LOOKED) {
        let open = open_above(&l.name);
        let (top, from) = if open { (None, "") } else { structure_top(&floors, sp, l, &heights).map_or((None, ""), |(h, w)| (Some(h * upf), w)) };
        let over = if open || !wants { None } else { framing(&l.name) };
        if let Some(o) = &over {
            let (n, ext) = o.summary();
            let r0 = |v: f64| v.round();
            framing_over.insert(l.name.clone(), json!({"members": n, "plan": ext.map(|(a, b)| json!([[r0(a.x), r0(a.y)], [r0(b.x), r0(b.y)]]))}));
        }
        floor_of.insert(l.name.to_ascii_lowercase(), (l.elevation_ft * upf, top, from, open, over));
    }
    let mut floors: Vec<f64> = sp.levels.iter().take(MAX_LEVELS_LOOKED).map(|l| l.elevation_ft * upf).filter(|z| z.is_finite()).collect();
    floors.sort_by(f64::total_cmp);
    floors.dedup_by(|a, b| (*a - *b).abs() <= tol);
    let upper: Vec<f64> = floors.iter().skip(1).copied().collect();
    // The built walls' bodies (Q6847): a raceway inside one is held by the studs it passes
    // through, never by a trapeze or a rod in the wall.
    let walls_of = if wants { wall_bodies_by_level(d, upf) } else { HashMap::new() };
    let mut in_wall_legs = 0usize;
    let mut run_ids: HashMap<String, usize> = HashMap::new();
    let mut legs: Vec<Leg> = Vec::new();
    let mut straps: Vec<Strap> = Vec::new();
    let mut straps_before = 0usize;
    for (i, (a, ctx)) in atoms.iter().enumerate() {
        match a.kind {
            "conduit" => {
                let Some(rw) = rl.raceways.get(&a.ty) else { continue };
                let (floor, top, top_from, open, over) =
                    floor_of.get(&ctx.level.to_ascii_lowercase()).cloned().unwrap_or((f64::NEG_INFINITY, None, "", false, None));
                let n = run_ids.len();
                let run = if ctx.run.is_empty() { usize::MAX - i } else { *run_ids.entry(ctx.run.clone()).or_insert(n) };
                let pts: Vec<Vec3> = if a.path.len() >= 2 { a.path.clone() } else { vec![a.a, a.b] };
                for w in pts.windows(2).take(64) {
                    let [p, q] = w else { continue };
                    // In the ground or the slab: held by it, no hangers.
                    if p.z.max(q.z) < floor - tol {
                        continue;
                    }
                    let walls = walls_of.get(&ctx.level.to_ascii_lowercase()).or_else(|| walls_of.get("")).cloned();
                    let in_wall = !open && walls.as_deref().is_some_and(|w| w.holds("", *p, *q));
                    in_wall_legs += usize::from(in_wall);
                    legs.push(Leg {
                        atom: i,
                        run,
                        a: *p,
                        b: *q,
                        dia_in: a.body_in,
                        spacing_ft: rw.strap_spacing(a.body_in),
                        size: a.size.clone(),
                        ty: a.ty.clone(),
                        top_z: top,
                        top_from,
                        rests_on: (open && floor.is_finite()).then_some(floor),
                        over: over.clone(),
                        in_wall,
                        cap_z: floors.iter().copied().find(|f| *f > floor + tol),
                        walls,
                    });
                }
            }
            "strap" => {
                let Some(&held) = a.connects.first() else { continue };
                if atoms.get(held).is_some_and(|h| h.0.kind == "conduit" && rl.raceways.contains_key(&h.0.ty)) {
                    straps_before += 1;
                    straps.push(Strap { atom: i, held, at: a.a });
                }
            }
            _ => {}
        }
    }
    let base = atoms.len();
    let room = MAX_ATOMS.saturating_sub(base);
    let planned = plan(&legs, &straps, &upper, sr, upf, base, room);
    let basis = super::super::provenance::rule("E-RACEWAY-SUPPORTS").basis_for("");
    let mut by_kind: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut made: Vec<(Atom, AtomCtx)> = Vec::with_capacity(planned.pieces.len().min(room));
    for p in planned.pieces.into_iter().take(room) {
        let Some(mut ctx) = atoms.get(p.ctx_of).map(|x| x.1.clone()) else { continue };
        if p.shared {
            ctx.run = String::new();
            ctx.feeder = String::new();
            ctx.circuit = String::new();
            ctx.circuits = String::new();
            ctx.source = Handle(0);
        }
        ctx.body = None;
        ctx.src = rule_source(&format!("{} — {}", sr.bank_source, p.atom.source));
        ctx.made = Made::Inferred;
        ctx.basis = basis.clone();
        *by_kind.entry(p.atom.kind).or_default() += 1;
        made.push((p.atom, ctx));
    }
    // The rods not on a member, where they are (level, plan point): for review (Q6747).
    let off_member: Vec<Value> = made
        .iter()
        .filter(|(a, _)| a.kind == "rod")
        .filter(|(a, _)| a.extra.iter().any(|x| x.0 == "hangs_from" && !x.1.ends_with(" over it") && !x.1.contains("bridged")))
        .take(40)
        .map(|(a, c)| json!({key::LEVEL: c.level, "at": [(a.a.x * 10.0).round() / 10.0, (a.a.y * 10.0).round() / 10.0, (a.a.z * 10.0).round() / 10.0]}))
        .collect();
    let n = made.len();
    atoms.extend(made);
    for (old, new) in planned.back {
        if new < base + n
            && let Some(a) = atoms.get_mut(old)
        {
            a.0.connects.push(new);
        }
    }
    let replaced = planned.dropped.len();
    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    let mut after: BTreeMap<&'static str, usize> = by_kind.clone();
    after.insert("strap", straps_before.saturating_sub(replaced));
    let report = json!({
        "byKind": after,
        "strapsBefore": straps_before,
        "strapsReplaced": replaced,
        "banks": planned.banks,
        "trapezes": planned.trapezes,
        "wallStruts": planned.wall_struts,
        "riserClamps": planned.riser_clamps,
        "roofSupports": planned.roof_trapezes,
        "roofBases": planned.roof_bases,
        "strutFt": r1(planned.strut_ft),
        "rodFt": r1(planned.rod_ft),
        // What the rods hang from (Q6747): a framing member over them, a strut bridged across two
        // members' bottoms, the framing's bottom with no member within reach, the structure where
        // no member is built over the level.
        "rodTops": {
            "onMember": planned.rods_on_member,
            "besideMember": planned.rods_beside_member,
            "onStructure": planned.rods_on_structure,
            "trapezesMoved": planned.trapezes_moved,
            "rodsSlid": planned.rods_slid,
            "onBridge": planned.rods_on_bridge,
            "stretchesInFraming": planned.stretches_in_framing,
            // Q6847: raceway legs inside a wall's body, the bank stretches among them held by the
            // studs (no trapeze), rods ended under the floor over their storey.
            "legsInWall": in_wall_legs,
            "stretchesInWall": planned.stretches_in_wall,
            "rodsCapped": planned.rods_capped,
            "stationsInWall": planned.stations_in_wall,
            "rodsOffWall": planned.rods_off_wall,
            "rodsInWallReview": planned.rods_in_wall,
            "strutEndsOnWall": planned.strut_ends_on_wall,
            "framingOverLevels": framing_over,
            "offMemberSample": off_member,
            "source": sr.member_source,
        },
        "source": sr.bank_source,
    });
    (report, planned.dropped)
}

/// The built walls' bodies (Q6847, [`super::supports::WallBodies`]): each wall mesh's pieces,
/// their levels and the heights they span.
pub(crate) fn wall_bodies(d: &Drawing, upf: f64) -> super::supports::WallBodies {
    let pieces = super::super::propfill::wall_footprints(d).into_iter().map(|(level, _, poly, zr)| (level, poly, zr));
    super::supports::WallBodies::new(pieces, upf)
}

/// The built walls' bodies by level (lowercased; Q6847): each level's pieces and those naming
/// no level (also under "": every piece).
fn wall_bodies_by_level(d: &Drawing, upf: f64) -> HashMap<String, std::sync::Arc<super::supports::WallBodies>> {
    let all = super::super::propfill::wall_footprints(d);
    let mut levels: BTreeSet<String> = all.iter().filter_map(|w| w.0.as_ref().map(|l| l.to_ascii_lowercase())).collect();
    levels.insert(String::new());
    levels
        .into_iter()
        .map(|lv| {
            let pieces = all
                .iter()
                .filter(|w| lv.is_empty() || w.0.as_ref().is_none_or(|l| l.eq_ignore_ascii_case(&lv)))
                .map(|(level, _, poly, zr)| (level.clone(), poly.clone(), *zr));
            let b = super::supports::WallBodies::new(pieces, upf);
            (lv, std::sync::Arc::new(b))
        })
        .collect()
}

/// The underside of the structure over a level (feet above the datum) and what gives it, where
/// no framing member is built over it (Q6747): its documented framing (the next storey's floor
/// framing or the roof's, [`ceilheight::structure_over`]); else the floor over it as built from
/// its documents (its topping, deck and the members its notes name under them); else the slab.
pub(crate) fn structure_top(
    floors: &HashMap<String, f64>,
    sp: &BuildingSpec,
    l: &cadaddy_walk3d::Level,
    heights: &super::super::ceilheight::Rule,
) -> Option<(f64, &'static str)> {
    if let Some((s, _)) = super::super::ceilheight::structure_over(sp, &l.name, heights)
        && s.is_finite()
        && s > l.elevation_ft
        && s <= l.elevation_ft + l.height_ft
    {
        return Some((s, "the documented framing over it"));
    }
    if let Some(s) = assembly_under(floors, sp, l) {
        return Some((s, "the floor assembly over it"));
    }
    super::super::ceilingseat::structure_under(sp, &l.name, heights).map(|h| (l.elevation_ft + h, "the slab over it"))
}

/// Each level's framed floor as built (by its lowercased name): the deepest of its floor
/// elements' build-ups whose documents name the members under the deck (Q6408), inches: topping,
/// deck and members.
pub(crate) fn framed_floors(d: &Drawing) -> HashMap<String, f64> {
    let mut out: HashMap<String, f64> = HashMap::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("floor")).take(MAX_FLOORS_LOOKED) {
        let Some(level) = super::super::bspec::made_level(e) else { continue };
        let Some(b) = super::super::floorasm::of_element(e).filter(|b| b.framed) else { continue };
        let Some((member, _)) = b.member else { continue };
        let inches = member + b.topping_in.unwrap_or(0.0) + b.deck_in.unwrap_or(0.0);
        if inches.is_finite() && inches > 0.0 {
            let x = out.entry(level.to_ascii_lowercase()).or_insert(inches);
            *x = x.max(inches);
        }
    }
    out
}

/// The bottom of the floor built over a level (feet above the datum) where its documents name the
/// members under its deck ([`framed_floors`]): the next storey's elevation less its topping, deck
/// and members. None where no such floor is built.
fn assembly_under(floors: &HashMap<String, f64>, sp: &BuildingSpec, l: &cadaddy_walk3d::Level) -> Option<f64> {
    let top = l.elevation_ft + l.height_ft;
    if !(top.is_finite() && l.height_ft > 0.0) {
        return None;
    }
    let above = sp.storeys().into_iter().filter(|(_, e)| (*e - top).abs() < 0.5 && *e > l.elevation_ft).map(|(n, _)| n).next()?;
    let at = sp.level(&above).map(|a| a.elevation_ft).filter(|e| e.is_finite())?;
    let s = at - floors.get(&above.to_ascii_lowercase())? / 12.0;
    (s.is_finite() && s > l.elevation_ft && s <= top).then_some(s)
}

/// The splices in every box and every luminaire's own junction box (Q6349): from the
/// conductors of each run end in it, by circuit and what each conductor is, the devices in it and
/// its material; each connector one atom in the box. The count by box kind, size and conductor.
fn splice_atoms(
    atoms: &mut Vec<(Atom, AtomCtx)>,
    boxes: &[DevBox],
    bare: &[Bare],
    external: &[(usize, Handle)],
    box_rule_at: &HashMap<usize, BoxRule>,
    pigtails: &HashMap<Handle, Pigtail>,
    upf: f64,
) -> Value {
    use super::splices::{Conductor, DeviceIn, box_splices, entry_conductors};
    let rl = rules();
    let mut sr = rl.splices.clone();
    if sr.item.trim().is_empty() {
        sr.item = super::super::conduitroute::rules().terminals.connector.clone();
    }
    if sr.item.trim().is_empty() || sr.connectors.is_empty() {
        return json!({"connectors": 0, "note": "no splice rules"});
    }
    // Each run end's wires (a raceway's conductors connect to both its ends).
    let mut wires_at: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, (a, _)) in atoms.iter().enumerate() {
        if a.kind == "wire" && !a.extra.iter().any(|x| x.0 == "pigtail_of" || x.0 == "conductors_of_feeder") {
            for &e in a.connects.iter().take(4) {
                wires_at.entry(e).or_default().push(i);
            }
        }
    }
    let extra = |a: &Atom, k: &str| a.extra.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
    // The conductors a run end brings in, and its wiring method (`raceway`, `NM`…).
    let entry_of = |e: usize| -> Option<(Vec<Conductor>, String)> {
        let (ea, _) = atoms.get(e)?;
        if let Some(ws) = wires_at.get(&e) {
            let (mut ins, mut gr, mut size, mut gsize, mut circuit) = (0u32, 0u32, String::new(), String::new(), String::new());
            for (w, wctx) in ws.iter().filter_map(|i| atoms.get(*i)) {
                if circuit.is_empty() {
                    circuit = wctx.circuit.clone();
                }
                if extra(w, "conductor") == "ground" {
                    gr += 1;
                    if gsize.is_empty() {
                        gsize = w.size.clone();
                    }
                } else {
                    ins += 1;
                    if size.is_empty() {
                        size = w.size.clone();
                    }
                }
            }
            return (ins > 0).then(|| (entry_conductors(&circuit, ins, gr, &size, &gsize), "raceway".to_string()));
        }
        let ci = if ea.kind == "cable" { Some(e) } else { ea.connects.iter().copied().find(|c| atoms.get(*c).is_some_and(|x| x.0.kind == "cable")) }?;
        let (ca, cctx) = atoms.get(ci)?;
        // `NM 12/2 w/G`: a power cable of the rules (a fire alarm or low-voltage cable is not
        // spliced in a twist-on).
        let mut words = ca.ty.split_whitespace();
        let kind = words.next()?.to_ascii_uppercase();
        rl.cables.get(&kind)?;
        let (sz, n) = words.next()?.split_once('/')?;
        let n: u32 = n.trim().parse().ok()?;
        let g = u32::from(ca.ty.to_ascii_uppercase().contains("W/G"));
        Some((entry_conductors(&cctx.circuit, n, g, sz, sz), kind))
    };
    let mut made: Vec<(Atom, AtomCtx)> = Vec::new();
    let mut by_kind: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut by_size: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_role: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut capped, mut split) = (0usize, 0usize);
    let basis = super::super::provenance::rule("E-SPLICES").basis_for("");
    let src = rule_source(&format!("{} — {}", sr.source, sr.connectors_source));
    let mut put =
        |made: &mut Vec<(Atom, AtomCtx)>, at: Vec3, connect: usize, mut ctx: AtomCtx, list: Vec<super::splices::Connector>, kind: String| {
            if list.is_empty() {
                return;
            }
            let row = by_kind.entry(kind).or_default();
            row.0 += 1;
            row.1 += list.len();
            ctx.body = None;
            ctx.src = src.clone();
            ctx.made = Made::Inferred;
            ctx.basis = basis.clone();
            if list.windows(2).any(|w| matches!(w, [a, b] if a.role == b.role && a.circuit == b.circuit && a.why == b.why)) {
                split += 1;
            }
            for (i, c) in list.into_iter().enumerate().take(400) {
                *by_size.entry(format!("{} {}", c.item, c.size)).or_default() += 1;
                *by_role.entry(c.role.as_str()).or_default() += 1;
                capped += usize::from(c.cap);
                let joins = c.conductors.iter().map(|s| format!("#{s}")).collect::<Vec<_>>().join(", ");
                let mut a = Atom::fitting(
                    "connector",
                    c.item,
                    "wire connector",
                    &c.size,
                    at,
                    Vec3::new(0.0, 0.0, 0.01 * upf * (i as f64 + 1.0)),
                    0.4,
                    &sr.source,
                );
                a.connects = vec![connect];
                a.extra.push(("splice", c.role.as_str().to_string(), "computed".into()));
                a.extra.push(("splice_circuit", c.circuit.clone(), "computed".into()));
                a.extra.push((key::CONDUCTORS, c.conductors.len().to_string(), "computed".into()));
                a.extra.push(("joins", joins, "computed".into()));
                a.extra.push(("splice_why", c.why, sr.source.clone()));
                a.extra.push(("connector_rule", sr.connectors_source.clone(), sr.connectors_source.clone()));
                made.push((a, ctx.clone()));
            }
        };
    // Each box: the run ends it connects to, its devices, its material.
    let mut devices_of: BTreeMap<usize, Vec<&DevBox>> = BTreeMap::new();
    for b in boxes {
        devices_of.entry(b.atom).or_default().push(b);
    }
    for j in 0..atoms.len() {
        let Some((bx, bctx)) = atoms.get(j) else { continue };
        if bx.kind != "box" {
            continue;
        }
        let mut entries: Vec<Vec<Conductor>> = Vec::new();
        let mut method = "raceway".to_string();
        for &e in bx.connects.iter().take(64) {
            if let Some((c, m)) = entry_of(e) {
                if m != "raceway" {
                    method = m;
                }
                entries.push(c);
            }
        }
        if entries.is_empty() {
            continue;
        }
        let devs: Vec<DeviceIn> = devices_of
            .get(&j)
            .into_iter()
            .flatten()
            .map(|b| DeviceIn { family: b.family.to_string(), circuit: b.circuit.clone(), pigtail: pigtails.get(&b.device).map(|p| p.size.clone()) })
            .collect();
        let material = box_rule_at.get(&j).map(|r| r.material.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| extra(bx, "material"));
        let list = box_splices(&entries, &devs, sr.bonds(&material), &method, &sr);
        let kind = devices_of.get(&j).and_then(|d| d.first()).map_or_else(|| "junction box".to_string(), |b| b.family.to_string());
        put(&mut made, bx.a, j, bctx.clone(), list, kind);
    }
    // A luminaire whose type carries its own junction box: its leads spliced in it.
    let lum: HashMap<Handle, &Bare> = bare.iter().filter(|b| b.leads).map(|b| (b.device, b)).collect();
    let mut ends_of: BTreeMap<Handle, Vec<usize>> = BTreeMap::new();
    for (e, h) in external.iter().take(MAX_ATOMS) {
        if lum.contains_key(h) {
            ends_of.entry(*h).or_default().push(*e);
        }
    }
    for (h, ends) in ends_of {
        let Some(b) = lum.get(&h) else { continue };
        let entries: Vec<(Vec<Conductor>, String)> = ends.iter().filter_map(|e| entry_of(*e)).collect();
        let (Some(first), Some(ctx)) = (ends.first().copied(), ends.first().and_then(|e| atoms.get(*e)).map(|x| x.1.clone())) else { continue };
        let method = entries.iter().map(|x| x.1.clone()).find(|m| m != "raceway").unwrap_or_else(|| "raceway".into());
        let entries: Vec<Vec<Conductor>> = entries.into_iter().map(|x| x.0).collect();
        let devs = [DeviceIn { family: "luminaire".into(), circuit: b.circuit.clone(), pigtail: None }];
        let list = box_splices(&entries, &devs, false, &method, &sr);
        put(&mut made, b.entry, first, ctx, list, "luminaire (its own junction box)".into());
    }
    let n = made.len();
    let room = MAX_ATOMS.saturating_sub(atoms.len());
    atoms.extend(made.into_iter().take(room));
    json!({
        "connectors": n.min(room),
        "boxes": by_kind.values().map(|v| v.0).sum::<usize>(),
        "byBoxKind": by_kind.iter().map(|(k, (b, c))| (k.clone(), json!({"boxes": b, "connectors": c}))).collect::<serde_json::Map<String, Value>>(),
        "bySize": by_size,
        "bySplice": by_role,
        "capped": capped,
        "splitBundles": split,
        "source": sr.source,
        "connectorSource": sr.connectors_source,
        "groundSource": sr.bond_source,
        "methodSource": sr.methods_source,
    })
}

/// Join atoms `i` and `j` both ways.
fn join(atoms: &mut [(Atom, AtomCtx)], i: usize, j: usize) {
    if let Some(a) = atoms.get_mut(i) {
        a.0.connects.push(j);
    }
    if let Some(b) = atoms.get_mut(j) {
        b.0.connects.push(i);
    }
}

/// The fire alarm circuits' cable (Q6503): each leg of each circuit's tag one cable per piece
/// (across, up or down the riser, across), the pieces joined end to end, the first landing on the
/// element the leg leaves (a device's box when it has one) and the last on the one it reaches;
/// and the raceway the documents call for below a height, along the cable there.
fn fa_atoms(sp: &BuildingSpec, upf: f64, boxes: &[DevBox], atoms: &mut Vec<(Atom, AtomCtx)>, external: &mut Vec<(usize, Handle)>) -> Value {
    use super::super::conduitroute::fa;
    let fr = fa::rules();
    let rl = rules();
    let box_of: HashMap<Handle, usize> = boxes.iter().map(|b| (b.device, b.atom)).collect();
    let (mut cables, mut legs, mut ft, mut raceway_ft) = (0usize, 0usize, 0.0f64, 0.0f64);
    let mut by_system: BTreeMap<String, f64> = BTreeMap::new();
    for t in sp.tags.iter().filter(|t| t.kind == fa::TAG_KIND).take(MAX_RUNS) {
        let f = |k: &str| t.fields.get(k).map(|x| x.value.trim().to_string()).unwrap_or_default();
        let system = f(key::SYSTEM);
        if !fa::is_system(&system) {
            continue;
        }
        let (circuit, source_tag, size) = (f(key::CIRCUIT), f("source"), f("cable_size"));
        let ty = format!("{} {size}", f("cable_type")).trim().to_string();
        let item = format!("{}, {ty}", if f("cable_item").is_empty() { "Fire alarm cable".to_string() } else { f("cable_item") });
        let src = Source::from_doc(SourceKind::Rule, &f("cable_source"));
        let basis = f("basis");
        let raceway = Some(f("raceway")).filter(|r| !r.is_empty()).and_then(|r| {
            let rw = rl.raceways.get(&r)?;
            let below = f("raceway_below_ft").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(f64::INFINITY);
            Some((r, rw, below, f("raceway_source")))
        });
        for (from, to, runs) in fa::legs_of(t, &sp.mep.runs) {
            let (mut first, mut prev): (Option<usize>, Option<usize>) = (None, None);
            for r in runs {
                let Some(level) = sp.level(&r.level) else { continue };
                let floor = level.elevation_ft * upf;
                let path = run_path(r, floor, upf);
                let (Some(p0), Some(p1)) = (path.first().copied(), path.last().copied()) else { continue };
                if path.len() < 2 || atoms.len() >= MAX_ATOMS {
                    continue;
                }
                let len = super::path_ft(&path, upf);
                let ctx = AtomCtx {
                    level: level.name.clone(),
                    system: system.clone(),
                    circuit: circuit.clone(),
                    circuits: String::new(),
                    panel: source_tag.clone(),
                    run: r.id.clone(),
                    feeder: String::new(),
                    estimated: false,
                    source: Handle(0),
                    body: None,
                    src: src.clone(),
                    made: Made::Inferred,
                    basis: basis.clone(),
                };
                let i = atoms.len();
                atoms.push((
                    Atom {
                        kind: "cable",
                        item: item.clone(),
                        ty: ty.clone(),
                        size: size.clone(),
                        body_in: fr.cables.body_in.max(0.1),
                        length_ft: len,
                        a: p0,
                        b: p1,
                        path: path.clone(),
                        extra: vec![
                            ("circuit_role", f("role"), "computed".into()),
                            ("circuit_class", f("class"), f("cable_source")),
                            (key::CONDUCTORS, format!("2 #{}", f("cable_awg")), f("cable_source")),
                        ],
                        source: f("cable_source"),
                        ..Atom::default()
                    },
                    ctx.clone(),
                ));
                if let Some(p) = prev {
                    join(atoms, p, i);
                }
                first.get_or_insert(i);
                prev = Some(i);
                cables += 1;
                ft += len;
                *by_system.entry(system.clone()).or_default() += len;
                // In its raceway where the documents call for one (below a height, or all of it).
                if let Some((name, rw, below, why)) = &raceway {
                    let z = if below.is_finite() { floor + below * upf } else { f64::INFINITY };
                    for sub in fa::below(&path, z) {
                        let pieces = raceway_pieces(&sub, upf, fr.documents.raceway_in, name, rw, false, rl);
                        raceway_ft += pieces.length_ft;
                        let base = atoms.len();
                        let mut rctx = ctx.clone();
                        rctx.src = Source::from_doc(SourceKind::Print, why);
                        for mut a in pieces.atoms {
                            for x in &mut a.connects {
                                *x += base;
                            }
                            atoms.push((a, rctx.clone()));
                        }
                    }
                }
            }
            // Its ends: a device's box where it has one, else the device or the gear itself.
            for (end, h) in [(first, from), (prev, to)] {
                let Some(i) = end else { continue };
                match box_of.get(&h) {
                    Some(j) => join(atoms, i, *j),
                    None => external.push((i, h)),
                }
            }
            legs += 1;
        }
    }
    json!({
        "cables": cables, "legs": legs, "cableFt": (ft * 10.0).round() / 10.0,
        "cableFtBySystem": by_system.iter().map(|(k, v)| (k.clone(), json!((v * 10.0).round() / 10.0))).collect::<serde_json::Map<_, _>>(),
        "racewayFt": (raceway_ft * 10.0).round() / 10.0,
    })
}

/// Each fire alarm element its circuit's names (`fa_circuit`, `fa_system`, `fa_source`), what
/// `bim.chain` walks by; each power supply fed from the control panel its start circuit leaves.
fn fa_links(d: &mut Drawing, sp: &BuildingSpec) {
    use super::super::conduitroute::fa;
    for t in sp.tags.iter().filter(|t| t.kind == fa::TAG_KIND).take(MAX_RUNS) {
        let f = |k: &str| t.fields.get(k).map(|x| x.value.trim().to_string()).unwrap_or_default();
        let (circuit, system, source, role) = (f(key::CIRCUIT), f(key::SYSTEM), f("source"), f("role"));
        let from = Handle::parse_hex(&f("source_handle"));
        let why = Source::from_doc(SourceKind::Rule, &f("basis"));
        for h in f("members").split(',').filter_map(|x| Handle::parse_hex(x.trim())).take(MAX_DEVICES) {
            let _ = d.modify_entity(h, |e| {
                let mut ps = props::read(&e.common.xdata);
                ps.set("fa_circuit", Prop::new(circuit.clone(), why.clone()).with_note("the fire alarm circuit it is wired on"));
                ps.set("fa_system", Prop::new(system.clone(), Source::computed()));
                ps.set("fa_source", Prop::new(source.clone(), why.clone()).with_note("the panel or power supply its circuit leaves"));
                if role == "power supply start"
                    && let Some(u) = from
                {
                    ps.set(
                        key::FED_FROM,
                        Prop::new(u.hex(), why.clone())
                            .with_note(&format!("started by {source} over its circuit {circuit} (and powered by its own 120 V branch circuit)")),
                    );
                }
                let x = props::write(&e.common.xdata, &ps);
                e.common.xdata = x.into();
            });
        }
    }
}

/// The plaster rings as their devices' walls need them (`mud_ring`, which `bim.props.fill`
/// reads from the partition legend after the build, or a person sets): each ring's depth and
/// size from its box's device. How many changed.
pub(crate) fn sync_rings(d: &mut Drawing) -> usize {
    let mut changes: Vec<(Handle, Props)> = Vec::new();
    for e in d.model.iter().take(super::MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        if ps.get(super::ATOM_KEY).map(Prop::text).as_deref() != Some("ring") {
            continue;
        }
        let device = super::connects_of(e)
            .into_iter()
            .filter_map(|b| d.model.get(b))
            .find_map(|b| props::read(&b.common.xdata).get(key::BOX_OF).map(Prop::text).and_then(|h| Handle::parse_hex(h.trim())))
            .and_then(|h| d.model.get(h));
        let Some(dev) = device else { continue };
        let dps = props::read(&dev.common.xdata);
        let Some(ring) = dps.get(key::MUD_RING) else { continue };
        let Some(depth) = ring.text().trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v < 6.0) else { continue };
        let now = ps.get("depth_in").map(Prop::text).and_then(|t| t.parse::<f64>().ok());
        if now.is_some_and(|v| (v - depth).abs() < 1e-6) {
            continue;
        }
        let rl = rules();
        let mut ps2 = ps.clone();
        ps2.set("depth_in", Prop::new(format!("{depth}"), ring.source.clone()).with_unit("in"));
        // Its gangs as made (`2 gang`), else the rules' ring.
        let gangs = ps.get("type").map(Prop::text).filter(|t| t.ends_with("gang")).unwrap_or_else(|| rl.ring.size.clone());
        ps2.set("size", Prop::new(format!("{gangs}, {} deep", super::super::walltypes::frac(depth)), ring.source.clone()));
        changes.push((e.handle, ps2));
    }
    let n = changes.len();
    for (h, ps) in changes {
        let _ = d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &ps).into());
    }
    n
}

/// What a run end lands in.
enum Land {
    /// An atom of this build (a box), by index.
    Atom(usize),
    /// A gear element.
    Gear(Handle),
    /// Equipment fed in its own wiring compartment, or a device the build gives no box (a
    /// luminaire whose type carries its own junction box).
    Device(Handle),
}

/// Where an atom is in the model and what it is part of.
#[derive(Clone)]
struct AtomCtx {
    level: String,
    system: String,
    circuit: String,
    /// The circuits it holds when more than one ([`Method::circuits`]).
    circuits: String,
    panel: String,
    run: String,
    /// The feeder leg it is the raceway or conductors of (`feeder <tag> <from>→<to>`, as the
    /// routing names its runs); empty off a feeder.
    feeder: String,
    estimated: bool,
    /// The plan object (or device) it was made for.
    source: Handle,
    /// A box's body: centre, the way along its face, width, depth across, height.
    body: Option<(Vec3, Vec2, f64, f64, f64)>,
    /// Where what it is came from.
    src: Source,
    /// What it is by the documents (its run's, its device's), and why (Q6216).
    made: Made,
    basis: String,
}

/// What the pieces of runs `runs` are by the documents: the least documented of them (inferred,
/// then derived, then drawn) and its basis.
fn chain_made(sp: &BuildingSpec, runs: &[usize]) -> (Made, String) {
    runs.iter()
        .filter_map(|i| sp.mep.runs.get(*i))
        .map(super::super::provenance::of_run)
        .max_by(|a, b| a.0.cmp(&b.0))
        .unwrap_or((Made::Drawn, String::new()))
}

/// Whether a piece of gear is the panel `panel` or a typical room's copy of it (`P-1A` of `P`).
fn is_panel(tag: &str, panel: &str) -> bool {
    let (t, p) = (tag.trim().to_ascii_uppercase(), panel.trim().to_ascii_uppercase());
    !p.is_empty() && (t == p || t.starts_with(&format!("{p}-")))
}

/// The panel a routed run's end at `p` (on `level`'s plan) is on: a piece of gear whose can holds
/// `p` within `touch` (in plan, and in height when its body gives one), the run's own panel
/// first, then the nearest. Gear on another storey is where the stacked building has it (a
/// riser drops or rises to it): its plan carried by the levels' stacking moves.
fn touched_gear(gear: &[Gear], level: &str, panel: &str, p: Vec3, touch: f64, moves: &HashMap<String, Vec2>) -> Option<Handle> {
    let mv = |l: &str| moves.get(&l.to_ascii_lowercase()).copied().unwrap_or(Vec2::new(0.0, 0.0));
    // `p` on each gear's own plan.
    let on = |g: &Gear| {
        let q = if g.level.eq_ignore_ascii_case(level) { Vec2::new(p.x, p.y) } else { Vec2::new(p.x, p.y) + mv(level) - mv(&g.level) };
        q.is_finite().then_some(q)
    };
    gear.iter()
        .filter_map(|g| on(g).map(|q| (g, q)))
        .filter(|(g, q)| g.plan.expand(touch).contains(*q))
        .filter(|(g, _)| g.level.eq_ignore_ascii_case(level) || g.z.is_some())
        .filter(|(g, _)| g.z.is_none_or(|(lo, hi)| p.z >= lo - touch && p.z <= hi + touch))
        .map(|(g, q)| (g.handle, !is_panel(&g.tag, panel), g.plan.center().dist(q)))
        .min_by(|a, b| (a.1, a.2).partial_cmp(&(b.1, b.2)).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(h, _, _)| h)
}

/// How far the build moved a device for the field (its `location` from its `design:location`,
/// model feet; drawing units by `upf`): none when it carries no such correction.
fn moved_for_field(ps: &Props, upf: f64) -> Option<Vec2> {
    let xy = |k: &str| -> Option<Vec2> {
        let v: Vec<f64> = ps.get(k)?.text().split(',').filter_map(|x| x.trim().parse().ok()).collect();
        match v[..] {
            [x, y, ..] if x.is_finite() && y.is_finite() => Some(Vec2::new(x, y)),
            _ => None,
        }
    };
    let moved = (xy("location")? - xy("design:location")?) * upf;
    (moved.len() > 1e-9 && moved.len().is_finite()).then_some(moved)
}

/// Fixed furniture placed from the plan (FURNISH's): each piece's plan extent and its body's
/// bottom and top (drawing units). A piece whose height is unknown is left out.
fn furniture_bodies(d: &Drawing) -> Vec<(Bounds2, f64, f64)> {
    let zs = |m: &Mesh, k: f64, z: f64| {
        m.vertices
            .iter()
            .take(100_000)
            .filter(|v| v.z.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z * k + z), b.max(v.z * k + z)))
    };
    d.model
        .iter()
        .filter(|e| e.common.xdata.iter().any(|t| t.code == 1001 && t.value == super::super::furnish::FURNISH_APP))
        .take(MAX_DEVICES)
        .filter_map(|e| {
            let (z0, z1) = match &e.kind {
                EntityKind::Mesh(m) => zs(m, 1.0, 0.0),
                EntityKind::Insert(i) => d.blocks.get(&i.block).map_or((f64::INFINITY, f64::NEG_INFINITY), |b| {
                    b.entities.iter().take(10_000).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, c), x| match &x.kind {
                        EntityKind::Mesh(m) => {
                            let (lo, hi) = zs(m, i.scale.z, i.insert.z);
                            (a.min(lo.min(hi)), c.max(hi.max(lo)))
                        }
                        _ => (a, c),
                    })
                }),
                _ => return None,
            };
            let bb = cadaddy_doc::entity_bounds(d, e, 0);
            (z0 < z1 && z0.is_finite() && z1.is_finite() && !bb.is_empty()).then(|| (Bounds2::from_points([bb.min, bb.max]), z0, z1))
        })
        .collect()
}

/// Whether a built wall's type (its `type` build tag: a wall type of the spec by name or legend
/// tag) carries a fire rating (`1 HR`; none, empty or zero hours: not rated).
fn wall_rated(e: &cadaddy_doc::Entity, sp: &BuildingSpec) -> bool {
    let Some(name) = super::super::bimlook::made_tag(e, "type").map(str::trim).filter(|t| !t.is_empty()) else { return false };
    let named = |t: &cadaddy_walk3d::WallType| {
        t.name.trim().eq_ignore_ascii_case(name) || t.assembly.as_ref().is_some_and(|a| a.tag.trim().eq_ignore_ascii_case(name))
    };
    sp.wall_types.iter().filter(|t| named(t)).any(|t| {
        // Hours of rating: a digit other than 0 (`1 HR`, `3/4 HR`; not `NONE`, `0 HR`).
        t.assembly.as_ref().and_then(|a| a.fire_rating.as_deref()).is_some_and(|r| r.chars().any(|c| c.is_ascii_digit() && c != '0'))
    })
}

/// The box a routed run's end at `p` is at: the box of its level whose entry, or whose device
/// (where the router ends the device's runs; a gang box holds several; a device moved for the
/// field also where the documents draw it), is nearest it, within `touch`, whatever its circuit,
/// never `not` (the box the run's other end is in).
fn touched_box(boxes: &[DevBox], level: &str, p: Vec3, touch: f64, not: Option<usize>) -> Option<usize> {
    boxes
        .iter()
        .enumerate()
        .filter(|(bi, b)| Some(*bi) != not && b.level.eq_ignore_ascii_case(level))
        .map(|(bi, b)| (bi, super::dist(b.entry, p).min(super::dist(b.at, p)).min(b.drawn.map_or(f64::INFINITY, |q| super::dist(q, p)))))
        .filter(|(_, d)| *d <= touch)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(bi, _)| bi)
}

/// Move a run's end onto a box's entry as the field runs it: the drop the route ends in (the
/// points straight over or under its end) is taken back to where the run arrives at its height,
/// the run goes on square at that height (along the way it arrived, then across) to over or
/// under the entry, and plumb into it. A run arriving level at the box's own height (no drop)
/// jogs square at that height. Never a chord across the room at the box's height.
/// The plan point a run comes to its end `end` from (the last one off its end's drop), if any.
fn came_from(pts: &[Vec3], end: usize, upf: f64) -> Option<Vec2> {
    let tiny = upf / 192.0;
    let plan = |p: &Vec3| Vec2::new(p.x, p.y);
    let last = plan(if end == 0 { pts.first()? } else { pts.last()? });
    let mut it: Box<dyn Iterator<Item = &Vec3>> = if end == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
    it.find(|q| plan(q).dist(last) > tiny).map(plan)
}

/// A run end's key among the planned knockouts: its box, its end and where it comes from
/// (eighths of a sheet unit).
type KnockKey = (usize, [i64; 3], [i64; 2]);

fn knock_key(atom: usize, p: Vec3, came: Option<Vec2>) -> KnockKey {
    let q = |v: f64| if v.is_finite() { (v * 8.0).round().clamp(-1e15, 1e15) as i64 } else { 0 };
    let c = came.unwrap_or(Vec2::new(p.x, p.y));
    (atom, [q(p.x), q(p.y), q(p.z)], [q(c.x), q(c.y)])
}

/// The planned knockout of a run's end at `p` in the box `atom`, coming from `came`.
fn planned_entry(planned: &mut HashMap<KnockKey, Vec<Vec3>>, atom: usize, p: Vec3, came: Option<Vec2>) -> Option<Vec3> {
    planned.get_mut(&knock_key(atom, p, came)).and_then(Vec::pop)
}

/// The top of a run's drop at its end `end` (0: its first point; else its last): the highest of
/// the points over that end's plan point; its end's own height when it has none.
fn drop_top(pts: &[Vec3], end: usize, upf: f64) -> f64 {
    let tiny = upf / 192.0;
    let plan = |v: &Vec3| Vec2::new(v.x, v.y);
    let Some(p) = (if end == 0 { pts.first() } else { pts.last() }).copied() else { return 0.0 };
    let it: Box<dyn Iterator<Item = &Vec3>> = if end == 0 { Box::new(pts.iter()) } else { Box::new(pts.iter().rev()) };
    it.take_while(|q| plan(q).dist(plan(&p)) <= tiny).fold(p.z, |z, q| z.max(q.z))
}

/// The framing over each level (its joists, rim boards and trusses, as the router sees them, on
/// the level's plan; Q6631): where a run's drop into a box may not stand.
#[derive(Default)]
struct FrameCols {
    /// By level (lowercased): each member's centreline ends, half its thickness, its bottom and
    /// top, and what it is (`joist`, `truss`, `rim`).
    by_level: HashMap<String, Vec<(Vec2, Vec2, f64, f64, f64, &'static str)>>,
}

impl FrameCols {
    fn of(d: &Drawing, sp: &BuildingSpec, moves: &HashMap<String, Vec2>, upf: f64) -> FrameCols {
        let members = super::super::tradeatoms::framing_members(d, sp);
        // The members come on each level's own plan; the pieces are cut where the level's built
        // objects stand now: a stacked model's runs are moved by its stacking move before they
        // are cut again (`conduit.reroute`), none before the build stacks. The same move onto the
        // members (Q6747: an upper storey's rods found no joist over them).
        let now = level_offsets(d);
        let by_level = super::super::conduitroute::framing_over_levels(d, sp, &members, moves, upf)
            .into_iter()
            .map(|(k, v)| {
                let off = now.get(&k).copied().unwrap_or(Vec2::new(0.0, 0.0));
                (k, v.into_iter().map(|(o, f)| (f.a + off, f.b + off, f.t / 2.0, o.lo.z, o.hi.z, frame_word(f.kind))).collect())
            })
            .collect();
        FrameCols { by_level }
    }

    /// Whether a drop at `at` (its plan point; radius `r`) from its height up to `top` stands
    /// clear of every member over `level` (a member it reaches into it would go through the depth of).
    fn clear(&self, level: &str, at: Vec3, top: f64, r: f64) -> bool {
        let Some(list) = self.by_level.get(&level.to_ascii_lowercase()) else { return true };
        if !(at.is_finite() && top.is_finite() && r.is_finite()) {
            return true;
        }
        let (lo, hi) = (at.z.min(top), at.z.max(top));
        let p = Vec2::new(at.x, at.y);
        !list.iter().any(|(a, b, half, zb, zt, _)| hi > *zb && lo < *zt && super::super::conduitroute::seg_dist(p, *a, *b) < half + r)
    }

    /// The members over `level` a trapeze's rods hang from (Q6747); None where none is built.
    fn overhead(&self, level: &str, upf: f64) -> Option<std::sync::Arc<super::supports::Overhead>> {
        let list = self.by_level.get(&level.to_ascii_lowercase()).filter(|l| !l.is_empty())?;
        let members = list.iter().map(|&(a, b, half, z0, z1, kind)| super::supports::Member { a, b, half, z0, z1, kind }).collect();
        let o = super::supports::Overhead::new(members, upf);
        (!o.is_empty()).then(|| std::sync::Arc::new(o))
    }
}

/// How far each level's built objects stand from its own plan now (lowercased level name): the
/// stacking move a stacked model's objects took, none before the build stacks them.
fn level_offsets(d: &Drawing) -> HashMap<String, Vec2> {
    let mut out: HashMap<String, Vec2> = HashMap::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).is_some()) {
        if let Some(l) = super::super::bspec::made_level(e) {
            out.entry(l.to_ascii_lowercase()).or_insert_with(|| super::super::bspec::stacked_by(e));
        }
    }
    out
}

/// A framing member's kind as a word.
fn frame_word(k: super::super::conduitroute::FrameKind) -> &'static str {
    use super::super::conduitroute::FrameKind;
    match k {
        FrameKind::Truss => "truss",
        FrameKind::Rim => "rim board",
        FrameKind::IJoist | FrameKind::SawnJoist => "joist",
    }
}

/// Each box's knockouts for the routed runs ending in it (Q6552), chosen together so that no run
/// passes through another's drop: the runs coming along the box's long way from one end take its
/// knockouts from that end in, the lowest first (a higher run passes over a lower one's elbow);
/// the runs coming across it the middle ones left; one run, its centre. More runs than its top's
/// knockouts: one into each of its ends too (down beside it, into its side), the lowest from that
/// end; more still, its side's nearest again. `knocked`: each box's knockouts taken.
#[allow(clippy::too_many_arguments)]
fn plan_knockouts(
    paths: &BTreeMap<GroupKey, (Method, Vec<Path3>)>,
    boxes: &[DevBox],
    gear: &[Gear],
    moves: &HashMap<String, Vec2>,
    touch: f64,
    spacing: f64,
    keep: f64,
    upf: f64,
    clear: &dyn Fn(&DevBox, Vec3, f64) -> bool,
    knocked: &mut HashMap<usize, Vec<i64>>,
) -> HashMap<KnockKey, Vec<Vec3>> {
    let mut out: HashMap<KnockKey, Vec<Vec3>> = HashMap::new();
    if !(spacing.is_finite() && spacing > 0.0) {
        return out;
    }
    let tiny = upf / 192.0;
    let plan = |v: Vec3| Vec2::new(v.x, v.y);
    // Each box's arrivals: (side along it: -1, 1, or 0 across; height it comes at; key).
    let mut at_box: BTreeMap<usize, (usize, Vec<(i8, f64, KnockKey)>)> = BTreeMap::new();
    let mut n_ends = 0usize;
    for (key, (m, ps)) in paths {
        if !(m.routed && m.devices.is_empty() && m.feeder.is_none()) {
            continue;
        }
        for path in ps {
            for end in 0..2 {
                n_ends += 1;
                if n_ends > 2 * MAX_ATOMS {
                    return out;
                }
                let Some(p) = (if end == 0 { path.pts.first() } else { path.pts.last() }).copied() else { continue };
                if touched_gear(gear, &key.level, &m.panel, p, touch, moves).is_some() {
                    continue;
                }
                let Some(bi) = touched_box(boxes, &key.level, p, touch, None) else { continue };
                let Some(b) = boxes.get(bi) else { continue };
                let came = came_from(&path.pts, end, upf);
                // The height it comes at: the top of its drop.
                let top = drop_top(&path.pts, end, upf);
                let side = came.map_or(0, |c| {
                    let v = c - plan(b.entry);
                    let along = v.dot(b.along);
                    let across = (v - b.along * along).len();
                    if along.abs() > across + tiny { if along > 0.0 { 1 } else { -1 } } else { 0 }
                });
                at_box.entry(b.atom).or_insert((bi, Vec::new())).1.push((side, top, knock_key(b.atom, p, came)));
            }
        }
    }
    for (atom, (bi, mut arrivals)) in at_box {
        let Some(b) = boxes.get(bi) else { continue };
        if !(b.width.is_finite() && b.along.is_finite()) || arrivals.len() > 64 {
            continue;
        }
        let n = knockouts_each_side(b, spacing, keep);
        arrivals.sort_by(|x, y| x.1.total_cmp(&y.1));
        let taken = knocked.entry(atom).or_default();
        // A knockout whose drop from `top` stands clear of the framing (Q6631).
        let ok = |k: i64, top: f64| clear(b, knockout_at(b, k, n, spacing, keep), top);
        // One run into it: its centre; where a framing member stands over it, the nearest clear
        // knockout of its top, then of its ends.
        if let [(_, top, key)] = arrivals.as_slice() {
            let mut near: Vec<i64> = (-(n + 1)..=(n + 1)).collect();
            near.sort_by_key(|k| (k.abs() > n, k.abs(), *k));
            let k = near.into_iter().find(|k| ok(*k, *top)).unwrap_or(0);
            taken.push(k);
            out.entry(*key).or_default().push(knockout_at(b, k, n, spacing, keep));
            continue;
        }
        // Its knockouts from one end to the other (steps); more runs than its top takes: one
        // into each of its ends too.
        let mut free: Vec<i64> = (-n..=n).collect();
        // A knockout a framing member stands over is none of its top's (Q6631).
        let highest = arrivals.iter().map(|a| a.1).fold(f64::NEG_INFINITY, f64::max);
        let shut = free.iter().filter(|k| !ok(**k, highest)).count();
        if arrivals.len() + shut > free.len() {
            free.insert(0, -(n + 1));
            free.push(n + 1);
        }
        for (side, top, key) in arrivals.iter().filter(|a| a.0 != 0).chain(arrivals.iter().filter(|a| a.0 == 0)) {
            // From its own end inward; across: the middle; none free: its side's again. Each the
            // first whose drop clears the framing (Q6631), else as if none stood there.
            let pick = match side {
                -1 => free.iter().copied().find(|k| ok(*k, *top)).or_else(|| free.first().copied()),
                1 => free.iter().rev().copied().find(|k| ok(*k, *top)).or_else(|| free.last().copied()),
                _ => free.iter().copied().filter(|k| ok(*k, *top)).min_by_key(|k| k.abs()).or_else(|| free.iter().copied().min_by_key(|k| k.abs())),
            };
            let k = pick.unwrap_or(match side {
                -1 => -n,
                1 => n,
                _ => 0,
            });
            free.retain(|x| *x != k);
            taken.push(k);
            out.entry(*key).or_default().push(knockout_at(b, k, n, spacing, keep));
        }
    }
    out
}

/// How many knockouts box `b`'s top has each side of its centre (Q6552): `spacing` apart centre
/// to centre along its long way, each raceway's outside (`spacing` less the clearance `keep`)
/// within its width.
fn knockouts_each_side(b: &DevBox, spacing: f64, keep: f64) -> i64 {
    let outside = (spacing - keep).max(0.0) / 2.0;
    (((b.width / 2.0 - outside).max(0.0) / spacing + 1e-6).floor() as i64).clamp(0, 16)
}

/// Knockout `k` of box `b`: steps from its centre along its top, past the top's `n` each side
/// one in its end (beside it, at half its height); `keep` the conduit clearance.
fn knockout_at(b: &DevBox, k: i64, n: i64, spacing: f64, keep: f64) -> Vec3 {
    let (off, z) = if k.abs() <= n {
        ((k as f64) * spacing, b.entry.z)
    } else {
        ((k.signum() as f64) * (b.width / 2.0 + (spacing - keep).max(0.0) / 2.0), b.entry.z - b.height.max(0.0) / 2.0)
    };
    let o = b.along * off;
    Vec3::new(b.entry.x + o.x, b.entry.y + o.y, z)
}

/// Where a run enters box `b` (Q6552): its own knockout ([`knockouts_each_side`]); the box's
/// first, its centre, then the free one of its top nearest the side it comes from (`from`), then
/// one in its end on that side; every one taken, the nearest of its top's. `taken`: the box's
/// knockouts so far.
fn knockout(b: &DevBox, taken: &mut Vec<i64>, from: Option<Vec2>, spacing: f64, keep: f64, clear: &dyn Fn(Vec3) -> bool) -> Vec3 {
    if !(spacing.is_finite() && spacing > 0.0 && b.width.is_finite() && b.along.is_finite()) || taken.len() > 64 {
        return b.entry;
    }
    let n = knockouts_each_side(b, spacing, keep);
    let side = from.map_or(0.0, |q| (q - Vec2::new(b.entry.x, b.entry.y)).dot(b.along));
    // Its top's first, then its ends; the nearest the run's side.
    let rank = |k: &i64| {
        let at = knockout_at(b, *k, n, spacing, keep);
        (k.abs() > n, ((Vec2::new(at.x, at.y) - Vec2::new(b.entry.x, b.entry.y)).dot(b.along) - side).abs() + (*k as f64).abs() * 1e-6)
    };
    let by = |a: &i64, c: &i64| {
        let (x, y) = (rank(a), rank(c));
        x.0.cmp(&y.0).then(x.1.total_cmp(&y.1))
    };
    let all: Vec<i64> = (-(n + 1)..=(n + 1)).collect();
    // Its drop clear of the framing over the box (Q6631): a free knockout clear of it first.
    let ok = |k: &i64| clear(knockout_at(b, *k, n, spacing, keep));
    let k = if taken.is_empty() && ok(&0) {
        0
    } else {
        all.iter()
            .copied()
            .filter(|k| !taken.contains(k) && ok(k))
            .min_by(by)
            .or_else(|| taken.is_empty().then_some(0))
            .or_else(|| all.iter().copied().filter(|k| !taken.contains(k)).min_by(by))
            .or_else(|| all.iter().copied().filter(|k| k.abs() <= n).min_by(by))
            .unwrap_or(0)
    };
    taken.push(k);
    knockout_at(b, k, n, spacing, keep)
}

fn land_on(pts: &mut Vec<Vec3>, end: usize, entry: Vec3, upf: f64) {
    if end == 0 {
        pts.reverse();
    }
    let tiny = upf / 192.0;
    let plan = |p: Vec3| Vec2::new(p.x, p.y);
    if let Some(&last) = pts.last() {
        // The drop at the end: the trailing points over or under the last.
        let mut k = pts.len() - 1;
        while k > 0 && pts.get(k - 1).is_some_and(|q| plan(*q).dist(plan(last)) <= tiny) {
            k -= 1;
        }
        pts.truncate(k + 1);
        // A knockout on its way in (Q6552): it turns down there, never past it and back; one
        // beside its last stretch, a dogleg over onto it just before.
        if let (Some(&top), Some(&before)) = (pts.last(), k.checked_sub(1).and_then(|j| pts.get(j))) {
            let (a, p, q) = (plan(before), plan(top), plan(entry));
            let d = p - a;
            let l2 = d.dot(d);
            if l2 > tiny * tiny && p.dist(q) > tiny && (before.z - top.z).abs() <= tiny {
                let t = (q - a).dot(d) / l2;
                let m = a + d * t;
                let side = q - m;
                if (0.0..=1.0).contains(&t) {
                    let back = m - d * (side.len().min(t * l2.sqrt()) / l2.sqrt());
                    if let Some(last) = pts.last_mut() {
                        *last = Vec3::new(back.x, back.y, top.z);
                    }
                    if side.len() > tiny {
                        pts.push(Vec3::new(back.x + side.x, back.y + side.y, top.z));
                        if (back + side).dist(q) > tiny {
                            pts.push(Vec3::new(q.x, q.y, top.z));
                        }
                    }
                }
            }
        }
        if let Some(&top) = pts.last() {
            let (p, q) = (plan(top), plan(entry));
            let came = k.checked_sub(1).and_then(|j| pts.get(j)).map(|a| p - plan(*a));
            if p.dist(q) > tiny {
                if (q.x - p.x).abs() > tiny && (q.y - p.y).abs() > tiny {
                    // Along the way it arrived first, then across.
                    let along_x = came.is_none_or(|d| d.x.abs() >= d.y.abs());
                    let corner = if along_x { Vec2::new(q.x, p.y) } else { Vec2::new(p.x, q.y) };
                    pts.push(Vec3::new(corner.x, corner.y, top.z));
                }
                pts.push(Vec3::new(q.x, q.y, top.z));
            }
            if (entry.z - top.z).abs() > tiny || p.dist(q) > tiny {
                pts.push(entry);
            }
        }
    }
    // No piece of no length where a turn landed on a point already there.
    pts.dedup_by(|b, a| super::dist(*a, *b) <= tiny);
    if end == 0 {
        pts.reverse();
    }
}

/// Whether a luminaire takes an outlet box, from what its properties say (its schedule's and its
/// submittal's words; rules `luminaire_box`), and its type's fixture schedule row where its
/// properties don't carry the row yet.
pub(crate) fn luminaire_box(ps: &Props, schedule: &[cadaddy_walk3d::FixtureType]) -> super::BoxDecision {
    let lb = &rules().luminaire_box;
    let mut said: Vec<(String, String, String)> =
        lb.fields.iter().filter_map(|k| ps.get(k).map(|p| (k.clone(), p.text(), p.source.doc.clone().unwrap_or_default()))).collect();
    let mark = ps.get(key::TYPE_MARK).map(Prop::text).unwrap_or_default();
    if let Some(row) = schedule.iter().find(|r| !mark.trim().is_empty() && r.tag.trim().eq_ignore_ascii_case(mark.trim())) {
        let doc = format!("{} type {}", row.source, row.tag);
        for (k, v) in [("installation", &row.installation), ("fixture_description", &row.description)] {
            if !v.trim().is_empty() && !said.iter().any(|s| s.0 == k) {
                said.push((k.to_string(), v.clone(), doc.clone()));
            }
        }
    }
    lb.decide(&said)
}

/// The luminaires' boxes as their types need them now (a submittal applied since the build may
/// say a type has its own junction box): a box its luminaire no longer needs goes, and what ran
/// into it lands on the luminaire. How many went, and how many luminaires need a box they have
/// not got (the next build or `conduit.reroute` makes them).
pub(crate) fn sync_luminaire_boxes(d: &mut Drawing) -> (usize, usize) {
    let schedule = d.building_spec.as_deref().and_then(|j| BuildingSpec::from_json(j).ok()).map(|sp| sp.mep.fixture_schedule).unwrap_or_default();
    let mut gone: HashMap<Handle, Handle> = HashMap::new();
    let mut boxed: BTreeSet<Handle> = BTreeSet::new();
    for e in d.model.iter().take(super::MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        if ps.get(super::ATOM_KEY).map(Prop::text).as_deref() != Some("box") {
            continue;
        }
        let Some(dev) = ps.get(key::BOX_OF).and_then(|p| Handle::parse_hex(p.text().trim())) else { continue };
        let Some(de) = d.model.get(dev) else { continue };
        let dps = props::read(&de.common.xdata);
        let kind = dps.get(key::KIND).map(Prop::text).unwrap_or_default();
        if box_kind(&kind, &de.common.layer) != Some("luminaire") {
            continue;
        }
        boxed.insert(dev);
        if !luminaire_box(&dps, &schedule).takes_box {
            gone.insert(e.handle, dev);
        }
    }
    // Luminaires that need a box and have none (one a person or the scope left out aside).
    let missing = d
        .model
        .iter()
        .take(super::MAX_ELEMENTS)
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("device") && !boxed.contains(&e.handle))
        .filter(|e| {
            let ps = props::read(&e.common.xdata);
            let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
            box_kind(&kind, &e.common.layer) == Some("luminaire")
                && ps.get(key::MISPLACED).is_none()
                && ps.get("junction_box").is_some()
                && luminaire_box(&ps, &schedule).takes_box
        })
        .count();
    if gone.is_empty() {
        return (0, missing);
    }
    // The ring on a box that goes goes with it.
    let rings: BTreeSet<Handle> = d
        .model
        .iter()
        .take(super::MAX_ELEMENTS)
        .filter(|e| props::read(&e.common.xdata).get(super::ATOM_KEY).map(Prop::text).as_deref() == Some("ring"))
        .filter(|e| super::connects_of(e).iter().any(|h| gone.contains_key(h)))
        .map(|e| e.handle)
        .collect();
    // Whatever names a box that goes names its luminaire instead; the luminaire loses its box.
    let mut changes: Vec<(Handle, Props)> = Vec::new();
    for e in d.model.iter().take(super::MAX_ELEMENTS) {
        if gone.contains_key(&e.handle) || rings.contains(&e.handle) {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        let own_box = ps.get("box").and_then(|p| Handle::parse_hex(p.text().trim())).filter(|b| gone.contains_key(b));
        let cn = super::connects_of(e);
        if own_box.is_none() && !cn.iter().any(|h| gone.contains_key(h)) {
            continue;
        }
        let mut ps2 = ps.clone();
        if own_box.is_some() {
            ps2.remove("box");
            let fed = ps.get("fed_by").map(Prop::text).unwrap_or_default();
            if fed.trim().is_empty() {
                ps2.remove(key::CONNECTS);
            } else {
                ps2.set(key::CONNECTS, Prop::new(fed, Source::computed()));
            }
        } else {
            let mut now: Vec<Handle> = cn.iter().map(|h| gone.get(h).copied().unwrap_or(*h)).collect();
            now.dedup();
            ps2.set(key::CONNECTS, Prop::new(now.iter().map(|h| h.hex()).collect::<Vec<_>>().join(","), Source::computed()));
        }
        changes.push((e.handle, ps2));
    }
    for (h, ps) in changes {
        let _ = d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &ps).into());
    }
    let n = gone.len();
    for b in gone.into_keys().chain(rings) {
        d.remove_entity(b);
    }
    super::reindex(d);
    (n, missing)
}

/// Why a luminaire takes a box or none, in words: the words found and where.
fn why_box(dec: &super::BoxDecision) -> String {
    let yes = if dec.takes_box { "box" } else { "no box" };
    if dec.found.is_empty() {
        return format!("{yes}: {}", dec.source);
    }
    let doc = if dec.doc.is_empty() { String::new() } else { format!(", {}", dec.doc) };
    format!("{yes}: {} \"{}\"{doc}", dec.field, dec.found)
}

/// Where a feeder's riser was cut (Q6347), one end of its piece runs on in the next piece.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cut {
    /// At a floor: the head of the piece below (`true`: it takes the coupling) or the foot of
    /// the piece over it (`false`: its fittings go).
    Floor(bool),
    /// At the slab level's stub-up top: the buried piece's head (its transition) or the foot of
    /// the piece over it (`false`: the transition joins them, its fittings go).
    Stub(bool),
}

/// Whether end `end` of a feeder's chain `pts` (on `level`; `buried`: the buried raceway's) is
/// where the model cut its riser (Q6347): a vertical end at a floor it passes (its foot at its
/// level's floor over a level below, its head at a higher level's floor; Q6453: the levels whose
/// plan holds it, [`super::super::risercut::riser_levels`]) or at the slab level's
/// stub-up top (the underground rules' stub height over the floor). Such an end lands in no gear
/// or box: it runs on in the next piece.
fn feeder_cut(sp: &BuildingSpec, level: &str, buried: bool, pts: &[Vec3], end: usize, tol: f64, upf: f64) -> Option<Cut> {
    let here = sp.level(level).map(|l| l.elevation_ft).filter(|e| e.is_finite())?;
    let on_slab = super::super::ugplan::slab_level(sp).is_some_and(|s| s.eq_ignore_ascii_case(level));
    let stub = super::super::ugplan::rules().stubup.conduit_top_ft;
    let near = |a: f64, b: f64| (a - b).abs() <= tol.max(1e-6);
    let (p, q) = if end == 0 { (pts.first(), pts.get(1)) } else { (pts.last(), pts.len().checked_sub(2).and_then(|i| pts.get(i))) };
    let (p, q) = (p?, q?);
    if (p.x - q.x).hypot(p.y - q.y) > tol || (p.z - q.z).abs() <= tol {
        return None;
    }
    let up = p.z > q.z;
    if on_slab && stub.is_finite() && near(p.z, (here + stub) * upf) && up == buried {
        return Some(Cut::Stub(buried));
    }
    // Only the floors the riser passes where it stands (Q6453): a mezzanine or partial level
    // elsewhere at the same height is no floor it was cut at.
    let floors: Vec<f64> =
        super::super::risercut::riser_levels(sp, level, [p.x, p.y], &|q, from, to| super::super::gearbuild::feeder_carry(sp, q, from, to))
            .into_iter()
            .map(|l| l.elevation_ft)
            .collect();
    if up && floors.iter().any(|f| *f > here + 1e-6 && near(p.z, f * upf)) {
        return Some(Cut::Floor(true));
    }
    (!up && !on_slab && floors.iter().any(|f| *f < here - 1e-6) && near(p.z, here * upf)).then_some(Cut::Floor(false))
}

/// The joints of a feeder chain's cut ends (`cut`, from [`feeder_cut`]; the buried piece's
/// head at its stub-up is [`bury`]'s transition): one coupling at each floor, on the piece below;
/// the piece over the floor or over the stub-up gives up its end's fittings. Returns the joints
/// made.
fn feeder_joints(cut: [Option<Cut>; 2], pieces: &mut Pieces, rw: &super::Raceway, rl: &super::AtomRules) -> usize {
    let mut made = 0usize;
    // The head first: dropping the foot's fittings moves the pieces' indices, not the ends'.
    for end in [1usize, 0] {
        let joint = match cut.get(end).copied().flatten() {
            Some(Cut::Floor(keep)) => Some((keep, rl.floor_joint_source.as_str())),
            Some(Cut::Stub(false)) => Some((false, rl.transition_source.as_str())),
            _ => None,
        };
        if let Some((keep, why)) = joint
            && super::join_at_floor(pieces, end, keep, rw, why)
        {
            made += 1;
        }
    }
    made
}

/// The feeder a feeder's run is routed for (`mep.feeders` index): its source names the feeder's
/// tag and source (`feeder F7 PA→U-101→U-201`), and the gear it goes to first is the feeder's
/// end, or a copy of it (`U-101` of a typical `U`). Feeders alike in all three are one type: the
/// first. A row whose end names that very copy goes before a typical panel's row (Q6680: a
/// per-copy row `F6 P1→U-101` beside the typical `F6 P1→U`).
pub(crate) fn feeder_of_run(sp: &BuildingSpec, r: &MepRun) -> Option<usize> {
    let rest = r.source_sheet.strip_prefix("feeder ")?;
    let first_of = |f: &cadaddy_walk3d::Feeder| {
        rest.strip_prefix(&format!("{} {}→", f.tag, f.from)).map(|to| to.split('→').next().unwrap_or_default().trim().to_string())
    };
    let feeders = || sp.mep.feeders.iter().take(MAX_RUNS);
    feeders()
        .position(|f| first_of(f).is_some_and(|first| !f.to.trim().is_empty() && f.to.trim().eq_ignore_ascii_case(&first)))
        .or_else(|| feeders().position(|f| first_of(f).is_some_and(|first| !f.to.trim().is_empty() && feeder_lands_on(f, &first))))
}

/// Whether a piece of gear is one a feeder lands on: its source, its end, or a copy of its end.
pub(crate) fn feeder_lands_on(f: &cadaddy_walk3d::Feeder, tag: &str) -> bool {
    let (t, to) = (tag.trim().to_ascii_uppercase(), f.to.trim().to_ascii_uppercase());
    t == f.from.trim().to_ascii_uppercase() || t == to || (!to.is_empty() && t.strip_prefix(&to).is_some_and(|x| x.starts_with('-')))
}

/// A cable's or wire's makeup at the panels its run ends in (`ends`: none, one or both): each
/// end a panel's makeup in place of a box's.
/// `ends`: each panel end's can height, feet, where known (Q6206: the makeup runs down the can to
/// the breaker).
fn panel_makeup(a: &mut Atom, ends: &[Option<f64>], rl: &super::AtomRules) {
    let each: Vec<f64> = ends.iter().take(2).map(|h| super::super::conduitroute::panel_end_makeup_ft(*h)).collect();
    let more: f64 = each.iter().map(|m| (m - rl.makeup_ft.max(0.0)).max(0.0)).sum();
    if more > 0.0 && more.is_finite() {
        a.length_ft += more;
        let shown = each.iter().map(|m| format!("{:.2}", m)).collect::<Vec<_>>().join(", ");
        a.extra.push(("panel_makeup_ft", shown, rl.panel_makeup_source.clone()));
    }
}

/// One set of a feeder's conductors as a makeup (`3#1 + 1#1 + 1#6G`).
pub(crate) fn feeder_makeup(f: &cadaddy_walk3d::Feeder) -> String {
    let size = |s: &str| -> String {
        let t = s.trim().trim_start_matches('#').to_ascii_lowercase();
        t.split_whitespace().next().unwrap_or_default().to_string()
    };
    let phase = size(&f.size);
    let mut parts = vec![format!("{}#{}", f.phases.clamp(1, 4), if phase.is_empty() { "12".into() } else { phase.clone() })];
    if f.neutrals > 0 {
        let n = size(&f.neutral_size);
        parts.push(format!("{}#{}", f.neutrals.min(4), if n.is_empty() { phase.clone() } else { n }));
    }
    if f.grounds > 0 {
        let g = size(&f.ground_size);
        parts.push(format!("{}#{}G", f.grounds.min(4), if g.is_empty() { phase } else { g }));
    }
    parts.join(" + ")
}

/// A panel's phase count (1 or 3) by its schedule header's `volts/phase` (or a `phase` entry),
/// else its equipment row's properties; 3 when neither says (most panelboards are three phase).
pub(crate) fn panel_phases(sp: &BuildingSpec, panel: &str) -> u32 {
    let p = panel.trim();
    if p.is_empty() {
        return 3;
    }
    let is_volt_or_phase = |k: &str| {
        let k = k.to_ascii_uppercase();
        k.contains("VOLT") || k.contains("PHASE")
    };
    let from_schedule = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|s| s.panel.trim().eq_ignore_ascii_case(p))
        .flat_map(|s| s.header.iter())
        .filter(|(k, _)| is_volt_or_phase(k))
        .find_map(|(_, v)| super::phases_in(v));
    from_schedule
        .or_else(|| {
            sp.mep
                .equipment
                .iter()
                .filter(|e| e.tag.trim().eq_ignore_ascii_case(p))
                .flat_map(|e| e.properties.iter())
                .filter(|(k, _)| is_volt_or_phase(k))
                .find_map(|(_, v)| super::phases_in(v))
        })
        .unwrap_or(3)
}

/// A panel's voltage from its schedule row's properties (`VOLTS`, `VOLTAGE`), as the colour
/// table names it.
pub(crate) fn gear_voltage(sp: &BuildingSpec, panel: &str) -> Option<String> {
    let e = sp.mep.equipment.iter().find(|e| !panel.is_empty() && e.tag.trim().eq_ignore_ascii_case(panel.trim()))?;
    let v = e.properties.iter().find(|(k, _)| k.to_ascii_uppercase().contains("VOLT")).map(|(_, v)| v.to_ascii_uppercase())?;
    if v.contains("480") || v.contains("277") {
        Some("277/480".into())
    } else if v.contains("240") {
        Some("120/240".into())
    } else if v.contains("208") {
        Some("120/208".into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6867: a wall device's back (its body on the face of a wall behind it, facing +y) and a
    /// routed run ending in the wall behind it going on through that back into it, square out
    /// of the wall at its height; no face, nothing.
    #[test]
    fn a_run_ending_in_the_wall_behind_a_device_goes_into_its_back() {
        let plan = Bounds2::new(Vec2::new(26.0, 7.25), Vec2::new(34.0, 11.25));
        let back = back_of(&plan, Some(Vec2::new(0.0, 2.0)), 72.0).expect("back");
        assert!((back.x - 30.0).abs() < 1e-9 && (back.y - 7.25).abs() < 1e-9 && (back.z - 72.0).abs() < 1e-9, "{back:?}");
        assert!(back_of(&plan, None, 72.0).is_none());
        let mut pts = vec![Vec3::new(30.0, 3.625, 110.0), Vec3::new(30.0, 3.625, 72.0)];
        into_back(&mut pts, 1, Some(back), 12.0);
        assert_eq!(pts.last(), Some(&Vec3::new(30.0, 7.25, 72.0)), "{pts:?}");
        let mut rev = vec![Vec3::new(30.0, 3.625, 72.0), Vec3::new(30.0, 3.625, 110.0)];
        into_back(&mut rev, 0, Some(back), 12.0);
        assert_eq!(rev.first(), Some(&Vec3::new(30.0, 7.25, 72.0)), "{rev:?}");
        // Already at its back, or no back: unchanged.
        let mut at = vec![Vec3::new(30.0, 0.0, 110.0), Vec3::new(30.0, 7.25, 72.0)];
        into_back(&mut at, 1, Some(back), 12.0);
        assert_eq!(at.len(), 2);
        into_back(&mut at, 1, None, 12.0);
        assert_eq!(at.len(), 2);
        let bare = [Bare {
            device: Handle(1),
            level: "L1".into(),
            circuit: "LP1-5".into(),
            entry: Vec3::new(30.0, 9.25, 72.0),
            back: Some(back),
            leads: true,
        }];
        // An end 3-5/8" behind its back, 9-1/4" from its middle: found by its back.
        assert!(touched_bare_at(&bare, "L1", Vec3::new(30.0, 3.625, 72.0), 6.0, None).is_some());
        assert!(touched_bare_at(&bare, "L1", Vec3::new(30.0, -3.0, 72.0), 6.0, None).is_none());
    }

    fn path(run: usize, pts: &[[f64; 3]]) -> Path3 {
        Path3 { pts: pts.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect(), run }
    }

    fn length(ps: &[Path3]) -> f64 {
        ps.iter().map(|p| p.pts.windows(2).map(|w| if let [a, b] = w { super::super::dist(*a, *b) } else { 0.0 }).sum::<f64>()).sum()
    }

    /// A 4" box at (48, 0), its top at 20 (sheet inches), its long way along x.
    fn box_at_48() -> DevBox {
        DevBox {
            device: Handle(0x10),
            level: "L1".into(),
            circuit: "LP1-1".into(),
            entry: Vec3::new(48.0, 0.0, 20.0),
            along: Vec2::new(1.0, 0.0),
            width: 4.0,
            height: 4.0,
            atom: 0,
            at: Vec3::new(48.0, 0.0, 18.0),
            drawn: None,
            family: "receptacle",
        }
    }

    #[test]
    fn a_segment_runs_into_a_wall_footprint_when_it_crosses_touches_or_lies_in_it() {
        let wall = [Vec2::new(117.0, 6.0), Vec2::new(123.0, 6.0), Vec2::new(123.0, 138.0), Vec2::new(117.0, 138.0)];
        // Across the partition in front of the south wall: two rooms.
        assert!(segment_crosses(&wall, Vec2::new(110.0, 11.0), Vec2::new(130.0, 11.0)));
        // Both in one room beside it, or past its end.
        assert!(!segment_crosses(&wall, Vec2::new(100.0, 11.0), Vec2::new(116.0, 11.0)));
        assert!(!segment_crosses(&wall, Vec2::new(110.0, 2.0), Vec2::new(130.0, 2.0)));
        // Wholly inside it; touching its face.
        assert!(segment_crosses(&wall, Vec2::new(118.0, 20.0), Vec2::new(122.0, 30.0)));
        assert!(segment_crosses(&wall, Vec2::new(110.0, 20.0), Vec2::new(117.0, 20.0)));
        // Hostile: too few points, not numbers.
        assert!(!segment_crosses(&wall[..2], Vec2::new(110.0, 11.0), Vec2::new(130.0, 11.0)));
        assert!(!segment_crosses(&wall, Vec2::new(f64::NAN, 11.0), Vec2::new(130.0, f64::NAN)));
    }

    #[test]
    fn a_run_turns_down_at_its_knockout_on_its_way_in_never_past_it_and_back() {
        // Q6552: from the west at 100 to the box's centre; its knockout is 1-1/2" short of it.
        let mut pts = vec![Vec3::new(0.0, 0.0, 100.0), Vec3::new(48.0, 0.0, 100.0), Vec3::new(48.0, 0.0, 20.0)];
        land_on(&mut pts, 1, Vec3::new(46.5, 0.0, 20.0), 12.0);
        assert!(pts.iter().all(|p| p.x <= 46.5 + 1e-9), "{pts:?}");
        assert_eq!(pts.last().copied(), Some(Vec3::new(46.5, 0.0, 20.0)));
        assert_eq!(pts.get(pts.len() - 2).copied(), Some(Vec3::new(46.5, 0.0, 100.0)));
        // One beside its last stretch: a dogleg over onto it just before, square; the stretch
        // itself stays where it was laid.
        let mut pts = vec![Vec3::new(0.0, 0.0, 100.0), Vec3::new(48.0, 0.0, 100.0), Vec3::new(48.0, 0.0, 20.0)];
        land_on(&mut pts, 1, Vec3::new(48.0, 1.5, 20.0), 12.0);
        assert_eq!(pts.get(pts.len() - 2).copied(), Some(Vec3::new(48.0, 1.5, 100.0)), "{pts:?}");
        assert!(pts.iter().filter(|p| p.y > 1e-9).all(|p| p.x >= 46.5 - 1e-9), "{pts:?}");
        assert!(pts.windows(2).all(|w| matches!(w, [a, b] if (a.x - b.x).abs() < 1e-9 || (a.y - b.y).abs() < 1e-9)), "{pts:?}");
    }

    #[test]
    fn runs_into_one_box_from_one_end_take_its_knockouts_from_that_end_the_lowest_first() {
        // Q6552: three runs come along the box's long way from the west at 108, 100 and 104, one
        // from the east at 100.
        let key =
            GroupKey { system: "E-BRANCH".into(), level: "L1".into(), circuit_tag: "c".into(), cable: false, buried: false, steel: false, copy: 0 };
        let m = Method { routed: true, ..Method::default() };
        let run = |from_x: f64, z: f64| Path3 { pts: vec![Vec3::new(from_x, 0.0, z), Vec3::new(48.0, 0.0, z), Vec3::new(48.0, 0.0, 20.0)], run: 0 };
        let mut paths = BTreeMap::new();
        paths.insert(key, (m, vec![run(0.0, 108.0), run(10.0, 100.0), run(20.0, 104.0), run(96.0, 100.0)]));
        let mut knocked = HashMap::new();
        let mut planned = plan_knockouts(&paths, &[box_at_48()], &[], &HashMap::new(), 6.0, 1.5, 0.5, 12.0, &|_, _, _| true, &mut knocked);
        let mut at = |from_x: f64| planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(Vec2::new(from_x, 0.0))).expect("planned");
        // Four into a box of three knockouts: the lowest from the west into its west end
        // (beside it, into its side at half its height), the next ones further in; the east one
        // into its east end.
        assert_eq!(at(10.0), Vec3::new(45.5, 0.0, 18.0));
        assert_eq!(at(96.0), Vec3::new(50.5, 0.0, 18.0));
        assert_eq!(at(20.0), Vec3::new(46.5, 0.0, 20.0));
        assert_eq!(at(0.0), Vec3::new(48.0, 0.0, 20.0));
        assert_eq!(knocked.get(&0).map(Vec::len), Some(4));
        // Each once: a second run with the same end and way in gets none planned.
        assert!(planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(Vec2::new(10.0, 0.0))).is_none());
        // Unplanned, one at a time: the first at the centre, then the free one of its top nearest
        // its side.
        assert_eq!(knockout(&box_at_48(), &mut vec![], Some(Vec2::new(0.0, 0.0)), 1.5, 0.5, &|_| true), Vec3::new(48.0, 0.0, 20.0));
        let mut taken = vec![0];
        assert_eq!(knockout(&box_at_48(), &mut taken, Some(Vec2::new(0.0, 0.0)), 1.5, 0.5, &|_| true), Vec3::new(46.5, 0.0, 20.0));
        assert_eq!(knockout(&box_at_48(), &mut taken, Some(Vec2::new(0.0, 0.0)), 1.5, 0.5, &|_| true), Vec3::new(49.5, 0.0, 20.0));
        // Its top full: into its end on the run's side.
        assert_eq!(knockout(&box_at_48(), &mut taken, Some(Vec2::new(0.0, 0.0)), 1.5, 0.5, &|_| true), Vec3::new(45.5, 0.0, 18.0));
        let _ = knockout(&box_at_48(), &mut vec![], Some(Vec2::new(f64::NAN, 0.0)), f64::NAN, 0.5, &|_| true);
    }

    #[test]
    fn a_drop_into_a_knockout_never_stands_in_a_framing_member() {
        // Q6631: an I-joist (1-3/4" wide, 90 to 110 sheet inches) runs square to the box's long
        // way over one of its knockouts; a run's drop there would go through the joist's depth.
        let joist_at = |x: f64| FrameCols {
            by_level: HashMap::from([("l1".to_string(), vec![(Vec2::new(x, -50.0), Vec2::new(x, 50.0), 0.875, 90.0, 110.0, "joist")])]),
        };
        let r = (1.5 - 0.5) / 2.0;
        let in_joist = |q: Vec3, x: f64| (q.x - x).abs() < 0.875 + r;
        // The column's own test: under the joist's bottom, or beside it, it is clear.
        let fc = joist_at(46.5);
        assert!(!fc.clear("L1", Vec3::new(46.5, 0.0, 20.0), 100.0, r));
        assert!(fc.clear("L1", Vec3::new(46.5, 0.0, 20.0), 80.0, r), "a drop wholly under the joist");
        assert!(fc.clear("L1", Vec3::new(48.0, 0.0, 20.0), 100.0, r));
        assert!(fc.clear("L2", Vec3::new(46.5, 0.0, 20.0), 100.0, r), "another level's framing");
        let key =
            GroupKey { system: "E-BRANCH".into(), level: "L1".into(), circuit_tag: "c".into(), cable: false, buried: false, steel: false, copy: 0 };
        let run = |from_x: f64, z: f64| Path3 { pts: vec![Vec3::new(from_x, 0.0, z), Vec3::new(48.0, 0.0, z), Vec3::new(48.0, 0.0, 20.0)], run: 0 };
        let plan = |runs: Vec<Path3>, x: f64| {
            let fc = joist_at(x);
            let clear = |b: &DevBox, q: Vec3, top: f64| fc.clear(&b.level, q, top, r);
            let mut paths = BTreeMap::new();
            paths.insert(key.clone(), (Method { routed: true, ..Method::default() }, runs));
            plan_knockouts(&paths, &[box_at_48()], &[], &HashMap::new(), 6.0, 1.5, 0.5, 12.0, &clear, &mut HashMap::new())
        };
        // Two from the west: the lowest would take the west knockout (46.5), in the joist; it
        // takes the centre, the next the east one.
        let mut planned = plan(vec![run(10.0, 100.0), run(0.0, 104.0)], 46.5);
        let low = planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(Vec2::new(10.0, 0.0))).expect("planned");
        let high = planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(Vec2::new(0.0, 0.0))).expect("planned");
        assert!(!in_joist(low, 46.5) && !in_joist(high, 46.5), "{low:?} {high:?}");
        assert_eq!((low, high), (Vec3::new(48.0, 0.0, 20.0), Vec3::new(49.5, 0.0, 20.0)));
        // Three runs (west, east, across) into a box of three knockouts, one shut by the joist:
        // none takes the shut one; the box's end is opened for the third.
        let across = Path3 { pts: vec![Vec3::new(48.0, 60.0, 104.0), Vec3::new(48.0, 0.0, 104.0), Vec3::new(48.0, 0.0, 20.0)], run: 0 };
        let mut planned = plan(vec![run(10.0, 100.0), run(96.0, 100.0), across], 46.5);
        let entries: Vec<Vec3> = [Vec2::new(10.0, 0.0), Vec2::new(96.0, 0.0), Vec2::new(48.0, 60.0)]
            .iter()
            .map(|c| planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(*c)).expect("planned"))
            .collect();
        assert!(entries.iter().all(|q| !in_joist(*q, 46.5)), "{entries:?}");
        assert!(entries.iter().enumerate().all(|(i, q)| entries.iter().skip(i + 1).all(|o| o != q)), "each its own: {entries:?}");
        // One run, the joist over the box's centre: the nearest knockout clear of it.
        let mut planned = plan(vec![run(10.0, 100.0)], 48.0);
        let one = planned_entry(&mut planned, 0, Vec3::new(48.0, 0.0, 20.0), Some(Vec2::new(10.0, 0.0))).expect("planned");
        assert_eq!(one, Vec3::new(46.5, 0.0, 20.0));
        // Unplanned, one at a time: the same.
        let fc = joist_at(48.0);
        let clear = |q: Vec3| fc.clear("L1", q, 100.0, r);
        let first = knockout(&box_at_48(), &mut vec![], Some(Vec2::new(96.0, 0.0)), 1.5, 0.5, &clear);
        assert_eq!(first, Vec3::new(49.5, 0.0, 20.0), "the clear one nearest the run's side");
        // No clear one at all: as before (the centre), never no knockout.
        assert_eq!(knockout(&box_at_48(), &mut vec![], None, 1.5, 0.5, &|_| false), Vec3::new(48.0, 0.0, 20.0));
    }

    #[test]
    fn a_route_laid_before_its_device_moved_still_lands_in_its_box() {
        // Test finding (fix-box-collisions): a device moved 2 ft for the field; the router's
        // route still ended where the documents draw it, found no box within its touch and the
        // circuit's raceway was cut there.
        let moved = Vec3::new(24.0, 0.0, 0.0);
        let drawn = Vec3::new(100.0, 50.0, 20.0);
        let b = |drawn_at: Option<Vec3>| DevBox {
            device: Handle(0x10),
            level: "L1".into(),
            circuit: "LP1-3".into(),
            entry: drawn + moved + Vec3::new(0.0, 0.0, 2.0),
            along: Vec2::new(1.0, 0.0),
            width: 4.0,
            height: 4.0,
            atom: 0,
            at: drawn + moved,
            drawn: drawn_at,
            family: "receptacle",
        };
        assert_eq!(touched_box(&[b(Some(drawn))], "L1", drawn, 6.0, None), Some(0));
        assert_eq!(touched_box(&[b(None)], "L1", drawn, 6.0, None), None, "without its drawn spot the route finds nothing");
        assert_eq!(touched_box(&[b(Some(drawn))], "L2", drawn, 6.0, None), None);
    }

    #[test]
    fn a_stretch_two_legs_of_one_circuit_run_is_laid_once_and_they_part_in_a_box() {
        // Two legs leave one box (0,0) up to the ceiling (z 0 → 96) and east 20' together, then
        // one turns north and the other south: the shared rise and run are laid once.
        let a = path(0, &[[0.0, 0.0, 0.0], [0.0, 0.0, 96.0], [240.0, 0.0, 96.0], [240.0, 120.0, 96.0]]);
        let b = path(1, &[[0.0, 0.0, 0.0], [0.0, 0.0, 96.0], [240.0, 0.0, 96.0], [240.0, -120.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![a, b], 1.0);
        assert!((length(&laid) - (96.0 + 240.0 + 120.0 + 120.0)).abs() < 1e-6, "{once:?} {}", length(&laid));
        assert!((once.removed - 336.0).abs() < 1e-6, "{once:?}");
        // The second leg is what is left of it: from where they part.
        let second: Vec<&Path3> = laid.iter().filter(|p| p.run == 1).collect();
        assert_eq!(second.len(), 1);
        assert!(second.first().is_some_and(|p| p.pts.first().is_some_and(|q| super::super::dist(*q, Vec3::new(240.0, 0.0, 96.0)) < 1e-6)));
        // The same leg routed twice is one raceway.
        let c = path(2, &[[0.0, 0.0, 96.0], [120.0, 0.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![c.clone(), Path3 { pts: c.pts.iter().rev().copied().collect(), run: 3 }], 1.0);
        assert!((length(&laid) - 120.0).abs() < 1e-6 && once.stretches == 1, "{once:?}");
    }

    #[test]
    fn a_leg_that_leaves_another_midway_splits_it_there_for_the_junction() {
        // The second leg runs the first one's last 10' then turns off: the first is split where
        // the second leaves it, so three ends meet there.
        let a = path(0, &[[0.0, 0.0, 96.0], [240.0, 0.0, 96.0]]);
        let b = path(1, &[[240.0, 0.0, 96.0], [120.0, 0.0, 96.0], [120.0, 120.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![a, b], 1.0);
        assert_eq!(once.tees, 1, "{once:?}");
        let at = Vec3::new(120.0, 0.0, 96.0);
        let ends =
            laid.iter().flat_map(|p| [p.pts.first().copied(), p.pts.last().copied()]).flatten().filter(|q| super::super::dist(*q, at) < 1.0).count();
        assert_eq!(ends, 3, "{:?}", laid.iter().map(|p| &p.pts).collect::<Vec<_>>());
        assert!((length(&laid) - 360.0).abs() < 1e-6);
    }

    #[test]
    fn a_conduit_into_a_box_and_the_next_out_of_it_are_two() {
        // Device to device: one run drops into the box at (120, 0), the next rises out of it
        // and goes on the other way. Two conduits at the box (one in, one out), nothing taken.
        let into = path(0, &[[0.0, 0.0, 96.0], [120.0, 0.0, 96.0], [120.0, 0.0, 20.0]]);
        let out = path(1, &[[120.0, 0.0, 20.0], [120.0, 0.0, 96.0], [240.0, 0.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![into, out], 1.0);
        assert_eq!(once, Once::default());
        assert_eq!(laid.len(), 2);
        // The same, but the second goes back the way the first came: that stretch (and its rise
        // with it) was laid twice.
        let into = path(0, &[[0.0, 0.0, 96.0], [120.0, 0.0, 96.0], [120.0, 0.0, 20.0]]);
        let back = path(1, &[[120.0, 0.0, 20.0], [120.0, 0.0, 96.0], [60.0, 0.0, 96.0], [60.0, 60.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![into, back], 1.0);
        assert!((once.removed - (76.0 + 60.0)).abs() < 1e-6, "{once:?}");
        assert!((length(&laid) - (120.0 + 76.0 + 60.0)).abs() < 1e-6, "{laid:?}");
    }

    #[test]
    fn a_run_is_never_split_at_its_own_end_or_on_a_point_it_has_twice() {
        // A routed run starts with its box's point twice (then rises): another run cut there
        // makes no zero-length piece of it.
        let a = path(0, &[[0.0, 0.0, 20.0], [0.0, 0.0, 20.0], [0.0, 0.0, 96.0], [240.0, 0.0, 96.0], [240.0, 0.0, 20.0]]);
        let b = path(1, &[[0.0, 0.0, 20.0], [0.0, 0.0, 96.0], [120.0, 0.0, 96.0], [120.0, 120.0, 96.0]]);
        let Laid { paths: laid, once, .. } = lay_once(vec![a.clone(), b], 1.0);
        assert!(laid.iter().all(|p| length(std::slice::from_ref(p)) > 1.0), "{laid:?}");
        // The first is split only where the second leaves it (120, 0): two pieces, its points kept.
        let first: Vec<&Path3> = laid.iter().filter(|p| p.run == 0).collect();
        assert_eq!(first.len(), 2, "{first:?}");
        assert_eq!(once.tees, 1);
        assert_eq!(first.first().map(|p| p.pts.len()), Some(4), "{first:?}");
        assert!((length(&laid) - (length(std::slice::from_ref(&a)) + 120.0)).abs() < 1e-6);
    }

    #[test]
    fn legs_side_by_side_or_crossing_or_at_another_height_stay_as_they_are() {
        // Parallel 6" apart (two raceways), crossing at a point, one a tier higher: nothing laid
        // twice, nothing taken.
        let a = path(0, &[[0.0, 0.0, 96.0], [240.0, 0.0, 96.0]]);
        let side = path(1, &[[0.0, 6.0, 96.0], [240.0, 6.0, 96.0]]);
        let cross = path(2, &[[120.0, -60.0, 96.0], [120.0, 60.0, 96.0]]);
        let high = path(3, &[[0.0, 0.0, 108.0], [240.0, 0.0, 108.0]]);
        let before = length(&[a.clone(), side.clone(), cross.clone(), high.clone()]);
        let Laid { paths: laid, once, .. } = lay_once(vec![a, side, cross, high], 1.0);
        assert_eq!(once, Once::default());
        assert_eq!(laid.len(), 4);
        assert!((length(&laid) - before).abs() < 1e-9);
    }

    #[test]
    fn hostile_paths_are_laid_once_without_panicking() {
        let nan = path(0, &[[f64::NAN, 0.0, 0.0], [1.0, f64::INFINITY, 0.0]]);
        let one = path(1, &[[0.0, 0.0, 0.0]]);
        let zero = path(2, &[[5.0, 5.0, 5.0], [5.0, 5.0, 5.0]]);
        let laid = lay_once(vec![nan, one, zero, path(3, &[])], f64::NAN).paths;
        assert!(laid.len() <= 4);
        let Laid { paths: laid, once, .. } = lay_once(Vec::new(), 1.0);
        assert!(laid.is_empty() && once == Once::default());
    }

    /// A switch leg that starts where a run of its circuit ended, that run all along another of
    /// the circuit's runs: laid once it is as if routed once (the leg leaves the raceway there);
    /// and a homerun run that ended at a shared raceway's end still meets it in its junction box.
    #[test]
    fn a_run_another_raceway_met_still_meets_it_when_its_stretch_is_laid_once() {
        let run = |id: &str, pts: serde_json::Value| json!({"system": "E-BRANCH", "level": "Level 1", "id": id, "points": pts, "size_in": [0.5, 0], "bottoms_ft": [8.0, 8.0], "height_source": "routed"});
        let tag = |id: &str| json!({"id": id, "kind": "circuit", "level": "Level 1", "at_ft": [0, 0], "fields": {"circuit": {"value": "Q-1", "source": "plan"}, "panel": {"value": "Q", "source": "plan"}}});
        let spec = |runs: Vec<serde_json::Value>| {
            let sp = json!({
                "version": 1, "units_per_foot": 12,
                "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10}],
                "mep": {"systems": [{"name": "E-BRANCH", "layer": "E-BRANCH", "kind": "conduit", "size_in": [0.5, 0], "bottom_ft": 8, "show": true}], "runs": runs},
                "tags": [tag("circuit:Level 1:room-1:Q-1"), tag("circuit:Level 1:room-1:Q-1~sw1")]
            });
            cadaddy_walk3d::BuildingSpec::from_json(&sp.to_string()).expect("spec")
        };
        let leg = run("circuit:Level 1:room-1:Q-1~sw1#3", json!([[240, 0], [240, 120]]));
        // Run 2 is all along run 1: it goes, and its end at (240, 0) is inside run 1.
        let twice = spec(vec![
            run("circuit:Level 1:room-1:Q-1#1", json!([[0, 0], [480, 0]])),
            run("circuit:Level 1:room-1:Q-1#2", json!([[0, 0], [240, 0]])),
            leg.clone(),
        ]);
        // As the field runs it: one raceway, the leg leaving it at (240, 0).
        let once = spec(vec![
            run("circuit:Level 1:room-1:Q-1#1", json!([[0, 0], [240, 0]])),
            run("circuit:Level 1:room-1:Q-1#2", json!([[240, 0], [480, 0]])),
            leg,
        ]);
        let (mut d1, mut d2) = (Drawing::default(), Drawing::default());
        let (r1, r2) = (build(&mut d1, &twice), build(&mut d2, &once));
        assert_eq!(r1["racewayLaidOnce"]["ft"], json!(20.0), "{r1}");
        for k in ["openEnds", "junctionBoxes", "atomChains"] {
            assert_eq!(r1[k], r2[k], "{k}: {r1} vs {r2}");
        }
        // A homerun's two runs, the second all along the first, its end where a shared
        // raceway starts: the shared raceway still meets the homerun there.
        let home = |id: &str| run(id, json!([[0, 0], [480, 0]]));
        let mut sp = spec(vec![
            home("circuit:Level 1:home:Q:1#home"),
            run("circuit:Level 1:home:Q:1#home2", json!([[0, 0], [240, 0]])),
            run("circuit:Level 1:home:Q:shared-0#shared", json!([[240, 0], [240, 120]])),
        ]);
        sp.tags.push(cadaddy_walk3d::tags::ElementTag {
            id: "circuit:Level 1:home:Q:1".into(),
            kind: "circuit".into(),
            level: "Level 1".into(),
            ..Default::default()
        });
        sp.tags.push(cadaddy_walk3d::tags::ElementTag {
            id: "circuit:Level 1:home:Q:shared-0".into(),
            kind: "circuit".into(),
            level: "Level 1".into(),
            ..Default::default()
        });
        let mut d3 = Drawing::default();
        let r3 = build(&mut d3, &sp);
        assert_eq!(r3["racewayLaidOnce"]["ft"], json!(20.0), "{r3}");
        assert_eq!(r3["junctionBoxes"], json!(1), "the shared raceway meets the homerun: {r3}");
    }

    #[test]
    fn the_rated_wall_remedy_is_the_project_rules_else_the_documents_else_the_default() {
        use super::super::boxclear::Remedy;
        let b = &super::super::rules().box_clear.back_to_back;
        let mut d = Drawing::default();
        let (r, src, named) = rated_box_remedy(&d, b);
        assert_eq!((r, named), (Remedy::Separate, false));
        assert!(src.contains("putty pads"), "the default names the alternative: {src}");
        // The job's documents named the pads.
        let m = super::super::super::conduitroute::Methods {
            rated_box_remedy: "putty pads".into(),
            rated_box_remedy_source: "spec 26 05 33: protect boxes with listed putty pads".into(),
            ..Default::default()
        };
        m.store(&mut d);
        let (r, src, named) = rated_box_remedy(&d, b);
        assert_eq!((r, named), (Remedy::Putty, true));
        assert!(src.starts_with("spec 26 05 33"), "{src}");
        // A note forbidding back-to-back devices over the pads the documents name (Q6553).
        let mut m = m;
        m.back_to_back_forbidden = "Sheet X-9 note 4: DO NOT INSTALL DEVICES BACK-TO-BACK".into();
        m.store(&mut d);
        let (r, src, _) = rated_box_remedy(&d, b);
        assert_eq!(r, Remedy::Separate);
        assert!(src.starts_with("Sheet X-9 note 4"), "{src}");
        assert_eq!(back_to_back_forbid(&d, b).map(|f| f.1), Some(false));
        // A project rule allowing them over the note: the documents' pads again.
        let v = cadaddy_doc::projrules::RuleValue::new("permitted").with_source("RFI 8");
        d.project_rules.set(cadaddy_doc::projrules::RuleDomain::Clearance, "back_to_back_boxes", v, "answered");
        assert_eq!(back_to_back_forbid(&d, b), None);
        assert_eq!(rated_box_remedy(&d, b).0, Remedy::Putty);
        // A project rule over them.
        let v = cadaddy_doc::projrules::RuleValue::new("separate").with_source("RFI 7");
        d.project_rules.set(cadaddy_doc::projrules::RuleDomain::Clearance, "rated_wall_boxes", v, "answered");
        let (r, src, _) = rated_box_remedy(&d, b);
        assert_eq!(r, Remedy::Separate);
        assert!(src.contains("RFI 7"), "{src}");
    }

    /// Two routed runs of one circuit leaving a box the same way: the circuit's shared stretch is
    /// one raceway, with its junction box where they part.
    #[test]
    fn the_atoms_lay_one_circuits_shared_stretch_once() {
        let routed = |id: &str, end: f64| json!({"system": "E-BRANCH", "level": "Level 1", "id": id, "points": [[0, 0], [240, 0], [240, end]], "size_in": [0.5, 0], "bottoms_ft": [8.0, 8.0], "height_source": "routed"});
        let sp = json!({
            "version": 1, "units_per_foot": 12,
            "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10}],
            "mep": {
                "systems": [{"name": "E-BRANCH", "layer": "E-BRANCH", "kind": "conduit", "size_in": [0.5, 0], "bottom_ft": 8, "show": true}],
                "runs": [routed("circuit:Level 1:room-1:Q-1#1", 120.0), routed("circuit:Level 1:room-1:Q-1#2", -120.0)]
            },
            "tags": [{"id": "circuit:Level 1:room-1:Q-1", "kind": "circuit", "level": "Level 1", "at_ft": [0, 0], "fields": {"circuit": {"value": "Q-1", "source": "plan"}, "panel": {"value": "Q", "source": "plan"}}}]
        });
        let sp = cadaddy_walk3d::BuildingSpec::from_json(&sp.to_string()).expect("spec");
        let mut d = Drawing::default();
        let r = build(&mut d, &sp);
        // 20' shared and two 10' legs: 40' of conduit, not 60'.
        let conduit_ft: f64 = d
            .model
            .iter()
            .filter(|e| props::read(&e.common.xdata).get(super::super::ATOM_KEY).map(Prop::text).as_deref() == Some("conduit"))
            .filter_map(|e| props::read(&e.common.xdata).get("length_ft").map(Prop::text).and_then(|t| t.parse::<f64>().ok()))
            .sum();
        assert!((conduit_ft - 40.0).abs() < 0.5, "{conduit_ft} ft {r}");
        assert_eq!(r["racewayLaidOnce"]["ft"], json!(20.0), "{r}");
        assert_eq!(r["junctionBoxes"], json!(1), "{r}");
    }

    /// Q6562: a junction box the build infers over a gypsum ceiling gets an access panel in the
    /// ceiling under it (NEC 314.29), listed with the box and counted; one over a grid or no
    /// typed ceiling, or over a ceiling higher than the box, gets none.
    #[test]
    fn a_junction_box_over_a_gypsum_ceiling_gets_an_access_panel_under_it() {
        let routed = |id: &str, end: f64| json!({"system": "E-BRANCH", "level": "Level 1", "id": id, "points": [[0, 0], [240, 0], [240, end]], "size_in": [0.5, 0], "bottoms_ft": [8.0, 8.0], "height_source": "routed"});
        let build_with = |rcp: serde_json::Value| {
            let sp = json!({
                "version": 1, "units_per_foot": 12,
                "levels": [{"name": "Level 1", "elevation_ft": 0, "height_ft": 10}],
                "ceiling_types": [{"name": "CX-1", "kind": "gypsum"}, {"name": "CX-2", "kind": "grid"}],
                "rcp": rcp,
                "mep": {
                    "systems": [{"name": "E-BRANCH", "layer": "E-BRANCH", "kind": "conduit", "size_in": [0.5, 0], "bottom_ft": 8, "show": true}],
                    "runs": [routed("circuit:Level 1:room-1:Q-1#1", 120.0), routed("circuit:Level 1:room-1:Q-1#2", -120.0)]
                },
                "tags": [{"id": "circuit:Level 1:room-1:Q-1", "kind": "circuit", "level": "Level 1", "at_ft": [0, 0], "fields": {"circuit": {"value": "Q-1", "source": "plan"}, "panel": {"value": "Q", "source": "plan"}}}]
            });
            let sp = cadaddy_walk3d::BuildingSpec::from_json(&sp.to_string()).expect("spec");
            let mut d = Drawing::default();
            let r = build(&mut d, &sp);
            (d, r)
        };
        let area = |ty: &str, h: f64| json!({"ceilings": [{"level": "Level 1", "room": "A", "outline": [[-60, -180], [540, -180], [540, 180], [-60, 180]], "height_ft": h, "ceiling_type": ty}]});
        let of_kind = |d: &Drawing, k: &str| -> Vec<Props> {
            d.model
                .iter()
                .map(|e| props::read(&e.common.xdata))
                .filter(|ps| ps.get(super::super::ATOM_KEY).map(Prop::text).as_deref() == Some(k))
                .collect()
        };
        let text = |ps: &Props, k: &str| ps.get(k).map(Prop::text).unwrap_or_default();
        // Over a gypsum ceiling at 7'-6": one panel, at the ceiling, under the box.
        let (d, r) = build_with(area("CX-1", 7.5));
        assert_eq!(r["junctionBoxes"], json!(1), "{r}");
        assert_eq!(r["junctionAccess"]["accessPanels"], json!(1), "{r}");
        let panels = of_kind(&d, "access_panel");
        assert_eq!(panels.len(), 1, "{r}");
        let p = panels.first().expect("panel");
        assert!(text(p, "item").to_ascii_lowercase().contains("access panel"), "{}", text(p, "item"));
        assert!(text(p, "ceiling").contains("room A") && text(p, "ceiling").contains("7'-6\""), "{}", text(p, "ceiling"));
        assert!(text(p, "elevation").parse::<f64>().is_ok_and(|z| (z - 7.5).abs() < 0.1), "flush with the ceiling: {}", text(p, "elevation"));
        // Counted: the takeoff and the BOM list it.
        let ix = super::super::Index::of(&d);
        assert_eq!(
            ix.rows.iter().filter(|(k, _)| k.kind == "access_panel").map(|(_, t)| t.count).sum::<u64>(),
            1,
            "{:?}",
            ix.rows.keys().map(|k| &k.kind).collect::<Vec<_>>()
        );
        // The box keeps the design value beside the correction.
        let jb: Vec<Props> = of_kind(&d, "box").into_iter().filter(|ps| ps.get("junction").is_some()).collect();
        let b = jb.first().expect("junction box");
        assert!(text(b, "design:access").starts_with("none"), "{}", text(b, "design:access"));
        assert!(text(b, "access").to_ascii_lowercase().contains("access panel"), "{}", text(b, "access"));
        assert!(text(b, "correction:access").starts_with(super::super::jboxaccess::RULE) && text(b, "correction:access").contains("314.29"));
        // Over a grid ceiling: reached through its tiles, no panel.
        let (d, r) = build_with(area("CX-2", 7.5));
        assert_eq!((r["junctionAccess"]["accessPanels"].clone(), of_kind(&d, "access_panel").len()), (json!(0), 0), "{r}");
        // A gypsum ceiling over the box (the box in the room under it): no panel.
        let (d, r) = build_with(area("CX-1", 9.5));
        assert_eq!(of_kind(&d, "access_panel").len(), 0, "{r}");
        // No ceiling read: not known, left as it is and counted.
        let (d, r) = build_with(json!({}));
        assert_eq!(of_kind(&d, "access_panel").len(), 0, "{r}");
        assert_eq!(r["junctionAccess"]["ceilingNotKnown"], json!(1), "{r}");
    }
}
