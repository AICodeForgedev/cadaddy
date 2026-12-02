//! Wall pieces standing free inside the building are equipment, not walls (Q6637).
//!
//! A kitchen's shelving, prep tables, cook line and walk-in equipment, a store's fixtures, a
//! column's box, drawn on the floor plan as small outlines a few inches to a foot and a half
//! deep, pair up like a wall's faces. A wall runs between other walls, the outside or a door: at
//! least one of its ends meets another wall (its corner or its tee), carries on in line across an
//! opening, or holds a door. A group of pieces none of whose ends does any of that, small, and
//! inside the building clear of its outside walls, walling in no room, is the equipment or casework drawn there:
//! left out of the walls (its linework stays for the equipment readers), counted in the notes.
//!
//! Most of a kitchen's equipment stands against a wall, not free (Q6670): the cook line on the
//! back wall, shelving off a partition, a box drawn against a wall. Read as walls they are
//! stubs hung off a real wall by one end, their other end free in the room, and small outlines
//! whose sides meet one wall. [`drop_hung_on_walls`] leaves those out too: a group of short
//! pieces (each under a room's side) that meets the other walls on one wall line only, whose free
//! ends have no wall ahead of them or door within an opening's width, small, holding no door and
//! no room name, none of it a wall type's thickness, a wall a type mark names or filled solid (a
//! cut wall's poché: the caller keeps those). Wing walls at a
//! door, jambs, pieces carrying another wall (a tee into them), pieces in line with a wall across
//! an opening and closets with their doors stay.
//!
//! The sizes are rule data (`wallcheck.json`).

use cadaddy_geom::Vec2;

use super::{PlanWall, WallGrid, root, seg_dist};

/// Pieces whose ends this many degrees or more apart in direction meet as a corner or a tee;
/// closer, they run the same way (in line, or side by side).
const CORNER_DEG: f64 = 20.0;
/// Pieces within this many degrees run in line across an opening.
const IN_LINE_DEG: f64 = 3.0;
/// Two pieces in line are one wall's across an opening when the thinner is at least this share
/// of the thicker (a wall's one type either side of a door; a shelf in line with a wall is not).
const IN_LINE_THICK_SHARE: f64 = 0.66;
/// How far past a wall's body an end may stop and still meet it, inches (an end read short of
/// the face it meets).
const MEET_SLACK_IN: f64 = 3.0;
/// How far from a door's hinge or the ends of its swing a wall's end holds it, inches, past
/// half the wall's thickness.
const DOOR_REACH_IN: f64 = 6.0;
/// Walls weighed at most (a level; hostile drawings): more and nothing is dropped.
const MAX_WALLS: usize = 20_000;
/// Pairs compared at most.
const MAX_COMPARED: usize = 20_000_000;

/// The sizes the rule uses, drawing units.
pub(super) struct Sizes {
    /// A group of free pieces at most this long on its longest side is equipment.
    pub max_side: f64,
    /// It stands at least this far inside the building's outside walls.
    pub shell_clear: f64,
    /// A group walling in a room at least this across both ways is the room's walls.
    pub room_min: f64,
    /// Two pieces in line across a gap of at most this are one wall across an opening.
    pub max_opening: f64,
    /// A corner post between two walls' ends (they meet across it).
    pub corner_post: f64,
    /// The side of the smallest room (a piece hung on a wall shorter than this, and a group no
    /// wider, may be equipment).
    pub room_side: f64,
    /// An opening's width: a hung piece's free end this close to a wall ahead of it, or to a
    /// door, is a wall leaving a way through.
    pub free_end_clear: f64,
    /// Drawing units an inch.
    pub k: f64,
}

/// Whether the end `p` of `w` meets `o`: on (or just short of) its body, turning a corner or
/// making a tee with it; or at its end across a corner post.
pub(super) fn end_meets(p: Vec2, w: &PlanWall, o: &PlanWall, z: &Sizes) -> bool {
    let (dw, d_o) = (w.b - w.a, o.b - o.a);
    let (lw, lo) = (dw.len(), d_o.len());
    if lw <= 1e-9 || lo <= 1e-9 {
        return false;
    }
    let sin = (dw.cross(d_o) / (lw * lo)).abs();
    if sin < CORNER_DEG.to_radians().sin() {
        return false;
    }
    let reach = 0.5 * (w.thickness + o.thickness) + MEET_SLACK_IN * z.k;
    seg_dist(p, o.a, o.b) <= reach || o.a.dist(p).min(o.b.dist(p)) <= reach + z.corner_post
}

/// Whether two pieces' bodies cross (an X of walls, each running through the other).
pub(super) fn crosses(w: &PlanWall, o: &PlanWall) -> bool {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    side(o.a, o.b, w.a) * side(o.a, o.b, w.b) < 0.0 && side(w.a, w.b, o.a) * side(w.a, w.b, o.b) < 0.0
}

