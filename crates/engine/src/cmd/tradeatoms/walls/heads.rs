//! Where a wall's framing stops (Q6768): directly under the floor or roof framing over it, as
//! platform framing builds it, not at the head its finish is drawn to.
//!
//! - Members over the wall (joists bearing on it or crossing it, the rim over it, a beam, the
//!   trusses at their bearing): its top plate's top is the lowest member's bottom.
//! - No member over it, joists running along it beside it (an exterior long wall, a corridor
//!   wall): the plate's top is the underside of the floor sheathing (the joists' top; flat
//!   blocking or clips tie it to the first joist).
//! - A wall drawn short of that structure goes up to it where it carries the members (one lands
//!   on it) or its type runs to the structure (deck or full height); a wall stopped at a ceiling
//!   keeps its head. A wall drawn into the framing is cut down under it.
//!
//! The members are those the floors' and roof's layout makes ([`super::super::framing_members`]),
//! so the walls and the framing they meet are laid out from the same documents and rules.

use super::*;

/// Most members kept for the walls (hostile models).
const MAX_OVER: usize = 400_000;
/// The members' plan index cell, feet.
const CELL_FT: f64 = 8.0;
/// Most index cells one member or one look covers.
const MAX_CELLS: i64 = 4_096;
/// A member within this angle (degrees) of the wall's way runs along it.
const ALONG_DEG: f64 = 30.0;

/// The floors' and roof's framing members, bucketed in plan.
pub(in crate::cmd::tradeatoms) struct Over {
    members: Vec<Member>,
    cells: HashMap<(i64, i64), Vec<usize>>,
    cell: f64,
}

impl Over {
    /// The members (sheet units; `upf` sheet units per foot); members not finite are left out.
    pub(in crate::cmd::tradeatoms) fn new(members: Vec<Member>, upf: f64) -> Over {
        let cell = (CELL_FT * upf).max(1e-6);
        let mut o = Over { members: Vec::new(), cells: HashMap::new(), cell };
        for m in members.into_iter().take(MAX_OVER) {
            let fine = m.a.is_finite() && m.b.is_finite() && m.t.is_finite() && m.z0.is_finite() && m.z1.is_finite() && m.z1 > m.z0;
            if !fine {
                continue;
            }
            let r = m.t / 2.0;
            let (lo, hi) = (Vec2::new(m.a.x.min(m.b.x) - r, m.a.y.min(m.b.y) - r), Vec2::new(m.a.x.max(m.b.x) + r, m.a.y.max(m.b.y) + r));
            let Some(cells) = o.cells_of(lo, hi) else { continue };
            let i = o.members.len();
            for c in cells {
                o.cells.entry(c).or_default().push(i);
            }
            o.members.push(m);
        }
        o
    }

    fn c(&self, v: f64) -> i64 {
        (v / self.cell).floor().clamp(-1e9, 1e9) as i64
    }

