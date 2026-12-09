//! A raceway's supports belong to its sticks (Q6819).
//!
//! The build straps each raceway along its path (within its rule's distance of each box or
//! termination, then at its spacing), and the supports pass hangs the runs that share a stretch
//! on strut. A stick laid again afterwards (its device or box moved, the wall it is on moved, a
//! run joined, a person's own move or stretch) used to keep the supports where the first route
//! put them: on a whole hotel 3,294 straps stood off the stick they were meant to hold and 250
//! drops had no support within 3 ft of their box. Now, after every command:
//!
//! - **The supports of a raceway whose sticks changed are derived again**: a support still on
//!   its stick stays (a strut strap, a riser clamp, a strap a person placed or moved); the build's
//!   own straps are laid again at the stations its rule gives the raceway as it now runs, and
//!   any stretch the kept ones leave longer than the spacing, or an end further than the rule's
//!   distance from one, takes a strap of its own; a support whose stick moved away is erased.
//! - **The check** ([`check`]): every support lies on its stick (within the stick's radius and
//!   1/4 in), every end of a strapped raceway at a box has a support within its rule's distance
//!   along the raceway, and no raceway ends inside another's stick (a join is made at a box, a
//!   conduit body or a fitting).

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Mesh};
use cadaddy_geom::Vec3;
use serde_json::{Value, json};

use super::{ATOM_KEY, rules};

/// Most pieces looked at, raceways followed, supports made in one command (hostile models).
const MAX_PIECES: usize = 2_000_000;
/// Most pieces read around the changed sticks, pieces in one raceway.
const MAX_AROUND: usize = 400_000;
const MAX_RACEWAY: usize = 100_000;
const MAX_SAMPLES: usize = 12;
/// What holds a raceway on its stick.
pub(crate) const SUPPORTS: [&str; 3] = ["strap", "strut_strap", "riser_clamp"];
/// The pieces a raceway is made of between its ends.
const RACEWAY: [&str; 5] = ["conduit", "coupling", "elbow", "bend", "offset"];
/// The note on a support laid again on its stick.
pub(crate) const RELAID_KEY: &str = "relaid";
/// The rule every change here cites.
pub(crate) const RULE: &str =
    "a raceway's supports belong to its sticks: laid again whenever a stick is, within its rule's distance of each box and at its spacing (Q6819)";

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

fn handles(t: &str) -> Vec<Handle> {
    t.split([',', ' ']).filter_map(|x| Handle::parse_hex(x.trim())).take(64).collect()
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
    let s = vs.iter().fold(Vec3 { x: 0.0, y: 0.0, z: 0.0 }, |a, v| a + *v);
    let c = s * (1.0 / vs.len() as f64);
    c.is_finite().then_some(c)
}

/// Distance from `p` to segment `a`–`b` and how far along it (0..1) the nearest point is.
pub(crate) fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> (f64, f64) {
    let d = b - a;
    let l2 = d.dot(d);
    let t = if l2 > 1e-18 { ((p - a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p - (a + d * t)).len(), t)
}

/// One piece of the electrical model as the check reads it.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub kind: String,
    pub connects: Vec<Handle>,
    /// A stick's path (its tubes' centrelines) and radius; a fitting's middle.
    pub segs: Vec<(Vec3, Vec3)>,
    pub r: f64,
    pub at: Option<Vec3>,
    /// Its raceway material (`EMT`) and size (inches).
    pub ty: String,
    pub size_in: f64,
    /// Its lowest point and its `elevation` (feet over its level): where its level's floor is.
    pub low_z: f64,
    pub elevation_ft: Option<f64>,
    /// Its end was laid again after the build (a moved device or box).
    pub relaid: bool,
    /// Laid out by a rule (the build's straps carry their station along the raceway).
    pub by_rule: bool,
}

pub(crate) fn piece_of(e: &Entity) -> Option<Piece> {
    let ps = props::read(&e.common.xdata);
    let kind = text(&ps, ATOM_KEY);
    if kind.is_empty() {
        return None;
    }
    let m = mesh_of(e)?;
    let (segs, r) = if kind == "conduit" {
        let (s, r, _) = super::follow::segments(m)?;
        (s, r)
    } else {
        (Vec::new(), 0.0)
    };
    let low_z = m.vertices.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    Some(Piece {
        connects: handles(&text(&ps, key::CONNECTS)),
        at: centroid(&m.vertices),
        ty: text(&ps, "type"),
        size_in: text(&ps, "body_in").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0),
        low_z,
        elevation_ft: text(&ps, "elevation").parse::<f64>().ok().filter(|v| v.is_finite()),
        relaid: ps.get("relaid").is_some(),
        by_rule: ps.get("station_ft").is_some() || ps.get(RELAID_KEY).is_some(),
        kind,
        segs,
        r,
    })
}

impl Piece {
    /// Its level's floor (drawing units), from its lowest point and its elevation over it.
    fn floor(&self, upf: f64) -> Option<f64> {
        let e = self.elevation_ft?;
        let f = self.low_z - e * upf;
        f.is_finite().then_some(f)
    }
}

/// The electrical model's raceway pieces, the boxes they land in and their supports.
#[derive(Default)]
pub(crate) struct Net {
    pub pieces: HashMap<Handle, Piece>,
    /// Each stick's supports: where they stand, and which (the support names its stick; the
    /// stick may not name it back).
    pub held: HashMap<Handle, Vec<Vec3>>,
    pub sups: HashMap<Handle, Vec<Handle>>,
    pub upf: f64,
}

impl Net {
    pub(crate) fn of(d: &Drawing) -> Net {
        let mut pieces = HashMap::new();
        for e in d.model.iter().take(MAX_PIECES) {
            if !matches!(e.kind, EntityKind::Mesh(_)) {
                continue;
            }
            if let Some(p) = piece_of(e)
                && (RACEWAY.contains(&p.kind.as_str())
                    || SUPPORTS.contains(&p.kind.as_str())
                    || matches!(p.kind.as_str(), "connector" | "box" | "bushing" | "roof_support"))
            {
                pieces.insert(e.handle, p);
            }
        }
        let mut net = Net { pieces, held: HashMap::new(), sups: HashMap::new(), upf: super::follow::upf_of(d) };
        net.file_supports();
        net
    }

    /// The raceways holding the sticks `seeds` and every piece they name (and their supports
    /// name), read from `d` alone.
    pub(crate) fn around(d: &Drawing, seeds: &[Handle], upf: f64) -> Net {
        let mut pieces: HashMap<Handle, Piece> = HashMap::new();
        // (piece, reached from a raceway piece: walked on when it is one too)
        let mut todo: Vec<(Handle, bool)> = seeds.iter().map(|h| (*h, true)).collect();
        let mut walked: HashSet<Handle> = HashSet::new();
        let mut steps = 0usize;
        while let Some((h, walk)) = todo.pop() {
            steps += 1;
            if pieces.len() >= MAX_AROUND || steps > MAX_AROUND * 8 {
                break;
            }
            if let std::collections::hash_map::Entry::Vacant(v) = pieces.entry(h) {
                let Some(p) = d.model.get(h).and_then(|e| piece_of(e)) else { continue };
                v.insert(p);
            }
            let Some(p) = pieces.get(&h) else { continue };
            let k = p.kind.as_str();
            if !walk || !(RACEWAY.contains(&k) || SUPPORTS.contains(&k)) || !walked.insert(h) {
                continue;
            }
            // Along a raceway's own pieces; what a support names (its strut, its rooftop base)
            // read, not walked.
            let on = RACEWAY.contains(&k);
            todo.extend(p.connects.iter().filter(|c| !walked.contains(c)).map(|c| (*c, on)));
        }
        let mut net = Net { pieces, held: HashMap::new(), sups: HashMap::new(), upf };
        net.file_supports();
        net
    }

    /// Each support filed under the stick it holds.
    fn file_supports(&mut self) {
        let mut held: HashMap<Handle, Vec<Vec3>> = HashMap::new();
        let mut sups: HashMap<Handle, Vec<Handle>> = HashMap::new();
        for (h, p) in self.pieces.iter().filter(|(_, p)| SUPPORTS.contains(&p.kind.as_str())) {
            if let (Some(s), Some(at)) = (self.stick_of(p), p.at) {
                held.entry(s).or_default().push(at);
                sups.entry(s).or_default().push(*h);
            }
        }
        for v in sups.values_mut() {
            v.sort();
        }
        self.held = held;
        self.sups = sups;
    }

    fn kind(&self, h: Handle) -> &str {
        self.pieces.get(&h).map_or("", |p| p.kind.as_str())
    }

    /// The stick a support holds: the first conduit it names.
    pub(crate) fn stick_of(&self, p: &Piece) -> Option<Handle> {
        p.connects.iter().copied().find(|h| self.kind(*h) == "conduit")
    }

    /// The raceway holding piece `h`: the pieces joined to it through their fittings.
    fn raceway_of(&self, h: Handle, seen: &mut HashSet<Handle>) -> Vec<Handle> {
        let mut comp = vec![h];
        seen.insert(h);
        let mut i = 0;
        while let Some(x) = comp.get(i).copied() {
            i += 1;
            let Some(p) = self.pieces.get(&x) else { continue };
            for c in &p.connects {
                if RACEWAY.contains(&self.kind(*c)) && seen.insert(*c) {
                    comp.push(*c);
                }
            }
            if comp.len() > MAX_RACEWAY {
                break;
            }
        }
        comp
    }