/// Whether `w` and `o` run in line, one wall either side of an opening: the same way, on one
/// line, of about one thickness, the gap between their nearest ends at most an opening. Some
/// with the opening's ends (`w`'s end and `o`'s facing it; none where they overlap).
fn in_line(w: &PlanWall, o: &PlanWall, z: &Sizes) -> Option<Option<(Vec2, Vec2)>> {
    let (dw, d_o) = (w.b - w.a, o.b - o.a);
    let (lw, lo) = (dw.len(), d_o.len());
    if lw <= 1e-9 || lo <= 1e-9 {
        return None;
    }
    let (thin, thick) = (w.thickness.min(o.thickness), w.thickness.max(o.thickness));
    if !(thick > 0.0 && thin >= IN_LINE_THICK_SHARE * thick) {
        return None;
    }
    let u = dw * (1.0 / lw);
    if (u.cross(d_o) / lo).abs() > IN_LINE_DEG.to_radians().sin() {
        return None;
    }
    let n = u.perp();
    let off = |p: Vec2| n.dot(p - w.a).abs();
    if off(o.a).max(off(o.b)) > 0.5 * thick + z.k {
        return None;
    }
    // Along `w`: `o` starts past its end or ends before its start, within an opening.
    let (sa, sb) = (u.dot(o.a - w.a), u.dot(o.b - w.a));
    let (near, s0, s1) = if sa <= sb { (o.a, sa, sb) } else { (o.b, sb, sa) };
    let far = if sa <= sb { o.b } else { o.a };
    if s0 >= lw {
        (s0 - lw <= z.max_opening).then_some(Some((w.b, near)))
    } else if s1 <= 0.0 {
        (-s1 <= z.max_opening).then_some(Some((far, w.a)))
    } else {
        Some(None)
    }
}

/// Whether the pieces `members` of `walls` wall in a room at least `room_min` across both ways
/// (a shaft, a closet, a walk-in: walls on three sides or more of the middle of their extents);
/// shelving in a row or an L walls in nothing.
fn walls_in_a_room(walls: &[PlanWall], members: &[usize], room_min: f64) -> bool {
    let ws: Vec<&PlanWall> = members.iter().filter_map(|&i| walls.get(i)).collect();
    if ws.len() < 3 {
        return false;
    }
    let Some(long) = ws.iter().max_by(|a, b| a.a.dist(a.b).total_cmp(&b.a.dist(b.b))) else { return false };
    let len = long.a.dist(long.b);
    if len <= 1e-9 {
        return false;
    }
    let u = (long.b - long.a) * (1.0 / len);
    let n = u.perp();
    // Its extents along its own two ways.
    let span = |d: Vec2| {
        let (lo, hi) =
            ws.iter().flat_map(|w| [d.dot(w.a), d.dot(w.b)]).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
        (lo, hi)
    };
    let ((u0, u1), (n0, n1)) = (span(u), span(n));
    if u1 - u0 < room_min || n1 - n0 < room_min {
        return false;
    }
    let c = u * (0.5 * (u0 + u1)) + n * (0.5 * (n0 + n1));
    // A ray from the middle each way: does it pass through one of the pieces?
    let hits = |d: Vec2| {
        ws.iter().any(|w| {
            let e = w.b - w.a;
            let den = d.cross(e);
            if den.abs() <= 1e-12 {
                return false;
            }
            let t = (w.a - c).cross(e) / den;
            let s = (w.a - c).cross(d) / den;
            t > 0.0 && (0.0..=1.0).contains(&s)
        })
    };
    [u, u * -1.0, n, n * -1.0].into_iter().filter(|d| hits(*d)).count() >= 3
}