    /// The index cells over plan box `lo`–`hi`; None past the cap.
    fn cells_of(&self, lo: Vec2, hi: Vec2) -> Option<Vec<(i64, i64)>> {
        let (x0, x1, y0, y1) = (self.c(lo.x), self.c(hi.x), self.c(lo.y), self.c(hi.y));
        let n = x1.checked_sub(x0)?.checked_add(1)?.checked_mul(y1.checked_sub(y0)?.checked_add(1)?)?;
        if !(1..=MAX_CELLS).contains(&n) {
            return None;
        }
        Some((x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))).collect())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The members whose plan box meets plan box `lo`–`hi` (each once).
    fn near(&self, lo: Vec2, hi: Vec2) -> Vec<&Member> {
        let Some(cells) = self.cells_of(lo, hi) else { return Vec::new() };
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for c in cells {
            if let Some(v) = self.cells.get(&c) {
                seen.extend(v.iter().copied());
            }
        }
        seen.into_iter().filter_map(|i| self.members.get(i)).collect()
    }

    /// The lowest bottom of the members over plan box `lo`–`hi` (taken in by `inset` where it is
    /// big enough) whose bottoms are from `z0` up to `z1`: the framing a ceiling there hangs from.
    pub(super) fn lowest_over(&self, lo: Vec2, hi: Vec2, inset: f64, z0: f64, z1: f64) -> Option<f64> {
        let (a, b) = (Vec2::new(lo.x + inset, lo.y + inset), Vec2::new(hi.x - inset, hi.y - inset));
        let (a, b) = if a.x < b.x && a.y < b.y { (a, b) } else { (lo, hi) };
        self.near(a, b)
            .into_iter()
            .filter(|m| m.z0 >= z0 && m.z0 <= z1)
            .filter(|m| {
                let r = m.t / 2.0;
                m.a.x.max(m.b.x) + r > a.x && m.a.x.min(m.b.x) - r < b.x && m.a.y.max(m.b.y) + r > a.y && m.a.y.min(m.b.y) - r < b.y
            })
            .map(|m| m.z0)
            .reduce(f64::min)
    }

    /// The members whose body meets block `b` in plan (shrunk by `eps`) and in height.
    pub(in crate::cmd::tradeatoms) fn hit(&self, b: &Block, eps: f64) -> Vec<&Member> {
        let r = b.t / 2.0;
        let lo = Vec2::new(b.a.x.min(b.b.x) - r, b.a.y.min(b.b.y) - r);
        let hi = Vec2::new(b.a.x.max(b.b.x) + r, b.a.y.max(b.b.y) + r);
        self.near(lo, hi).into_iter().filter(|m| b.z1 > m.z0 + eps && b.z0 < m.z1 - eps && overlap(b.a, b.b, b.t, m.a, m.b, m.t, eps)).collect()
    }
}

/// The floors' and roof's framing over each storey, in that storey's plan (Q6777). `model.build`
/// lays the trades out before it stacks the levels, while each level still stands over its own
/// plan (plans drawn side by side): a floor's framing is then carried onto the plan of the storey
/// it caps by the moves the stack will give the two levels. Once stacked (or not stacking), one
/// set serves every storey.
pub(super) struct Overs {
    one: Over,
    by_level: HashMap<String, Over>,
}

/// Most levels the framing is carried onto.
const MAX_LEVELS: usize = 200;

impl Overs {
    pub(super) fn new(d: &Drawing, sp: &BuildingSpec, members: Vec<Member>, levels: &BTreeSet<String>, upf: f64) -> Overs {
        let built = || d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).is_some());
        let stacked = built().any(|e| super::super::super::bspec::stacked_by(e).len() > 1e-9);
        let offs: HashMap<String, Vec2> = if sp.stack && !stacked {
            super::super::super::bspec::stack_offsets(d, sp)
                .into_iter()
                .filter(|(_, o)| o.is_finite())
                .map(|(n, o)| (n.to_ascii_uppercase(), o))
                .collect()
        } else {
            HashMap::new()
        };
        if offs.values().all(|o| o.len() < 1e-9) {
            return Overs { one: Over::new(members, upf), by_level: HashMap::new() };
        }
        let off = |l: &str| offs.get(&l.to_ascii_uppercase()).copied().unwrap_or(Vec2::ZERO);
        let mut by_level = HashMap::new();
        for l in levels.iter().take(MAX_LEVELS) {
            let here = off(l);
            let moved: Vec<Member> = members
                .iter()
                .map(|m| {
                    let by = off(&m.level) - here;
                    Member { a: m.a + by, b: m.b + by, ..m.clone() }
                })
                .collect();
            by_level.insert(l.to_ascii_uppercase(), Over::new(moved, upf));
        }
        Overs { one: Over::new(Vec::new(), upf), by_level }
    }

    /// The framing over level `level`'s storey, in its plan.
    pub(super) fn of(&self, level: &str) -> &Over {
        if self.by_level.is_empty() {
            return &self.one;
        }
        self.by_level.get(&level.to_ascii_uppercase()).unwrap_or(&self.one)
    }
}

