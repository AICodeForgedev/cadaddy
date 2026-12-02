//! A truss's body from its profile (Q6917): its chords, end verticals and webs, never one solid
//! box of its envelope (span x overall height x plies) unless it is a flat parallel-chord truss.
//!
//! A mono (single-slope) truss is its heel at the low end, its top chord up the roof plane to its
//! overall height at the high end, its bottom chord at the bearing; a common (and the other
//! peaked types) its heels at both ends and its peak at mid-span. Its top chord never rises above
//! the deck it carries (`cap`, the deck's underside) and nothing of it is under its bearing. The
//! profile each type takes, the chord, web and ply sizes, the heel and the panel length used when
//! the truss's design gives none, are rule data (`tradepractice.json` [`RULE`]); nothing here
//! names a job.

use cadaddy_doc::{Mesh, MeshFace};
use cadaddy_geom::{Vec2, Vec3};
use serde_json::Value;

/// The trade-practice rule a truss's body follows (`tradepractice.json`).
pub(crate) const RULE: &str = "S-TRUSS-PROFILE";

/// Most panels a truss body is cut into (hostile spans).
const MAX_PANELS: usize = 64;

/// The shape a truss's top chord takes over its span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Flat (parallel chords): its envelope is its shape.
    Parallel,
    /// One slope: the heel at one end, the overall height at the other.
    Mono,
    /// Two slopes: the heels at the ends, the overall height at mid-span.
    Peak,
}

impl Shape {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Shape::Parallel => "parallel",
            Shape::Mono => "mono",
            Shape::Peak => "peak",
        }
    }
    fn parse(s: &str) -> Option<Shape> {
        match s.trim().to_ascii_lowercase().as_str() {
            "parallel" | "flat" => Some(Shape::Parallel),
            "mono" => Some(Shape::Mono),
            "peak" => Some(Shape::Peak),
            _ => None,
        }
    }
}

/// The rule's numbers (inches, feet) and the profile each truss type takes.
#[derive(Clone, Debug)]
pub(crate) struct TrussRule {
    /// One ply's thickness (a 2x member's 1 1/2").
    pub ply_in: f64,
    /// A chord's and a web's depth in the truss's plane when its design gives none.
    pub chord_in: f64,
    pub web_in: f64,
    /// A heel's height when its design gives none.
    pub heel_in: f64,
    /// The longest panel between web points.
    pub panel_ft: f64,
    /// The type's words (`mono`, `jack`, `kicker`, `common`) and the shape each takes.
    pub profiles: Vec<(String, Shape)>,
    pub basis: String,
}

pub(crate) fn rule() -> TrussRule {
    let v = super::provenance::rule_data(RULE);
    let num = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0).unwrap_or(d);
    let profiles = v
        .get("profiles")
        .and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, s)| Some((k.to_ascii_uppercase(), Shape::parse(s.as_str()?)?))).take(64).collect())
        .unwrap_or_default();
    TrussRule {
        ply_in: num("ply_in", 1.5),
        chord_in: num("chord_in", 3.5),
        web_in: num("web_in", 3.5),
        heel_in: num("heel_in", 4.0),
        panel_ft: num("panel_ft", 6.0).max(1.0),
        profiles,
        basis: super::provenance::rule(RULE).basis_for(""),
    }
}

impl TrussRule {
    /// The shape the type words make a truss (`MONO`, `MK3 KICKER`, `common`): the first word of
    /// them the rule lists; parallel (its envelope) when none.
    pub(crate) fn shape_of(&self, words: &str) -> Shape {
        let up = words.to_ascii_uppercase();
        let ws: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        ws.iter().find_map(|w| self.profiles.iter().find(|(k, _)| k == w).map(|(_, s)| *s)).unwrap_or(Shape::Parallel)
    }
}

/// A truss's profile, drawing units over its bearing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Profile {
    pub shape: Shape,
    /// The overall height: at the high end (mono), at mid-span (peak), throughout (parallel).
    pub top: f64,
    /// The heel's height at the low end (both ends of a peak).
    pub heel: f64,
    /// A mono truss's high end is its `b` end (else its `a` end).
    pub high_at_b: bool,
    /// Across all its plies.
    pub width: f64,
    pub top_chord: f64,
    pub bottom_chord: f64,
    pub web: f64,
    /// The longest panel between web points.
    pub panel: f64,
}