    /// The raceways: the pieces joined through their fittings, each a list of handles.
    pub(crate) fn raceways(&self) -> Vec<Vec<Handle>> {
        let mut seen: HashSet<Handle> = HashSet::new();
        let mut keys: Vec<Handle> = self.pieces.iter().filter(|(_, p)| RACEWAY.contains(&p.kind.as_str())).map(|(h, _)| *h).collect();
        keys.sort();
        let mut out = Vec::new();
        for h in keys {
            if !seen.contains(&h) {
                out.push(self.raceway_of(h, &mut seen));
            }
        }
        out
    }
}

/// What the check found.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Checked {
    pub supports: usize,
    /// Supports standing off the stick they hold (further than its radius and 1/4 in), by kind.
    pub off_stick: BTreeMap<String, usize>,
    /// Supports naming no stick that is in the model.
    pub no_stick: usize,
    /// Ends of strapped raceways at a box, and those with no support within the rule's distance.
    pub box_ends: usize,
    pub unsupported_ends: usize,
    /// Of those, the ones on a stick laid again after the build.
    pub unsupported_relaid: usize,
    /// Raceway ends inside another stick's body (no box, conduit body or fitting there).
    pub joins_in_stick: usize,
    pub samples: Vec<String>,
}

impl Checked {
    pub(crate) fn off_total(&self) -> usize {
        self.off_stick.values().sum()
    }
    pub(crate) fn json(&self) -> Value {
        json!({
            "supports": self.supports, "supportsOffStick": self.off_total(), "offByKind": self.off_stick, "supportsNoStick": self.no_stick,
            "boxEnds": self.box_ends, "boxEndsUnsupported": self.unsupported_ends, "boxEndsUnsupportedRelaid": self.unsupported_relaid, "joinsInStick": self.joins_in_stick,
            "samples": self.samples, "rule": RULE,
        })
    }
}

/// How far a support at `p` stands off stick `s` (0 on its centreline).
fn off_of(s: &Piece, p: Vec3) -> f64 {
    s.segs.iter().map(|(a, b)| to_segment(p, *a, *b).0).fold(f64::INFINITY, f64::min)
}

/// The raceway rule of a stick's material, its spacing and distance from each end (feet).
fn rule_of(p: &Piece) -> Option<(&'static super::Raceway, f64, f64)> {
    let rw = rules().raceways.get(p.ty.as_str())?;
    if rw.strap.trim().is_empty() {
        return None;
    }
    Some((rw, rw.strap_spacing(p.size_in), rw.strap_from_end_ft.max(0.0)))
}

/// The check of the model's raceway supports (module doc).
pub(crate) fn check(d: &Drawing) -> Checked {
    let net = Net::of(d);
    check_net(&net)
}

/// The pieces of a hung trapeze: none stands inside a wall's body (Q6847).
const TRAPEZE_PARTS: [&str; 5] = ["strut", "strut_strap", "rod", "support_anchor", "strut_nut"];
/// The rule the placement check cites.
pub(crate) const PLACEMENT_RULE: &str = "raceway inside a framed wall is held by the framing it passes through (bored studs, straps on studs: NEC 358.30(A)/(B), 300.4(A)), never by a trapeze or rod in the wall; a rod runs from its strut to the structure over it on its own storey and never passes a floor or roof (Q6847)";

/// Where the trapezes stand (Q6847): the trapeze pieces lying inside a built wall's body, and
/// the rods whose top passes the floor over their storey. `{trapezePieces, supportsInWall,
/// inWallByKind, rods, rodsThroughFloor, samples, rule}`.
pub(crate) fn placement(d: &Drawing) -> Value {
    let upf = super::follow::upf_of(d);
    let walls = super::build::wall_bodies(d, upf);
    let tol = upf / 48.0;
    let mut floors: Vec<f64> = super::super::bspec::stored(d)
        .ok()
        .flatten()
        .map(|sp| sp.levels.iter().take(10_000).map(|l| l.elevation_ft * upf).filter(|z| z.is_finite()).collect())
        .unwrap_or_default();
    floors.sort_by(f64::total_cmp);
    floors.dedup_by(|a, b| (*a - *b).abs() <= tol);
    let (mut pieces, mut rods, mut through) = (0usize, 0usize, 0usize);
    let mut in_wall: BTreeMap<String, usize> = BTreeMap::new();
    let mut samples: Vec<String> = Vec::new();
    for e in d.model.iter().take(MAX_PIECES) {
        let Some(m) = mesh_of(e) else { continue };
        let ps = props::read(&e.common.xdata);
        let kind = text(&ps, ATOM_KEY);
        if !TRAPEZE_PARTS.contains(&kind.as_str()) {
            continue;
        }
        let (lo, hi) = m.vertices.iter().take(100_000).fold(
            (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY)),
            |(a, b), v| (Vec3::new(a.x.min(v.x), a.y.min(v.y), a.z.min(v.z)), Vec3::new(b.x.max(v.x), b.y.max(v.y), b.z.max(v.z))),
        );
        if !(lo.is_finite() && hi.is_finite()) {
            continue;
        }
        pieces += 1;
        let level = super::super::bspec::made_level(e).unwrap_or_default();
        if walls.holds_box(&level, lo, hi) {
            *in_wall.entry(kind.clone()).or_default() += 1;
            if samples.len() < 20 {
                samples.push(format!("{} {} inside a wall at {}", kind, e.handle.hex(), ft((lo + hi) * 0.5, upf)));
            }
        }
        if kind == "rod" {
            rods += 1;
            // Its storey's floor: the highest at or under its foot; the next one over it.
            let next = floors.iter().copied().filter(|f| *f > lo.z + tol).reduce(f64::min);
            if next.is_some_and(|n| hi.z > n + tol) {
                through += 1;
                if samples.len() < 20 {
                    samples.push(format!("rod {} passes the floor over its storey at {}", e.handle.hex(), ft(hi, upf)));
                }
            }
        }
    }
    json!({
        "trapezePieces": pieces, "supportsInWall": in_wall.values().sum::<usize>(), "inWallByKind": in_wall,
        "rods": rods, "rodsThroughFloor": through, "samples": samples, "rule": PLACEMENT_RULE,
    })
}

fn ft(p: Vec3, upf: f64) -> String {
    format!("{:.1},{:.1},{:.1}", p.x / upf, p.y / upf, p.z / upf)
}

pub(crate) fn check_net(net: &Net) -> Checked {
    let ways = net.raceways();
    check_ways(net, &ways)
}

/// The check of raceways `ways` of `net` (each a list of its pieces).
fn check_ways(net: &Net, ways: &[Vec<Handle>]) -> Checked {
    let mut out = Checked::default();
    let upf = net.upf;
    let quarter = upf / 48.0;
    // Supports on their sticks: those of the raceways looked at.
    let mut sticks: HashSet<Handle> = HashSet::new();
    for w in ways {
        sticks.extend(w.iter().copied().filter(|h| net.kind(*h) == "conduit"));
    }
    let mut keys: Vec<(&Handle, &Piece)> = net.pieces.iter().filter(|(_, p)| SUPPORTS.contains(&p.kind.as_str())).collect();
    keys.sort_by_key(|(h, _)| **h);
    for (h, p) in keys {
        let Some(at) = p.at else { continue };
        let Some(sh) = net.stick_of(p) else {
            // A support naming no stick in the model (its stick erased).
            if p.connects.iter().all(|c| !sticks.contains(c)) && p.by_rule {
                out.supports += 1;
                out.no_stick += 1;
            }
            continue;
        };
        if !sticks.contains(&sh) {
            continue;
        }
        out.supports += 1;
        let Some(s) = net.pieces.get(&sh) else { continue };
        let off = off_of(s, at);
        if off > s.r + quarter {
            *out.off_stick.entry(p.kind.clone()).or_default() += 1;
            if out.samples.len() < MAX_SAMPLES {
                out.samples.push(format!("{} {} at {} stands {:.1} in off stick {}", p.kind, h.hex(), ft(at, upf), off / upf * 12.0, sh.hex()));
            }
        }
    }
    // Box ends and joins.
    let mut index = SegIndex::new(upf * 4.0);
    let all = net.raceways();
    for (wi, w) in all.iter().enumerate() {
        for h in w {
            if let Some(p) = net.pieces.get(h) {
                for (a, b) in &p.segs {
                    index.add(*a, *b, (wi, *h));
                }
            }
        }
    }
    let way_of: HashMap<Handle, usize> = all.iter().enumerate().flat_map(|(i, w)| w.iter().map(move |h| (*h, i))).collect();
    for w in ways {
        let wi = w.first().and_then(|h| way_of.get(h)).copied().unwrap_or(usize::MAX);
        let walk = Walk::of(net, w);
        for ch in walk.chains(net) {
            let Some(rule) = ch.rule else { continue };
            if ch.free(rule.0, upf) {
                continue;
            }
            let reach = rule.2 * upf + quarter;
            for (e, sh) in walk.box_ends(net, &ch) {
                if ch.stub_up(sh, e, net) {
                    continue;
                }
                out.box_ends += 1;
                let near = walk.nearest_support(net, e, reach.max(50.0 * upf));
                if near.is_none_or(|x| x > reach) {
                    out.unsupported_ends += 1;
                    let relaid = walk.relaid_at(net, e);
                    if relaid {
                        out.unsupported_relaid += 1;
                    }
                    if out.samples.len() < MAX_SAMPLES * 2 {
                        let near = near.map_or("none within 50 ft".to_string(), |x| format!("{:.2} ft", x / upf));
                        out.samples.push(format!(
                            "box end of stick {} at {} has no support within {} ft (nearest {near})",
                            sh.hex(),
                            ft(e, upf),
                            rule.2
                        ));
                    }
                }
            }
        }
        // Its free ends (no fitting or box there) inside another raceway's stick.
        for (e, sh) in walk.loose_ends(net) {
            if let Some(oh) = inside_other(net, &index, e, wi) {
                out.joins_in_stick += 1;
                if out.samples.len() < MAX_SAMPLES * 3 {
                    out.samples.push(format!("stick {} ends inside stick {} at {}", sh.hex(), oh.hex(), ft(e, upf)));
                }
            }
        }
    }
    out
}

