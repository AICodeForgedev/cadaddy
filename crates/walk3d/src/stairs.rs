//! Stairs and ramps between levels: the geometry of a flight of steps, its landings, a ramp,
//! their handrails, and the sloped surfaces Walk mode climbs.
//!
//! A stair rises from one floor to the next in equal risers: a run of `n` treads has `n + 1`
//! risers (the last one lands on the landing or the floor above), so a stair of runs
//! `n₁ … nₖ` divides its rise into `Σ (nᵢ + 1)` risers. Code limits checked against are those of
//! the International Code Council's *International Building Code* (2021) §1011.5.2 (risers 4″ to
//! 7″, treads at least 11″), *International Residential Code* (2021) §R311.7.5 (risers at most
//! 7¾″, treads at least 10″), IBC §1012.2 (ramps at most 1:12) and §1014.2 (handrails 34″ to
//! 38″ above the nosings); guards stand 42″ above a landing's open sides (§1015.3). The walker climbs a flight as the slope through its nosings, the
//! "step offset" a character controller takes stairs with (after Fauerby, "Improved Collision
//! detection and Response", 2003).

use cadaddy_doc::geom::Vec2;
use serde::{Deserialize, Serialize};

/// Handrail height above the nosings (or a ramp's surface), feet: 36″, inside 34″–38″.
pub const HANDRAIL_FT: f64 = 3.0;
/// Guard height above a landing, feet: 42″ (IBC 1015.3).
pub const GUARD_FT: f64 = 3.5;
/// Code limits, inches: commercial (IBC 1011.5.2, the default) and residential (IRC R311.7.5).
pub const RISER_MIN_IN: f64 = 4.0;
pub const RISER_MAX_IN: f64 = 7.75;
pub const RISER_MAX_COMMERCIAL_IN: f64 = 7.0;
pub const TREAD_MIN_IN: f64 = 10.0;
pub const TREAD_MIN_COMMERCIAL_IN: f64 = 11.0;
/// Risers this shallow are lawful but no stair is drawn so (a tread count misread, a ladder
/// drawn as a stair): built with a warning to check it.
pub const RISER_SHALLOW_IN: f64 = 5.0;
/// Steepest ramp: 1 in 12.
pub const RAMP_MAX_SLOPE: f64 = 1.0 / 12.0;

/// One straight run of a stair (or a ramp): its centreline on the sheet from the bottom step to
/// the top, and its treads (none for a ramp).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StairRun {
    pub from: [f64; 2],
    pub to: [f64; 2],
    #[serde(default)]
    pub treads: u32,
}

/// A stair as Walk mode and the model build need it: its runs on the sheet and the heights it
/// climbs between (feet).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StairRule {
    pub name: String,
    /// The level it starts on (its plan places it).
    pub level: String,
    pub runs: Vec<StairRun>,
    /// Width, drawing units.
    pub width: f64,
    pub z_bottom_ft: f64,
    pub z_top_ft: f64,
    #[serde(default)]
    pub ramp: bool,
    /// A turning landing's depth (drawing units), as drawn (its CLEAR dimension or its outline);
    /// none = as deep as the stair is wide (IBC 1011.6). A landing between runs in line is as
    /// long as the gap between them either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing_depth: Option<f64>,
    /// An open stringer stair's pieces; none = a solid stair (each step a block to the floor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenBuild>,
}

/// An open stringer stair's pieces, inches: treads and risers as boards on stringers, the
/// underside open (or boarded).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenBuild {
    /// The tread board's thickness (a landing's deck is one too).
    pub tread_in: f64,
    /// The riser board's thickness; 0 = open risers.
    pub riser_in: f64,
    /// Stringers under each flight (the outer two at its sides, the rest evenly between); 0 =
    /// none of its own (the floor's framing lays them).
    pub stringers: u32,
    /// A stringer's depth square to its slope, and its thickness.
    pub stringer_depth_in: f64,
    pub stringer_in: f64,
    /// The board under the stringers; 0 = open under the flights.
    pub soffit_in: f64,
}