impl Profile {
    /// The top chord's top at `s` along a span `len` from `a`, over the bearing.
    fn top_at(&self, s: f64, len: f64) -> f64 {
        let f = if len > 1e-12 { (s / len).clamp(0.0, 1.0) } else { 0.0 };
        let rise = (self.top - self.heel).max(0.0);
        match self.shape {
            Shape::Parallel => self.top,
            Shape::Mono => self.heel + rise * if self.high_at_b { f } else { 1.0 - f },
            Shape::Peak => self.heel + rise * (1.0 - (2.0 * f - 1.0).abs()),
        }
    }
}

/// A heel from a design's overall height, its pitch (rise per 12) and span when it gives no heel:
/// the height less the rise over the run to the high point (a mono's span, half a peak's).
pub(crate) fn heel_from_pitch(shape: Shape, top: f64, pitch_in12: f64, span: f64) -> Option<f64> {
    let run = match shape {
        Shape::Mono => span,
        Shape::Peak => span / 2.0,
        Shape::Parallel => return None,
    };
    let h = top - pitch_in12 / 12.0 * run;
    (pitch_in12.is_finite() && pitch_in12 > 0.0 && h.is_finite() && h > 0.0).then_some(h)
}

/// One member: a quad in the truss's plane (`s` along `a`–`b`, `z` up) made solid across it.
fn member(m: &mut Mesh, a: Vec2, u: Vec2, n: Vec2, quad: [(f64, f64); 4]) {
    if !quad.iter().all(|(s, z)| s.is_finite() && z.is_finite()) {
        return;
    }
    let base = u32::try_from(m.vertices.len()).unwrap_or(u32::MAX);
    for side in [-1.0, 1.0] {
        for (s, z) in quad {
            let p = a + u * s + n * side;
            m.vertices.push(Vec3::new(p.x, p.y, z));
        }
    }
    let f = |v: [u32; 4]| MeshFace { v: v.iter().map(|i| base + i).collect(), hidden: 0 };
    m.faces.extend([f([0, 1, 2, 3]), f([7, 6, 5, 4]), f([0, 4, 5, 1]), f([1, 5, 6, 2]), f([2, 6, 7, 3]), f([3, 7, 4, 0])]);
}