/// The stick of another raceway (not `wi`) whose body point `e` lies inside, away from its ends.
fn inside_other(net: &Net, index: &SegIndex, e: Vec3, wi: usize) -> Option<Handle> {
    let quarter = net.upf / 48.0;
    index
        .near(e)
        .into_iter()
        .find(|(owi, oh, a, b)| {
            if *owi == wi {
                return false;
            }
            let r = net.pieces.get(oh).map_or(0.0, |p| p.r);
            let (dd, t) = to_segment(e, *a, *b);
            let len = (*b - *a).len();
            // Inside its body, further than its diameter from either end of that tube (a joint).
            dd <= r + quarter && t * len > r * 2.0 + quarter && (1.0 - t) * len > r * 2.0 + quarter
        })
        .map(|x| x.1)
}

/// One tube of a raceway's path, or the gap a fitting bridges between two of its sticks.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: usize,
    b: usize,
    len: f64,
    /// The stick it is part of (`None`: a fitting's gap).
    stick: Option<Handle>,
}

/// A stretch of a raceway between its ends, its branches and where its material changes: its
/// edges in order (each with its direction along the stretch), its length and rule.
struct Chain {
    edges: Vec<(usize, bool)>,
    len: f64,
    ty: String,
    size_in: f64,
    rule: Option<(&'static super::Raceway, f64, f64)>,
    /// Its level's floor (drawing units), when its sticks say.
    floor: Option<f64>,
}

impl Chain {
    /// A whip short enough to hang free at its termination: no strap (the rule's exception).
    fn free(&self, rw: &super::Raceway, upf: f64) -> bool {
        rw.unsupported_max_ft > 0.0 && self.len / upf <= rw.unsupported_max_ft + 1e-9
    }
    /// Whether point `p` is below the floor of a raceway the rules leave unstrapped there.
    fn buried_at(&self, p: Vec3, net: &Net) -> bool {
        !rules().underground_strapped && self.floor.is_some_and(|f| p.z < f - net.upf / 12.0)
    }
    /// Whether the end at `p` on stick `h` comes up out of the ground (its stick runs below the
    /// floor): the build straps none of it there, nor the stub at the box.
    fn stub_up(&self, h: Handle, p: Vec3, net: &Net) -> bool {
        self.buried_at(p, net) || net.pieces.get(&h).is_some_and(|s| s.segs.iter().any(|(a, b)| self.buried_at(*a, net) || self.buried_at(*b, net)))
    }
}

/// A raceway's path as a graph: its tubes' ends (merged within a hair), the tubes between and
/// the gaps its fittings bridge.
struct Walk {
    nodes: Vec<Vec3>,
    edges: Vec<Edge>,
    adj: Vec<Vec<usize>>,
}

impl Walk {
    fn of(net: &Net, w: &[Handle]) -> Walk {
        let tol = net.upf / 64.0;
        let key = |p: Vec3| {
            let q = |v: f64| {
                let k = (v / tol).round();
                if k.is_finite() { k.clamp(-1e15, 1e15) as i64 } else { 0 }
            };
            (q(p.x), q(p.y), q(p.z))
        };
        let mut at: HashMap<(i64, i64, i64), usize> = HashMap::new();
        let mut nodes: Vec<Vec3> = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut node = |p: Vec3, nodes: &mut Vec<Vec3>| -> usize {
            *at.entry(key(p)).or_insert_with(|| {
                nodes.push(p);
                nodes.len() - 1
            })
        };
        let mut ends: HashMap<Handle, [usize; 2]> = HashMap::new();
        for h in w {
            let Some(p) = net.pieces.get(h) else { continue };
            for (a, b) in &p.segs {
                let (i, j) = (node(*a, &mut nodes), node(*b, &mut nodes));
                if i != j {
                    edges.push(Edge { a: i, b: j, len: (*b - *a).len(), stick: Some(*h) });
                }
            }
            if let (Some(f), Some(l)) = (p.segs.first(), p.segs.last()) {
                ends.insert(*h, [node(f.0, &mut nodes), node(l.1, &mut nodes)]);
            }
        }
        // Two sticks a fitting joins (through other fittings) whose ends stand apart: the gap
        // between their nearest ends.
        let mine: HashSet<Handle> = w.iter().copied().collect();
        let mut bridged: HashSet<(usize, usize)> = HashSet::new();
        for h in w {
            let Some(p) = net.pieces.get(h).filter(|p| p.kind != "conduit") else { continue };
            let _ = p;
            let joined = sticks_through(net, *h, &mine);
            for (i, x) in joined.iter().enumerate() {
                for y in joined.iter().skip(i + 1) {
                    let (Some(ex), Some(ey)) = (ends.get(x), ends.get(y)) else { continue };
                    let best = ex
                        .iter()
                        .flat_map(|a| ey.iter().map(move |b| (*a, *b)))
                        .filter_map(|(a, b)| Some((a, b, (*nodes.get(a)? - *nodes.get(b)?).len())))
                        .min_by(|p, q| p.2.total_cmp(&q.2));
                    if let Some((a, b, l)) = best
                        && a != b
                        && l <= 3.0 * net.upf
                        && bridged.insert((a.min(b), a.max(b)))
                    {
                        edges.push(Edge { a, b, len: l, stick: None });
                    }
                }
            }
        }
        let mut adj = vec![Vec::new(); nodes.len()];
        for (k, e) in edges.iter().enumerate() {
            if let Some(x) = adj.get_mut(e.a) {
                x.push(k);
            }
            if let Some(x) = adj.get_mut(e.b) {
                x.push(k);
            }
        }
        Walk { nodes, edges, adj }
    }

    fn other(&self, e: &Edge, n: usize) -> usize {
        if e.a == n { e.b } else { e.a }
    }

    fn degree(&self, n: usize) -> usize {
        self.adj.get(n).map_or(0, Vec::len)
    }

    fn ty_of(&self, net: &Net, e: &Edge) -> Option<String> {
        e.stick.and_then(|h| net.pieces.get(&h)).map(|p| p.ty.clone())
    }

    /// Whether node `n` ends a stretch: an end, a branch, or where the material changes.
    fn stops(&self, net: &Net, n: usize) -> bool {
        let Some(a) = self.adj.get(n) else { return true };
        if a.len() != 2 {
            return true;
        }
        let tys: Vec<Option<String>> = a.iter().filter_map(|k| self.edges.get(*k)).map(|e| self.ty_of(net, e)).collect();
        matches!(tys.as_slice(), [Some(x), Some(y)] if x != y)
    }

    /// The raceway's stretches (module doc of [`Chain`]).
    fn chains(&self, net: &Net) -> Vec<Chain> {
        let mut used = vec![false; self.edges.len()];
        let mut out = Vec::new();
        let mut starts: Vec<usize> = (0..self.nodes.len()).filter(|n| self.stops(net, *n)).collect();
        // A closed loop has no stop: start anywhere on it.
        starts.extend(0..self.nodes.len());
        for s in starts {
            for k0 in self.adj.get(s).cloned().unwrap_or_default() {
                if used.get(k0).copied().unwrap_or(true) {
                    continue;
                }
                let mut edges = Vec::new();
                let (mut n, mut k) = (s, Some(k0));
                while let Some(e) = k.and_then(|k| self.edges.get(k).map(|e| (k, e))) {
                    let (ki, e) = e;
                    if let Some(u) = used.get_mut(ki) {
                        *u = true;
                    }
                    edges.push((ki, e.a == n));
                    n = self.other(e, n);
                    k = if self.stops(net, n) || edges.len() > MAX_RACEWAY {
                        None
                    } else {
                        self.adj.get(n).and_then(|a| a.iter().copied().find(|x| !used.get(*x).copied().unwrap_or(true)))
                    };
                }
                let len = edges.iter().filter_map(|(k, _)| self.edges.get(*k)).map(|e| e.len).sum();
                let first = edges.iter().filter_map(|(k, _)| self.edges.get(*k)).find_map(|e| e.stick.and_then(|h| net.pieces.get(&h)));
                let floor = edges
                    .iter()
                    .filter_map(|(k, _)| self.edges.get(*k))
                    .find_map(|e| e.stick.and_then(|h| net.pieces.get(&h)).and_then(|p| p.floor(net.upf)));
                out.push(Chain {
                    len,
                    ty: first.map(|p| p.ty.clone()).unwrap_or_default(),
                    size_in: first.map_or(0.0, |p| p.size_in),
                    rule: first.and_then(rule_of),
                    floor,
                    edges,
                });
            }
        }
        out
    }