/// Most stringers one flight has (hostile input).
pub const MAX_STRINGERS: u32 = 24;

/// A sloped member, feet: on `a`–`b`, `width` wide, its top at `za` at `a` and `zb` at `b`, `dv`
/// deep plumb, its underside cut level where it would go below `floor` (a stringer's seat).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Member {
    pub a: Vec2,
    pub b: Vec2,
    pub width: f64,
    pub za: f64,
    pub zb: f64,
    pub dv: f64,
    pub floor: f64,
}

/// A walkable surface, feet: the rectangle `half_width` either side of `a`–`b`, at height `za`
/// at `a` rising evenly to `zb` at `b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slope {
    pub a: Vec2,
    pub b: Vec2,
    pub half_width: f64,
    pub za: f64,
    pub zb: f64,
}

impl Slope {
    /// The surface's height at `p`, if `p` is over it.
    pub fn height_at(&self, p: Vec2) -> Option<f64> {
        let d = self.b - self.a;
        let len2 = d.dot(d);
        if len2.is_nan() || len2 <= 1e-12 {
            return None;
        }
        let t = (p - self.a).dot(d) / len2;
        let off = (p - self.a).cross(d).abs() / len2.sqrt();
        ((-1e-6..=1.0 + 1e-6).contains(&t) && off <= self.half_width).then(|| self.za + (self.zb - self.za) * t.clamp(0.0, 1.0))
    }
}

/// A solid block, feet: on the centreline `a`–`b`, `width` wide, from `z0` up to `z1` (a step
/// or a landing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub a: Vec2,
    pub b: Vec2,
    pub width: f64,
    pub z0: f64,
    pub z1: f64,
}

/// A ramp's solid, feet: on `a`–`b`, `width` wide, its top from `za` at `a` to `zb` at `b`, its
/// bottom at `z0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wedge {
    pub a: Vec2,
    pub b: Vec2,
    pub width: f64,
    pub z0: f64,
    pub za: f64,
    pub zb: f64,
}

/// A guard along a landing's open side, feet: on `a`–`b`, from the landing at `z0` up to `z1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guard {
    pub a: Vec2,
    pub b: Vec2,
    pub z0: f64,
    pub z1: f64,
}

/// What a stair is made of, feet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StairGeometry {
    pub blocks: Vec<Block>,
    pub wedges: Vec<Wedge>,
    /// Handrails: (start, end) as (x, y, z).
    pub rails: Vec<([f64; 3], [f64; 3])>,
    /// Guards on the landings' open sides.
    pub guards: Vec<Guard>,
    /// An open stringer stair's stringers and the boards under them.
    pub stringers: Vec<Member>,
    pub soffits: Vec<Member>,
    pub slopes: Vec<Slope>,
    /// Risers and their height (feet); 0 for a ramp.
    pub risers: u32,
    pub riser_ft: f64,
}

/// Most steps one stair makes (hostile input).
const MAX_STEPS: u32 = 1_000;

impl StairRule {
    /// The total risers (Σ treads + 1 per run).
    pub fn risers(&self) -> u32 {
        if self.ramp {
            return 0;
        }
        self.runs.iter().map(|r| r.treads.min(MAX_STEPS).saturating_add(1)).fold(0u32, u32::saturating_add)
    }