/// The truss between its bearing points `a` and `b`, bearing at `z0`, into `m`: its bottom
/// chord, its top chord in pieces between panel points, a vertical at each end tall enough for
/// one, and webs zig-zag between the chords. Its top chord follows its profile and stays under
/// `cap` (the deck's underside, absolute) where given. The members it is made of.
pub(crate) fn add(m: &mut Mesh, a: Vec2, b: Vec2, z0: f64, p: &Profile, cap: Option<&dyn Fn(Vec2) -> f64>) -> usize {
    let len = a.dist(b);
    let vals = [p.top, p.heel, p.width, p.top_chord, p.bottom_chord, p.web, p.panel];
    if !(len > 1e-9 && z0.is_finite() && vals.iter().all(|v| v.is_finite() && *v > 0.0)) {
        return 0;
    }
    let u = (b - a) * (1.0 / len);
    let n = u.perp() * (p.width / 2.0);
    let (bc, tc) = (p.bottom_chord, p.top_chord);
    // The least a truss can be deep: its bottom chord (at a heel the top chord laps down over
    // the bottom chord's end, so a heel may be less than the two chords' depths).
    let least = bc;
    let at = |s: f64| a + u * s;
    let height = |s: f64| {
        let h = p.top_at(s, len);
        let h = match cap {
            Some(c) => {
                let z = c(at(s));
                if z.is_finite() { h.min(z - z0) } else { h }
            }
            None => h,
        };
        h.max(least)
    };
    // Panel points: a peak's at its mid-span too.
    let mut panels = ((len / p.panel).ceil() as usize).clamp(1, MAX_PANELS);
    if p.shape == Shape::Peak && panels % 2 == 1 {
        panels = (panels + 1).min(MAX_PANELS);
    }
    let stations: Vec<f64> = (0..=panels).map(|k| len * k as f64 / panels as f64).collect();
    let tops: Vec<f64> = stations.iter().map(|s| height(*s)).collect();
    let mut count = 0usize;
    // Bottom chord at the bearing.
    member(m, a, u, n, [(0.0, z0), (len, z0), (len, z0 + bc), (0.0, z0 + bc)]);
    count += 1;
    // Top chord: each piece between panel points as deep as the chord (plumb, by its slope).
    let plumb = |s0: f64, h0: f64, s1: f64, h1: f64| {
        let k = if (s1 - s0).abs() > 1e-12 { (h1 - h0) / (s1 - s0) } else { 0.0 };
        tc * (1.0 + k * k).sqrt()
    };
    let mut under: Vec<f64> = vec![0.0; stations.len()];
    for k in 0..panels {
        let (Some(&s0), Some(&s1), Some(&h0), Some(&h1)) = (stations.get(k), stations.get(k + 1), tops.get(k), tops.get(k + 1)) else { break };
        let d = plumb(s0, h0, s1, h1);
        member(m, a, u, n, [(s0, z0 + (h0 - d).max(0.0)), (s1, z0 + (h1 - d).max(0.0)), (s1, z0 + h1), (s0, z0 + h0)]);
        count += 1;
        // The chord's underside at each station: the deeper of the two pieces meeting there.
        if let Some(x) = under.get_mut(k) {
            *x = x.max(d);
        }
        if let Some(x) = under.get_mut(k + 1) {
            *x = x.max(d);
        }
    }
    let low = |k: usize| z0 + (tops.get(k).copied().unwrap_or(least) - under.get(k).copied().unwrap_or(tc)).max(0.0);
    // End verticals where there is height between the chords (a heel, a mono's high end).
    let w = p.web.min(len / 4.0);
    let last = stations.len().saturating_sub(1);
    for (k, s0, s1) in [(0usize, 0.0, w), (last, len - w, len)] {
        let top = low(k);
        if top - (z0 + bc) > 0.25 * bc {
            member(m, a, u, n, [(s0, z0 + bc), (s1, z0 + bc), (s1, top), (s0, top)]);
            count += 1;
        }
    }
    // Webs zig-zag from the bottom chord to the top chord's underside, inside the end verticals.
    let half = p.web / 2.0;
    for k in 0..panels {
        let (Some(&s0), Some(&s1)) = (stations.get(k), stations.get(k + 1)) else { break };
        let (s0, s1) = (s0.max(w + half), s1.min(len - w - half));
        if s1 - s0 <= p.web {
            continue;
        }
        let (k0, k1) = (k, k + 1);
        // The top end at the panel point: its chord's underside there, interpolated when inset.
        let under_at = |s: f64| {
            let (sa, sb) = (stations.get(k0).copied().unwrap_or(0.0), stations.get(k1).copied().unwrap_or(len));
            let t = if sb - sa > 1e-12 { ((s - sa) / (sb - sa)).clamp(0.0, 1.0) } else { 0.0 };
            low(k0) + (low(k1) - low(k0)) * t
        };
        let (p0, p1) = if k % 2 == 0 { ((s0, z0 + bc), (s1, under_at(s1))) } else { ((s0, under_at(s0)), (s1, z0 + bc)) };
        let (ds, dz) = (p1.0 - p0.0, p1.1 - p0.1);
        let l = (ds * ds + dz * dz).sqrt();
        if !(l > p.web && p1.1.max(p0.1) - (z0 + bc) > p.web) {
            continue;
        }
        // Its width square to its line, kept between the chords at its ends.
        let (ns, nz) = (-dz / l * half, ds / l * half);
        let q = [(p0.0 - ns, p0.1 - nz), (p1.0 - ns, p1.1 - nz), (p1.0 + ns, p1.1 + nz), (p0.0 + ns, p0.1 + nz)];
        let q = q.map(|(s, z)| {
            let s = s.clamp(0.0, len);
            (s, z.clamp(z0 + bc, under_at(s).max(z0 + bc)))
        });
        member(m, a, u, n, q);
        count += 1;
    }
    count
}

