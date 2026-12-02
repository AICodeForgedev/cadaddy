//! A stair's framing laid as the stair it carries (Q6864).
//!
//! A floor's framing layout (or framing plan) draws the members of the stair that rises to the
//! floor in the floor's plan: the stringers along each flight and the framing of its mid
//! landings. They are not floor framing: laid flat at the floor's joist depth they stand in the
//! headroom of the flights under them. Each member the layout draws over that stair (most of its
//! length over the stair's built body, and standing in the stair's clear headroom where the floor
//! would put it) is laid as the stair's framing ([`RULE`] in `tradepractice.json`):
//! - over a flight, its top on the line through the flight's nosings less the finish under the
//!   treads, from the landing (or floor) at the flight's foot to the one at its head; its depth
//!   square to its slope, its foot seated on the surface it starts from;
//! - over a landing, flat, its top the landing's surface less the finish.
//!
//! The finish is the floor's own build-up over its framing (its subfloor and underlayment). The
//! stair is read off its built body (each tread's and landing's flat top), so a stair built from
//! the plans, from a model or by hand is read the same way. [`Stair::clashes`] says where a member
//! stands in the clear headroom over a flight (measured up from the line through its nosings) or a
//! landing. Nothing here names a job.

use super::*;

/// The rule a stair's framing is laid by.
pub(super) const RULE: &str = "S-STAIR-FRAMING";
/// Most faces of a stair's body looked at; most treads one stair has; most stairs read.
const MAX_FACES: usize = 200_000;
const MAX_TREADS: usize = 2_000;
const MAX_STAIRS: usize = 500;
/// Points along a member its place over the stair is judged at.
const SAMPLES: usize = 21;

/// The rule's numbers, inches (a share for `over_share`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Numbers {
    /// The clear headroom over a flight's nosings or a landing.
    pub headroom_in: f64,
    /// How far past a tread's or landing's side a member still stands over it.
    pub pad_in: f64,
    /// The share of a member's length over the stair that makes it the stair's.
    pub over_share: f64,
    /// A flat top this shallow (or shallower) is a tread; this deep both ways, a landing.
    pub tread_max_in: f64,
    /// A flat top shallower than this is a board's edge (a riser's), not a tread.
    pub tread_min_in: f64,
    pub landing_min_in: f64,
    /// The highest riser between two treads of one flight.
    pub riser_max_in: f64,
    /// How far under the floor's surface the stair's top tread may be to rise to the floor.
    pub top_reach_in: f64,
}

impl Numbers {
    pub(super) fn of_rule() -> Numbers {
        let data = super::super::provenance::rule_data(RULE);
        let num = |k: &str, d: f64| data.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d);
        Numbers {
            headroom_in: num("headroom_in", 80.0),
            pad_in: num("pad_in", 3.0),
            over_share: num("over_share", 0.75).min(1.0),
            tread_max_in: num("tread_max_in", 18.0),
            tread_min_in: num("tread_min_in", 4.0),
            landing_min_in: num("landing_min_in", 30.0),
            riser_max_in: num("riser_max_in", 9.0),
            top_reach_in: num("top_reach_in", 12.0),
        }
    }
}

/// A flat top of a stair's body (a tread or a landing): its middle, its short way (unit), half
/// its depth that way and half its width across, and its height (sheet units).
#[derive(Clone, Copy, Debug)]
struct Top {
    c: Vec2,
    u: Vec2,
    hd: f64,
    hw: f64,
    z: f64,
}

impl Top {
    /// `p` over it, `along` past its ends the short way and `across` past its sides.
    fn holds(&self, p: Vec2, along: f64, across: f64) -> bool {
        let d = p - self.c;
        d.dot(self.u).abs() <= self.hd + along && d.dot(self.u.perp()).abs() <= self.hw + across
    }
}

/// A flight: up it is `u` from `a`, its nosings on `z = alpha + beta * s` (`s` along `u` from
/// `a`); the surface at its foot `z_lo` and at its head `z_hi`; its treads.
#[derive(Clone, Debug)]
struct Flight {
    a: Vec2,
    u: Vec2,
    alpha: f64,
    beta: f64,
    z_lo: f64,
    z_hi: f64,
    treads: Vec<Top>,
}