    /// The stair in world feet: the sheet point `base` is the building origin, `upf` drawing
    /// units per foot.
    pub fn geometry(&self, base: Vec2, upf: f64) -> StairGeometry {
        let mut g = StairGeometry::default();
        let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
        let w = (self.width / upf).abs();
        let (zb, zt) = (self.z_bottom_ft, self.z_top_ft);
        if !(w > 1e-6 && w.is_finite() && zb.is_finite() && zt.is_finite()) || self.runs.is_empty() {
            return g;
        }
        let world = |p: [f64; 2]| Vec2 { x: (p[0] - base.x) / upf, y: (p[1] - base.y) / upf };
        let rise = zt - zb;
        let risers = self.risers();
        let h = if risers > 0 { rise / f64::from(risers) } else { 0.0 };
        g.risers = risers;
        g.riser_ft = h;
        // Ramps: the rise shared along their runs' lengths.
        let total_len: f64 = self.runs.iter().map(|r| world(r.from).dist(world(r.to))).sum();
        let mut z = zb;
        let n = self.runs.len().min(100);
        for (i, r) in self.runs.iter().take(n).enumerate() {
            let (a, b) = (world(r.from), world(r.to));
            let len = a.dist(b);
            if len.is_nan() || len <= 1e-6 {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            let side = Vec2 { x: -u.y, y: u.x };
            let z_end = if self.ramp { z + rise * len / total_len.max(1e-9) } else { z + h * f64::from(r.treads.min(MAX_STEPS) + 1) };
            let treads = r.treads.min(MAX_STEPS);
            let t = len / f64::from(treads.max(1));
            if self.ramp {
                g.wedges.push(Wedge { a, b, width: w, z0: zb, za: z, zb: z_end });
            } else if let Some(o) = self.open.filter(|_| h > 1e-6) {
                open_flight(&mut g, &o, (a, b, u, side), (w, t, h), (z, z_end), treads);
            } else {
                for k in 0..treads {
                    let (s0, s1) = (f64::from(k) * t, f64::from(k + 1) * t);
                    g.blocks.push(Block { a: a + u * s0, b: a + u * s1, width: w, z0: zb, z1: z + h * f64::from(k + 1) });
                }
            }
            // The walking surface: through the nosings (or along the ramp).
            let first = if self.ramp { z } else { z + h };
            g.slopes.push(Slope { a, b, half_width: w / 2.0, za: z, zb: z_end });
            for sgn in [-1.0, 1.0] {
                let off = side * (sgn * (w / 2.0 - 0.15).max(0.0));
                let (p, q) = (a + off, b + off);
                g.rails.push(([p.x, p.y, first + HANDRAIL_FT], [q.x, q.y, z_end + HANDRAIL_FT]));
            }
            // A landing to the next run: across both ends, as deep as drawn (else as the stair is
            // wide), or up to the next run when it carries straight on.
            if let Some(next) = self.runs.get(i + 1).filter(|_| i + 1 < n) {
                let (na, nb) = (world(next.from), world(next.to));
                let rel = |p: Vec2| ((p - b).dot(u), (p - b).dot(side));
                let ends = [b + side * (w / 2.0), b - side * (w / 2.0)];
                let nlen = na.dist(nb).max(1e-9);
                let nside = Vec2 { x: -(nb - na).y, y: (nb - na).x } * (1.0 / nlen);
                let starts = [na + nside * (w / 2.0), na - nside * (w / 2.0)];
                let pts: Vec<(f64, f64)> = ends.iter().chain(starts.iter()).map(|p| rel(*p)).collect();
                let (lo, hi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), (_, s)| (l.min(*s), h.max(*s)));
                let ahead = (nb - na).dot(u) / nlen;
                let gap = rel(na).0;
                let drawn = self.landing_depth.map(|d| d / upf).filter(|d| d.is_finite() && *d > 0.05 && *d < 100.0);
                let depth = if ahead > 0.99 && gap > 0.05 { gap } else { drawn.unwrap_or(w) };
                let mid = (lo + hi) / 2.0;
                let (la, lb) = (b + side * mid, b + side * mid + u * depth);
                // An open stair's landing is its deck (its framing is the floor framing's); a
                // solid one a block to the floor.
                let bottom = match self.open.filter(|_| h > 1e-6) {
                    Some(o) => z_end - deck(&o, h),
                    None => zb,
                };
                g.blocks.push(Block { a: la, b: lb, width: hi - lo, z0: bottom, z1: z_end });
                g.slopes.push(Slope { a: la, b: lb, half_width: (hi - lo) / 2.0, za: z_end, zb: z_end });
                // Guards on its open sides: every edge but the one this run arrives at and the
                // one the next run leaves from (a switchback leaves from the same edge, so its
                // outer edge and both ends are guarded).
                let (na_along, na_across) = rel(na);
                let leaves = [na_along.abs(), (na_along - depth).abs(), (na_across - lo).abs(), (na_across - hi).abs()]
                    .iter()
                    .enumerate()
                    .fold((0, f64::INFINITY), |m, (k, d)| if *d < m.1 { (k, *d) } else { m })
                    .0;
                let corner = |along: f64, across: f64| b + u * along + side * across;
                let edges = [
                    (corner(0.0, lo), corner(0.0, hi)),
                    (corner(depth, lo), corner(depth, hi)),
                    (corner(0.0, lo), corner(depth, lo)),
                    (corner(0.0, hi), corner(depth, hi)),
                ];
                for (k, (ga, gb)) in edges.iter().enumerate().skip(1) {
                    if k != leaves && ga.dist(*gb) > 1e-6 {
                        g.guards.push(Guard { a: *ga, b: *gb, z0: z_end, z1: z_end + GUARD_FT });
                    }
                }
            }
            z = z_end;
        }
        g
    }
}

