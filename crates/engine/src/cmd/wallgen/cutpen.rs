//! A plan draws what the cut plane passes through in its heavy pen and what stands below it in a
//! lighter one (Q6857). The walls are cut: their faces are the plan's wall pen. A kitchen's cook
//! line, its shelving, counters, sinks and the boxes round its equipment stand below the cut and
//! are drawn light; their outlines still pair up like a wall's faces, and pieces joined to each
//! other and to the walls round them (a counter run from one wall to another, a cook line off a
//! partition) pass the free-standing and hung-on-a-wall rules ([`super::freestanding`]) and
//! cut the floor into pockets.
//!
//! On a plan drawn in more than one pen, a short wall piece (under a room's side) both of whose
//! faces are lighter than the plan's wall pen is the equipment or casework drawn there and is
//! left out of the walls, unless the walls need it: it lies on the line of a wall that stays (a
//! storefront's glazing, a window's frame or a stretch of the outside drawn lighter), a wall
//! that stays ends on it or crosses it, it runs from one wall that stays to another (a light
//! partition closing a room), it is joined to a light wall that stays (the end panels of a long
//! counter run, which stays as long walls do), it holds a door, or the caller keeps it (a wall
//! type's thickness, a wall a type mark names, a poché).
//!
//! A print the import sorted by what it draws put its heavy cut lines on the wall layer, and its
//! leftover layers' light pairs (booths, benches, a cook line) are weighed the same (Q6909). A
//! drawing made in CAD has no pens on its lines (by layer): it is left as read.
//!
//! Q6909: a light piece standing inside the building (walls beyond both its faces) is weighed
//! whatever its length, and only a cut wall crossing it or ending on its body, a door or the
//! caller keeps it: lined up with a partition or running between two walls, it is a counter or a
//! shelf (see [`drop_light_pen`]).
//!
//! The plan's wall pen (its cut pen) is read off its long walls (a room's side or longer: few of
//! those are equipment): heaviest first, the pen at which those drawn in it or a heavier one make
//! the rules' share of their length (half: the pen most of the walls are cut in, not a storefront's
//! or a rail's lighter one). A piece's pen is the heaviest whose lines (that pen or heavier) run
//! along at least half of a face. A plan drawn in one pen (or with no pens, a DXF with every line
//! by layer) is left as read. The share is rule data (`wallcheck.json` `cut_pen_share`).

use cadaddy_geom::Vec2;

use super::freestanding::{Sizes, crosses, end_meets};
use super::{PlanWall, WallGrid, seg_dist};
use crate::cmd::perceive::geometry::Seg;

/// A line lies along a wall's face within this of it, inches.
const FACE_SLACK_IN: f64 = 0.75;
/// Lines and walls within this many degrees run the same way.
const PARALLEL_DEG: f64 = 1.0;
/// A face is drawn in a pen when lines of that pen or heavier run along at least this share of it.
const FACE_COVER: f64 = 0.5;
/// How far from a door's hinge or the ends of its swing a piece's end holds it, inches, past
/// half the piece's thickness.
const DOOR_REACH_IN: f64 = 6.0;
/// Rounds settling which long light pieces stay (each round a partition teed onto one that stays).
const LONG_ROUNDS: usize = 8;
/// Walls weighed at most (a level; hostile drawings): more and nothing is dropped.
const MAX_WALLS: usize = 20_000;
/// Lines looked at at most, each wall.
const MAX_NEAR: usize = 20_000;
/// Wall and line comparisons at most, all told.
const MAX_COMPARED: usize = 20_000_000;