impl Flight {
    /// The line through the nosings at `p`, between the foot's and the head's surfaces.
    fn nosing_at(&self, p: Vec2) -> f64 {
        (self.alpha + self.beta * (p - self.a).dot(self.u)).clamp(self.z_lo, self.z_hi)
    }
    fn holds(&self, p: Vec2, along: f64, across: f64) -> bool {
        self.treads.iter().any(|t| t.holds(p, along, across))
    }
}

/// A stair as its built body gives it: its flights and landings (sheet units).
#[derive(Clone, Debug)]
pub(super) struct Stair {
    pub name: String,
    flights: Vec<Flight>,
    landings: Vec<Top>,
    /// Its top tread's (or landing's) height.
    top: f64,
}

/// Where a member over a stair is laid: its top at each end, what it frames and the surface
/// it is laid under.
#[derive(Clone, Debug)]
pub(super) struct Laid {
    pub za: f64,
    pub zb: f64,
    /// The lowest its underside goes at each end (the surface a flight's foot is seated on).
    pub floor_a: f64,
    pub floor_b: f64,
    /// `stringer` (along a flight), `flight` (across one) or `landing`.
    pub part: &'static str,
    pub stair: String,
}

/// The flat tops of a mesh: each up-facing four-sided face at one height above the mesh's
/// lowest point, as a rectangle.
fn tops(m: &Mesh, eps: f64) -> Vec<Top> {
    let lowest = m.vertices.iter().take(1 << 20).map(|v| v.z).filter(|z| z.is_finite()).fold(f64::INFINITY, f64::min);
    let mut out = Vec::new();
    for f in m.faces.iter().take(MAX_FACES) {
        let [i0, i1, i2, i3] = f.v.as_slice() else { continue };
        let at = |i: &u32| m.vertices.get(*i as usize).copied();
        let (Some(p0), Some(p1), Some(p2), Some(p3)) = (at(i0), at(i1), at(i2), at(i3)) else { continue };
        let z = p0.z;
        if !z.is_finite() || [p1.z, p2.z, p3.z].iter().any(|w| (w - z).abs() > eps) || z <= lowest + eps {
            continue;
        }
        let [q0, q1, q2, q3] = [p0, p1, p2, p3].map(|p| Vec2::new(p.x, p.y));
        let area = (q0.cross(q1) + q1.cross(q2) + q2.cross(q3) + q3.cross(q0)) / 2.0;
        if area.is_nan() || area <= eps * eps {
            continue;
        }
        let (e1, e2) = (q1 - q0, q2 - q1);
        let (l1, l2) = (e1.len(), e2.len());
        if !(l1 > eps && l2 > eps) || (e1.dot(e2) / (l1 * l2)).abs() > 0.05 {
            continue;
        }
        let (u, hd, hw) = if l1 <= l2 { (e1 * (1.0 / l1), l1 / 2.0, l2 / 2.0) } else { (e2 * (1.0 / l2), l2 / 2.0, l1 / 2.0) };
        let c = (q0 + q1 + q2 + q3) * 0.25;
        out.push(Top { c, u, hd, hw, z });
    }
    out
}