/// A tread board's thickness, feet: as given, under the riser.
fn deck(o: &OpenBuild, h: f64) -> f64 {
    let t = o.tread_in / 12.0;
    let t = if t.is_finite() && t > 1e-3 { t } else { 1.5 / 12.0 };
    t.min(0.9 * h)
}

/// One flight of an open stringer stair, feet: its treads (boards at their thickness), risers
/// (boards under each nosing and the landing's or floor's at its head), stringers (along the
/// line under the treads' backs, seat-cut on the floor at the foot) and the board under them.
/// `a`–`b` up the flight, `u` its way and `side` across; `w` wide, treads `t` deep a riser `h`
/// apart, from the surface at `z` to `z_end`.
fn open_flight(
    g: &mut StairGeometry,
    o: &OpenBuild,
    (a, b, u, side): (Vec2, Vec2, Vec2, Vec2),
    (w, t, h): (f64, f64, f64),
    (z, z_end): (f64, f64),
    treads: u32,
) {
    let tt = deck(o, h);
    let rt = (o.riser_in / 12.0).clamp(0.0, 0.5 * t);
    for k in 0..treads {
        let (s0, s1) = (f64::from(k) * t, f64::from(k + 1) * t);
        let top = z + h * f64::from(k + 1);
        g.blocks.push(Block { a: a + u * s0, b: a + u * s1, width: w, z0: top - tt, z1: top });
        if rt > 1e-6 && top - tt > z + h * f64::from(k) + 1e-6 {
            g.blocks.push(Block { a: a + u * s0, b: a + u * (s0 + rt), width: w, z0: z + h * f64::from(k), z1: top - tt });
        }
    }
    // The riser under the landing's (or the floor's) nosing.
    let last = z + h * f64::from(treads);
    if rt > 1e-6 && z_end - tt > last + 1e-6 {
        g.blocks.push(Block { a: b, b: b + u * rt, width: w, z0: last, z1: z_end - tt });
    }
    // The stringers: their tops on the line through the treads' back undersides, from the first
    // tread's back to the head; depth square to the slope.
    let slope = h / t.max(1e-9);
    let dv = (o.stringer_depth_in / 12.0).max(1e-3) * (1.0 + slope * slope).sqrt();
    let line = |s: f64| z - tt + slope * s;
    let len = a.dist(b);
    let st = (o.stringer_in / 12.0).clamp(1e-3, w / 2.0);
    let n = if o.stringers == 0 { 0 } else { o.stringers.clamp(2, MAX_STRINGERS) };
    if treads >= 2 && len > t + 1e-6 {
        for j in 0..n {
            let c = -w / 2.0 + st / 2.0 + f64::from(j) * (w - st) / f64::from(n - 1);
            let (p, q) = (a + u * t + side * c, b + side * c);
            g.stringers.push(Member { a: p, b: q, width: st, za: line(t), zb: line(len), dv, floor: z });
        }
        // The board under them, from where it clears the floor to the head.
        let sf = o.soffit_in / 12.0;
        if sf > 1e-6 && sf.is_finite() {
            let s0 = ((dv + tt + sf) / slope).max(t);
            if s0 < len - 1e-6 {
                g.soffits.push(Member { a: a + u * s0, b, width: w, za: line(s0) - dv, zb: line(len) - dv, dv: sf, floor: z });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(runs: Vec<StairRun>, ramp: bool) -> StairRule {
        StairRule {
            name: "S1".into(),
            level: "L1".into(),
            runs,
            width: 48.0,
            z_bottom_ft: 0.0,
            z_top_ft: 10.0,
            ramp,
            landing_depth: None,
            open: None,
        }
    }

    #[test]
    fn a_straight_flight_divides_the_rise() {
        // 16 treads of 11" over 14'-8": 17 risers of 7.06".
        let r = rule(vec![StairRun { from: [0.0, 0.0], to: [176.0, 0.0], treads: 16 }], false);
        let g = r.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!(g.risers, 17);
        assert!((g.riser_ft * 12.0 - 120.0 / 17.0).abs() < 1e-9);
        assert_eq!(g.blocks.len(), 16);
        let top = g.blocks.last().map_or(0.0, |b| b.z1);
        assert!((top - 16.0 * 10.0 / 17.0).abs() < 1e-9);
        let s = g.slopes[0];
        assert_eq!(s.height_at(Vec2 { x: 0.0, y: 0.0 }), Some(0.0));
        assert!((s.height_at(Vec2 { x: 14.0 + 2.0 / 3.0, y: 1.0 }).unwrap_or(0.0) - 10.0).abs() < 1e-9);
        assert_eq!(s.height_at(Vec2 { x: 5.0, y: 3.0 }), None);
        assert_eq!(g.rails.len(), 2);
        assert!((g.rails[0].0[2] - (10.0 / 17.0 + 3.0)).abs() < 1e-9);
    }

    #[test]
    fn a_switchback_lands_halfway() {
        // Two runs of 8 treads side by side, turning on a landing.
        let r =
            rule(vec![StairRun { from: [0.0, 0.0], to: [88.0, 0.0], treads: 8 }, StairRun { from: [88.0, 48.0], to: [0.0, 48.0], treads: 8 }], false);
        let g = r.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!(g.risers, 18);
        let landing = g.blocks.iter().find(|b| (b.width - 8.0).abs() < 1e-9).copied().unwrap_or(Block {
            a: Vec2 { x: 0.0, y: 0.0 },
            b: Vec2 { x: 0.0, y: 0.0 },
            width: 0.0,
            z0: 0.0,
            z1: 0.0,
        });
        assert!((landing.z1 - 5.0).abs() < 1e-9, "{landing:?}");
        assert!((landing.a.x - 88.0 / 12.0).abs() < 1e-9 && (landing.b.x - 88.0 / 12.0 - 4.0).abs() < 1e-9, "{landing:?}");
        assert!((g.slopes[2].zb - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_switchback_landing_is_guarded() {
        let r =
            rule(vec![StairRun { from: [0.0, 0.0], to: [88.0, 0.0], treads: 8 }, StairRun { from: [88.0, 48.0], to: [0.0, 48.0], treads: 8 }], false);
        let g = r.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        // Guards 42" over the landing on its outer edge and both ends, none where the runs meet it.
        assert_eq!(g.guards.len(), 3, "{:?}", g.guards);
        assert!(g.guards.iter().all(|q| (q.z0 - 5.0).abs() < 1e-9 && (q.z1 - 8.5).abs() < 1e-9));
        let outer = g.guards.iter().find(|q| (q.a.x - 88.0 / 12.0 - 4.0).abs() < 1e-9 && (q.b.x - 88.0 / 12.0 - 4.0).abs() < 1e-9);
        assert!(outer.is_some_and(|q| (q.a.y - q.b.y).abs() > 7.9), "{:?}", g.guards);
        assert!(!g.guards.iter().any(|q| (q.a.x - 88.0 / 12.0).abs() < 1e-9 && (q.b.x - 88.0 / 12.0).abs() < 1e-9));
    }

    #[test]
    fn a_straight_landing_is_guarded_on_its_sides() {
        // Two runs in line with a 4' landing between: guards on both sides, none across it.
        let r = rule(
            vec![StairRun { from: [0.0, 0.0], to: [88.0, 0.0], treads: 8 }, StairRun { from: [136.0, 0.0], to: [224.0, 0.0], treads: 8 }],
            false,
        );
        let g = r.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!(g.guards.len(), 2, "{:?}", g.guards);
        assert!(g.guards.iter().all(|q| (q.a.y - q.b.y).abs() < 1e-9 && ((q.a.x - q.b.x).abs() - 4.0).abs() < 1e-9));
    }

    /// A U stair in inches: two 48" flights of 9 treads of 11" side by side, 10' floor to floor.
    fn u_stair(landing_in: Option<f64>, open: Option<OpenBuild>) -> StairRule {
        StairRule {
            landing_depth: landing_in,
            open,
            ..rule(
                vec![StairRun { from: [0.0, 24.0], to: [99.0, 24.0], treads: 9 }, StairRun { from: [99.0, 76.0], to: [0.0, 76.0], treads: 9 }],
                false,
            )
        }
    }

    const OPEN: OpenBuild = OpenBuild { tread_in: 1.5, riser_in: 0.75, stringers: 3, stringer_depth_in: 11.875, stringer_in: 1.75, soffit_in: 0.0 };

    #[test]
    fn a_turning_landing_is_as_deep_as_drawn() {
        // Drawn 74" clear: the landing runs 74" past the flights' heads, not the stair's 48".
        let landing = |g: &StairGeometry| g.blocks.iter().copied().find(|b| b.width > 8.0).map(|b| (b.b - b.a).len() * 12.0);
        let drawn = u_stair(Some(74.0), None).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert!(landing(&drawn).is_some_and(|d| (d - 74.0).abs() < 1e-6), "{:?}", landing(&drawn));
        let undrawn = u_stair(None, None).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert!(landing(&undrawn).is_some_and(|d| (d - 48.0).abs() < 1e-6), "{:?}", landing(&undrawn));
        // Its guards follow it: the outer edge 74" out.
        assert!(drawn.guards.iter().any(|q| (q.a.x * 12.0 - 173.0).abs() < 1e-6 && (q.b.x * 12.0 - 173.0).abs() < 1e-6), "{:?}", drawn.guards);
    }

    #[test]
    fn an_open_stringer_stair_is_boards_on_stringers_open_underneath() {
        let g = u_stair(Some(74.0), Some(OPEN)).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        let h = 10.0 / 20.0;
        // Treads: 18 boards 1½" thick at the step heights, none down to the floor.
        let treads: Vec<&Block> = g.blocks.iter().filter(|b| ((b.b - b.a).len() * 12.0 - 11.0).abs() < 1e-6).collect();
        assert_eq!(treads.len(), 18, "{:?}", g.blocks);
        assert!(treads.iter().all(|b| ((b.z1 - b.z0) * 12.0 - 1.5).abs() < 1e-6), "{treads:?}");
        assert!(g.blocks.iter().all(|b| b.z0 > 1e-9 || b.z1 <= h + 1e-9), "nothing but the first riser stands on the floor: {:?}", g.blocks);
        // Risers: a board under each nosing and under the landing's and the floor's, ¾" thick.
        let risers: Vec<&Block> = g.blocks.iter().filter(|b| ((b.b - b.a).len() * 12.0 - 0.75).abs() < 1e-6).collect();
        assert_eq!(risers.len(), 20, "{risers:?}");
        // The landing: a deck 1½" thick, 74" deep.
        let deck = g.blocks.iter().find(|b| b.width > 8.0).copied();
        assert!(deck.is_some_and(|d| ((d.z1 - d.z0) * 12.0 - 1.5).abs() < 1e-6 && ((d.b - d.a).len() * 12.0 - 74.0).abs() < 1e-6), "{deck:?}");
        // Three stringers a flight, the outer two at its sides, sloped at the rise over the run.
        assert_eq!(g.stringers.len(), 6, "{:?}", g.stringers);
        let first: Vec<&Member> = g.stringers.iter().filter(|m| m.floor.abs() < 1e-9).collect();
        assert_eq!(first.len(), 3);
        let ys: Vec<f64> = first.iter().map(|m| m.a.y * 12.0).collect();
        assert!(
            ys.iter().any(|y| (y - 0.875).abs() < 1e-6) && ys.iter().any(|y| (y - 47.125).abs() < 1e-6) && ys.iter().any(|y| (y - 24.0).abs() < 1e-6),
            "{ys:?}"
        );
        let m = first[0];
        let slope = (m.zb - m.za) / m.a.dist(m.b);
        assert!((slope - h / (11.0 / 12.0)).abs() < 1e-9, "{slope}");
        // Under the treads, never through them: the top under each tread's back underside.
        assert!((m.za * 12.0 - (6.0 - 1.5)).abs() < 1e-6, "{m:?}");
        assert!(g.soffits.is_empty());
        // Boarded under: one board a flight, clear of the floor.
        let boarded = u_stair(Some(74.0), Some(OpenBuild { soffit_in: 0.625, ..OPEN })).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!(boarded.soffits.len(), 2);
        assert!(boarded.soffits.iter().all(|s| s.za - s.dv >= s.floor - 1e-9), "{:?}", boarded.soffits);
        // Stringers the floor's framing lays: none of its own, the rest as before.
        let framed = u_stair(Some(74.0), Some(OpenBuild { stringers: 0, ..OPEN })).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert!(framed.stringers.is_empty() && framed.blocks == g.blocks);
        // The walking surface and the rails are the solid stair's.
        let solid = u_stair(Some(74.0), None).geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!((g.slopes.clone(), g.rails.clone(), g.guards.clone()), (solid.slopes, solid.rails, solid.guards));
    }

    #[test]
    fn a_ramp_is_one_slope() {
        let r = StairRule { z_top_ft: 2.0, ..rule(vec![StairRun { from: [0.0, 0.0], to: [288.0, 0.0], treads: 0 }], true) };
        let g = r.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0);
        assert_eq!((g.risers, g.blocks.len(), g.wedges.len()), (0, 0, 1));
        assert_eq!(g.slopes[0].height_at(Vec2 { x: 12.0, y: 0.0 }), Some(1.0));
    }

    #[test]
    fn a_single_flight_or_ramp_has_no_guards() {
        let flight = rule(vec![StairRun { from: [0.0, 0.0], to: [176.0, 0.0], treads: 16 }], false);
        let ramp = rule(vec![StairRun { from: [0.0, 0.0], to: [288.0, 0.0], treads: 0 }], true);
        assert!(flight.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0).guards.is_empty());
        assert!(ramp.geometry(Vec2 { x: 0.0, y: 0.0 }, 12.0).guards.is_empty());
    }
}