/// The highest point of `m` over its plan point less `cap` there, and its lowest less `z0`: how
/// far a body rises above its deck's underside (positive: through it) and sinks under its bearing
/// (negative: under it). For the tests.
#[cfg(test)]
pub(crate) fn excess(m: &Mesh, z0: f64, cap: &dyn Fn(Vec2) -> f64) -> (f64, f64) {
    let mut over = f64::NEG_INFINITY;
    let mut under = f64::INFINITY;
    for v in &m.vertices {
        let c = cap(Vec2::new(v.x, v.y));
        if c.is_finite() {
            over = over.max(v.z - c);
        }
        under = under.min(v.z - z0);
    }
    (over, under)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prof(shape: Shape, top: f64, heel: f64) -> Profile {
        Profile { shape, top, heel, high_at_b: true, width: 1.5, top_chord: 3.5, bottom_chord: 3.5, web: 3.5, panel: 72.0 }
    }

    /// A mono truss 30" long (1 unit an inch), heel 6", 33" at its high end: chords, verticals and a
    /// web, under the plane from heel to high end, never a box; its high end at `b`.
    #[test]
    fn a_mono_truss_is_its_chords_and_webs_under_its_slope() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(30.0, 0.0));
        let p = prof(Shape::Mono, 33.0, 6.0);
        let mut m = super::super::wallgen::empty_mesh();
        let n = add(&mut m, a, b, 100.0, &p, None);
        assert!(n >= 4, "bottom, top, two verticals: {n}");
        assert_eq!(m.vertices.len(), 8 * n);
        let plane = |q: Vec2| 100.0 + 6.0 + 27.0 * q.x / 30.0;
        let (over, under) = excess(&m, 100.0, &plane);
        assert!(over <= 1e-6 && under >= -1e-6, "{over} {under}");
        // Near the low end nothing is above the heel's height; the high end reaches its top.
        let near_low = m.vertices.iter().filter(|v| v.x < 1.0).map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!(near_low <= 107.0, "{near_low}");
        let high = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((high - 133.0).abs() < 1e-6, "{high}");
        // The same truss high at `a`: mirrored.
        let mut m2 = super::super::wallgen::empty_mesh();
        add(&mut m2, a, b, 100.0, &Profile { high_at_b: false, ..p }, None);
        let near_a = m2.vertices.iter().filter(|v| v.x < 1.0).map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((near_a - 133.0).abs() < 1e-6, "{near_a}");
    }

    /// A peaked truss 20' long: its heels at the ends, its top at mid-span; under a flat deck at 30"
    /// it stops under the deck.
    #[test]
    fn a_peaked_truss_rises_to_mid_span_and_stays_under_its_deck() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0));
        let p = prof(Shape::Peak, 48.0, 8.0);
        let mut m = super::super::wallgen::empty_mesh();
        add(&mut m, a, b, 0.0, &p, None);
        let mid = m.vertices.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((mid - 48.0).abs() < 1e-6, "{mid}");
        let at_end = m.vertices.iter().filter(|v| v.x < 1.0 || v.x > 239.0).map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!(at_end <= 8.0 + 1e-6, "{at_end}");
        let deck = |_: Vec2| 30.0;
        let mut m = super::super::wallgen::empty_mesh();
        add(&mut m, a, b, 0.0, &p, Some(&deck));
        let (over, under) = excess(&m, 0.0, &deck);
        assert!(over <= 1e-6 && under >= -1e-6, "{over} {under}");
    }

    #[test]
    fn a_heel_follows_from_a_pitch_and_bad_values_build_nothing() {
        assert_eq!(heel_from_pitch(Shape::Mono, 40.0, 12.0, 36.0), Some(4.0));
        assert_eq!(heel_from_pitch(Shape::Peak, 40.0, 4.0, 60.0), Some(30.0));
        assert_eq!(heel_from_pitch(Shape::Parallel, 40.0, 4.0, 60.0), None);
        assert_eq!(heel_from_pitch(Shape::Mono, 10.0, 12.0, 36.0), None);
        let mut m = super::super::wallgen::empty_mesh();
        assert_eq!(add(&mut m, Vec2::ZERO, Vec2::ZERO, 0.0, &prof(Shape::Mono, 30.0, 4.0), None), 0);
        assert_eq!(add(&mut m, Vec2::ZERO, Vec2::new(10.0, 0.0), f64::NAN, &prof(Shape::Mono, 30.0, 4.0), None), 0);
        assert_eq!(add(&mut m, Vec2::ZERO, Vec2::new(10.0, 0.0), 0.0, &prof(Shape::Mono, f64::INFINITY, 4.0), None), 0);
        assert!(m.vertices.is_empty());
        // A huge span is cut into at most the most panels.
        let n = add(&mut m, Vec2::ZERO, Vec2::new(1e7, 0.0), 0.0, &prof(Shape::Peak, 30.0, 4.0), None);
        assert!(n <= 2 * MAX_PANELS + 4, "{n}");
    }

    #[test]
    fn the_rule_gives_each_type_its_shape() {
        let r = rule();
        assert_eq!(r.shape_of("MONO"), Shape::Mono);
        assert_eq!(r.shape_of("MK3 kicker"), Shape::Mono);
        assert_eq!(r.shape_of("jack"), Shape::Mono);
        assert_eq!(r.shape_of("COMMON"), Shape::Peak);
        assert_eq!(r.shape_of("flat"), Shape::Parallel);
        assert_eq!(r.shape_of("GIRDER"), Shape::Parallel);
        assert_eq!(r.shape_of(""), Shape::Parallel);
        assert!(r.ply_in > 0.0 && r.heel_in > 0.0 && r.panel_ft >= 1.0 && !r.basis.is_empty());
    }
}