/// Whether two plan rectangles (centreline `a`–`b`, `t` across it) overlap by more than `eps`.
fn overlap(a1: Vec2, b1: Vec2, t1: f64, a2: Vec2, b2: Vec2, t2: f64, eps: f64) -> bool {
    let corners = |a: Vec2, b: Vec2, t: f64| -> Option<[Vec2; 4]> {
        let l = a.dist(b);
        if !(l.is_finite() && l > 1e-12) {
            return None;
        }
        let u = (b - a) * (1.0 / l);
        let n = u.perp() * (t / 2.0);
        Some([a - n, b - n, b + n, a + n])
    };
    let (Some(p), Some(q)) = (corners(a1, b1, t1), corners(a2, b2, t2)) else { return false };
    let axes = |c: &[Vec2; 4]| [c[1] - c[0], c[3] - c[0]];
    for ax in axes(&p).into_iter().chain(axes(&q)) {
        let l = ax.len();
        if l.is_nan() || l <= 1e-12 {
            continue;
        }
        let ax = ax * (1.0 / l);
        let span = |c: &[Vec2; 4]| c.iter().map(|v| v.dot(ax)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        let ((p0, p1), (q0, q1)) = (span(&p), span(&q));
        if p1.min(q1) - p0.max(q0) <= eps {
            return false;
        }
    }
    true
}

/// Where a wall's framing stops and why.
#[derive(Clone, Debug)]
pub(super) struct Top {
    /// The top plate's top (sheet units).
    pub z: f64,
    /// What it stops under (`under the joists over it`, `under the floor sheathing …`).
    pub why: String,
    /// Members land on it (it carries them).
    pub bearing: bool,
}

/// What the framing rule says (tradeatoms.json `framing.plate_under_framing*`).
pub(super) struct HeadRule {
    pub on: bool,
    /// How far beside the wall a joist running along it still frames the floor over it.
    pub reach: f64,
    /// Most a wall drawn short of the structure goes up to it.
    pub raise_max: f64,
}

impl HeadRule {
    pub(super) fn of(r: &Rules, k: f64) -> HeadRule {
        HeadRule {
            on: r.get("framing.plate_under_framing").and_then(Value::as_bool) != Some(false),
            reach: r.num("framing.plate_under_framing_reach_in", 30.0).clamp(0.0, 120.0) * k,
            raise_max: r.num("framing.plate_under_framing_raise_max_in", 24.0).clamp(0.0, 120.0) * k,
        }
    }
}

/// The plural of a member's kind.
fn plural(kind: &str) -> &'static str {
    match kind {
        "truss" => "trusses",
        "rim" => "rim board",
        _ => "joists",
    }
}

/// Where `w`'s framing stops under the framing over it; None where no member is over it or
/// beside it, or where it stays as drawn. `to_structure`: its type runs to the structure (not
/// stopped at a ceiling). `k`: sheet units per inch.
pub(super) fn framing_top(w: &Wall, to_structure: bool, over: &Over, rule: &HeadRule, k: f64) -> Option<Top> {
    if !rule.on || over.is_empty() || w.zt.is_nan() || w.zf.is_nan() || w.zt <= w.zf {
        return None;
    }
    let eps = 0.05 * k;
    let (a, b) = (w.at(w.s0, 0.0), w.at(w.s1, 0.0));
    // Members over the wall's storey: above its middle, not past the most it may go up.
    let mid = w.zf + (w.zt - w.zf) / 2.0;
    let in_storey = |m: &&Member| m.z0 > mid && m.z1 > w.zf && m.z0 <= w.zt + rule.raise_max + eps;
    let along = |m: &Member| {
        let d = m.b - m.a;
        let l = d.len();
        l > 1e-9 && (d.dot(w.u) / l).abs() >= ALONG_DEG.to_radians().cos()
    };
    let r = w.t / 2.0 + rule.reach;
    let lo = Vec2::new(a.x.min(b.x) - r, a.y.min(b.y) - r);
    let hi = Vec2::new(a.x.max(b.x) + r, a.y.max(b.y) + r);
    let near: Vec<&Member> = over.near(lo, hi).into_iter().filter(in_storey).collect();
    // On the wall's plate in plan.
    let on: Vec<&Member> = near.iter().copied().filter(|m| overlap(a, b, w.t, m.a, m.b, m.t, eps)).collect();
    let (z, why, bearing) = if let Some(low) = on.iter().copied().min_by(|x, y| x.z0.total_cmp(&y.z0)) {
        // A member lands on it: one of its ends on the plate, or one running along it over it
        // (a rim, a joist over the wall).
        let lands = |m: &Member| {
            along(m)
                || [m.a, m.b].iter().any(|p| {
                    let s = (*p - w.o).dot(w.u);
                    let off = (*p - w.o).dot(w.n).abs();
                    s >= w.s0 - m.t && s <= w.s1 + m.t && off <= w.t / 2.0 + m.t
                })
        };
        let bearing = on.iter().any(|m| lands(m));
        let what = if bearing { "bearing on it" } else { "crossing it" };
        (low.z0, format!("under the {} over it ({what})", plural(low.kind)), bearing)
    } else {
        // Joists along it beside it: the underside of the floor sheathing, their top.
        let s_mid = |m: &Member| {
            let (sa, sb) = ((m.a - w.o).dot(w.u), (m.b - w.o).dot(w.u));
            sa.min(sb) < w.s1 && sa.max(sb) > w.s0
        };
        let beside: Vec<&Member> = near.iter().copied().filter(|m| m.kind != "truss" && along(m) && s_mid(m)).collect();
        let low = beside.iter().copied().min_by(|x, y| x.z1.total_cmp(&y.z1))?;
        (low.z1, format!("under the floor sheathing over it ({} running along it beside it)", plural(low.kind)), false)
    };
    if !z.is_finite() || z <= w.zf + eps {
        return None;
    }
    if z < w.zt - eps {
        return Some(Top { z, why, bearing });
    }
    let up = z - w.zt;
    if up > eps && up <= rule.raise_max + eps && (bearing || to_structure) {
        let why = if bearing { format!("{why}: it carries them") } else { format!("{why}: its type runs to the structure") };
        return Some(Top { z, why, bearing });
    }
    None
}