/// The pens of `w`'s two faces (hundredths of a millimetre; 0: none known): for each, the
/// heaviest pen whose lines (that pen or heavier) run along at least [`FACE_COVER`] of it.
fn face_pens(w: &PlanWall, segs: &[Seg], near: &[usize], k: f64) -> [u16; 2] {
    let len = w.a.dist(w.b);
    if len <= 1e-9 {
        return [0, 0];
    }
    let u = (w.b - w.a) * (1.0 / len);
    let n = u.perp();
    let slack = FACE_SLACK_IN * k;
    let sin = PARALLEL_DEG.to_radians().sin();
    // Each face: (pen, from, to) of the lines along it, in its length.
    let mut runs: [Vec<(u16, f64, f64)>; 2] = [Vec::new(), Vec::new()];
    for s in near.iter().filter_map(|&i| segs.get(i)) {
        let sl = s.a.dist(s.b);
        if s.weight == 0 || sl <= 1e-9 || (u.cross((s.b - s.a) * (1.0 / sl))).abs() > sin {
            continue;
        }
        let (o0, o1) = (n.dot(s.a - w.a), n.dot(s.b - w.a));
        let off = 0.5 * (o0 + o1);
        if (o0 - o1).abs() > slack || (off.abs() - 0.5 * w.thickness).abs() > slack {
            continue;
        }
        let (s0, s1) = (u.dot(s.a - w.a), u.dot(s.b - w.a));
        let (lo, hi) = (s0.min(s1).max(0.0), s0.max(s1).min(len));
        if hi > lo
            && let Some(r) = runs.get_mut(usize::from(off < 0.0))
        {
            r.push((s.weight, lo, hi));
        }
    }
    runs.map(|mut r| {
        // Heaviest first: the first pen whose lines and the heavier ones cover enough of it.
        r.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
        let mut pens: Vec<u16> = r.iter().map(|x| x.0).collect();
        pens.dedup();
        pens.into_iter()
            .find(|&p| {
                let mut iv: Vec<(f64, f64)> = r.iter().filter(|x| x.0 >= p).map(|x| (x.1, x.2)).collect();
                iv.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (mut covered, mut end) = (0.0f64, f64::NEG_INFINITY);
                for (lo, hi) in iv {
                    if hi > end {
                        covered += hi - lo.max(end);
                        end = hi;
                    }
                }
                covered >= FACE_COVER * len
            })
            .unwrap_or(0)
    })
}

/// The plan's wall pen: of `long` ((length, pen) each, the heavier face's pen), heaviest first,
/// the pen at which those drawn in it or a heavier one make at least `share` of their length.
/// None when no pen is known.
pub(super) fn plan_wall_pen(long: &[(f64, u16)], share: f64) -> Option<u16> {
    let mut by: std::collections::BTreeMap<u16, f64> = std::collections::BTreeMap::new();
    for &(len, p) in long {
        if len.is_finite() && len > 0.0 && p > 0 {
            *by.entry(p).or_default() += len;
        }
    }
    let total: f64 = by.values().sum();
    if total <= 0.0 {
        return None;
    }
    let mut heavier = 0.0;
    by.iter()
        .rev()
        .find(|(_, l)| {
            heavier += **l;
            heavier >= share * total
        })
        .map(|(p, _)| *p)
}

/// Whether the piece `w` lies on the line of `o`: running its way, its centre line within half
/// of `o`'s thickness of `o`'s, along it or across a gap of at most an opening (a window's frame
/// or a storefront's glazing in a wall's line, whatever its depth).
fn on_line(w: &PlanWall, o: &PlanWall, z: &Sizes) -> bool {
    let (lw, lo) = (w.a.dist(w.b), o.a.dist(o.b));
    if lw <= 1e-9 || lo <= 1e-9 {
        return false;
    }
    let u = (o.b - o.a) * (1.0 / lo);
    if (u.cross((w.b - w.a) * (1.0 / lw))).abs() > (3.0f64).to_radians().sin() {
        return false;
    }
    let n = u.perp();
    let off = |p: Vec2| n.dot(p - o.a).abs();
    if off(w.a).max(off(w.b)) > 0.5 * o.thickness + z.k {
        return false;
    }
    let (s0, s1) = (u.dot(w.a - o.a), u.dot(w.b - o.a));
    let (lo_s, hi_s) = (s0.min(s1), s0.max(s1));
    // The gap between them along the line (0 where they overlap).
    let gap = (lo_s - lo).max(-hi_s).max(0.0);
    gap <= z.max_opening
}