    /// The point `s` along chain `ch`, the stick there and its direction. A point on a gap a
    /// fitting bridges goes to the nearer stick's end.
    fn point_at(&self, ch: &Chain, s: f64) -> Option<(Vec3, Handle, Vec3)> {
        let mut s0 = 0.0;
        let mut last: Option<(Vec3, Handle, Vec3)> = None;
        let mut pending_gap = false;
        for (k, fwd) in &ch.edges {
            let e = self.edges.get(*k)?;
            let (pa, pb) = (*self.nodes.get(if *fwd { e.a } else { e.b })?, *self.nodes.get(if *fwd { e.b } else { e.a })?);
            let here = s0 + e.len;
            match e.stick {
                Some(h) => {
                    let dir = pb - pa;
                    if pending_gap || s <= here + 1e-9 {
                        let t = if pending_gap {
                            0.0
                        } else if e.len > 1e-12 {
                            ((s - s0) / e.len).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        return Some((pa + dir * t, h, dir));
                    }
                    last = Some((pb, h, dir));
                }
                None => {
                    if s <= here + 1e-9 {
                        // On the side of the stretch's nearer end: the stick before it (its end)
                        // in the first half, else the next stick's start.
                        if s <= ch.len / 2.0
                            && let Some(l) = last
                        {
                            return Some(l);
                        }
                        pending_gap = true;
                    }
                }
            }
            s0 = here;
        }
        last
    }

    /// Where along chain `ch` point `p` (a support on stick `h`) is: its station and how far it
    /// stands off the path.
    fn station_of(&self, ch: &Chain, h: Handle, p: Vec3) -> Option<(f64, f64)> {
        let mut s0 = 0.0;
        let mut best: Option<(f64, f64)> = None;
        for (k, fwd) in &ch.edges {
            let e = self.edges.get(*k)?;
            if e.stick == Some(h) {
                let (pa, pb) = (*self.nodes.get(if *fwd { e.a } else { e.b })?, *self.nodes.get(if *fwd { e.b } else { e.a })?);
                let (off, t) = to_segment(p, pa, pb);
                if best.is_none_or(|b| off < b.1) {
                    best = Some((s0 + t * e.len, off));
                }
            }
            s0 += e.len;
        }
        best
    }

    /// Whether the stick ending at `p` was laid again after the build.
    fn relaid_at(&self, net: &Net, p: Vec3) -> bool {
        self.edges.iter().any(|e| {
            (self.nodes.get(e.a).is_some_and(|q| (*q - p).len() < 1e-6) || self.nodes.get(e.b).is_some_and(|q| (*q - p).len() < 1e-6))
                && e.stick.and_then(|h| net.pieces.get(&h)).is_some_and(|s| s.relaid)
        })
    }

    /// Chain `ch`'s ends at a box: a connector of one of its sticks naming a box, at the
    /// chain's end nearest it.
    fn box_ends(&self, net: &Net, ch: &Chain) -> Vec<(Vec3, Handle)> {
        let mut ends: Vec<(usize, Handle)> = Vec::new();
        if let (Some((k0, f0)), Some((k1, f1))) = (ch.edges.first(), ch.edges.last()) {
            if let Some(e) = self.edges.get(*k0)
                && let Some(h) = e.stick
            {
                ends.push((if *f0 { e.a } else { e.b }, h));
            }
            if let Some(e) = self.edges.get(*k1)
                && let Some(h) = e.stick
            {
                ends.push((if *f1 { e.b } else { e.a }, h));
            }
        }
        let mut out = Vec::new();
        for (n, h) in ends {
            if self.degree(n) != 1 {
                continue;
            }
            let Some(p) = self.nodes.get(n).copied() else { continue };
            let Some(s) = net.pieces.get(&h) else { continue };
            let at_box = s
                .connects
                .iter()
                .filter_map(|c| net.pieces.get(c))
                .filter(|c| c.kind == "connector")
                .any(|c| c.connects.iter().any(|b| net.kind(*b) == "box") && c.at.is_some_and(|q| (q - p).len() <= net.upf));
            if at_box && !out.iter().any(|(q, _): &(Vec3, Handle)| (*q - p).len() < 1e-6) {
                out.push((p, h));
            }
        }
        out
    }

    /// The path's ends with no fitting, connector or box at them: where a raceway was left open.
    fn loose_ends(&self, net: &Net) -> Vec<(Vec3, Handle)> {
        let reach = net.upf / 2.0;
        let mut out = Vec::new();
        for (n, a) in self.adj.iter().enumerate() {
            if a.len() != 1 {
                continue;
            }
            let Some(p) = self.nodes.get(n).copied() else { continue };
            let Some(h) = a.first().and_then(|k| self.edges.get(*k)).and_then(|e| e.stick) else { continue };
            let Some(s) = net.pieces.get(&h) else { continue };
            let fitted = s.connects.iter().filter_map(|c| net.pieces.get(c)).any(|c| {
                matches!(c.kind.as_str(), "connector" | "bushing" | "coupling" | "elbow" | "offset" | "box")
                    && c.at.is_some_and(|q| (q - p).len() <= reach)
            });
            if !fitted {
                out.push((p, h));
            }
        }
        out
    }

    /// How far along the path from point `from` (a path end) the nearest support on this
    /// raceway's sticks stands, looked for up to `cap`.
    fn nearest_support(&self, net: &Net, from: Vec3, cap: f64) -> Option<f64> {
        let start = self.nodes.iter().position(|q| (*q - from).len() < 1e-6)?;
        let mut dist: HashMap<usize, f64> = HashMap::new();
        dist.insert(start, 0.0);
        let mut todo = vec![start];
        let mut steps = 0usize;
        while let Some(n) = todo.pop() {
            steps += 1;
            if steps > 100_000 {
                break;
            }
            let dn = dist.get(&n).copied().unwrap_or(f64::INFINITY);
            for k in self.adj.get(n).into_iter().flatten() {
                let Some(e) = self.edges.get(*k) else { continue };
                let m = self.other(e, n);
                let dm = dn + e.len;
                if dm <= cap && dist.get(&m).is_none_or(|x| dm < *x - 1e-9) {
                    dist.insert(m, dm);
                    todo.push(m);
                }
            }
        }
        let mut best: Option<f64> = None;
        for e in &self.edges {
            let Some(sh) = e.stick else { continue };
            let r = net.pieces.get(&sh).map_or(0.0, |s| s.r);
            for at in net.held.get(&sh).into_iter().flatten().copied() {
                let (Some(a), Some(b)) = (self.nodes.get(e.a), self.nodes.get(e.b)) else { continue };
                let (off, t) = to_segment(at, *a, *b);
                if off > r + net.upf / 48.0 {
                    continue;
                }
                let via_a = dist.get(&e.a).map_or(f64::INFINITY, |x| x + t * e.len);
                let via_b = dist.get(&e.b).map_or(f64::INFINITY, |x| x + (1.0 - t) * e.len);
                let x = via_a.min(via_b);
                if x <= cap && best.is_none_or(|b| x < b) {
                    best = Some(x);
                }
            }
        }
        best
    }
}

/// The sticks of raceway `mine` fitting `f` joins, through other fittings.
fn sticks_through(net: &Net, f: Handle, mine: &HashSet<Handle>) -> Vec<Handle> {
    let mut out = Vec::new();
    let mut seen: HashSet<Handle> = HashSet::from([f]);
    let mut todo = vec![(f, 0u8)];
    while let Some((h, depth)) = todo.pop() {
        let Some(p) = net.pieces.get(&h) else { continue };
        for c in &p.connects {
            if !mine.contains(c) || !seen.insert(*c) {
                continue;
            }
            match net.kind(*c) {
                "conduit" => out.push(*c),
                "coupling" | "elbow" | "offset" if depth < 3 => todo.push((*c, depth + 1)),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

// ─── Laying the supports again ──────────────────────────────────────────────

/// Where supports go along a stretch `total` long whose supports at stations `fixed` stay: none
/// kept, the stations the build gives it ([`super::support_stations`]); else a support within
/// `from_end` of each end the kept ones leave further, and the stretches between kept ones
/// longer than `spacing` cut evenly.
pub(crate) fn stations_around(total: f64, fixed: &[f64], from_end: f64, spacing: f64) -> Vec<f64> {
    if !(total.is_finite() && total > 1e-6 && spacing.is_finite() && spacing > 1e-6) {
        return Vec::new();
    }
    let mut f: Vec<f64> = fixed.iter().copied().filter(|x| x.is_finite()).map(|x| x.clamp(0.0, total)).collect();
    if f.is_empty() {
        return super::support_stations(total, from_end, spacing);
    }
    f.sort_by(f64::total_cmp);
    f.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let from_end = from_end.max(0.0).min(total / 2.0);
    let mut out = Vec::new();
    // Between two supports (or a support and an end's own), evenly, at most `spacing` apart.
    let fill = |a: f64, b: f64, out: &mut Vec<f64>| {
        if b - a > spacing + 1e-9 {
            let n = ((b - a) / spacing - 1e-9).ceil().max(1.0) as usize;
            for k in 1..n.min(super::MAX_PIECES) {
                out.push(a + (b - a) * k as f64 / n as f64);
            }
        }
    };
    let (Some(lo), Some(hi)) = (f.first().copied(), f.last().copied()) else { return out };
    if lo > from_end + 1e-9 {
        out.push(from_end);
        fill(from_end, lo, &mut out);
    }
    for w in f.windows(2) {
        if let [a, b] = w {
            fill(*a, *b, &mut out);
        }
    }
    if total - hi > from_end + 1e-9 {
        let last = total - from_end;
        fill(hi, last, &mut out);
        out.push(last);
    }
    out
}

/// One change to the model.
enum Change {
    Body(Handle, Mesh, Props),
    /// A new piece: a copy of the template's tags with this body and these props.
    New(Handle, Handle, Mesh, Props),
    Erase(Handle),
}

/// What the supports' follow did.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Relaid {
    pub raceways: usize,
    pub kept: usize,
    pub moved: usize,
    pub added: usize,
    pub erased: usize,
}

impl Relaid {
    fn any(&self) -> bool {
        self.moved + self.added + self.erased > 0
    }
    #[cfg(test)]
    pub(crate) fn json(&self) -> Value {
        json!({"raceways": self.raceways, "kept": self.kept, "moved": self.moved, "added": self.added, "erased": self.erased, "rule": RULE})
    }
}

/// What a plan needs of the model.
struct Cx<'a> {
    d: &'a Drawing,
    net: &'a Net,
    /// Supports the command placed or moved itself: as it left them.
    hand: &'a HashSet<Handle>,
    upf: f64,
}

/// The changes being planned: the model's pieces and each stick's support links.
#[derive(Default)]
struct Plan {
    out: Vec<Change>,
    links: BTreeMap<Handle, (BTreeSet<Handle>, BTreeSet<Handle>)>,
    next: u64,
    done: Relaid,
}

impl Plan {
    fn link(&mut self, stick: Handle, sup: Handle, on: bool) {
        let e = self.links.entry(stick).or_default();
        if on {
            e.0.remove(&sup);
            e.1.insert(sup);
        } else {
            e.1.remove(&sup);
            e.0.insert(sup);
        }
    }
    fn handle(&mut self) -> Handle {
        let h = Handle(self.next);
        self.next += 1;
        h
    }
}

/// A strap's body at `at` along `dir` on a raceway of `size_in`.
fn strap_body(rw: &super::Raceway, ty: &str, size_in: f64, at: Vec3, dir: Vec3, upf: f64) -> Mesh {
    let a = super::Atom::fitting("strap", rw.strap.clone(), ty, &super::trade_size(size_in), at, dir, size_in.max(0.1) * 1.4, &rw.strap_source);
    super::build::body(&a, upf)
}

/// A piece's height props for body `m` over floor `floor`.
fn heights(ps: &mut Props, m: &Mesh, floor: Option<f64>, upf: f64) {
    let (Some((z0, z1)), Some(f)) = (super::build::z_range(m), floor) else { return };
    for (k, p) in super::build::elevation_props(z0, z1, f, upf, false, &cadaddy_doc::props::Source::computed()) {
        ps.set(k, p);
    }
}

fn moved_by(m: &Mesh, d: Vec3) -> Mesh {
    let mut out = m.clone();
    for v in &mut out.vertices {
        *v = *v + d;
    }
    out
}

fn note(ps: &mut Props) {
    ps.set(RELAID_KEY, Prop::new("laid again on its stick as the raceway now runs", super::rule_source(RULE)));
}

/// The supports of raceway `w` laid again (module doc).
fn plan_raceway(cx: &Cx, w: &[Handle], plan: &mut Plan) {
    let (net, d, upf) = (cx.net, cx.d, cx.upf);
    let tol = upf / 48.0;
    let walk = Walk::of(net, w);
    let chains = walk.chains(net);
    if chains.is_empty() {
        return;
    }
    // The raceway's supports: each with the stretch it is on and where.
    let mut sups: BTreeMap<Handle, (usize, f64, f64)> = BTreeMap::new();
    for h in w {
        if net.kind(*h) != "conduit" {
            continue;
        }
        for c in net.sups.get(h).into_iter().flatten() {
            let Some(sp) = net.pieces.get(c) else { continue };
            if sups.contains_key(c) {
                continue;
            }
            let Some(at) = sp.at else { continue };
            let best = chains
                .iter()
                .enumerate()
                .filter_map(|(i, ch)| walk.station_of(ch, *h, at).map(|(s, off)| (i, s, off)))
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some(b) = best {
                sups.insert(*c, b);
            }
        }
    }
    plan.done.raceways += 1;
    for (ci, ch) in chains.iter().enumerate() {
        let Some((rw, spacing, from_end)) = ch.rule else { continue };
        let mine: Vec<(Handle, f64, f64)> = sups.iter().filter(|(_, v)| v.0 == ci).map(|(h, v)| (*h, v.1, v.2)).collect();
        let r_of = |h: &Handle| net.pieces.get(h).and_then(|p| net.stick_of(p)).and_then(|s| net.pieces.get(&s)).map_or(0.0, |s| s.r);
        let mut fixed: Vec<f64> = Vec::new();
        let mut candidates: Vec<Handle> = Vec::new();
        for (h, s, off) in &mine {
            let Some(p) = net.pieces.get(h) else { continue };
            let on = *off <= r_of(h) + tol;
            let own = p.kind == "strap" && p.by_rule && !cx.hand.contains(h);
            if own {
                candidates.push(*h);
            } else if on {
                fixed.push(*s);
                plan.done.kept += 1;
            } else if !cx.hand.contains(h) && p.by_rule_or_built() {
                // A strut strap or riser clamp whose stick moved away from it.
                off_path(cx, *h, p, plan);
            }
        }
        let wanted: Vec<f64> = if ch.free(rw, upf) { Vec::new() } else { stations_around(ch.len, &fixed, from_end * upf, spacing * upf) };
        let mut spots: Vec<(f64, Vec3, Handle, Vec3)> = Vec::new();
        for s in wanted {
            let Some((p, stick, dir)) = walk.point_at(ch, s) else { continue };
            if ch.buried_at(p, net) {
                continue;
            }
            spots.push((s, p, stick, dir));
        }
        // Each spot takes the nearest of the raceway's own straps; the others go.
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (i, (_, p, ..)) in spots.iter().enumerate() {
            for (j, h) in candidates.iter().enumerate() {
                if let Some(q) = net.pieces.get(h).and_then(|x| x.at) {
                    pairs.push(((q - *p).len(), i, j));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spot_of: Vec<Option<usize>> = vec![None; candidates.len()];
        let mut taken = vec![false; spots.len()];
        for (_, i, j) in pairs {
            if taken.get(i).copied().unwrap_or(true) || spot_of.get(j).is_none_or(|x| x.is_some()) {
                continue;
            }
            if let (Some(t), Some(x)) = (taken.get_mut(i), spot_of.get_mut(j)) {
                *t = true;
                *x = Some(i);
            }
        }
        let floor = ch.floor;
        for (j, h) in candidates.iter().enumerate() {
            let Some(p) = net.pieces.get(h) else { continue };
            let old_stick = net.stick_of(p);
            match spot_of.get(j).copied().flatten().and_then(|i| spots.get(i)) {
                Some((s, at, stick, dir)) => {
                    let still = p.at.is_some_and(|q| (q - *at).len() <= upf / 768.0) && old_stick == Some(*stick);
                    let listed = net.pieces.get(stick).is_some_and(|x| x.connects.contains(h));
                    if still {
                        plan.done.kept += 1;
                        if !listed {
                            plan.link(*stick, *h, true);
                        }
                        continue;
                    }
                    let Some(e) = d.model.get(*h) else { continue };
                    let mut ps = props::read(&e.common.xdata);
                    let m = strap_body(rw, &ch.ty, ch.size_in, *at, *dir, upf);
                    let mut cn: Vec<Handle> = p.connects.iter().copied().filter(|c| Some(*c) != old_stick).collect();
                    cn.insert(0, *stick);
                    ps.set(key::CONNECTS, Prop::new(cn.iter().map(|x| x.hex()).collect::<Vec<_>>().join(","), Source::computed()));
                    ps.set("station_ft", Prop::new(format!("{:.2}", s / upf), Source::computed()));
                    heights(&mut ps, &m, floor, upf);
                    note(&mut ps);
                    if let Some(o) = old_stick.filter(|o| o != stick) {
                        plan.link(o, *h, false);
                    }
                    if !listed || old_stick != Some(*stick) {
                        plan.link(*stick, *h, true);
                    }
                    // Its rooftop base with it, in plan.
                    if let (Some(q), Some(from)) = (Some(*at), p.at) {
                        let dv = Vec3 { x: q.x - from.x, y: q.y - from.y, z: 0.0 };
                        for b in bases_of(net, *h) {
                            if let Some(bm) = d.model.get(b).and_then(|e| mesh_of(e)) {
                                let bps = d.model.get(b).map(|e| props::read(&e.common.xdata)).unwrap_or_default();
                                plan.out.push(Change::Body(b, moved_by(bm, dv), bps));
                            }
                        }
                    }
                    plan.out.push(Change::Body(*h, m, ps));
                    plan.done.moved += 1;
                }
                None => {
                    erase_support(net, *h, p, plan);
                }
            }
        }
        // The spots no strap took: a strap of its own, made as the raceway's others are.
        let template = candidates.first().copied().or_else(|| w.iter().copied().find(|h| net.kind(*h) == "conduit"));
        let base = candidates.iter().flat_map(|h| bases_of(net, *h)).next();
        for (i, (s, at, stick, dir)) in spots.iter().enumerate() {
            if taken.get(i).copied().unwrap_or(true) {
                continue;
            }
            let Some(t) = template else { continue };
            let Some(te) = d.model.get(t) else { continue };
            let from_strap = net.kind(t) == "strap";
            let mut ps = props::read(&te.common.xdata);
            if !from_strap {
                for k in
                    ["length_ft", "cut", "start", "end", "stock_ft", "vertical", "elevation_top", "angle_deg", "relaid", "run_ft", "design:length_ft"]
                {
                    ps.remove(k);
                }
                ps.set(ATOM_KEY, Prop::new("strap", Source::computed()));
            }
            ps.set("item", Prop::new(rw.strap.clone(), super::rule_source(&rw.strap_source)));
            ps.set("source_rule", Prop::new(rw.strap_source.clone(), super::rule_source(&rw.strap_source)));
            ps.set("body_in", Prop::new(format!("{}", ch.size_in.max(0.1) * 1.4), Source::computed()).with_unit("in"));
            ps.set("station_ft", Prop::new(format!("{:.2}", s / upf), Source::computed()));
            let m = strap_body(rw, &ch.ty, ch.size_in, *at, *dir, upf);
            heights(&mut ps, &m, floor, upf);
            note(&mut ps);
            let nh = plan.handle();
            let mut cn = vec![*stick];
            // On a roof: a base of its own, as the raceway's other straps stand.
            if let Some(b) = base
                && let Some(bp) = net.pieces.get(&b)
                && let (Some(bm), Some(bat)) = (d.model.get(b).and_then(|e| mesh_of(e)), bp.at)
            {
                let nb = plan.handle();
                let mut bps = d.model.get(b).map(|e| props::read(&e.common.xdata)).unwrap_or_default();
                bps.set(key::CONNECTS, Prop::new(nh.hex(), Source::computed()));
                let dv = Vec3 { x: at.x - bat.x, y: at.y - bat.y, z: 0.0 };
                plan.out.push(Change::New(nb, b, moved_by(bm, dv), bps));
                cn.push(nb);
            }
            ps.set(key::CONNECTS, Prop::new(cn.iter().map(|x| x.hex()).collect::<Vec<_>>().join(","), Source::computed()));
            plan.out.push(Change::New(nh, t, m, ps));
            plan.link(*stick, nh, true);
            plan.done.added += 1;
        }
    }
}

impl Piece {
    /// Made by the build (a rule's support), not placed by hand.
    fn by_rule_or_built(&self) -> bool {
        self.by_rule || matches!(self.kind.as_str(), "strut_strap" | "riser_clamp")
    }
}

/// The rooftop bases under support `h`.
fn bases_of(net: &Net, h: Handle) -> Vec<Handle> {
    net.pieces.get(&h).map(|p| p.connects.iter().copied().filter(|c| net.kind(*c) == "roof_support").collect()).unwrap_or_default()
}

/// Support `h` goes: its rooftop bases with it, its stick's and strut's links to it.
fn erase_support(net: &Net, h: Handle, p: &Piece, plan: &mut Plan) {
    for b in bases_of(net, h) {
        plan.out.push(Change::Erase(b));
        plan.done.erased += 1;
    }
    for c in &p.connects {
        if matches!(net.kind(*c), "conduit" | "strut") {
            plan.link(*c, h, false);
        }
    }
    plan.out.push(Change::Erase(h));
    plan.done.erased += 1;
}

/// A strut strap or riser clamp its stick moved away from: a riser clamp slides in plan onto
/// its riser where the riser still passes its floor; anything else goes.
fn off_path(cx: &Cx, h: Handle, p: &Piece, plan: &mut Plan) {
    let (net, upf) = (cx.net, cx.upf);
    if p.kind == "riser_clamp"
        && let (Some(at), Some(sh)) = (p.at, net.stick_of(p))
        && let Some(st) = net.pieces.get(&sh)
    {
        let up = st.segs.iter().find(|(a, b)| {
            let d = *b - *a;
            d.len() > 1e-9 && d.z.abs() > 0.9 * d.len() && at.z >= a.z.min(b.z) - upf / 12.0 && at.z <= a.z.max(b.z) + upf / 12.0
        });
        if let Some((a, _)) = up
            && let Some(e) = cx.d.model.get(h)
            && let Some(m) = mesh_of(e)
        {
            let mut ps = props::read(&e.common.xdata);
            note(&mut ps);
            plan.out.push(Change::Body(h, moved_by(m, Vec3 { x: a.x - at.x, y: a.y - at.y, z: 0.0 }), ps));
            plan.done.moved += 1;
            return;
        }
    }
    erase_support(net, h, p, plan);
}

fn apply(d: &mut Drawing, plan: Plan) {
    let Plan { out, links, .. } = plan;
    for c in out {
        match c {
            Change::Body(h, m, ps) => {
                let _ = d.modify_entity(h, |e| {
                    e.kind = EntityKind::Mesh(m);
                    let x = props::write(&e.common.xdata, &ps);
                    e.common.xdata = x.into();
                });
            }
            Change::New(h, from, m, ps) => {
                let Some(src) = d.model.get(from).map(|e| (**e).clone()) else { continue };
                if d.model.get(h).is_some() {
                    continue;
                }
                let mut e = src;
                e.handle = h;
                e.kind = EntityKind::Mesh(m);
                let kind = text(&ps, ATOM_KEY);
                let item = text(&ps, "item");
                let x = retag_piece(props::write(&e.common.xdata, &ps), &kind, &item);
                e.common.xdata = super::follow::inferred(x, h, RULE).into();
                d.model.push(e);
                d.handseed = d.handseed.max(h.0.saturating_add(1));
            }
            Change::Erase(h) => {
                let _ = d.remove_entity(h);
            }
        }
    }
    // Each stick names its supports as they now are.
    for (stick, (gone, new)) in links {
        let _ = d.modify_entity(stick, |e| {
            let mut ps = props::read(&e.common.xdata);
            let mut cn: Vec<Handle> = handles(&text(&ps, key::CONNECTS)).into_iter().filter(|h| !gone.contains(h)).collect();
            for h in &new {
                if !cn.contains(h) {
                    cn.push(*h);
                }
            }
            ps.set(key::CONNECTS, Prop::new(cn.iter().map(|x| x.hex()).collect::<Vec<_>>().join(","), Source::computed()));
            let x = props::write(&e.common.xdata, &ps);
            e.common.xdata = x.into();
        });
    }
}

/// Build tags `x` made a piece of kind `kind` bought as `item` (a strap copied from a stick).
pub(crate) fn retag_piece(x: Vec<cadaddy_doc::RawTag>, kind: &str, item: &str) -> Vec<cadaddy_doc::RawTag> {
    x.into_iter()
        .map(|mut t| {
            if t.code == 1000 && t.value.starts_with("part:atom:") {
                t.value = format!("part:atom:{kind}");
            } else if t.code == 1000 && t.value.starts_with("type:") && !item.is_empty() {
                t.value = format!("type:{item}").chars().take(250).collect();
            }
            t
        })
        .collect()
}

/// Whether raceway `w` needs its supports laid again: a support off its stick, an end at a box
/// with none within its rule's distance, a stretch with a rule and no support at all.
fn needs_relay(net: &Net, w: &[Handle]) -> bool {
    let upf = net.upf;
    let quarter = upf / 48.0;
    for h in w {
        let Some(st) = net.pieces.get(h).filter(|p| p.kind == "conduit") else { continue };
        for c in net.sups.get(h).into_iter().flatten() {
            if let Some(sp) = net.pieces.get(c).filter(|p| p.by_rule_or_built())
                && sp.at.is_some_and(|at| off_of(st, at) > st.r + quarter)
            {
                return true;
            }
        }
    }
    let walk = Walk::of(net, w);
    for ch in walk.chains(net) {
        let Some(rule) = ch.rule else { continue };
        if ch.free(rule.0, upf) {
            continue;
        }
        for (e, sh) in walk.box_ends(net, &ch) {
            if !ch.stub_up(sh, e, net) && walk.nearest_support(net, e, rule.2 * upf + quarter).is_none() {
                return true;
            }
        }
    }
    false
}

/// Plan the supports of raceways `ways` laid again: those `seeded` (a stick of theirs changed)
/// and, with `failing`, any whose supports fail the check.
fn plan_ways(d: &Drawing, net: &Net, ways: &[Vec<Handle>], hand: &HashSet<Handle>, seeded: &HashSet<Handle>, failing: bool) -> Plan {
    let cx = Cx { d, net, hand, upf: net.upf };
    let mut plan = Plan { next: d.handseed.max(1), ..Plan::default() };
    for w in ways {
        if !(w.iter().any(|h| seeded.contains(h)) || (failing && needs_relay(net, w))) {
            continue;
        }
        plan_raceway(&cx, w, &mut plan);
    }
    plan
}

/// Every raceway of `d` whose supports fail the check, laid again (a model laid out before the
/// supports followed their sticks).
#[cfg(test)]
pub(crate) fn relay_all(d: &mut Drawing) -> (Relaid, super::joinfix::Joined) {
    let net = Net::of(d);
    let found = inside_all(&net);
    let (joined, _) = super::joinfix::fix(d, &found, net.upf, None);
    let net = if joined.any() { Net::of(d) } else { net };
    let ways = net.raceways();
    let plan = plan_ways(d, &net, &ways, &HashSet::new(), &HashSet::new(), true);
    let done = plan.done.clone();
    apply(d, plan);
    d.embedded.insert(MARK_FILE.into(), std::sync::Arc::new(b"1".to_vec()));
    (done, joined)
}

/// The raceway ends of `net` inside another raceway's stick.
fn inside_all(net: &Net) -> Vec<super::joinfix::Inside> {
    let all = net.raceways();
    let mut index = SegIndex::new(net.upf * 4.0);
    for (wi, w) in all.iter().enumerate() {
        for h in w {
            if let Some(p) = net.pieces.get(h) {
                for (a, b) in &p.segs {
                    index.add(*a, *b, (wi, *h));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (wi, w) in all.iter().enumerate() {
        let walk = Walk::of(net, w);
        for (e, sh) in walk.loose_ends(net) {
            if let Some(host) = inside_other(net, &index, e, wi) {
                out.push(super::joinfix::Inside { stick: sh, at: e, host });
            }
        }
    }
    out
}

/// The loose ends of the raceways holding `seeds` (read around them) inside a stick of another
/// raceway anywhere in `d`.
fn inside_around(d: &Drawing, seeds: &[Handle], upf: f64) -> Vec<super::joinfix::Inside> {
    let net = Net::around(d, seeds, upf);
    let mut seen: HashSet<Handle> = HashSet::new();
    let mut ends: Vec<(Vec3, Handle, HashSet<Handle>)> = Vec::new();
    for h in seeds {
        if seen.contains(h) || net.kind(*h) != "conduit" {
            continue;
        }
        let w = net.raceway_of(*h, &mut seen);
        let walk = Walk::of(&net, &w);
        let mine: HashSet<Handle> = w.iter().copied().collect();
        for (e, sh) in walk.loose_ends(&net) {
            ends.push((e, sh, mine.clone()));
        }
    }
    if ends.is_empty() {
        return Vec::new();
    }
    // The model's sticks whose bodies reach an end: one look at every stick.
    let grow = upf / 12.0;
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_PIECES) {
        let Some(m) = mesh_of(e) else { continue };
        if super::super::bimlook::made_tag(e, "part") != Some("atom:conduit") {
            continue;
        }
        let (mut lo, mut hi) = (
            Vec3 { x: f64::INFINITY, y: f64::INFINITY, z: f64::INFINITY },
            Vec3 { x: f64::NEG_INFINITY, y: f64::NEG_INFINITY, z: f64::NEG_INFINITY },
        );
        for v in &m.vertices {
            lo = Vec3 { x: lo.x.min(v.x), y: lo.y.min(v.y), z: lo.z.min(v.z) };
            hi = Vec3 { x: hi.x.max(v.x), y: hi.y.max(v.y), z: hi.z.max(v.z) };
        }
        for (p, sh, mine) in &ends {
            let inb =
                p.x >= lo.x - grow && p.x <= hi.x + grow && p.y >= lo.y - grow && p.y <= hi.y + grow && p.z >= lo.z - grow && p.z <= hi.z + grow;
            if !inb || mine.contains(&e.handle) {
                continue;
            }
            let Some(host) = piece_of(e) else { continue };
            let quarter = upf / 48.0;
            let hit = host.segs.iter().any(|(a, b)| {
                let (dd, t) = to_segment(*p, *a, *b);
                let len = (*b - *a).len();
                dd <= host.r + quarter && t * len > host.r * 2.0 + quarter && (1.0 - t) * len > host.r * 2.0 + quarter
            });
            if hit && !out.iter().any(|x: &super::joinfix::Inside| x.stick == *sh && (x.at - *p).len() < 1e-6) {
                out.push(super::joinfix::Inside { stick: *sh, at: *p, host: e.handle });
            }
        }
    }
    out
}

/// Where a drawing records that its supports follow their sticks (its whole model was looked at
/// once, or built so).
pub(crate) const MARK_FILE: &str = "route/supports-follow";

/// Mark a model just built: its supports are where its sticks are.
pub(crate) fn mark_built(d: &mut Drawing) {
    d.embedded.insert(MARK_FILE.into(), std::sync::Arc::new(b"1".to_vec()));
}

fn is_support(e: &Entity) -> bool {
    super::super::bimlook::made_tag(e, "part").and_then(|p| p.strip_prefix("atom:")).is_some_and(|k| SUPPORTS.contains(&k))
}

/// The supports a command placed, moved or changed itself (left as it left them): read before
/// any follow-up changes the model.
pub(crate) fn touched_supports(before: &Drawing, d: &Drawing) -> HashSet<Handle> {
    let (added, modified, _) = before.model.changes(&d.model);
    added.iter().chain(modified.iter()).take(MAX_PIECES).filter(|h| d.model.get(**h).is_some_and(|e| is_support(e))).copied().collect()
}

/// After a command (and the follow-ups before this one): the supports of every raceway a stick
/// of which the command (or a follow-up) laid again, made or took away, laid again on its sticks.
pub(crate) fn after_command(s: &mut crate::Session, before: &Drawing, hand: &HashSet<Handle>) {
    let Ok(st) = s.state() else { return };
    let d = st.doc.clone();
    let (added, modified, erased) = before.model.changes(&d.model);
    let is_stick = |e: &Entity| super::super::bimlook::made_tag(e, "part") == Some("atom:conduit");
    // A command that laid out supports itself (a build, a routing) made its sticks' too.
    let laid_own = added.iter().take(MAX_PIECES).any(|h| d.model.get(*h).is_some_and(|e| is_support(e)));
    let mut seeds: Vec<Handle> = Vec::new();
    for h in modified.iter().take(MAX_PIECES) {
        let (Some(a), Some(b)) = (before.model.get(*h), d.model.get(*h)) else { continue };
        if !is_stick(b) {
            continue;
        }
        let same = match (mesh_of(a), mesh_of(b)) {
            (Some(x), Some(y)) => x.vertices == y.vertices,
            _ => true,
        };
        if !same {
            seeds.push(*h);
        }
    }
    if !laid_own {
        seeds.extend(added.iter().take(MAX_PIECES).copied().filter(|h| d.model.get(*h).is_some_and(|e| is_stick(e))));
    }
    // The supports of sticks the command took away: their rule's supports go with them.
    let mut orphans: Vec<Handle> = Vec::new();
    for h in erased.iter().take(MAX_PIECES) {
        let Some(e) = before.model.get(*h) else { continue };
        if !is_stick(e) {
            continue;
        }
        for c in super::connects_of(e) {
            if d.model.get(c).is_some() && !hand.contains(&c) {
                orphans.push(c);
            }
        }
    }
    let first = !d.embedded.contains_key(MARK_FILE);
    if seeds.is_empty() && orphans.is_empty() {
        return;
    }
    let upf = super::follow::upf_of(&d);
    // First the joins: a raceway end the command left inside another's stick (module doc of
    // [`super::joinfix`]); the sticks that changed join the seeds.
    let found = if first {
        let net = Net::of(&d);
        inside_all(&net)
    } else {
        inside_around(&d, &seeds, upf)
    };
    let mut joined = super::joinfix::Joined::default();
    let mut relaid: Vec<Handle> = Vec::new();
    let d = if found.is_empty() {
        d
    } else {
        let Ok(dm) = s.doc_mut() else { return };
        let (j, changed) = super::joinfix::fix(dm, &found, upf, Some(before));
        joined = j;
        relaid.extend(changed.iter().copied());
        seeds.extend(changed);
        let Ok(st) = s.state() else { return };
        st.doc.clone()
    };
    // Then the sticks laid again, moved or made keep only the links they have (Q6988): a
    // fitting none of their ends stands at, nor stood at before, is no longer theirs.
    let stale = super::joinfix::untouched_links(&d, before, &seeds, upf);
    let d = if stale.is_empty() {
        d
    } else {
        let Ok(dm) = s.doc_mut() else { return };
        super::joinfix::drop_links(dm, &stale);
        let Ok(st) = s.state() else { return };
        st.doc.clone()
    };
    if joined.any() || !stale.is_empty() {
        let mut hs: Vec<String> = relaid.iter().map(|h| h.hex()).collect();
        hs.sort();
        hs.dedup();
        s.follow_report.insert(
            "raceway_joins".into(),
            json!({
                "ends_relaid": joined.ends_relaid,
                "junction_boxes": joined.junctions,
                "into_those_boxes": joined.junctions_joined,
                "sticks": hs.into_iter().take(MAX_SAMPLES).collect::<Vec<_>>(),
                "stale_links_dropped": stale.len(),
                "rule": super::joinfix::RULE,
            }),
        );
    }
    let seeded: HashSet<Handle> = seeds.iter().copied().collect();
    let plan = if first {
        // A model laid out before the supports followed: every raceway looked at once.
        let net = Net::of(&d);
        let ways = net.raceways();
        plan_ways(&d, &net, &ways, hand, &seeded, true)
    } else {
        let net = Net::around(&d, &seeds, upf);
        let mut seen: HashSet<Handle> = HashSet::new();
        let mut ways: Vec<Vec<Handle>> = Vec::new();
        for h in &seeds {
            if !seen.contains(h) {
                ways.push(net.raceway_of(*h, &mut seen));
            }
        }
        plan_ways(&d, &net, &ways, hand, &seeded, false)
    };
    let mut plan = plan;
    // Orphaned supports: the build's, naming no stick left.
    let mut gone = 0usize;
    for c in orphans {
        let Some(e) = d.model.get(c) else { continue };
        let Some(p) = piece_of(e) else { continue };
        if !SUPPORTS.contains(&p.kind.as_str()) || !p.by_rule_or_built() {
            continue;
        }
        if p.connects.iter().any(|x| d.model.get(*x).is_some_and(|e| is_stick(e))) {
            continue;
        }
        for b in
            p.connects.iter().filter(|x| d.model.get(**x).is_some_and(|e| super::super::bimlook::made_tag(e, "part") == Some("atom:roof_support")))
        {
            plan.out.push(Change::Erase(*b));
        }
        for x in p.connects.iter().filter(|x| d.model.get(**x).is_some_and(|e| super::super::bimlook::made_tag(e, "part") == Some("atom:strut"))) {
            plan.link(*x, c, false);
        }
        plan.out.push(Change::Erase(c));
        gone += 1;
    }
    plan.done.erased += gone;
    let done = plan.done.clone();
    if !done.any() && !first && !joined.any() {
        return;
    }
    let Ok(dm) = s.doc_mut() else { return };
    apply(dm, plan);
    if first {
        dm.embedded.insert(MARK_FILE.into(), std::sync::Arc::new(b"1".to_vec()));
    }
    if done.any() {
        s.echo(format!(
            "{} raceway(s)' supports laid again on their sticks: {} moved, {} added, {} removed",
            done.raceways, done.moved, done.added, done.erased
        ));
    }
    if joined.any() {
        s.echo(format!(
            "{} raceway end(s) inside another's stick: {} laid back to their own fitting, {} joined by a junction box",
            joined.ends_relaid + joined.junctions + joined.junctions_joined,
            joined.ends_relaid,
            joined.junctions + joined.junctions_joined
        ));
    }
}

/// Tubes by the cells of a plan grid, to find those near a point.
struct SegIndex {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<(usize, Handle, Vec3, Vec3)>>,
}

impl SegIndex {
    fn new(cell: f64) -> Self {
        SegIndex { cell: cell.max(1e-6), cells: HashMap::new() }
    }
    fn key(&self, x: f64, y: f64) -> (i64, i64) {
        let q = |v: f64| {
            let k = (v / self.cell).floor();
            if k.is_finite() { k.clamp(-1e12, 1e12) as i64 } else { 0 }
        };
        (q(x), q(y))
    }
    fn add(&mut self, a: Vec3, b: Vec3, id: (usize, Handle)) {
        let (k0, k1) = (self.key(a.x.min(b.x), a.y.min(b.y)), self.key(a.x.max(b.x), a.y.max(b.y)));
        if (k1.0 - k0.0).abs() > 2_000 || (k1.1 - k0.1).abs() > 2_000 {
            return;
        }
        for i in k0.0..=k1.0 {
            for j in k0.1..=k1.1 {
                self.cells.entry((i, j)).or_default().push((id.0, id.1, a, b));
            }
        }
    }
    fn near(&self, p: Vec3) -> Vec<(usize, Handle, Vec3, Vec3)> {
        self.cells.get(&self.key(p.x, p.y)).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stations_fill_round_the_supports_kept() {
        // None kept: the build's own stations.
        assert_eq!(stations_around(40.0, &[], 3.0, 10.0), super::super::support_stations(40.0, 3.0, 10.0));
        // A strut strap kept at 20 ft of a 40 ft stretch: one within 3 ft of each end, the
        // stretches between at most 10 ft.
        let s = stations_around(40.0, &[20.0], 3.0, 10.0);
        assert_eq!(s.first().copied(), Some(3.0), "{s:?}");
        assert_eq!(s.last().copied(), Some(37.0), "{s:?}");
        let mut all = s.clone();
        all.push(20.0);
        all.sort_by(f64::total_cmp);
        assert!(all.windows(2).all(|w| w[1] - w[0] <= 10.0 + 1e-9), "{all:?}");
        // Kept supports already within reach of both ends and close enough: nothing more.
        assert!(stations_around(12.0, &[2.0, 10.0], 3.0, 10.0).is_empty());
    }

    /// The hotel probe: `Q6819_CDY=<built .cdy>`: the check as the model stands.
    #[test]
    #[ignore]
    fn probe_built_model() {
        let Ok(path) = std::env::var("Q6819_CDY") else { return };
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = crate::Session::new();
        let o = s.execute("open", &serde_json::json!({"path": path}));
        eprintln!("open: {}", o.map(|v| v.to_string().chars().take(200).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let t = web_time::Instant::now();
        let c = check(s.doc().unwrap_or(&Drawing::default()));
        eprintln!("check {:.1} s: {}", t.elapsed().as_secs_f64(), c.json());
        // `Q6819_MOVES=n`: n devices with a raceway moved 2 ft along x, one command each (the
        // first runs the one look at the whole model), then the check.
        if let Ok(n) = std::env::var("Q6819_MOVES").map(|v| v.parse::<usize>().unwrap_or(10)) {
            let d = s.doc().cloned().unwrap_or_default();
            let devs: Vec<Handle> = d
                .model
                .iter()
                .filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("device"))
                .filter(|e| Handle::parse_hex(text(&props::read(&e.common.xdata), "box").trim()).is_some())
                .map(|e| e.handle)
                .collect();
            let step = (devs.len() / n.max(1)).max(1);
            let mut ms = Vec::new();
            for h in devs.iter().step_by(step).take(n) {
                let t = web_time::Instant::now();
                let r = s.execute("element.move", &serde_json::json!({"handle": h.hex(), "delta_ft": [2.0, 0.0]}));
                ms.push((t.elapsed().as_secs_f64() * 1000.0).round());
                if r.is_err() {
                    eprintln!("move {} failed: {:?}", h.hex(), r.err());
                }
            }
            eprintln!("moves ms: {ms:?}");
            let c = check(s.doc().unwrap_or(&Drawing::default()));
            eprintln!("after moves: {}", c.json());
        }
        if std::env::var("Q6819_RELAY").is_ok() {
            let mut d = s.doc().cloned().unwrap_or_default();
            let t = web_time::Instant::now();
            let (r, j) = relay_all(&mut d);
            eprintln!("relay {:.1} s: {} joins {}", t.elapsed().as_secs_f64(), r.json(), j.json());
            let c = check(&d);
            eprintln!("after relay: {}", c.json());
            if let Ok(hs) = std::env::var("Q6819_H2") {
                let upf = super::super::follow::upf_of(&d);
                for h in handles(&hs) {
                    let Some(e) = d.model.get(h) else { continue };
                    let ps = props::read(&e.common.xdata);
                    let pc = piece_of(e);
                    let segs: Vec<String> = pc
                        .iter()
                        .flat_map(|p| p.segs.iter())
                        .map(|(a, b)| {
                            format!("[{:.3},{:.3},{:.3}->{:.3},{:.3},{:.3}]", a.x / upf, a.y / upf, a.z / upf, b.x / upf, b.y / upf, b.z / upf)
                        })
                        .collect();
                    let at =
                        pc.as_ref().and_then(|p| p.at).map(|q| format!("{:.3},{:.3},{:.3}", q.x / upf, q.y / upf, q.z / upf)).unwrap_or_default();
                    eprintln!(
                        "H2 {} {} at {} cn={} segs={} station={}",
                        h.hex(),
                        text(&ps, ATOM_KEY),
                        at,
                        text(&ps, "connects"),
                        segs.join(""),
                        text(&ps, "station_ft")
                    );
                }
            }
        }
        // `Q6819_H=hex,hex`: those pieces and what they name.
        if let Ok(hs) = std::env::var("Q6819_H") {
            let d = s.doc().cloned().unwrap_or_default();
            let upf = super::super::follow::upf_of(&d);
            let mut todo: Vec<Handle> = handles(&hs);
            let first = todo.len();
            let mut k = 0;
            while let Some(h) = todo.get(k).copied() {
                k += 1;
                let Some(e) = d.model.get(h) else { continue };
                let ps = props::read(&e.common.xdata);
                let pc = piece_of(e);
                let segs: Vec<String> = pc.iter().flat_map(|p| p.segs.iter()).map(|(a, b)| format!("[{}->{}]", ft(*a, upf), ft(*b, upf))).collect();
                eprintln!(
                    "{}{} {} at {} cn={} segs={} item={} relaid={} station={} made={} basis={}",
                    if k <= first { "* " } else { "  " },
                    h.hex(),
                    text(&ps, ATOM_KEY),
                    pc.as_ref().and_then(|p| p.at).map(|q| ft(q, upf)).unwrap_or_default(),
                    text(&ps, "connects"),
                    segs.join(""),
                    text(&ps, "item"),
                    text(&ps, "relaid"),
                    text(&ps, "station_ft"),
                    super::super::super::bimlook::made_tag(e, "status").unwrap_or_default(),
                    super::super::super::bimlook::made_tag(e, "basis").unwrap_or_default().chars().take(90).collect::<String>()
                );
                if k <= first {
                    todo.extend(handles(&text(&ps, "connects")));
                }
            }
        }
        // `Q6819_AT=x,y,z` (feet): every piece within 4 ft of there.
        if let Ok(at) = std::env::var("Q6819_AT") {
            let d = s.doc().cloned().unwrap_or_default();
            let upf = super::super::follow::upf_of(&d);
            let v: Vec<f64> = at.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let p = Vec3 {
                x: v.first().copied().unwrap_or(0.0) * upf,
                y: v.get(1).copied().unwrap_or(0.0) * upf,
                z: v.get(2).copied().unwrap_or(0.0) * upf,
            };
            for e in d.model.iter() {
                let Some(pc) = piece_of(e) else { continue };
                let near = pc.at.is_some_and(|q| (q - p).len() < 4.0 * upf) || pc.segs.iter().any(|(a, b)| to_segment(p, *a, *b).0 < 4.0 * upf);
                if !near {
                    continue;
                }
                let ps = props::read(&e.common.xdata);
                let segs: Vec<String> = pc.segs.iter().map(|(a, b)| format!("[{}->{}]", ft(*a, upf), ft(*b, upf))).collect();
                eprintln!(
                    "{} {} at {} r={:.2}in cn={} segs={} item={} relaid={} station={} made={}",
                    e.handle.hex(),
                    pc.kind,
                    pc.at.map(|q| ft(q, upf)).unwrap_or_default(),
                    pc.r / upf * 12.0,
                    pc.connects.iter().map(|h| h.hex()).collect::<Vec<_>>().join(","),
                    segs.join(""),
                    text(&ps, "item"),
                    text(&ps, "relaid"),
                    text(&ps, "station_ft"),
                    super::super::super::bimlook::made_tag(e, "status").unwrap_or_default()
                );
            }
        }
    }
}