/// `w` with its top at `z`: an opening up to its old top stays open to the new one, the others
/// stop under it.
pub(super) fn with_top(w: &Wall, z: f64) -> Wall {
    let tol = (w.t * 0.05).max(1e-4);
    let holes = w.holes.iter().filter(|h| h.z0 < z - tol).map(|h| Hole { z1: if h.z1 >= w.zt - tol { z } else { h.z1.min(z) }, ..*h }).collect();
    Wall { zt: z, holes, ..w.clone() }
}

/// Whether a wall type runs to the structure: deck or full height (or no head given), not
/// stopped at a ceiling.
pub(super) fn to_structure(asm: &Assembly) -> bool {
    use cadaddy_walk3d::{HeadTo, HeightRule};
    !matches!(asm.height, Some(HeightRule::Ceiling | HeightRule::AboveCeiling)) && asm.head.as_ref().is_none_or(|h| h.to != HeadTo::Ceiling)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(kind: &'static str, a: (f64, f64), b: (f64, f64), t: f64, z0: f64, z1: f64) -> Member {
        Member {
            kind,
            item: String::new(),
            level: String::new(),
            host: Handle::default(),
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            t,
            z0,
            z1,
            source: String::new(),
        }
    }

    fn wall(a: (f64, f64), b: (f64, f64), zt: f64) -> Wall {
        let (a, b) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
        let l = a.dist(b);
        let u = (b - a) * (1.0 / l);
        Wall {
            handle: Handle::default(),
            level: "1".into(),
            wall_type: "A".into(),
            o: a,
            u,
            n: u.perp(),
            s0: 0.0,
            s1: l,
            t: 4.5,
            zf: 0.0,
            zt,
            holes: Vec::new(),
        }
    }

    fn rule() -> HeadRule {
        HeadRule { on: true, reach: 30.0, raise_max: 24.0 }
    }

    #[test]
    fn rectangles_overlap_only_where_they_meet() {
        let v = |x: f64, y: f64| Vec2::new(x, y);
        assert!(overlap(v(0.0, 0.0), v(100.0, 0.0), 4.0, v(50.0, -50.0), v(50.0, 50.0), 2.0, 0.01));
        assert!(!overlap(v(0.0, 0.0), v(100.0, 0.0), 4.0, v(50.0, 3.0), v(50.0, 50.0), 2.0, 0.01));
        // Touching only is not overlapping.
        assert!(!overlap(v(0.0, 0.0), v(100.0, 0.0), 4.0, v(0.0, 3.0), v(100.0, 3.0), 2.0, 0.01));
        assert!(overlap(v(0.0, 0.0), v(100.0, 0.0), 4.0, v(0.0, 2.5), v(100.0, 2.5), 2.0, 0.01));
        assert!(!overlap(v(0.0, 0.0), v(0.0, 0.0), 4.0, v(0.0, 0.0), v(1.0, 0.0), 2.0, 0.01));
    }

    #[test]
    fn a_wall_into_crossing_joists_stops_under_them_and_one_short_of_joists_bearing_on_it_goes_up() {
        // Joists across the wall at 24" o.c., 16" deep from 108.5" to 124.5".
        let joists: Vec<Member> =
            (0..6).map(|i| member("joist", (12.0 + 24.0 * i as f64, -100.0), (12.0 + 24.0 * i as f64, 100.0), 2.5, 108.5, 124.5)).collect();
        let over = Over::new(joists.clone(), 12.0);
        let t = framing_top(&wall((0.0, 0.0), (144.0, 0.0), 124.8), true, &over, &rule(), 1.0).unwrap();
        assert!((t.z - 108.5).abs() < 1e-9 && !t.bearing, "{t:?}");
        // A wall the joists end on, stopped 1.5" short at a ceiling: up to them.
        let bearing: Vec<Member> =
            (0..6).map(|i| member("joist", (12.0 + 24.0 * i as f64, 0.0), (12.0 + 24.0 * i as f64, 100.0), 2.5, 108.5, 124.5)).collect();
        let over = Over::new(bearing, 12.0);
        let t = framing_top(&wall((0.0, 0.0), (144.0, 0.0), 107.0), false, &over, &rule(), 1.0).unwrap();
        assert!((t.z - 108.5).abs() < 1e-9 && t.bearing, "{t:?}");
        // A partition stopped at a ceiling under joists that only cross it keeps its head.
        let over = Over::new(joists, 12.0);
        assert!(framing_top(&wall((0.0, 0.0), (144.0, 0.0), 96.0), false, &over, &rule(), 1.0).is_none());
        // A deck-headed partition just short of them goes up.
        let t = framing_top(&wall((0.0, 0.0), (144.0, 0.0), 107.0), true, &over, &rule(), 1.0).unwrap();
        assert!((t.z - 108.5).abs() < 1e-9);
        // A low wall far under them is left alone.
        assert!(framing_top(&wall((0.0, 0.0), (144.0, 0.0), 42.0), true, &over, &rule(), 1.0).is_none());
    }

    #[test]
    fn a_wall_between_joists_along_it_stops_under_the_sheathing() {
        let joists: Vec<Member> = (0..4)
            .map(|i| member("joist", (0.0, -40.0 + 24.0 * i as f64 + 2.0), (200.0, -40.0 + 24.0 * i as f64 + 2.0), 2.5, 108.5, 124.5))
            .collect();
        let over = Over::new(joists, 12.0);
        // Joists at y = -38, -14, 10, 34: a wall at y = 22 between two.
        let t = framing_top(&wall((0.0, 22.0), (200.0, 22.0), 126.0), true, &over, &rule(), 1.0).unwrap();
        assert!((t.z - 124.5).abs() < 1e-9 && !t.bearing, "{t:?}");
        // One on a joist's line: under the joist.
        let t = framing_top(&wall((0.0, 10.0), (200.0, 10.0), 126.0), true, &over, &rule(), 1.0).unwrap();
        assert!((t.z - 108.5).abs() < 1e-9 && t.bearing, "{t:?}");
    }

    #[test]
    fn an_opening_to_the_old_top_stays_open_to_the_new_one() {
        let mut w = wall((0.0, 0.0), (144.0, 0.0), 120.0);
        w.holes = vec![
            Hole { s0: 10.0, s1: 50.0, z0: 0.0, z1: 120.0 },
            Hole { s0: 60.0, s1: 90.0, z0: 36.0, z1: 84.0 },
            Hole { s0: 100.0, s1: 120.0, z0: 112.0, z1: 118.0 },
        ];
        let n = with_top(&w, 108.0);
        assert_eq!(n.holes.len(), 2);
        assert_eq!(n.holes[0].z1, 108.0);
        assert_eq!(n.holes[1].z1, 84.0);
        let up = with_top(&w, 130.0);
        assert_eq!(up.holes[0].z1, 130.0);
        assert_eq!(up.holes[2].z1, 118.0);
    }
}