/// Drops the short pieces among `walls[..droppable]` drawn lighter than the plan's wall pen (see
/// the module). `segs`: the plan's wall lines with their pens. `kept`: walls never dropped (by
/// index). `doors`: each door or window's hinge (or insertion point) and its swing's ends.
/// `inside`: the walls standing inside the building (walls beyond both their faces) or out beyond
/// it (walls beyond neither), by index: weighed strictly (below).
/// `share`: the rules' cut pen share. Returns how many pieces were dropped, their length and the
/// wall pen (hundredths of a millimetre; 0 when the plan has none).
///
/// A long piece drawn light (a room's side or longer) standing inside the building is weighed too
/// (Q6909: a counter, a shelving run, a hood or a bench is no wall however long and straight).
/// A light piece inside the building (any length) stays only where a cut wall crosses it or ends
/// on its body, it runs from one wall that stays to another and is a room's side long at least (a
/// partition drawn in a lighter pen than the outside walls), it holds a door, or the caller keeps
/// it: lined up with a partition, or a short one between two walls, it is a counter, a shelf or a
/// stair's tread below the cut. A light piece on the building's outside (the shell's
/// walls drawn lighter, a storefront's glazing in the wall line) keeps the rules above; a long
/// one there is left to the other rules. A light piece out beyond the building (no wall past either face: a site
/// line, a canopy's edge) is weighed as one inside. Short pieces joined to a long one that goes
/// don't stay with it.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop_light_pen(
    walls: &mut Vec<PlanWall>,
    droppable: usize,
    segs: &[Seg],
    kept: &[bool],
    doors: &[Vec2],
    inside: &[bool],
    share: f64,
    z: &Sizes,
) -> (usize, f64, u16) {
    let n = walls.len();
    let droppable = droppable.min(n);
    let sizes = [z.max_opening, z.corner_post, z.room_side, z.k];
    if !(2..=MAX_WALLS).contains(&n) || droppable == 0 || !sizes.iter().all(|v| v.is_finite() && *v >= 0.0) || z.k <= 0.0 || z.room_side <= 0.0 {
        return (0, 0.0, 0);
    }
    if !(share.is_finite() && share > 0.0 && share <= 1.0 && segs.iter().any(|s| s.weight > 0)) {
        return (0, 0.0, 0);
    }
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    let cell = (2.0 * max_thick + 2.0 * FACE_SLACK_IN * z.k).max(12.0 * z.k);
    let line_grid = WallGrid::of(segs.iter().map(|s| (s.a, s.b)), cell);
    let mut compared = 0usize;
    // Each wall's heavier face pen.
    let mut pen: Vec<u16> = Vec::with_capacity(n);
    for w in walls.iter() {
        let len = w.a.dist(w.b);
        if len <= 1e-9 {
            pen.push(0);
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        let steps = (len / cell).ceil().clamp(0.0, 4096.0) as usize;
        let mut near: Vec<usize> = Vec::new();
        for s in 0..=steps {
            near.extend_from_slice(line_grid.at(w.a + u * (s as f64 * cell).min(len)));
            if near.len() > MAX_NEAR {
                break;
            }
        }
        near.sort_unstable();
        near.dedup();
        compared = compared.saturating_add(near.len());
        if compared > MAX_COMPARED {
            return (0, 0.0, 0);
        }
        let [p0, p1] = face_pens(w, segs, &near, z.k);
        pen.push(p0.max(p1));
    }
    // The plan's wall pen, off its long walls read from face pairs.
    let long: Vec<(f64, u16)> =
        walls.iter().zip(&pen).take(droppable).filter(|(w, p)| **p > 0 && w.a.dist(w.b) >= z.room_side).map(|(w, p)| (w.a.dist(w.b), *p)).collect();
    let Some(wall_pen) = plan_wall_pen(&long, share) else { return (0, 0.0, 0) };
    // The pieces that may go: short (or long and inside the building), read off the plan's face
    // pairs, nothing keeping them, both faces lighter than the wall pen.
    let long: Vec<bool> = walls.iter().map(|w| w.a.dist(w.b) >= z.room_side).collect();
    let light: Vec<bool> = walls
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let len = w.a.dist(w.b);
            let p = pen.get(i).copied().unwrap_or(0);
            i < droppable
                && w.edit.is_none()
                && w.basis.is_none()
                && !kept.get(i).copied().unwrap_or(false)
                && len > 1e-9
                && (len < z.room_side || inside.get(i).copied().unwrap_or(false))
                && p > 0
                && p < wall_pen
        })
        .collect();
    if !light.iter().any(|l| *l) {
        return (0, 0.0, wall_pen);
    }
    let grid = WallGrid::build(walls, cell);
    let door_grid = WallGrid::of(doors.iter().take(MAX_WALLS * 4).map(|d| (*d, *d)), cell);
    let steps = (z.max_opening / cell).ceil().clamp(0.0, 64.0) as usize;
    // Whether the piece `i` stays, weighed against the walls `counts` says stay; None past the
    // comparison cap (hostile drawings: nothing dropped).
    let keep = |i: usize, counts: &dyn Fn(usize) -> bool, compared: &mut usize| -> Option<bool> {
        let Some(w) = walls.get(i) else { return Some(true) };
        let is_long = long.get(i).copied().unwrap_or(false);
        let is_inside = inside.get(i).copied().unwrap_or(false);
        let len = w.a.dist(w.b);
        let u = (w.b - w.a) * (1.0 / len);
        // A door holds it.
        let reach = 0.5 * w.thickness + DOOR_REACH_IN * z.k;
        if [w.a, w.b].iter().any(|p| door_grid.at(*p).iter().filter_map(|&d| doors.get(d)).any(|d| d.dist(*p) <= reach)) {
            return Some(true);
        }
        // The walls that stay round it: at its ends, along its line to an opening's width, and
        // along its body.
        let mut near: Vec<usize> = Vec::new();
        for (p, out) in [(w.a, u * -1.0), (w.b, u)] {
            for s in 0..=steps {
                near.extend_from_slice(grid.at(p + out * (s as f64 * cell)));
            }
        }
        let body_steps = (len / cell).ceil().clamp(0.0, 4096.0) as usize;
        for s in 0..=body_steps {
            near.extend_from_slice(grid.at(w.a + u * (s as f64 * cell).min(len)));
        }
        near.sort_unstable();
        near.dedup();
        let mut ends = [false; 2];
        for j in near {
            if j == i || !counts(j) {
                continue;
            }
            *compared += 1;
            if *compared > MAX_COMPARED {
                return None;
            }
            let Some(o) = walls.get(j) else { continue };
            // On its line, crossing it, or ending on its body away from its ends (a tee).
            let reach = 0.5 * (w.thickness + o.thickness) + 3.0 * z.k;
            let tee = [o.a, o.b]
                .into_iter()
                .any(|p| end_meets(p, o, w, z) && seg_dist(p, w.a, w.b) <= reach && w.a.dist(p).min(w.b.dist(p)) > reach + z.corner_post);
            // In line with a cut wall: a storefront's glazing, a window's frame or a stretch of
            // the outside drawn lighter; inside the building, a counter or a shelf lined up
            // with a partition (Q6909).
            if (on_line(w, o, z) && !is_inside) || crosses(w, o) || tee {
                return Some(true);
            }
            for (e, p) in [w.a, w.b].into_iter().enumerate() {
                if end_meets(p, w, o, z)
                    && let Some(m) = ends.get_mut(e)
                {
                    *m = true;
                }
            }
            // Joined to a light wall that stays (a long run, a rail): the short pieces at its
            // ends are its outline's (the run's end panels) and stay with it.
            let light_stays = !is_long && pen.get(j).is_some_and(|p| *p > 0 && *p < wall_pen);
            if light_stays && ([w.a, w.b].into_iter().any(|p| end_meets(p, w, o, z)) || [o.a, o.b].into_iter().any(|p| end_meets(p, o, w, z))) {
                return Some(true);
            }
        }
        // Running from one wall that stays to another: a light partition closing a room, a
        // room's side long at least inside the building (shorter, a shelf or a counter in a
        // niche, a stair's tread).
        Some(ends == [true, true] && (is_long || !is_inside))
    };
    let mut gone = vec![false; n];
    // The long pieces first, against the cut walls and the long pieces that stay (a light
    // partition teed onto another), to a settled set; then the short ones, which may stay with a
    // long light piece that stays.
    let candidate = |i: usize| light.get(i).copied().unwrap_or(false);
    let is_long = |i: usize| long.get(i).copied().unwrap_or(false);
    let mut stays = vec![false; n];
    for _ in 0..LONG_ROUNDS {
        let open: Vec<usize> = (0..n).filter(|&i| candidate(i) && is_long(i) && !stays.get(i).copied().unwrap_or(true)).collect();
        let mut now: Vec<usize> = Vec::new();
        {
            let counts = |j: usize| !candidate(j) || stays.get(j).copied().unwrap_or(false);
            for i in open {
                match keep(i, &counts, &mut compared) {
                    None => return (0, 0.0, wall_pen),
                    Some(true) => now.push(i),
                    Some(false) => {}
                }
            }
        }
        if now.is_empty() {
            break;
        }
        for i in now {
            if let Some(s) = stays.get_mut(i) {
                *s = true;
            }
        }
    }
    for i in (0..n).filter(|&i| candidate(i) && is_long(i) && !stays.get(i).copied().unwrap_or(true)) {
        if let Some(g) = gone.get_mut(i) {
            *g = true;
        }
    }
    let counts = |j: usize| !candidate(j) || stays.get(j).copied().unwrap_or(false);
    for i in (0..n).filter(|&i| candidate(i) && !is_long(i)) {
        match keep(i, &counts, &mut compared) {
            None => return (0, 0.0, wall_pen),
            Some(true) => {}
            Some(false) => {
                if let Some(g) = gone.get_mut(i) {
                    *g = true;
                }
            }
        }
    }
    let mut dropped = (0usize, 0.0f64);
    let mut i = 0usize;
    walls.retain(|w| {
        let g = gone.get(i).copied().unwrap_or(false);
        i += 1;
        if g {
            dropped.0 += 1;
            dropped.1 += w.a.dist(w.b);
        }
        !g
    });
    (dropped.0, dropped.1, wall_pen)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn w(a: (f64, f64), b: (f64, f64), t: f64) -> PlanWall {
        PlanWall {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            thickness: t,
            top: 0.0,
            source: Handle(0),
            cuts: Vec::new(),
            extra: Vec::new(),
            wall_type: None,
            fixed_top: false,
            head: None,
            basis: None,
            edit: None,
            faces: [0, 0],
            fit: None,
        }
    }

    fn seg(a: Vec2, b: Vec2, pen: u16) -> Seg {
        Seg { a, b, layer: "A-WALL".into(), outline_width: f64::INFINITY, unit_run: false, weight: pen }
    }

    /// The two face lines of `w`, drawn in pen `pen`.
    fn faces(w: &PlanWall, pen: u16) -> [Seg; 2] {
        let n = (w.b - w.a).perp() * (0.5 * w.thickness / w.a.dist(w.b));
        [seg(w.a + n, w.b + n, pen), seg(w.a - n, w.b - n, pen)]
    }

    /// Inches, as a plan drawn at 1" a unit.
    fn sizes() -> Sizes {
        Sizes {
            max_side: 16.0 * 12.0,
            shell_clear: 24.0,
            room_min: 36.0,
            max_opening: 16.0 * 12.0,
            corner_post: 12.0,
            room_side: 8.0 * 12.0,
            free_end_clear: 36.0,
            k: 1.0,
        }
    }

    /// A 40' x 30' shell of 6" walls (centrelines; the north wall broken by a 5' gap at x
    /// 100..160), a partition across it at x = 240 broken for a door, a 10' wall off the south
    /// wall at x = 330 and a short wall off the north wall at x = 436, all drawn in the heavy pen
    /// (0.35 mm). Then pieces drawn light (0.15 mm): a cook line of two pieces joined to each
    /// other, one off the north wall and one off the partition (A, B); a storefront's glazing in
    /// the north wall's gap (C); a light partition from the partition to the 10' wall (D); a stub
    /// a door hangs from (F); a piece the short wall ends on (G); a 10' counter run drawn light
    /// (long: it stays only on the outside, Q6909) and the 3' panel at its end (P). The walls
    /// (heavy first), the lines, and how many are heavy.
    fn plan() -> (Vec<PlanWall>, Vec<Seg>, usize) {
        let heavy = vec![
            w((0.0, 0.0), (480.0, 0.0), 6.0),
            w((480.0, 0.0), (480.0, 360.0), 6.0),
            w((480.0, 360.0), (160.0, 360.0), 6.0),
            w((100.0, 360.0), (0.0, 360.0), 6.0),
            w((0.0, 360.0), (0.0, 0.0), 6.0),
            w((240.0, 3.0), (240.0, 150.0), 4.5),
            w((240.0, 186.0), (240.0, 357.0), 4.5),
            w((330.0, 3.0), (330.0, 120.0), 4.5),
            w((436.0, 357.0), (436.0, 252.0), 4.5),
        ];
        let light = vec![
            w((304.0, 357.0), (304.0, 300.0), 8.0),
            w((242.25, 304.0), (308.0, 304.0), 8.0),
            w((100.0, 360.0), (160.0, 360.0), 3.0),
            w((242.25, 60.0), (327.75, 60.0), 4.5),
            w((420.0, 200.0), (420.0, 140.0), 4.0),
            w((400.0, 250.0), (470.0, 250.0), 4.0),
            // A counter run 10' long drawn light and its 3' end panel.
            w((60.0, 120.0), (180.0, 120.0), 4.0),
            w((180.0, 118.0), (180.0, 82.0), 4.0),
        ];
        let n_heavy = heavy.len();
        let mut segs: Vec<Seg> = heavy.iter().flat_map(|x| faces(x, 35)).collect();
        segs.extend(light.iter().flat_map(|x| faces(x, 15)));
        (heavy.into_iter().chain(light).collect(), segs, n_heavy)
    }

    #[test]
    fn a_wall_pen_is_the_one_most_of_the_long_walls_are_cut_in() {
        // Most of the long walls in 0.35 mm, a few in 0.60, a storefront's run in 0.20 and a
        // rail in 0.09: the walls are cut in 0.35.
        assert_eq!(plan_wall_pen(&[(1344.0, 35), (159.0, 60), (396.0, 20), (441.0, 9)], 0.5), Some(35));
        // Lighter runs nearly as long as the walls' share: still the walls' pen.
        assert_eq!(plan_wall_pen(&[(1000.0, 35), (300.0, 60), (700.0, 20), (600.0, 9)], 0.5), Some(35));
        // Partitions in a lighter pen than the outside and most of the walls: theirs.
        assert_eq!(plan_wall_pen(&[(400.0, 50), (500.0, 30)], 0.5), Some(30));
        assert_eq!(plan_wall_pen(&[(500.0, 35)], 0.5), Some(35));
        assert_eq!(plan_wall_pen(&[(500.0, 0)], 0.5), None);
        assert_eq!(plan_wall_pen(&[], 0.5), None);
    }

    #[test]
    fn a_face_takes_the_heaviest_pen_drawing_half_of_it() {
        let x = w((0.0, 0.0), (100.0, 0.0), 6.0);
        let segs = vec![
            // The left face: heavy along half, light along the rest; the right face light.
            seg(Vec2::new(0.0, 3.0), Vec2::new(50.0, 3.0), 35),
            seg(Vec2::new(50.0, 3.0), Vec2::new(100.0, 3.0), 9),
            seg(Vec2::new(0.0, -3.0), Vec2::new(100.0, -3.0), 9),
            // A line across the wall, and one off its face: neither is a face.
            seg(Vec2::new(10.0, -3.0), Vec2::new(10.0, 3.0), 60),
            seg(Vec2::new(0.0, 8.0), Vec2::new(100.0, 8.0), 60),
        ];
        let near: Vec<usize> = (0..segs.len()).collect();
        assert_eq!(face_pens(&x, &segs, &near, 1.0), [35, 9]);
        // A third heavy: the face is the light pen's.
        let segs = vec![seg(Vec2::new(0.0, 3.0), Vec2::new(30.0, 3.0), 35), seg(Vec2::new(30.0, 3.0), Vec2::new(100.0, 3.0), 9)];
        assert_eq!(face_pens(&x, &segs, &[0, 1], 1.0), [9, 0]);
    }

    /// The index of the 10' counter run in [`plan`].
    const COUNTER: usize = 15;

    #[test]
    fn pieces_drawn_lighter_than_the_walls_and_needed_by_none_are_no_walls() {
        let (mut walls, segs, n_heavy) = plan();
        let n = walls.len();
        let door = [Vec2::new(420.0, 202.0)];
        // Nothing long inside the building (the counter run taken for one on the outside).
        let (dropped, length, pen) = drop_light_pen(&mut walls, n, &segs, &vec![false; n], &door, &vec![false; n], 0.5, &sizes());
        assert_eq!(pen, 35);
        // A and B (the cook line joined to the north wall and the partition) go.
        assert_eq!(dropped, 2, "{walls:?}");
        assert!((length - (57.0 + 65.75)).abs() < 0.01, "{length}");
        assert_eq!(walls.len(), n - 2);
        assert!(walls.iter().take(n_heavy).all(|x| x.thickness < 7.0));
        // C (in the north wall's line), D (between two walls), F (a door's), G (a wall on it), the
        // light counter run (long) and P (its end panel) stay.
        for (a, b) in [
            ((100.0, 360.0), (160.0, 360.0)),
            ((242.25, 60.0), (327.75, 60.0)),
            ((420.0, 200.0), (420.0, 140.0)),
            ((400.0, 250.0), (470.0, 250.0)),
            ((60.0, 120.0), (180.0, 120.0)),
            ((180.0, 118.0), (180.0, 82.0)),
        ] {
            assert!(walls.iter().any(|x| x.a == Vec2::new(a.0, a.1) && x.b == Vec2::new(b.0, b.1)), "{a:?}-{b:?} kept: {walls:?}");
        }
        // With no door there, F goes too.
        let (mut walls, segs, _) = plan();
        assert_eq!(drop_light_pen(&mut walls, n, &segs, &vec![false; n], &[], &vec![false; n], 0.5, &sizes()).0, 3);
    }

    /// Q6909: a long piece drawn light standing inside the building (a counter or shelving run) is
    /// no wall however long: it goes, and its end panel with it. On a cut wall's line, crossed by
    /// one or with a cut wall ending on it, it stays.
    #[test]
    fn a_long_light_run_inside_the_building_is_no_wall() {
        let (mut walls, segs, n_heavy) = plan();
        let n = walls.len();
        assert_eq!(walls[COUNTER].a, Vec2::new(60.0, 120.0));
        let mut inside = vec![false; n];
        inside[COUNTER] = true;
        let door = [Vec2::new(420.0, 202.0)];
        let (dropped, length, _) = drop_light_pen(&mut walls, n, &segs, &vec![false; n], &door, &inside, 0.5, &sizes());
        // A, B, the counter run and its end panel P.
        assert_eq!(dropped, 4, "{walls:?}");
        assert!((length - (57.0 + 65.75 + 120.0 + 36.0)).abs() < 0.01, "{length}");
        assert!(walls.iter().take(n_heavy).all(|x| x.thickness < 7.0));
        assert!(!walls.iter().any(|x| x.a == Vec2::new(60.0, 120.0) || x.a == Vec2::new(180.0, 118.0)), "{walls:?}");
        // C, D, F and G stay as before.
        for (a, b) in
            [((100.0, 360.0), (160.0, 360.0)), ((242.25, 60.0), (327.75, 60.0)), ((420.0, 200.0), (420.0, 140.0)), ((400.0, 250.0), (470.0, 250.0))]
        {
            assert!(walls.iter().any(|x| x.a == Vec2::new(a.0, a.1) && x.b == Vec2::new(b.0, b.1)), "{a:?}-{b:?} kept: {walls:?}");
        }
        // A cut wall ending on its body (a tee): it stays, and its end panel with it.
        let (mut walls, mut segs, _) = plan();
        let tee = w((120.0, 3.0), (120.0, 117.0), 4.5);
        segs.extend(faces(&tee, 35));
        walls.push(tee);
        let m = walls.len();
        let mut inside = vec![false; m];
        inside[COUNTER] = true;
        let (dropped, _, _) = drop_light_pen(&mut walls, n, &segs, &vec![false; m], &door, &inside, 0.5, &sizes());
        assert_eq!(dropped, 2, "{walls:?}");
        assert!(walls.iter().any(|x| x.a == Vec2::new(60.0, 120.0)) && walls.iter().any(|x| x.a == Vec2::new(180.0, 118.0)));
        // Kept by the caller (a wall type's thickness): it stays.
        let (mut walls, segs, _) = plan();
        let mut kept = vec![false; n];
        kept[COUNTER] = true;
        let mut inside = vec![false; n];
        inside[COUNTER] = true;
        assert_eq!(drop_light_pen(&mut walls, n, &segs, &kept, &door, &inside, 0.5, &sizes()).0, 2);
        // Hostile: inside flags shorter than the walls are read as outside.
        let (mut walls, segs, _) = plan();
        assert_eq!(drop_light_pen(&mut walls, n, &segs, &vec![false; n], &door, &[], 0.5, &sizes()).0, 2);
    }

    #[test]
    fn a_plan_in_one_pen_or_none_and_pieces_kept_are_left_as_read() {
        let (walls, segs, n_heavy) = plan();
        let n = walls.len();
        // Every line in one pen.
        let one: Vec<Seg> = segs.iter().map(|s| Seg { weight: 25, ..s.clone() }).collect();
        let mut x = walls.clone();
        assert_eq!(drop_light_pen(&mut x, n, &one, &vec![false; n], &[], &[], 0.5, &sizes()).0, 0);
        // No pens known (a drawing with every line by layer).
        let none: Vec<Seg> = segs.iter().map(|s| Seg { weight: 0, ..s.clone() }).collect();
        let mut x = walls.clone();
        assert_eq!(drop_light_pen(&mut x, n, &none, &vec![false; n], &[], &[], 0.5, &sizes()).0, 0);
        // The caller keeps them (a wall type's thickness), or they are not face pairs.
        let mut x = walls.clone();
        assert_eq!(drop_light_pen(&mut x, n, &segs, &vec![true; n], &[], &[], 0.5, &sizes()).0, 0);
        let mut x = walls.clone();
        assert_eq!(drop_light_pen(&mut x, n_heavy, &segs, &vec![false; n], &[], &[], 0.5, &sizes()).0, 0);
        // Hostile sizes and shares.
        let mut x = walls.clone();
        let z = Sizes { room_side: f64::NAN, ..sizes() };
        assert_eq!(drop_light_pen(&mut x, n, &segs, &vec![false; n], &[], &[], 0.5, &z).0, 0);
        let mut x = walls;
        assert_eq!(drop_light_pen(&mut x, n, &segs, &vec![false; n], &[], &[], f64::INFINITY, &sizes()).0, 0);
    }

    /// Q6857, through the plan: a 40' x 30' building of 6" walls and a partition with a door,
    /// drawn in a 0.35 mm pen, and a kitchen's cook line drawn in 0.15 mm: an 8" deep run off the
    /// north wall and another off the partition, joined at a corner. The run meets two wall lines,
    /// so neither the free-standing nor the hung-on-a-wall rule leaves it out; drawn light, it is
    /// no wall. Drawn in the walls' pen, it stays (the plan's choice); on a print sorted onto a
    /// wall layer (`A-WALL`, the import's cut lines) it is weighed the same (Q6909).
    #[test]
    fn a_cook_line_drawn_light_off_two_walls_is_no_wall() {
        let planned_on = |cook_pen: u16, layer: &str| {
            let mut d = Drawing::new_imperial();
            let mut add = |kind: EntityKind, pen: u16| {
                let h = Handle(d.handseed);
                d.handseed = h.0 + 1;
                let mut e = Entity::new(h, kind);
                e.common.layer = layer.into();
                e.common.lineweight = cadaddy_doc::Lineweight::Mm100(pen);
                d.model.push(e);
            };
            let line =
                |a: (f64, f64), b: (f64, f64)| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) });
            let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
                EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                    vertices: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                        .iter()
                        .map(|&(x, y)| cadaddy_geom::PolyVertex { p: Vec2::new(x, y), bulge: 0.0, start_width: 0.0, end_width: 0.0 })
                        .collect(),
                    closed: true,
                    const_width: 0.0,
                    elevation: 0.0,
                    plinegen: false,
                })
            };
            add(rect(0.0, 0.0, 480.0, 360.0), 35);
            add(rect(6.0, 6.0, 474.0, 354.0), 35);
            for x in [237.75, 242.25] {
                add(line((x, 6.0), (x, 150.0)), 35);
                add(line((x, 186.0), (x, 354.0)), 35);
            }
            add(
                EntityKind::Arc(cadaddy_doc::Arc {
                    center: Vec3::new(240.0, 150.0, 0.0),
                    radius: 36.0,
                    start: 0.0,
                    end: std::f64::consts::FRAC_PI_2,
                }),
                35,
            );
            // The cook line: down from the north wall at x 300..308 to y 300, then west along y
            // 300..308 to the partition.
            for (a, b) in [
                ((300.0, 354.0), (300.0, 308.0)),
                ((308.0, 354.0), (308.0, 300.0)),
                ((308.0, 300.0), (242.25, 300.0)),
                ((300.0, 308.0), (242.25, 308.0)),
            ] {
                add(line(a, b), cook_pen);
            }
            let rules: Rules = serde_json::from_value(json!({
                "units_per_foot": 12,
                "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
                "layers": [{"layer": layer, "kind": "wall"}]
            }))
            .unwrap();
            let level = rules.levels[0].clone();
            let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: None };
            let mut notes = Vec::new();
            let walls = plan_level(&d, &g, &level, 12.0, &mut notes).walls;
            (walls, notes)
        };
        // A print on one layer.
        let planned = |cook_pen: u16| planned_on(cook_pen, "0");
        let cook = |walls: &[PlanWall]| {
            walls
                .iter()
                .filter(|x| {
                    let m = x.a.mid(x.b);
                    m.x > 245.0 && m.x < 470.0 && m.y > 290.0 && m.y < 350.0 && (x.thickness - 8.0).abs() < 0.5
                })
                .count()
        };
        let (walls, notes) = planned(15);
        let listed = || {
            walls
                .iter()
                .map(|x| format!("({:.1},{:.1})-({:.1},{:.1}) t={:.2}", x.a.x, x.a.y, x.b.x, x.b.y, x.thickness))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(cook(&walls), 0, "{}\n{notes:?}", listed());
        assert!(notes.iter().any(|n| n.contains("drawn lighter than the plan's walls (its wall pen 0.35 mm)")), "{notes:?}");
        // The shell's four walls and the partition's two pieces stay.
        assert_eq!(walls.iter().filter(|x| (x.thickness - 6.0).abs() < 0.1 && x.a.dist(x.b) > 300.0).count(), 4, "{}", listed());
        assert_eq!(walls.iter().filter(|x| (x.thickness - 4.5).abs() < 0.1).count(), 2, "{}", listed());
        // In the walls' pen it is the plan's wall: kept.
        let (walls, notes) = planned(35);
        assert_eq!(cook(&walls), 2, "{notes:?}");
        // On a sorted print's wall layer: weighed the same (Q6909: the import sorts by pen, and a
        // light line there is still below the cut).
        let (walls, notes) = planned_on(15, cadaddy_io::pdf_read::content_wall_layer());
        assert_eq!(cook(&walls), 0, "{notes:?}");
    }
}