/// The treads of one flight joined: two treads are steps of one flight when they turn the same
/// way, stand in line across, follow one another a tread apart and differ by a riser.
fn flights_of(treads: &[Top], n: &Numbers, k: f64) -> Vec<Flight> {
    let treads = treads.get(..treads.len().min(MAX_TREADS)).unwrap_or_default();
    let mut root: Vec<usize> = (0..treads.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while let Some(&r) = root.get(i) {
            if r == i {
                break;
            }
            let up = root.get(r).copied().unwrap_or(r);
            if let Some(x) = root.get_mut(i) {
                *x = up;
            }
            i = r;
        }
        i
    }
    let riser_max = n.riser_max_in * k;
    for (i, a) in treads.iter().enumerate() {
        for (j, b) in treads.iter().enumerate().skip(i + 1) {
            let d = b.c - a.c;
            let along = d.dot(a.u).abs();
            let step = a.hd + b.hd;
            let dz = (b.z - a.z).abs();
            if a.u.dot(b.u).abs() >= 0.98
                && d.dot(a.u.perp()).abs() <= 0.25 * a.hw.min(b.hw)
                && along >= 0.7 * step
                && along <= 1.6 * step
                && dz > 0.01 * k
                && dz <= riser_max
            {
                let (ri, rj) = (find(&mut root, i), find(&mut root, j));
                if let Some(x) = root.get_mut(ri) {
                    *x = rj;
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<Top>> = BTreeMap::new();
    for (i, t) in treads.iter().enumerate() {
        let r = find(&mut root, i);
        groups.entry(r).or_default().push(*t);
    }
    let mut out = Vec::new();
    for (_, mut g) in groups {
        if g.len() < 2 {
            continue;
        }
        g.sort_by(|x, y| x.z.total_cmp(&y.z));
        let (Some(lo), Some(hi)) = (g.first().copied(), g.last().copied()) else { continue };
        let u = if (hi.c - lo.c).dot(lo.u) >= 0.0 { lo.u } else { lo.u * -1.0 };
        let a = lo.c;
        // Each tread's nosing: its edge down the flight.
        let pts: Vec<(f64, f64)> = g.iter().map(|t| ((t.c - a).dot(u) - t.hd, t.z)).collect();
        let m = pts.len() as f64;
        let (ms, mz) = (pts.iter().map(|p| p.0).sum::<f64>() / m, pts.iter().map(|p| p.1).sum::<f64>() / m);
        let var: f64 = pts.iter().map(|p| (p.0 - ms) * (p.0 - ms)).sum();
        let cov: f64 = pts.iter().map(|p| (p.0 - ms) * (p.1 - mz)).sum();
        if var.is_nan() || var <= 1e-9 {
            continue;
        }
        let beta = cov / var;
        let riser = (hi.z - lo.z) / (m - 1.0);
        if !(beta.is_finite() && beta > 0.0 && riser.is_finite()) {
            continue;
        }
        out.push(Flight { a, u, alpha: mz - beta * ms, beta, z_lo: lo.z - riser, z_hi: hi.z + riser, treads: g });
    }
    out
}

/// A flat top is a tread: as deep as one (not a riser board's edge) and wider across than deep.
fn is_tread(t: &Top, n: &Numbers, k: f64) -> bool {
    2.0 * t.hd <= n.tread_max_in * k && 2.0 * t.hd >= n.tread_min_in * k && t.hw >= t.hd
}

/// The model's stairs as their built bodies give them (`k` sheet units per inch).
pub(super) fn stairs_of(d: &Drawing, upf: f64, n: &Numbers) -> Vec<Stair> {
    let k = upf / 12.0;
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("stair")) {
        if out.len() >= MAX_STAIRS {
            break;
        }
        let EntityKind::Mesh(m) = &e.kind else { continue };
        let all = tops(m, 0.01 * k);
        let treads: Vec<Top> = all.iter().filter(|t| is_tread(t, n, k)).copied().collect();
        let landings: Vec<Top> = all.iter().filter(|t| 2.0 * t.hd >= n.landing_min_in * k).copied().collect();
        let flights = flights_of(&treads, n, k);
        if flights.is_empty() {
            continue;
        }
        let top = flights.iter().flat_map(|f| f.treads.iter()).chain(landings.iter()).map(|t| t.z).fold(f64::NEG_INFINITY, f64::max);
        let name = e
            .common
            .xdata
            .iter()
            .find_map(|t| t.value.strip_prefix("stair:"))
            .map_or_else(|| format!("the stair {}", e.handle.hex()), str::to_string);
        out.push(Stair { name, flights, landings, top });
    }
    out
}

impl Stair {
    /// It rises to the floor whose surface is at `floor`: its top tread a riser or so under it.
    pub(super) fn rises_to(&self, floor: f64, upf: f64, n: &Numbers) -> bool {
        let gap = floor - self.top;
        gap > 0.0 && gap <= n.top_reach_in * upf / 12.0
    }

    /// The clear headroom's floor over the stair at `p` (the line through a flight's nosings, or
    /// a landing's surface), if `p` is inside one of its treads or landings (`inset` in from
    /// their ends: a member ending on a riser line is not over the next surface) or within
    /// `across` past their sides.
    fn walk_at(&self, p: Vec2, inset: f64, across: f64) -> Option<f64> {
        self.flights
            .iter()
            .filter(|f| f.holds(p, -inset, across))
            .map(|f| f.nosing_at(p))
            .chain(self.landings.iter().filter(|l| l.holds(p, -inset, across)).map(|l| l.z))
            .reduce(f64::max)
    }

    /// Where along `a`–`b` (`w` wide) a member from `bottom(t)` up to `top(t)` stands in the
    /// stair's clear headroom: the shares `t` along it.
    pub(super) fn clashes(&self, a: Vec2, b: Vec2, w: f64, bottom: &dyn Fn(f64) -> f64, top: &dyn Fn(f64) -> f64, upf: f64, n: &Numbers) -> Vec<f64> {
        let k = upf / 12.0;
        let clear = n.headroom_in * k;
        (0..SAMPLES)
            .map(|i| i as f64 / (SAMPLES - 1) as f64)
            .filter(|t| {
                self.walk_at(a.lerp(b, *t), 0.5 * k, w / 2.0).is_some_and(|z| {
                    let (lo, hi) = (bottom(*t), top(*t));
                    hi > z + 0.1 * k && lo < z + clear - 0.1 * k
                })
            })
            .collect()
    }

    /// The stair's framing a member `a`–`b`, `w` wide, is (its top at `z1` and `depth` deep where
    /// the floor would lay it), and where it is laid; none when it is not over the stair or does
    /// not stand in its headroom at the floor (a header at the stair's head, a joist crossing it).
    pub(super) fn lay(&self, a: Vec2, b: Vec2, w: f64, z1: f64, depth: f64, finish: f64, upf: f64, n: &Numbers) -> Option<Laid> {
        let k = upf / 12.0;
        let (along, across) = (w / 2.0, w / 2.0 + n.pad_in * k);
        let pts: Vec<Vec2> = (0..SAMPLES).map(|i| a.lerp(b, i as f64 / (SAMPLES - 1) as f64)).collect();
        let on_flight: Vec<Option<usize>> = pts.iter().map(|p| self.flights.iter().position(|f| f.holds(*p, along, across))).collect();
        let on_landing: Vec<Option<usize>> = pts.iter().map(|p| self.landings.iter().position(|l| l.holds(*p, along, across))).collect();
        let over = on_flight.iter().zip(&on_landing).filter(|(f, l)| f.is_some() || l.is_some()).count();
        if (over as f64) < n.over_share * SAMPLES as f64 {
            return None;
        }
        if self.clashes(a, b, w, &|_| z1 - depth, &|_| z1, upf, n).is_empty() {
            return None;
        }
        let most = |of: &[Option<usize>]| {
            let mut c: BTreeMap<usize, usize> = BTreeMap::new();
            for i in of.iter().flatten() {
                *c.entry(*i).or_default() += 1;
            }
            c.into_iter().max_by_key(|(_, n)| *n)
        };
        let (fl, ld) = (most(&on_flight), most(&on_landing));
        let name = self.name.clone();
        match (fl, ld) {
            (_, Some((l, nl))) if fl.is_none_or(|(_, nf)| nl >= nf) => {
                let z = self.landings.get(l)?.z - finish;
                Some(Laid { za: z, zb: z, floor_a: f64::NEG_INFINITY, floor_b: f64::NEG_INFINITY, part: "landing", stair: name })
            }
            (Some((f, _)), _) => {
                let f = self.flights.get(f)?;
                let dir = b - a;
                let along_flight = dir.len() > 1e-9 && (dir.normalized().dot(f.u)).abs() >= 0.9;
                // The foot is seated on the surface it starts from.
                let seat = |p: Vec2| {
                    if (p - f.a).dot(f.u) <= f.treads.iter().map(|t| (t.c - f.a).dot(f.u)).fold(0.0, f64::min) { f.z_lo } else { f64::NEG_INFINITY }
                };
                Some(Laid {
                    za: f.nosing_at(a) - finish,
                    zb: f.nosing_at(b) - finish,
                    floor_a: seat(a),
                    floor_b: seat(b),
                    part: if along_flight { "stringer" } else { "flight" },
                    stair: name,
                })
            }
            _ => None,
        }
    }
}

/// A member's body from `a` to `b`, `t` wide, its top at `za` and `zb` and `dv` deep (plumb),
/// its underside no lower than `floor_a` / `floor_b` at its ends (a seat cut on the floor).
pub(super) fn sloped_box(a: Vec2, b: Vec2, t: f64, (za, zb): (f64, f64), dv: f64, (floor_a, floor_b): (f64, f64)) -> Mesh {
    let mut m = super::super::wallgen::empty_mesh();
    let len = a.dist(b);
    if !(len > 1e-9 && t > 1e-9 && dv > 1e-9 && za.is_finite() && zb.is_finite()) {
        return m;
    }
    let ba = (za - dv).max(floor_a).min(za - 1e-6);
    let bb = (zb - dv).max(floor_b).min(zb - 1e-6);
    let n = (b - a).perp() * (t / 2.0 / len);
    for (p, z) in [(a - n, ba), (b - n, bb), (b + n, bb), (a + n, ba)] {
        m.vertices.push(Vec3::new(p.x, p.y, z));
    }
    for (p, z) in [(a - n, za), (b - n, zb), (b + n, zb), (a + n, za)] {
        m.vertices.push(Vec3::new(p.x, p.y, z));
    }
    let f = |v: [u32; 4]| cadaddy_doc::MeshFace { v: v.to_vec(), hidden: 0 };
    m.faces.extend([f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])]);
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_walk3d::stairs::{StairRule, StairRun};

    /// A switchback in inches (12 units per foot): two 8-tread runs of 11" side by side, a 44"
    /// landing between, 10' floor to floor; its body as the model build makes it.
    fn switchback() -> Stair {
        switchback_built(None)
    }

    fn switchback_built(open: Option<cadaddy_walk3d::stairs::OpenBuild>) -> Stair {
        let r = StairRule {
            name: "S1".into(),
            level: "1".into(),
            runs: vec![
                StairRun { from: [180.0, 60.0], to: [180.0, 148.0], treads: 8 },
                StairRun { from: [228.0, 148.0], to: [228.0, 60.0], treads: 8 },
            ],
            width: 44.0,
            z_bottom_ft: 0.0,
            z_top_ft: 10.0,
            ramp: false,
            landing_depth: None,
            open,
        };
        let g = r.geometry(Vec2::new(0.0, 0.0), 12.0);
        let mut m = super::super::super::wallgen::empty_mesh();
        for b in &g.blocks {
            super::super::super::wallgen::add_box(&mut m, b.a * 12.0, b.b * 12.0, b.width * 12.0, b.z0 * 12.0, b.z1 * 12.0);
        }
        // An open stair's stringers: sloped bodies, no flat top among them.
        for st in &g.stringers {
            let sb =
                sloped_box(st.a * 12.0, st.b * 12.0, st.width * 12.0, (st.za * 12.0, st.zb * 12.0), st.dv * 12.0, (st.floor * 12.0, st.floor * 12.0));
            let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
            m.vertices.extend(sb.vertices.iter().copied());
            m.faces.extend(sb.faces.iter().map(|f| cadaddy_doc::MeshFace { v: f.v.iter().map(|i| base + i).collect(), hidden: 0 }));
        }
        let n = Numbers::of_rule();
        let all = tops(&m, 0.01);
        let treads: Vec<Top> = all.iter().filter(|t| is_tread(t, &n, 1.0)).copied().collect();
        let landings: Vec<Top> = all.iter().filter(|t| 2.0 * t.hd >= n.landing_min_in).copied().collect();
        let flights = flights_of(&treads, &n, 1.0);
        let top = treads.iter().chain(landings.iter()).map(|t| t.z).fold(f64::NEG_INFINITY, f64::max);
        Stair { name: "S1".into(), flights, landings, top }
    }

    #[test]
    fn a_stairs_body_reads_as_its_flights_and_landing() {
        let s = switchback();
        let h = 120.0 / 18.0;
        assert_eq!((s.flights.len(), s.landings.len()), (2, 1), "{s:?}");
        assert!((s.top - 17.0 * h).abs() < 1e-6, "{}", s.top);
        assert!(s.rises_to(120.0, 12.0, &Numbers::of_rule()) && !s.rises_to(240.0, 12.0, &Numbers::of_rule()));
        // The first flight's nosings: a riser up at its foot, the landing at its head.
        let f = s.flights.iter().find(|f| f.u.y > 0.5).expect("the first flight climbs north");
        assert!((f.nosing_at(Vec2::new(180.0, 60.0)) - h).abs() < 1e-6);
        assert!((f.nosing_at(Vec2::new(180.0, 148.0)) - 60.0).abs() < 1e-6);
        assert!((f.beta - h / 11.0).abs() < 1e-9);
    }

    #[test]
    fn an_open_stringer_stairs_body_reads_as_the_same_flights_and_landing() {
        // Tread and riser boards on stringers (Q6923): the riser boards' edges are no treads,
        // the treads' undersides no tops; the flights and landing read as the solid stair's.
        let open = cadaddy_walk3d::stairs::OpenBuild {
            tread_in: 1.5,
            riser_in: 0.75,
            stringers: 3,
            stringer_depth_in: 11.875,
            stringer_in: 1.75,
            soffit_in: 0.0,
        };
        let (solid, open) = (switchback(), switchback_built(Some(open)));
        assert_eq!((open.flights.len(), open.landings.len()), (2, 1), "{open:?}");
        assert!((open.top - solid.top).abs() < 1e-6, "{} {}", open.top, solid.top);
        for (a, b) in solid.flights.iter().zip(open.flights.iter()) {
            assert_eq!(a.treads.len(), b.treads.len());
            assert!((a.beta - b.beta).abs() < 1e-9 && (a.alpha - b.alpha).abs() < 1e-6, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_stringer_slopes_along_its_flight_and_landing_framing_sits_under_the_landing() {
        let s = switchback();
        let n = Numbers::of_rule();
        // Where the floor above would lay them: top 119.25", 11 7/8" deep.
        let (z1, depth, finish) = (119.25, 11.875, 0.75);
        let st = s.lay(Vec2::new(180.0, 60.0), Vec2::new(180.0, 148.0), 1.75, z1, depth, finish, 12.0, &n).expect("a stringer");
        assert_eq!(st.part, "stringer");
        assert!((st.za - (120.0 / 18.0 - finish)).abs() < 1e-6 && (st.zb - (60.0 - finish)).abs() < 1e-6, "{st:?}");
        let up = s.lay(Vec2::new(228.0, 148.0), Vec2::new(228.0, 60.0), 1.75, z1, depth, finish, 12.0, &n).expect("the second flight's");
        assert!((up.zb - (120.0 - finish)).abs() < 1e-6, "its head flush with the floor's framing: {up:?}");
        let ld = s.lay(Vec2::new(160.0, 170.0), Vec2::new(248.0, 170.0), 1.75, z1, 9.5, finish, 12.0, &n).expect("landing framing");
        assert_eq!(ld.part, "landing");
        assert!((ld.za - 59.25).abs() < 1e-6 && (ld.zb - 59.25).abs() < 1e-6, "{ld:?}");
        // A joist crossing the whole bay, a header past the head of the second flight: floor framing.
        assert!(s.lay(Vec2::new(100.0, 100.0), Vec2::new(300.0, 100.0), 2.5, z1, depth, finish, 12.0, &n).is_none());
        assert!(s.lay(Vec2::new(206.0, 58.0), Vec2::new(250.0, 58.0), 3.5, z1, depth, finish, 12.0, &n).is_none());
    }

    #[test]
    fn the_headroom_is_measured_up_from_the_nosings() {
        let s = switchback();
        let n = Numbers::of_rule();
        let (a, b) = (Vec2::new(180.0, 60.0), Vec2::new(180.0, 148.0));
        // Flat at the floor's joist depth: in the headroom over the first flight's upper treads.
        assert!(!s.clashes(a, b, 1.75, &|_| 107.375, &|_| 119.25, 12.0, &n).is_empty());
        // Under the treads, along the nosings: clear.
        let h = 120.0 / 18.0;
        let top = |t: f64| h + (60.0 - h) * t - 0.75;
        assert!(s.clashes(a, b, 1.75, &|t| top(t) - 13.0, &top, 12.0, &n).is_empty());
    }
}