/// Drops the groups of wall pieces among `walls[..droppable]` that stand free inside the
/// building (see the module). `doors`: each door or window's hinge (or insertion point) and its
/// swing's ends. The walls at `droppable` and after (single-line walls, jambs) are never dropped,
/// and a group joined to one stays. Returns how many pieces were dropped and their length.
pub(super) fn drop_free_standing(walls: &mut Vec<PlanWall>, droppable: usize, doors: &[Vec2], z: &Sizes) -> (usize, f64) {
    let n = walls.len();
    let droppable = droppable.min(n);
    let sizes_ok = [z.max_side, z.shell_clear, z.room_min, z.max_opening, z.corner_post, z.k].iter().all(|v| v.is_finite() && *v >= 0.0);
    if !(4..=MAX_WALLS).contains(&n) || droppable == 0 || !sizes_ok || z.max_side <= 0.0 || z.k <= 0.0 {
        return (0, 0.0);
    }
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    // Cells about a corner's reach wide: each end looks in its own cell, and along its line out
    // to an opening's width for a piece in line.
    let cell = (2.0 * max_thick + z.corner_post + MEET_SLACK_IN * z.k).max(12.0 * z.k);
    let grid = WallGrid::build(walls, cell);
    let mut parent: Vec<usize> = (0..n).collect();
    let mut compared = 0usize;
    // The openings between pieces in line: each its ends, thickness and a piece of its wall. A
    // wall ending on one (running up to a wide opening between two lined-up walls) meets them.
    let mut bridges: Vec<(Vec2, Vec2, f64, usize)> = Vec::new();
    let join = |parent: &mut Vec<usize>, i: usize, j: usize| {
        let (ri, rj) = (root(parent, i), root(parent, j));
        if ri != rj
            && let Some(x) = parent.get_mut(ri)
        {
            *x = rj;
        }
    };
    for i in 0..n {
        let Some(w) = walls.get(i) else { continue };
        let len = w.a.dist(w.b);
        if len <= 1e-9 {
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        // The cells round each end, and along the line past it to an opening's width.
        let steps = (z.max_opening / cell).ceil().clamp(0.0, 64.0) as usize;
        let mut near: Vec<usize> = Vec::new();
        for (p, out) in [(w.a, u * -1.0), (w.b, u)] {
            for s in 0..=steps {
                near.extend_from_slice(grid.at(p + out * (s as f64 * cell)));
            }
        }
        // And along its body (a tee meeting it, a wall crossing it).
        let body_steps = (len / cell).ceil().clamp(0.0, 4096.0) as usize;
        for s in 0..=body_steps {
            near.extend_from_slice(grid.at(w.a + u * (s as f64 * cell).min(len)));
        }
        near.sort_unstable();
        near.dedup();
        for j in near {
            if j <= i {
                continue;
            }
            compared += 1;
            if compared > MAX_COMPARED {
                return (0, 0.0);
            }
            let Some(o) = walls.get(j) else { continue };
            let lined = in_line(w, o, z);
            if let Some(Some((a, b))) = lined
                && bridges.len() < MAX_WALLS
            {
                bridges.push((a, b, w.thickness.max(o.thickness), i));
            }
            let meets = lined.is_some()
                || end_meets(w.a, w, o, z)
                || end_meets(w.b, w, o, z)
                || end_meets(o.a, o, w, z)
                || end_meets(o.b, o, w, z)
                || crosses(w, o);
            if meets {
                join(&mut parent, i, j);
            }
        }
    }
    if !bridges.is_empty() {
        let bgrid = WallGrid::of(bridges.iter().map(|b| (b.0, b.1)), cell);
        for i in 0..n {
            let Some(w) = walls.get(i) else { continue };
            for p in [w.a, w.b] {
                for &bi in bgrid.at(p) {
                    let Some(&(a, b, t, j)) = bridges.get(bi) else { continue };
                    let opening = PlanWall { a, b, thickness: t, ..w.clone() };
                    if end_meets(p, w, &opening, z) && seg_dist(p, a, b) <= 0.5 * (w.thickness + t) + MEET_SLACK_IN * z.k {
                        join(&mut parent, i, j);
                    }
                }
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| root(&mut parent, i)).collect();
    let door_grid = WallGrid::of(doors.iter().take(MAX_WALLS * 4).map(|d| (*d, *d)), cell);
    // Each group: its length, its extents, whether a door holds it, whether all of it may go.
    struct Group {
        length: f64,
        lo: Vec2,
        hi: Vec2,
        held: bool,
        droppable: bool,
        members: Vec<usize>,
    }
    let mut groups: std::collections::HashMap<usize, Group> = std::collections::HashMap::new();
    for (i, w) in walls.iter().enumerate() {
        let r = roots.get(i).copied().unwrap_or(i);
        let half = 0.5 * w.thickness;
        let g = groups.entry(r).or_insert(Group {
            length: 0.0,
            lo: Vec2::new(f64::INFINITY, f64::INFINITY),
            hi: Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
            held: false,
            droppable: true,
            members: Vec::new(),
        });
        g.members.push(i);
        g.length += w.a.dist(w.b);
        g.lo = g.lo.min(w.a.min(w.b) - Vec2::new(half, half));
        g.hi = g.hi.max(w.a.max(w.b) + Vec2::new(half, half));
        g.droppable &= i < droppable && w.edit.is_none() && w.basis.is_none();
        let reach = half + DOOR_REACH_IN * z.k;
        g.held |= [w.a, w.b].iter().any(|p| door_grid.at(*p).iter().any(|&d| doors.get(d).is_some_and(|d| d.dist(*p) <= reach)));
    }
    // The building: the longest group. Free groups stand inside it, clear of its outside.
    let Some((&main, building)) = groups.iter().max_by(|a, b| a.1.length.total_cmp(&b.1.length)) else { return (0, 0.0) };
    let (blo, bhi) = (building.lo + Vec2::new(z.shell_clear, z.shell_clear), building.hi - Vec2::new(z.shell_clear, z.shell_clear));
    if !(blo.x < bhi.x && blo.y < bhi.y) {
        return (0, 0.0);
    }
    let free = |r: usize| {
        r != main
            && groups.get(&r).is_some_and(|g| {
                g.droppable
                    && !g.held
                    && !walls_in_a_room(walls, &g.members, z.room_min)
                    && (g.hi.x - g.lo.x).max(g.hi.y - g.lo.y) <= z.max_side
                    && g.lo.x >= blo.x
                    && g.lo.y >= blo.y
                    && g.hi.x <= bhi.x
                    && g.hi.y <= bhi.y
            })
    };
    let free: std::collections::HashSet<usize> = groups.keys().copied().filter(|&r| free(r)).collect();
    let mut dropped = (0usize, 0.0f64);
    let mut i = 0usize;
    walls.retain(|w| {
        let gone = roots.get(i).is_some_and(|r| free.contains(r));
        i += 1;
        if gone {
            dropped.0 += 1;
            dropped.1 += w.a.dist(w.b);
        }
        !gone
    });
    dropped
}

/// Two pieces in line across a gap at least this wide (inches) stand either side of an opening;
/// closer, they are one run (shelving units side by side).
const OPENING_MIN_IN: f64 = 24.0;
/// A wall ahead of a free end: its nearest point within this share of straight on (cos 45°).
const AHEAD_COS: f64 = 0.7;

/// How a short piece meets one of the walls that stay.
#[derive(Clone, Copy, PartialEq)]
enum Touch {
    /// It hangs on the wall: its end on the wall's body, or at the wall's end round a corner.
    Hung,
    /// The wall needs it: the wall ends on its body (a tee), it crosses the wall, runs in line
    /// with it, or ends on the line of an opening.
    Carries,
}

/// How piece `w` (short) meets the wall `o` that stays, if it does.
fn touch(w: &PlanWall, o: &PlanWall, z: &Sizes) -> Option<Touch> {
    if in_line(w, o, z).is_some() || crosses(w, o) {
        return Some(Touch::Carries);
    }
    let reach = 0.5 * (w.thickness + o.thickness) + MEET_SLACK_IN * z.k;
    // The wall's end on `w`'s body, away from `w`'s ends: a tee into it.
    if [o.a, o.b].into_iter().any(|p| end_meets(p, o, w, z) && w.a.dist(p).min(w.b.dist(p)) > reach + z.corner_post) {
        return Some(Touch::Carries);
    }
    let hung = end_meets(w.a, w, o, z) || end_meets(w.b, w, o, z) || end_meets(o.a, o, w, z) || end_meets(o.b, o, w, z);
    (hung || beside(w, o, z)).then_some(Touch::Hung)
}

/// Whether the short piece `w` lies along `o`'s face: the same way, its faces touching `o`'s,
/// at least half of it beside `o` (a shelf or a counter drawn against the wall).
fn beside(w: &PlanWall, o: &PlanWall, z: &Sizes) -> bool {
    let (lw, lo) = (w.a.dist(w.b), o.a.dist(o.b));
    if lw <= 1e-9 || lo <= 1e-9 {
        return false;
    }
    let u = (o.b - o.a) * (1.0 / lo);
    if (u.cross((w.b - w.a) * (1.0 / lw))).abs() > IN_LINE_DEG.to_radians().sin() {
        return false;
    }
    let off = u.perp().dot(w.a.mid(w.b) - o.a).abs();
    let (s0, s1) = (u.dot(w.a - o.a), u.dot(w.b - o.a));
    let along = s0.max(s1).min(lo) - s0.min(s1).max(0.0);
    off <= 0.5 * (w.thickness + o.thickness) + MEET_SLACK_IN * z.k && along >= 0.5 * lw
}

/// Drops the groups of short pieces among `walls[..droppable]` hung on one wall line inside a
/// room (see the module). `kept`: walls never dropped (by index; a wall type's thickness, a wall a
/// type mark names). `doors`: each door or window's hinge (or insertion point) and its swing's
/// ends. `tags`: the room names on the level. A piece is short under `z.room_side`. Returns how
/// many pieces were dropped and their length.
pub(super) fn drop_hung_on_walls(
    walls: &mut Vec<PlanWall>,
    droppable: usize,
    kept: &[bool],
    doors: &[Vec2],
    tags: &[Vec2],
    z: &Sizes,
) -> (usize, f64) {
    let n = walls.len();
    let droppable = droppable.min(n);
    let sizes = [z.max_side, z.shell_clear, z.room_min, z.max_opening, z.corner_post, z.room_side, z.free_end_clear, z.k];
    if !(4..=MAX_WALLS).contains(&n) || droppable == 0 || !sizes.iter().all(|v| v.is_finite() && *v >= 0.0) || z.room_side <= 0.0 || z.k <= 0.0 {
        return (0, 0.0);
    }
    // The pieces that may go: short, read off the plan's face pairs, nothing keeping them.
    let short: Vec<bool> = walls
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let len = w.a.dist(w.b);
            i < droppable && w.edit.is_none() && w.basis.is_none() && !kept.get(i).copied().unwrap_or(false) && len > 1e-9 && len < z.room_side
        })
        .collect();
    if !short.iter().any(|s| *s) {
        return (0, 0.0);
    }
    let max_thick = walls.iter().map(|w| w.thickness).filter(|t| t.is_finite()).fold(0.0f64, f64::max);
    let cell = (2.0 * max_thick + z.corner_post + MEET_SLACK_IN * z.k).max(12.0 * z.k);
    let grid = WallGrid::build(walls, cell);
    let mut parent: Vec<usize> = (0..n).collect();
    // Each short piece: the staying walls it hangs on, whether a staying wall needs it, and
    // whether each of its ends meets a wall.
    let mut hung_on: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut carries = vec![false; n];
    let mut ends_met = vec![[false; 2]; n];
    let mut compared = 0usize;
    let steps = (z.max_opening / cell).ceil().clamp(0.0, 64.0) as usize;
    for i in (0..n).filter(|&i| short.get(i).copied().unwrap_or(false)) {
        let Some(w) = walls.get(i) else { continue };
        let len = w.a.dist(w.b);
        let u = (w.b - w.a) * (1.0 / len);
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
        for j in near {
            if j == i {
                continue;
            }
            compared += 1;
            if compared > MAX_COMPARED {
                return (0, 0.0);
            }
            let Some(o) = walls.get(j) else { continue };
            // Its ends: on (or at a corner with) any other wall.
            let reach = 0.5 * (w.thickness + o.thickness) + MEET_SLACK_IN * z.k;
            for (e, p) in [w.a, w.b].into_iter().enumerate() {
                if (seg_dist(p, o.a, o.b) <= reach || o.a.dist(p).min(o.b.dist(p)) <= reach + z.corner_post)
                    && let Some(m) = ends_met.get_mut(i).and_then(|m| m.get_mut(e))
                {
                    *m = true;
                }
            }
            if short.get(j).copied().unwrap_or(false) {
                // Two short pieces: one group when they meet; either side of an opening, a wall.
                let lined = in_line(w, o, z);
                if let Some(Some((a, b))) = lined
                    && a.dist(b) >= OPENING_MIN_IN * z.k
                    && let Some(c) = carries.get_mut(i)
                {
                    *c = true;
                }
                if j > i && (lined.is_some() || end_meets(w.a, w, o, z) || end_meets(w.b, w, o, z) || crosses(w, o)) {
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if ri != rj
                        && let Some(x) = parent.get_mut(ri)
                    {
                        *x = rj;
                    }
                }
            } else {
                match touch(w, o, z) {
                    Some(Touch::Carries) => {
                        if let Some(c) = carries.get_mut(i) {
                            *c = true;
                        }
                    }
                    Some(Touch::Hung) => {
                        if let Some(h) = hung_on.get_mut(i)
                            && h.len() < 64
                        {
                            h.push(j);
                        }
                    }
                    None => {}
                }
            }
        }
    }
    // A short piece ending on the line of an opening between two walls in line runs up to it.
    let mut bridges: Vec<(Vec2, Vec2, f64)> = Vec::new();
    for (i, w) in walls.iter().enumerate() {
        if bridges.len() >= MAX_WALLS {
            break;
        }
        let len = w.a.dist(w.b);
        if len <= 1e-9 {
            continue;
        }
        let u = (w.b - w.a) * (1.0 / len);
        let mut near: Vec<usize> = Vec::new();
        for (p, out) in [(w.a, u * -1.0), (w.b, u)] {
            for s in 0..=steps {
                near.extend_from_slice(grid.at(p + out * (s as f64 * cell)));
            }
        }
        near.sort_unstable();
        near.dedup();
        for j in near.into_iter().filter(|&j| j > i) {
            compared += 1;
            if compared > MAX_COMPARED {
                return (0, 0.0);
            }
            let Some(o) = walls.get(j) else { continue };
            if let Some(Some((a, b))) = in_line(w, o, z)
                && a.dist(b) >= OPENING_MIN_IN * z.k
                && bridges.len() < MAX_WALLS
            {
                bridges.push((a, b, w.thickness.max(o.thickness)));
            }
        }
    }
    if !bridges.is_empty() {
        let bgrid = WallGrid::of(bridges.iter().map(|b| (b.0, b.1)), cell);
        for i in (0..n).filter(|&i| short.get(i).copied().unwrap_or(false)) {
            let Some(w) = walls.get(i) else { continue };
            let on_one = [w.a, w.b].into_iter().any(|p| {
                bgrid.at(p).iter().filter_map(|&bi| bridges.get(bi)).any(|&(a, b, t)| {
                    let opening = PlanWall { a, b, thickness: t, ..w.clone() };
                    end_meets(p, w, &opening, z) && seg_dist(p, a, b) <= 0.5 * (w.thickness + t) + MEET_SLACK_IN * z.k
                })
            });
            if on_one && let Some(c) = carries.get_mut(i) {
                *c = true;
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| root(&mut parent, i)).collect();
    let mut groups: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for i in (0..n).filter(|&i| short.get(i).copied().unwrap_or(false)) {
        groups.entry(roots.get(i).copied().unwrap_or(i)).or_default().push(i);
    }
    let reach_cell = (z.free_end_clear + max_thick + DOOR_REACH_IN * z.k).max(cell);
    let wide = WallGrid::build(walls, reach_cell);
    // Cells as wide as the biggest group that may go: a door anywhere in one is in its middle's.
    let door_grid = WallGrid::of(doors.iter().take(MAX_WALLS * 4).map(|d| (*d, *d)), reach_cell.max(z.room_side));
    let tag_grid = WallGrid::of(tags.iter().take(MAX_WALLS * 4).map(|t| (*t, *t)), cell.max(z.room_side));
    let goes = |members: &[usize]| -> bool {
        let ws: Vec<(usize, &PlanWall)> = members.iter().filter_map(|&i| walls.get(i).map(|w| (i, w))).collect();
        if ws.is_empty() || ws.iter().any(|(i, _)| carries.get(*i).copied().unwrap_or(true)) {
            return false;
        }
        // Small: no side of it a room's.
        let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
        for (_, w) in &ws {
            let h = Vec2::new(0.5 * w.thickness, 0.5 * w.thickness);
            lo = lo.min(w.a.min(w.b) - h);
            hi = hi.max(w.a.max(w.b) + h);
        }
        if (hi.x - lo.x).max(hi.y - lo.y) >= z.room_side {
            return false;
        }
        // Hung on the other walls on one wall line only (a corner, two walls across: a room's).
        let on: Vec<usize> = ws.iter().flat_map(|(i, _)| hung_on.get(*i).into_iter().flatten().copied()).collect();
        let Some(first) = on.first().and_then(|&j| walls.get(j)) else { return false };
        let fl = first.a.dist(first.b);
        if fl <= 1e-9 {
            return false;
        }
        let u0 = (first.b - first.a) * (1.0 / fl);
        let one_line = on.iter().filter_map(|&j| walls.get(j)).all(|o| {
            let ol = o.a.dist(o.b);
            let off = |p: Vec2| u0.perp().dot(p - first.a).abs();
            ol > 1e-9
                && (u0.cross((o.b - o.a) * (1.0 / ol))).abs() <= IN_LINE_DEG.to_radians().sin()
                && off(o.a).max(off(o.b)) <= 0.5 * first.thickness.max(o.thickness) + z.k
        });
        if !one_line {
            return false;
        }
        // No door holds it or stands in it, no room's name inside it.
        let held = ws.iter().any(|(_, w)| {
            let reach = 0.5 * w.thickness + DOOR_REACH_IN * z.k;
            [w.a, w.b].iter().any(|p| door_grid.at(*p).iter().filter_map(|&d| doors.get(d)).any(|d| d.dist(*p) <= reach))
        });
        let pad = DOOR_REACH_IN * z.k;
        let inside = |p: &Vec2| p.x >= lo.x - pad && p.x <= hi.x + pad && p.y >= lo.y - pad && p.y <= hi.y + pad;
        let mid = (lo + hi) * 0.5;
        if held
            || door_grid.at(mid).iter().filter_map(|&d| doors.get(d)).any(inside)
            || tag_grid.at(mid).iter().filter_map(|&t| tags.get(t)).any(inside)
        {
            return false;
        }
        // Each free end: no wall ahead of it, and no door, within an opening's width (a wall
        // leaving a way through between its end and another wall).
        ws.iter().all(|&(i, w)| {
            let len = w.a.dist(w.b);
            let u = (w.b - w.a) * (1.0 / len);
            [(w.a, u * -1.0, 0usize), (w.b, u, 1usize)].into_iter().all(|(p, out, e)| {
                if ends_met.get(i).and_then(|m| m.get(e)).copied().unwrap_or(true) {
                    return true;
                }
                let door_near = door_grid.at(p).iter().filter_map(|&d| doors.get(d)).any(|d| d.dist(p) <= z.free_end_clear);
                let wall_ahead = wide.at(p).iter().any(|&j| {
                    if members.contains(&j) {
                        return false;
                    }
                    let Some(o) = walls.get(j) else { return false };
                    let d = o.b - o.a;
                    let l2 = d.dot(d);
                    let t = if l2 > 1e-18 { ((p - o.a).dot(d) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let to = o.a + d * t - p;
                    let dist = to.len();
                    dist - 0.5 * o.thickness <= z.free_end_clear && out.dot(to) >= AHEAD_COS * dist
                });
                !door_near && !wall_ahead
            })
        })
    };
    let gone: std::collections::HashSet<usize> = groups.values().filter(|m| goes(m)).flatten().copied().collect();
    let mut dropped = (0usize, 0.0f64);
    let mut i = 0usize;
    walls.retain(|w| {
        let g = gone.contains(&i);
        i += 1;
        if g {
            dropped.0 += 1;
            dropped.1 += w.a.dist(w.b);
        }
        !g
    });
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::Handle;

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

    /// A 40' x 30' shell (6" walls, centrelines), a partition across it with a door gap.
    fn shell() -> Vec<PlanWall> {
        vec![
            w((0.0, 0.0), (480.0, 0.0), 6.0),
            w((480.0, 0.0), (480.0, 360.0), 6.0),
            w((480.0, 360.0), (0.0, 360.0), 6.0),
            w((0.0, 360.0), (0.0, 0.0), 6.0),
            // The partition at x = 240, broken for a 3' door at y 150..186.
            w((240.0, 3.0), (240.0, 150.0), 4.5),
            w((240.0, 186.0), (240.0, 357.0), 4.5),
        ]
    }

    #[test]
    fn shelving_standing_free_in_a_room_is_no_wall() {
        let mut walls = shell();
        let real = walls.len();
        // Shelving: an 18" x 4' unit, an L of two 12" units meeting at a corner, three 2'
        // units in a row; a 6" x 30" filled box (a column's casing, a piece of equipment).
        walls.push(w((300.0, 100.0), (348.0, 100.0), 18.0));
        walls.push(w((300.0, 200.0), (360.0, 200.0), 12.0));
        walls.push(w((366.0, 194.0), (366.0, 150.0), 12.0));
        for x in [60.0, 90.0, 120.0] {
            walls.push(w((x, 260.0), (x + 24.0, 260.0), 12.0));
        }
        walls.push(w((150.0, 80.0), (150.0, 110.0), 6.0));
        let n = walls.len();
        let (dropped, length) = drop_free_standing(&mut walls, n, &[], &sizes());
        assert_eq!(dropped, n - real, "{walls:?}");
        assert!((length - (48.0 + 60.0 + 44.0 + 72.0 + 30.0)).abs() < 1e-9, "{length}");
        assert_eq!(walls.len(), real);
    }

    #[test]
    fn a_wall_meeting_another_or_holding_a_door_stays() {
        let mut walls = shell();
        // A stub off the partition (a tee), a closet's two walls off the shell's north wall,
        // a wall in line with the partition across a 4' opening, a stub holding a door.
        walls.push(w((242.25, 60.0), (300.0, 60.0), 4.5));
        walls.push(w((400.0, 357.0), (400.0, 300.0), 4.5));
        walls.push(w((400.0, 300.0), (440.0, 300.0), 4.5));
        walls.push(w((100.0, 3.0), (100.0, 80.0), 4.5));
        walls.push(w((100.0, 128.0), (100.0, 200.0), 4.5));
        walls.push(w((160.0, 200.0), (160.0, 260.0), 4.5));
        let n = walls.len();
        let door = [Vec2::new(162.0, 262.0)];
        assert_eq!(drop_free_standing(&mut walls, n, &door, &sizes()).0, 0, "{walls:?}");
        // A wall ending on the line of a wide opening between two lined-up walls runs up to it.
        walls.push(w((3.0, 300.0), (60.0, 300.0), 4.5));
        walls.push(w((180.0, 300.0), (237.75, 300.0), 4.5));
        walls.push(w((120.0, 300.0), (120.0, 230.0), 4.5));
        let n = walls.len();
        assert_eq!(drop_free_standing(&mut walls, n, &door, &sizes()).0, 0, "{walls:?}");
        // Without its door, the stub goes; the rest are joined to the building.
        assert_eq!(drop_free_standing(&mut walls, n, &[], &sizes()).0, 1);
        assert_eq!(walls.len(), n - 1);
    }

    #[test]
    fn free_pieces_by_the_shell_long_ones_and_kept_walls_stay() {
        let mut walls = shell();
        // A piece just inside the outside wall, along it (by the shell: part of the outside,
        // a furring wall, not a room's equipment).
        walls.push(w((10.0, 100.0), (10.0, 140.0), 6.0));
        // A free wall longer than equipment (a screen wall across a room).
        walls.push(w((300.0, 120.0), (300.0, 320.0), 6.0));
        // A free piece the caller keeps (a single-line wall, a jamb).
        walls.push(w((60.0, 100.0), (100.0, 100.0), 6.0));
        let n = walls.len();
        assert_eq!(drop_free_standing(&mut walls, n - 1, &[], &sizes()).0, 0, "{walls:?}");
    }

    #[test]
    fn a_shaft_or_closet_standing_free_walls_in_a_room_and_stays() {
        let mut walls = shell();
        // A 7' x 6' shaft of 8" walls, its east side open; a 2' x 2' box of 3" walls (equipment).
        walls.push(w((300.0, 100.0), (384.0, 100.0), 8.0));
        walls.push(w((300.0, 172.0), (384.0, 172.0), 8.0));
        walls.push(w((300.0, 100.0), (300.0, 172.0), 8.0));
        walls.push(w((100.0, 100.0), (124.0, 100.0), 3.0));
        walls.push(w((100.0, 124.0), (124.0, 124.0), 3.0));
        walls.push(w((100.0, 100.0), (100.0, 124.0), 3.0));
        walls.push(w((124.0, 100.0), (124.0, 124.0), 3.0));
        let n = walls.len();
        assert_eq!(drop_free_standing(&mut walls, n, &[], &sizes()).0, 4, "{walls:?}");
        assert_eq!(walls.len(), n - 4);
        assert!(walls.iter().any(|x| x.a == Vec2::new(300.0, 100.0)));
    }

    /// Q6670: a kitchen's equipment against the walls (each piece joined to a wall).
    fn hung_equipment() -> Vec<PlanWall> {
        vec![
            // Three 12" x 30" units off the north wall, their front ends free.
            w((300.0, 357.0), (300.0, 327.0), 12.0),
            w((330.0, 357.0), (330.0, 327.0), 12.0),
            w((360.0, 357.0), (360.0, 327.0), 12.0),
            // A 12" filled block 34" out from the south wall.
            w((306.0, 3.0), (306.0, 37.0), 12.0),
            // A 4' x 5' box of 4" sides against the east wall (its back the wall).
            w((477.0, 92.0), (432.0, 92.0), 4.0),
            w((432.0, 92.0), (432.0, 148.0), 4.0),
            w((432.0, 148.0), (477.0, 148.0), 4.0),
            // An L off the partition: out 3', then 2' along it.
            w((242.25, 250.0), (278.0, 250.0), 8.0),
            w((278.0, 250.0), (278.0, 226.0), 8.0),
            // An 18" shelf 4' long along the north wall's face.
            w((400.0, 345.0), (448.0, 345.0), 18.0),
        ]
    }

    #[test]
    fn equipment_hung_on_one_wall_is_no_wall() {
        let mut walls = shell();
        let real = walls.len();
        walls.extend(hung_equipment());
        let n = walls.len();
        // The pass standing free leaves them all (each meets a wall).
        assert_eq!(drop_free_standing(&mut walls.clone(), n, &[], &sizes()).0, 0);
        let (dropped, length) = drop_hung_on_walls(&mut walls, n, &vec![false; n], &[], &[], &sizes());
        assert_eq!(dropped, n - real, "{walls:?}");
        assert!((length - (90.0 + 34.0 + 45.0 + 56.0 + 45.0 + 35.75 + 24.0 + 48.0)).abs() < 1e-6, "{length}");
        assert_eq!(walls.len(), real);
        // Hostile sizes: nothing.
        let mut walls = shell();
        walls.extend(hung_equipment());
        let mut z = sizes();
        z.room_side = f64::NAN;
        assert_eq!(drop_hung_on_walls(&mut walls, n, &vec![false; n], &[], &[], &z).0, 0);
        z = sizes();
        z.free_end_clear = -1.0;
        assert_eq!(drop_hung_on_walls(&mut walls, n, &vec![false; n], &[], &[], &z).0, 0);
    }

    #[test]
    fn real_stubs_and_small_rooms_against_a_wall_stay() {
        let mut walls = shell();
        let real = walls.len();
        // 1. A wing wall holding a door at its free end.
        walls.push(w((200.0, 3.0), (200.0, 48.0), 4.5));
        // 2. A stub leaving a 30" way through to a wall ahead of it (a doorway with no door drawn).
        walls.push(w((3.0, 200.0), (60.0, 200.0), 4.5));
        walls.push(w((90.0, 120.0), (90.0, 357.0), 4.5));
        // 3. A closet against the north wall, its front two pieces either side of a 30" opening.
        walls.push(w((300.0, 357.0), (300.0, 300.0), 4.5));
        walls.push(w((360.0, 357.0), (360.0, 300.0), 4.5));
        walls.push(w((300.0, 300.0), (315.0, 300.0), 4.5));
        walls.push(w((345.0, 300.0), (360.0, 300.0), 4.5));
        // 4. A small room against the east wall with its name inside, no door drawn.
        walls.push(w((477.0, 100.0), (420.0, 100.0), 4.5));
        walls.push(w((420.0, 100.0), (420.0, 160.0), 4.5));
        walls.push(w((420.0, 160.0), (477.0, 160.0), 4.5));
        // 5. A stub of a legend wall type's thickness.
        let typed = walls.len();
        walls.push(w((300.0, 3.0), (300.0, 60.0), 5.0));
        // 6. A stub a long wall ends on (a tee: the wall needs it).
        walls.push(w((60.0, 3.0), (60.0, 60.0), 4.5));
        walls.push(w((62.25, 35.0), (170.0, 35.0), 4.5));
        // 7. Two short walls closing a corner of the room (hung on two walls).
        walls.push(w((440.0, 3.0), (440.0, 50.0), 4.5));
        walls.push(w((440.0, 50.0), (477.0, 50.0), 4.5));
        // 8. A stub in line with a wall across a 3' opening.
        walls.push(w((160.0, 357.0), (160.0, 300.0), 4.5));
        walls.push(w((160.0, 264.0), (160.0, 140.0), 4.5));
        // 9. A long piece (a room's side) hung on the south wall.
        walls.push(w((340.0, 3.0), (340.0, 110.0), 4.5));
        let n = walls.len();
        let mut kept = vec![false; n];
        kept[typed] = true;
        let doors = [Vec2::new(200.0, 50.0)];
        let tags = [Vec2::new(445.0, 130.0)];
        let (dropped, _) = drop_hung_on_walls(&mut walls, n, &kept, &doors, &tags, &sizes());
        assert_eq!(dropped, 0, "{walls:?}");
        // Without the door, the name and the type, the wing wall, the small room and the typed
        // stub go; the rest stay.
        let (dropped, _) = drop_hung_on_walls(&mut walls, n, &vec![false; n], &[], &[], &sizes());
        assert_eq!(dropped, 5, "{walls:?}");
        assert_eq!(walls.len(), n - 5);
        let gone = [(200.0, 3.0), (477.0, 100.0), (420.0, 100.0), (420.0, 160.0), (300.0, 3.0)].map(|(x, y)| Vec2::new(x, y));
        assert!(!walls.iter().any(|x| gone.contains(&x.a)), "{walls:?}");
        // A piece the caller keeps (past `droppable`: single-line walls, jambs) never goes.
        let mut walls = shell();
        walls.push(w((306.0, 3.0), (306.0, 37.0), 12.0));
        assert_eq!(drop_hung_on_walls(&mut walls, real, &[false; 7], &[], &[], &sizes()).0, 0);
    }

    #[test]
    fn hostile_sizes_drop_nothing() {
        let mut walls = shell();
        walls.push(w((300.0, 100.0), (348.0, 100.0), 18.0));
        let n = walls.len();
        let mut z = sizes();
        z.k = f64::NAN;
        assert_eq!(drop_free_standing(&mut walls, n, &[], &z).0, 0);
        assert_eq!(drop_free_standing(&mut walls[..3].to_vec(), 3, &[], &sizes()).0, 0);
    }
}
