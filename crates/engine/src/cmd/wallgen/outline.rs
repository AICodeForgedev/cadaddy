//! A level's building outline from its walls: the floor plate inside the exterior walls' outside
//! faces (Q6023). An L or U plan's slab is its L or U, not the walls' extents; a court open to
//! the sky stays open. The walls are drawn into a grid, small gaps in them (a door the plan
//! breaks its wall for, a corner that does not quite meet) closed, and the grid flooded from
//! outside: what the flood cannot reach is the building.

use std::collections::VecDeque;

use cadaddy_geom::Vec2;
use cadaddy_walk3d::CirculationKind;

/// A grid cell, feet (when it fits [`MAX_CELLS`]).
const CELL_FT: f64 = 0.25;
/// Most grid cells (a hostile or vast plan gets bigger cells).
const MAX_CELLS: f64 = 4_000_000.0;
/// Gaps in the walls closed, feet (each closes a gap twice as wide); the smallest that encloses
/// the building is used, so a notch wider than its gap stays out.
const CLOSE_FT: [f64; 4] = [1.5, 3.0, 6.0, 10.0];
/// Wider gaps closed when [`CLOSE_FT`]'s do not enclose the building (Q6845: an entry or a
/// storefront the plan draws no wall across): its plate is still traced round its walls, never
/// their extents; the smallest that encloses it is used, as above.
const WIDE_CLOSE_FT: [f64; 3] = [20.0, 30.0, 40.0];
/// A plate traced across [`WIDE_CLOSE_FT`]'s gaps is the building's only when at most this share
/// of its boundary runs with no wall along it (an entry in a face; two walls with their ends
/// open, or a plan with a side missing, are no building).
const MAX_BRIDGED_SHARE: f64 = 0.15;
/// Most cells looked at drawing the walls into the grid.
const MAX_TESTS: usize = 200_000_000;
/// Most rectangles an outline is made of.
const MAX_RECTS: usize = 20_000;

/// A floor plate: rectangles (corners, sheet units) and its boundary edges, each run with the
/// plate on its left (counter-clockwise round the plate).
#[derive(Clone, Debug, Default)]
pub(super) struct Outline {
    pub rects: Vec<[Vec2; 2]>,
    pub edges: Vec<(Vec2, Vec2)>,
}

#[cfg(test)]
impl Outline {
    /// The plate's area, sheet units squared.
    pub fn area(&self) -> f64 {
        self.rects.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum()
    }
}

/// The outline of the building the walls (centreline ends and thickness, sheet units, `upf` per
/// foot) stand round, inside `lo`–`hi` (their faces' extents); none when they do not enclose it.
#[cfg(test)]
pub(super) fn building(walls: &[(Vec2, Vec2, f64)], lo: Vec2, hi: Vec2, upf: f64) -> Option<Outline> {
    building_with(walls, lo, hi, upf, false, &OpenBelow::default()).0
}

/// The spaces a plan labels open to the storey under it ([`building_open`]): each label's
/// insertion point, and the plan's other lines that may edge such a space (a guardrail, a slab
/// edge: centreline ends, sheet units), which are no walls.
#[derive(Clone, Copy, Default)]
pub(super) struct OpenBelow<'a> {
    pub at: &'a [Vec2],
    pub edges: &'a [(Vec2, Vec2)],
}

/// What [`building_open`] did with the spaces labelled open to below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OpenTally {
    /// Spaces left out of the plate.
    pub carved: usize,
    /// Labels on the plate whose space could not be traced to an edge (it gets out to most of the
    /// plate, or is smaller than a room, whatever edges it): the plate keeps its floor there.
    pub missed: usize,
    /// The walls do not close round the building: the plate is their extents less the spaces.
    pub on_extents: bool,
    /// The walls close round the building only across a gap wider than [`CLOSE_FT`]'s
    /// ([`WIDE_CLOSE_FT`]): the plate is traced across it.
    pub bridged: bool,
}

/// [`building`] less the spaces labelled open to the storey under them (`OPEN TO BELOW` at each
/// label of `open`, Q6322): a mezzanine's or an upper floor's plate has no floor there. A space
/// is traced from its label (door gaps closed) inside the walls and the plan's lines that may
/// edge it (Q6397: a guardrail or a slab edge drawn as a line, no wall), else inside the walls
/// alone; one that gets out to most of the plate or is smaller than a room stays floor. When the
/// walls do not close round the building (its open side has no wall), the plate is the walls'
/// extents less the spaces, and none when no space is left out.
pub(super) fn building_open(walls: &[(Vec2, Vec2, f64)], lo: Vec2, hi: Vec2, upf: f64, open: &OpenBelow) -> (Option<Outline>, OpenTally) {
    building_with(walls, lo, hi, upf, false, open)
}

/// [`building`] with every gap up to the widest closed ([`CLOSE_FT`]): the whole building, a
/// corridor open at its ends to the outside included (what may stand in it, not its slab).
pub(super) fn building_whole(walls: &[(Vec2, Vec2, f64)], lo: Vec2, hi: Vec2, upf: f64) -> Option<Outline> {
    building_with(walls, lo, hi, upf, true, &OpenBelow::default()).0
}

/// A group of joined wall pieces smaller than this share of the largest group (by its cells) is
/// part of the loop only when it runs in line with it (Q6735): a canopy's posts, a symbol or a
/// site note's lines outside the face are not.
const STRAY_SHARE: f64 = 0.2;
/// A wall piece in line with a wall of the loop, across a gap of at most this, feet (a window or
/// a storefront between pieces of the face; [`CLOSE_FT`]'s widest closes twice its own), is the
/// loop's.
const IN_LINE_GAP_FT: f64 = 20.0;
/// Pieces this many degrees apart or less run the same way.
const IN_LINE_DEG: f64 = 3.0;
/// Two pieces' centrelines this far apart across them, inches, past half the thicker's
/// thickness, are on one line.
const IN_LINE_OFF_IN: f64 = 3.0;
/// Most piece pairs weighed for being in line (hostile drawings): past it, no more pieces join.
const MAX_IN_LINE_TESTS: usize = 20_000_000;
/// The plate the stray-free walls close round is used when it keeps at least this share of the
/// plate all the walls close round (less: the pieces left out were the building's own).
const LOOP_KEEPS: f64 = 0.9;
/// Strips of the plate narrower than twice this, feet, are no part of the loop (a wall piece
/// hung off the outside face).
const LOOP_STRIP_FT: f64 = 1.0;

/// The lower-left corner of the closed loop of exterior walls the building stands in, for
/// stacking the storeys (Q6735): [`building_whole`]'s plate with the wall pieces not joined to
/// the building's walls left out (a group of touching pieces much smaller than the largest,
/// [`STRAY_SHARE`], that runs in line with none of the loop's walls: a face broken by windows
/// is in line with itself, a canopy's pieces a few feet off it are not) and strips a wall thick
/// hung off its faces trimmed ([`LOOP_STRIP_FT`]). A stray piece outside the face no longer
/// pulls the corner out, and with it the whole storey off the ones above and below. None when
/// the walls do not close round the building.
pub(super) fn loop_corner(walls: &[(Vec2, Vec2, f64)], lo: Vec2, hi: Vec2, upf: f64) -> Option<Vec2> {
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() && upf.is_finite() && upf > 0.0) {
        return None;
    }
    let max_close = CLOSE_FT.last().copied().unwrap_or(0.0) * upf;
    let cell = (CELL_FT * upf).max(((w + 2.0 * max_close) * (h + 2.0 * max_close) / MAX_CELLS).sqrt());
    let margin = (max_close / cell).ceil() as usize + 2;
    let nx = (w / cell).ceil() as usize + 2 * margin;
    let ny = (h / cell).ceil() as usize + 2 * margin;
    if nx as f64 * ny as f64 > MAX_CELLS * 1.5 {
        return None;
    }
    let origin = Vec2::new(lo.x - margin as f64 * cell, lo.y - margin as f64 * cell);
    let wall = raster(walls, origin, cell, nx, ny)?;
    let total = |g: &[bool]| g.iter().filter(|v| **v).count();
    let r = (max_close / cell).ceil() as usize;
    let full = enclosed(&wall, nx, ny, r);
    let (filled, walls_only) = (total(&full), total(&wall));
    // The same test as the shell's: the walls close round a building.
    if filled == 0 || (filled as f64) < 0.25 * (w * h) / (cell * cell) || filled <= walls_only + walls_only / 2 {
        return None;
    }
    let (group, sizes) = wall_groups(&wall, nx, ny);
    let g = Grid { nx, ny, cell, origin };
    let kept = loop_groups(walls, &group, &sizes, g, upf);
    let joined: Vec<bool> = group.iter().map(|k| kept.get(*k).copied().unwrap_or(false)).collect();
    let core = enclosed(&joined, nx, ny, r);
    let plate = if total(&core) as f64 >= LOOP_KEEPS * filled as f64 { core } else { full };
    // Strips a wall thick off the plate (opened: shrunk, then grown back).
    let k = (LOOP_STRIP_FT * upf / cell).ceil() as usize;
    let shrunk: Vec<bool> = grow(&plate.iter().map(|v| !v).collect::<Vec<bool>>(), nx, ny, k).into_iter().map(|v| !v).collect();
    let opened = grow(&shrunk, nx, ny, k).into_iter().zip(&plate).map(|(o, p)| o && *p).collect::<Vec<bool>>();
    let plate = if total(&opened) > 0 { opened } else { plate };
    let (mut i0, mut j0) = (usize::MAX, usize::MAX);
    for (n, _) in plate.iter().enumerate().filter(|(_, v)| **v) {
        i0 = i0.min(n % nx);
        j0 = j0.min(n / nx);
    }
    if i0 == usize::MAX {
        return None;
    }
    Some(Vec2::new((origin.x + i0 as f64 * cell).clamp(lo.x, hi.x), (origin.y + j0 as f64 * cell).clamp(lo.y, hi.y)))
}

/// The groups of touching wall cells (8-connected: pieces joined at a corner or a tee): each
/// cell's group (`usize::MAX` off the walls) and each group's size in cells.
fn wall_groups(wall: &[bool], nx: usize, ny: usize) -> (Vec<usize>, Vec<usize>) {
    let mut group = vec![usize::MAX; wall.len()];
    let mut sizes: Vec<usize> = Vec::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    for start in 0..wall.len() {
        if !wall.get(start).copied().unwrap_or(false) || group.get(start).is_none_or(|g| *g != usize::MAX) {
            continue;
        }
        let id = sizes.len();
        let mut size = 0usize;
        if let Some(g) = group.get_mut(start) {
            *g = id;
        }
        queue.push_back(start);
        while let Some(k) = queue.pop_front() {
            size += 1;
            let (i, j) = (k % nx, k / nx);
            for dj in [-1i64, 0, 1] {
                for di in [-1i64, 0, 1] {
                    let (ii, jj) = (i as i64 + di, j as i64 + dj);
                    if (di == 0 && dj == 0) || ii < 0 || jj < 0 || ii >= nx as i64 || jj >= ny as i64 {
                        continue;
                    }
                    let q = jj as usize * nx + ii as usize;
                    if wall.get(q).copied().unwrap_or(false)
                        && let Some(g) = group.get_mut(q)
                        && *g == usize::MAX
                    {
                        *g = id;
                        queue.push_back(q);
                    }
                }
            }
        }
        sizes.push(size);
    }
    (group, sizes)
}

/// Which wall groups ([`wall_groups`]) are the building's loop: those at least [`STRAY_SHARE`]
/// of the largest, and, in turn, each smaller group a piece of which runs in line with a piece
/// of the loop's across a gap of at most [`IN_LINE_GAP_FT`] (the face's pieces between its
/// windows, one after another from its corners).
fn loop_groups(walls: &[(Vec2, Vec2, f64)], group: &[usize], sizes: &[usize], g: Grid, upf: f64) -> Vec<bool> {
    let largest = sizes.iter().copied().max().unwrap_or(0);
    let mut kept: Vec<bool> = sizes.iter().map(|s| *s as f64 >= STRAY_SHARE * largest as f64).collect();
    // Each piece's group: the cell of its middle.
    let of: Vec<Option<usize>> = walls
        .iter()
        .map(|(a, b, _)| {
            let m = a.mid(*b);
            let (i, j) = (((m.x - g.origin.x) / g.cell).floor(), ((m.y - g.origin.y) / g.cell).floor());
            if !(i >= 0.0 && j >= 0.0 && (i as usize) < g.nx && (j as usize) < g.ny) {
                return None;
            }
            group.get(j as usize * g.nx + i as usize).copied().filter(|k| *k != usize::MAX)
        })
        .collect();
    let (gap, k) = (IN_LINE_GAP_FT * upf, upf / 12.0);
    let in_line = |(a, b, t): &(Vec2, Vec2, f64), (c, d, u): &(Vec2, Vec2, f64)| {
        let (p, q) = (*b - *a, *d - *c);
        let (lp, lq) = (p.len(), q.len());
        if lp <= 1e-9 || lq <= 1e-9 || (p.cross(q) / (lp * lq)).abs() > IN_LINE_DEG.to_radians().sin() {
            return false;
        }
        let dir = p * (1.0 / lp);
        let off = t.max(*u) / 2.0 + IN_LINE_OFF_IN * k;
        if (*c - *a).cross(dir).abs() > off || (*d - *a).cross(dir).abs() > off {
            return false;
        }
        let (s0, s1) = ((*c - *a).dot(dir), (*d - *a).dot(dir));
        let between = s0.min(s1).max(0.0) - s0.max(s1).min(lp);
        between <= gap
    };
    let mut tests = 0usize;
    for _ in 0..sizes.len().min(1_000) {
        let mut grew = false;
        for (wi, w) in walls.iter().enumerate() {
            let Some(gw) = of.get(wi).copied().flatten() else { continue };
            if kept.get(gw).copied().unwrap_or(true) {
                continue;
            }
            for (oi, o) in walls.iter().enumerate() {
                let Some(go) = of.get(oi).copied().flatten() else { continue };
                if go == gw || !kept.get(go).copied().unwrap_or(false) {
                    continue;
                }
                tests += 1;
                if tests > MAX_IN_LINE_TESTS {
                    return kept;
                }
                if in_line(o, w) {
                    if let Some(x) = kept.get_mut(gw) {
                        *x = true;
                    }
                    grew = true;
                    break;
                }
            }
        }
        if !grew {
            break;
        }
    }
    kept
}

fn building_with(walls: &[(Vec2, Vec2, f64)], lo: Vec2, hi: Vec2, upf: f64, whole: bool, open: &OpenBelow) -> (Option<Outline>, OpenTally) {
    let mut tally = OpenTally::default();
    let o = plate_with(walls, lo, hi, upf, whole, false, open, &mut tally);
    (o, tally)
}

/// The plate inside the walls with gaps up to [`CLOSE_FT`]'s closed, else (`wide`, not `whole`)
/// up to [`WIDE_CLOSE_FT`]'s.
#[allow(clippy::too_many_arguments)]
fn plate_with(
    walls: &[(Vec2, Vec2, f64)],
    lo: Vec2,
    hi: Vec2,
    upf: f64,
    whole: bool,
    wide: bool,
    open: &OpenBelow,
    tally: &mut OpenTally,
) -> Option<Outline> {
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() && upf.is_finite() && upf > 0.0) {
        return None;
    }
    let closes: &[f64] = if wide { &WIDE_CLOSE_FT } else { &CLOSE_FT };
    let max_close = closes.last().copied().unwrap_or(0.0) * upf;
    let cell = (CELL_FT * upf).max(((w + 2.0 * max_close) * (h + 2.0 * max_close) / MAX_CELLS).sqrt());
    let margin = (max_close / cell).ceil() as usize + 2;
    let nx = (w / cell).ceil() as usize + 2 * margin;
    let ny = (h / cell).ceil() as usize + 2 * margin;
    if nx as f64 * ny as f64 > MAX_CELLS * 1.5 {
        return None;
    }
    let origin = Vec2::new(lo.x - margin as f64 * cell, lo.y - margin as f64 * cell);
    let wall = raster(walls, origin, cell, nx, ny)?;
    let total = |g: &[bool]| g.iter().filter(|v| **v).count();
    let fills: Vec<Vec<bool>> = closes.iter().map(|r| enclosed(&wall, nx, ny, (r * upf / cell).ceil() as usize)).collect();
    let widest = fills.last().map_or(0, |g| total(g));
    // Nothing enclosed even with the widest gaps closed (walls that stand alone, a plan that is
    // all gap): no outline.
    let walls_only = total(&wall);
    let g = Grid { nx, ny, cell, origin };
    let carve = |fill: &[bool], tally: &mut OpenTally| {
        let edge = if open.edges.is_empty() {
            None
        } else {
            let lines: Vec<(Vec2, Vec2, f64)> = open.edges.iter().take(MAX_OPEN_EDGES).map(|(a, b)| (*a, *b, 0.0)).collect();
            raster(&lines, origin, cell, nx, ny).map(|e| e.iter().zip(&wall).map(|(e, w)| *e || *w).collect::<Vec<bool>>())
        };
        let (f, t) = carve_open(fill, &wall, edge.as_deref(), g, upf, open.at);
        *tally = t;
        f
    };
    let less;
    if widest == 0 || (widest as f64) < 0.25 * (w * h) / (cell * cell) || widest <= walls_only + walls_only / 2 {
        if whole || wide {
            return None;
        }
        // The walls do not close round the building: with a space labelled open to below, its
        // plate is their extents less the space (a mezzanine whose open side has no wall).
        let mut on_extents = None;
        if !open.at.is_empty() {
            let extents: Vec<bool> = (0..nx * ny)
                .map(|k| {
                    let p = Vec2::new(origin.x + ((k % nx) as f64 + 0.5) * cell, origin.y + ((k / nx) as f64 + 0.5) * cell);
                    p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
                })
                .collect();
            let carved = carve(&extents, tally);
            if tally.carved > 0 {
                on_extents = Some(carved);
            }
        }
        match on_extents {
            Some(carved) => less = carved,
            None => {
                // Else closed only across a wider gap (an entry the plan draws no wall across):
                // the plate round the walls across it, not their extents (Q6845).
                let mut t = OpenTally::default();
                let o = plate_with(walls, lo, hi, upf, false, true, open, &mut t);
                if o.is_some() {
                    *tally = OpenTally { bridged: true, ..t };
                }
                return o;
            }
        }
        tally.on_extents = true;
    } else {
        let pick = if whole { fills.len().checked_sub(1)? } else { fills.iter().position(|g| total(g) as f64 >= 0.8 * widest as f64)? };
        let fill = fills.into_iter().nth(pick)?;
        if wide && bridged_share(&fill, &wall, nx, ny) > MAX_BRIDGED_SHARE {
            return None;
        }
        less = if open.at.is_empty() { fill } else { carve(&fill, tally) };
    }
    let fill = &less;
    // The grid's lines on the walls' faces within a cell of them (Q6845): the plate ends at a
    // face, not a cell past it where a wall's end reaches into the next cell.
    let (vertical, horizontal) = faces_of(walls);
    let xs = snapped(&vertical, origin.x, cell, nx, lo.x, hi.x);
    let ys = snapped(&horizontal, origin.y, cell, ny, lo.y, hi.y);
    let x_at = |i: usize| xs.get(i).copied().unwrap_or(hi.x);
    let y_at = |j: usize| ys.get(j).copied().unwrap_or(hi.y);
    let at = |i: usize, j: usize| i < nx && j < ny && fill.get(j * nx + i).copied().unwrap_or(false);
    let mut out = Outline { rects: rects_of(fill, nx, ny, x_at, y_at)?, edges: Vec::new() };
    out.rects.retain(|[a, b]| b.x > a.x && b.y > a.y);
    // Edges: a cell side with no plate across it, joined along its row or column.
    for j in 0..=ny {
        // Below the cells of row j (plate above, none below): runs west to east.
        let mut i = 0;
        while i < nx {
            let edge = |i: usize| at(i, j) != (j > 0 && at(i, j - 1));
            if edge(i) {
                let up = at(i, j);
                let i0 = i;
                while i < nx && edge(i) && at(i, j) == up {
                    i += 1;
                }
                let (a, b) = (Vec2::new(x_at(i0), y_at(j)), Vec2::new(x_at(i), y_at(j)));
                out.edges.push(if up { (a, b) } else { (b, a) });
            } else {
                i += 1;
            }
        }
    }
    for i in 0..=nx {
        let mut j = 0;
        while j < ny {
            let edge = |j: usize| at(i, j) != (i > 0 && at(i - 1, j));
            if edge(j) {
                let right = at(i, j);
                let j0 = j;
                while j < ny && edge(j) && at(i, j) == right {
                    j += 1;
                }
                let (a, b) = (Vec2::new(x_at(i), y_at(j0)), Vec2::new(x_at(i), y_at(j)));
                // Plate to the east: run north to south keeps it on the left.
                out.edges.push(if right { (b, a) } else { (a, b) });
            } else {
                j += 1;
            }
        }
    }
    out.edges.retain(|(a, b)| a.dist(*b) > 0.0);
    (!out.rects.is_empty()).then_some(out)
}

/// A raster's size and place: cells across and up, a cell's side, its corner (sheet units).
#[derive(Clone, Copy)]
struct Grid {
    nx: usize,
    ny: usize,
    cell: f64,
    origin: Vec2,
}

/// The thickest wall round a space open to below, feet: its cells go with the space.
const OPEN_WALL_FT: f64 = 1.5;
/// Most open-to-below labels looked at on one plate.
const MAX_OPEN_LABELS: usize = 64;
/// A space traced open to below that is more of the plate than this got out of its edge (a
/// guardrail drawn as no wall): it stays floor.
const MAX_OPEN_SHARE: f64 = 0.9;

/// Most of the plan's lines looked at as the edges of spaces open to below.
const MAX_OPEN_EDGES: usize = 200_000;
/// How many cells wide an edge line's raster is at most ([`raster`]: within 0.75 of a cell of
/// its line).
const EDGE_LINE_CELLS: usize = 2;

/// The barriers a space open to below is traced in: the cells blocked, and those with door gaps
/// closed ([`DOOR_FT`]).
struct Barrier {
    blocked: Vec<bool>,
    grown: Vec<bool>,
}

/// `fill` (a plate) less the space round each label of `open_at` ([`building_open`]), traced in
/// the walls and the plan's edge lines (`edge`: the walls' cells and the lines', when it has
/// any) first, else in the walls alone; what it did.
fn carve_open(fill: &[bool], wall: &[bool], edge: Option<&[bool]>, g: Grid, upf: f64, open_at: &[Vec2]) -> (Vec<bool>, OpenTally) {
    let Grid { nx, ny, cell, origin } = g;
    let mut out = fill.to_vec();
    let mut tally = OpenTally::default();
    // Every cell left out.
    let mut taken = vec![false; fill.len()];
    let plate = fill.iter().filter(|f| **f).count();
    let r = (DOOR_FT * upf / cell).ceil() as usize;
    let reach = (LABEL_REACH_FT * upf / cell).ceil() as usize;
    // Blocked: a wall (or an edge line), or off the plate.
    let barrier = |lines: &[bool]| {
        let blocked: Vec<bool> = fill.iter().zip(lines).map(|(f, w)| !*f || *w).collect();
        let grown = grow(&blocked, nx, ny, r);
        Barrier { blocked, grown }
    };
    let walls = barrier(wall);
    let edged = edge.map(barrier);
    let min_cells = ROOM_SF.0 * upf * upf / (cell * cell);
    // The space round `k0` traced in `b`, when it is a room's size and not most of the plate.
    let trace = |b: &Barrier, k0: usize| -> Option<Vec<bool>> {
        let start = nearest(&b.blocked, &b.grown, nx, ny, k0, reach)?;
        let mut floor = vec![false; nx * ny];
        let mut queue = VecDeque::from([start]);
        if let Some(f) = floor.get_mut(start) {
            *f = true;
        }
        while let Some(k) = queue.pop_front() {
            let (i, j) = (k % nx, k / nx);
            for (a, b2) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                let q = b2.wrapping_mul(nx).wrapping_add(a);
                if a < nx && b2 < ny && !b.grown.get(q).copied().unwrap_or(true) && floor.get(q) == Some(&false) {
                    if let Some(f) = floor.get_mut(q) {
                        *f = true;
                    }
                    queue.push_back(q);
                }
            }
        }
        // Back out to the walls' faces and the edge lines.
        let mut open: Vec<bool> = grow(&floor, nx, ny, r).into_iter().zip(&b.blocked).map(|(f, b)| f && !*b).collect();
        // The edge lines' own cells along it go with it (a rail's line, a wall face drawn
        // again, a line across it that edges nothing): open beside them, on the plate, no
        // wall. Never further than a line is wide, so the floor past a rail stays.
        let line_in = |q: usize| fill.get(q) == Some(&true) && wall.get(q) == Some(&false) && b.blocked.get(q) == Some(&true);
        for _ in 0..EDGE_LINE_CELLS {
            let beside: Vec<usize> = (0..nx * ny)
                .filter(|&q| line_in(q) && open.get(q) == Some(&false))
                .filter(|&q| {
                    let (i, j) = (q % nx, q / nx);
                    [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)]
                        .iter()
                        .any(|&(a, b2)| a < nx && b2 < ny && open.get(b2 * nx + a) == Some(&true))
                })
                .collect();
            for q in beside {
                if let Some(o) = open.get_mut(q) {
                    *o = true;
                }
            }
        }
        let n = open.iter().filter(|f| **f).count();
        ((n as f64) >= min_cells && n as f64 <= MAX_OPEN_SHARE * plate as f64).then_some(open)
    };
    for at in open_at.iter().take(MAX_OPEN_LABELS) {
        let (fi, fj) = ((at.x - origin.x) / cell, (at.y - origin.y) / cell);
        if !(fi >= 0.0 && fj >= 0.0 && (fi as usize) < nx && (fj as usize) < ny) {
            continue;
        }
        let k0 = fj as usize * nx + fi as usize;
        // A label on a wall or off the plate is no space's; one in a space already left out
        // (a second label in it) is that space's.
        if walls.blocked.get(k0).copied().unwrap_or(true) || taken.get(k0) == Some(&true) {
            continue;
        }
        let Some(open) = edged.as_ref().and_then(|b| trace(b, k0)).or_else(|| trace(&walls, k0)) else {
            tally.missed += 1;
            continue;
        };
        let mut any = false;
        for ((o, f), t) in out.iter_mut().zip(&open).zip(taken.iter_mut()) {
            if *f && *o {
                *o = false;
                *t = true;
                any = true;
            }
        }
        tally.carved += usize::from(any);
    }
    let carved = tally.carved;
    if carved > 0 {
        // The walls round a space left out go with it (the outside wall along an open space is
        // no floor); a wall the floor kept is beside (its edge's guardrail, its own walls) stays.
        let k = (OPEN_WALL_FT * upf / cell).ceil() as usize;
        let floor: Vec<bool> = out.iter().zip(wall).map(|(o, w)| *o && !*w).collect();
        let (near_floor, near_open) = (grow(&floor, nx, ny, k), grow(&taken, nx, ny, k));
        for (q, o) in out.iter_mut().enumerate() {
            if *o && wall.get(q) == Some(&true) && near_open.get(q) == Some(&true) && near_floor.get(q) != Some(&true) {
                *o = false;
            }
        }
    }
    (out, tally)
}

/// The cells of `fill` as rectangles: each row's runs, a run carried up while the rows above
/// repeat it. None past [`MAX_RECTS`].
fn rects_of(fill: &[bool], nx: usize, ny: usize, x_at: impl Fn(usize) -> f64, y_at: impl Fn(usize) -> f64) -> Option<Vec<[Vec2; 2]>> {
    let at = |i: usize, j: usize| i < nx && j < ny && fill.get(j * nx + i).copied().unwrap_or(false);
    let mut rects = Vec::new();
    let mut open: Vec<(usize, usize, usize)> = Vec::new(); // (i0, i1, j0) — still growing
    for j in 0..=ny {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while j < ny && i < nx {
            if at(i, j) {
                let i0 = i;
                while at(i, j) {
                    i += 1;
                }
                runs.push((i0, i));
            } else {
                i += 1;
            }
        }
        let mut next = Vec::new();
        for (i0, i1, j0) in open.drain(..) {
            if let Some(k) = runs.iter().position(|r| *r == (i0, i1)) {
                runs.remove(k);
                next.push((i0, i1, j0));
            } else {
                rects.push([Vec2::new(x_at(i0), y_at(j0)), Vec2::new(x_at(i1), y_at(j))]);
            }
        }
        next.extend(runs.into_iter().map(|(i0, i1)| (i0, i1, j)));
        open = next;
        if rects.len() > MAX_RECTS {
            return None;
        }
    }
    rects.retain(|[a, b]| b.x > a.x && b.y > a.y);
    Some(rects)
}

/// Door gaps closed tracing a space, feet each side: a door up to twice as wide.
const DOOR_FT: f64 = 2.0;
/// How far from its label a space's floor is looked for, feet (a label set against its wall).
const LABEL_REACH_FT: f64 = 3.0;
/// The widest corridor, feet: a wider space a label calls a corridor is traced whole.
const CORRIDOR_FT: f64 = 14.0;
/// How far a corridor's walls may step out along it, feet (a door's alcove does not widen it).
const CORRIDOR_JOG_FT: f64 = 1.0;

/// The floor area a space of the kind can have, square feet: less is a symbol's or a tag's box,
/// more a trace that got out (a stair open to its lobby, a hoistway's door wider than a door).
fn space_sf(kind: CirculationKind) -> (f64, f64) {
    match kind {
        CirculationKind::Hoistway => (20.0, 300.0),
        CirculationKind::Stair => (30.0, 800.0),
        CirculationKind::Corridor => (30.0, 20_000.0),
    }
}

/// The thinnest wall round a hoistway, inches: the shaft's rated walls (masonry, shaft wall); the
/// car drawn inside it is thinner.
const HOISTWAY_WALL_IN: f64 = 4.0;

/// The circulation spaces the labels (kind, centre) name on a storey: each traced on the walls'
/// grid inside the shell (rectangles), its door gaps closed — the hoistways first (on their
/// shaft walls, [`HOISTWAY_WALL_IN`]), then the corridors, then the stairs, each in what those
/// before it leave. A corridor runs along its axis between its walls (through a lobby or a
/// stair's landing it opens onto, not across it), so a stair open to it stays in its own
/// enclosure. Why not, for a label on a wall or in a space already traced, and for a trace
/// bigger or smaller than its kind's ([`space_sf`]).
pub(super) fn spaces(
    walls: &[(Vec2, Vec2, f64)],
    shell: &[[Vec2; 2]],
    upf: f64,
    labels: &[(CirculationKind, Vec2)],
) -> Vec<Result<Vec<[Vec2; 2]>, String>> {
    let mut out = vec![Err("no shell to trace in".to_string()); labels.len()];
    if labels.is_empty() || shell.is_empty() || !(upf.is_finite() && upf > 0.0) {
        return out;
    }
    let lo = Vec2::new(shell.iter().map(|r| r[0].x).fold(f64::INFINITY, f64::min), shell.iter().map(|r| r[0].y).fold(f64::INFINITY, f64::min));
    let hi =
        Vec2::new(shell.iter().map(|r| r[1].x).fold(f64::NEG_INFINITY, f64::max), shell.iter().map(|r| r[1].y).fold(f64::NEG_INFINITY, f64::max));
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return out;
    }
    let cell = (CELL_FT * upf).max((w * h / MAX_CELLS).sqrt());
    let nx = (w / cell).ceil() as usize + 4;
    let ny = (h / cell).ceil() as usize + 4;
    if nx as f64 * ny as f64 > MAX_CELLS * 1.5 {
        return out;
    }
    let origin = Vec2::new(lo.x - 2.0 * cell, lo.y - 2.0 * cell);
    let Some(wall) = raster(walls, origin, cell, nx, ny) else { return out };
    let thick: Vec<(Vec2, Vec2, f64)> = walls.iter().copied().filter(|w| w.2 >= HOISTWAY_WALL_IN * upf / 12.0).collect();
    let Some(shaft_wall) = raster(&thick, origin, cell, nx, ny) else { return out };
    let centre = |i: usize, j: usize| Vec2::new(origin.x + (i as f64 + 0.5) * cell, origin.y + (j as f64 + 0.5) * cell);
    let outside: Vec<bool> = (0..nx * ny)
        .map(|k| {
            let p = centre(k % nx, k / nx);
            !shell.iter().any(|[a, b]| p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y)
        })
        .collect();
    // Blocked: a wall, outside the shell, or a space already traced; for a hoistway, its shaft's
    // walls only.
    let mut blocked: Vec<bool> = wall.iter().zip(&outside).map(|(w, o)| *w || *o).collect();
    let mut shaft_blocked: Vec<bool> = shaft_wall.iter().zip(&outside).map(|(w, o)| *w || *o).collect();
    let r = (DOOR_FT * upf / cell).ceil() as usize;
    let reach = (LABEL_REACH_FT * upf / cell).ceil() as usize;
    let jog = (CORRIDOR_JOG_FT * upf / cell).ceil() as usize;
    let sf = cell * cell / (upf * upf);
    let x_at = |i: usize| origin.x + i as f64 * cell;
    let y_at = |j: usize| origin.y + j as f64 * cell;
    let rank = |k: CirculationKind| match k {
        CirculationKind::Hoistway => 0,
        CirculationKind::Corridor => 1,
        CirculationKind::Stair => 2,
    };
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|i| labels.get(*i).map_or(3, |l| rank(l.0)));
    for n in order {
        let Some(&(kind, at)) = labels.get(n) else { continue };
        let Some(o) = out.get_mut(n) else { continue };
        let (i0, j0) = ((at.x - origin.x) / cell, (at.y - origin.y) / cell);
        if !(i0 >= 0.0 && j0 >= 0.0 && (i0 as usize) < nx && (j0 as usize) < ny) {
            *o = Err("outside the shell".into());
            continue;
        }
        let k0 = j0 as usize * nx + i0 as usize;
        let (here, walls_here) = if kind == CirculationKind::Hoistway { (&shaft_blocked, &shaft_wall) } else { (&blocked, &wall) };
        if here.get(k0).copied().unwrap_or(true) {
            *o = Err(if outside.get(k0).copied().unwrap_or(true) {
                "outside the shell"
            } else if walls_here.get(k0).copied().unwrap_or(true) {
                "on a wall"
            } else {
                "in a space already traced"
            }
            .into());
            continue;
        }
        let grown = grow(here, nx, ny, r);
        // The floor nearest the label, not across a wall from it.
        let Some(start) = nearest(here, &grown, nx, ny, k0, reach) else {
            *o = Err(format!("no floor within {LABEL_REACH_FT}' (walls closer than a door's width)"));
            continue;
        };
        let (si, sj) = (start % nx, start / nx);
        let free = |i: usize, j: usize| !grown.get(j * nx + i).copied().unwrap_or(true);
        let run = |di: isize, dj: isize| {
            let (mut i, mut j, mut n) = (si as isize, sj as isize, 0usize);
            while i + di >= 0 && j + dj >= 0 && ((i + di) as usize) < nx && ((j + dj) as usize) < ny && free((i + di) as usize, (j + dj) as usize) {
                i += di;
                j += dj;
                n += 1;
            }
            n
        };
        // A corridor's band: across its axis, its width at the label (its walls' faces).
        let band: Option<(bool, usize, usize)> = (kind == CirculationKind::Corridor)
            .then(|| {
                let (west, east, south, north) = (run(-1, 0), run(1, 0), run(0, -1), run(0, 1));
                let along_x = west + east >= south + north;
                let (a, b) = if along_x { (sj - south, sj + north) } else { (si - west, si + east) };
                ((b - a + 1 + 2 * r) as f64 * cell <= CORRIDOR_FT * upf).then_some((along_x, a.saturating_sub(jog), b + jog))
            })
            .flatten();
        let in_band = |i: usize, j: usize, widen: usize| {
            band.is_none_or(|(along_x, a, b)| {
                let c = if along_x { j } else { i };
                c + widen >= a && c <= b + widen
            })
        };
        let mut floor = vec![false; nx * ny];
        let mut queue = VecDeque::from([start]);
        floor[start] = true;
        while let Some(k) = queue.pop_front() {
            let (i, j) = (k % nx, k / nx);
            let mut step = |i: usize, j: usize| {
                let q = j * nx + i;
                if free(i, j) && in_band(i, j, 0) && !floor[q] {
                    floor[q] = true;
                    queue.push_back(q);
                }
            };
            if i > 0 {
                step(i - 1, j);
            }
            if i + 1 < nx {
                step(i + 1, j);
            }
            if j > 0 {
                step(i, j - 1);
            }
            if j + 1 < ny {
                step(i, j + 1);
            }
        }
        // Back out to the walls' faces: the gaps' closing undone.
        let floor: Vec<bool> = grow(&floor, nx, ny, r)
            .into_iter()
            .enumerate()
            .map(|(k, f)| f && !here.get(k).copied().unwrap_or(true) && in_band(k % nx, k / nx, r))
            .collect();
        let area = floor.iter().filter(|f| **f).count() as f64 * sf;
        let (min, max) = space_sf(kind);
        let Some(o) = out.get_mut(n) else { continue };
        if !(min..=max).contains(&area) {
            *o = Err(format!("traced {area:.0} sf, not {min:.0}–{max:.0} sf"));
            continue;
        }
        let Some(rects) = rects_of(&floor, nx, ny, x_at, y_at) else {
            *o = Err("too many pieces".into());
            continue;
        };
        for ((b, sb), f) in blocked.iter_mut().zip(shaft_blocked.iter_mut()).zip(&floor) {
            *b |= *f;
            *sb |= *f;
        }
        *o = Ok(rects);
    }
    out
}

/// The smallest and largest room traced on a storey's floor grid, square feet: less is a symbol's
/// or a tag's box, more a trace that got out through an opening wider than a door.
const ROOM_SF: (f64, f64) = (16.0, 3_000.0);

/// A storey's floor for tracing its rooms: its walls drawn in with their door gaps closed, the
/// shell's outside and its circulation's floor taken. Each room is traced once, from the first
/// label on it; another label on the same floor finds that room again.
pub(crate) struct Floors {
    nx: usize,
    ny: usize,
    cell: f64,
    origin: Vec2,
    upf: f64,
    /// A wall, outside the shell, or circulation.
    blocked: Vec<bool>,
    grown: Vec<bool>,
    /// Open floor inside the shell that the outside reaches through a gap wider than a door
    /// with no door or window in it ([`exterior_of`]): a recessed entry, a canopy, a patio the
    /// shell's closing took in. No room's.
    exterior: Vec<bool>,
    /// Which traced room (1-based) a cell is on; 0 none.
    owner: Vec<u32>,
    rooms: Vec<Vec<[Vec2; 2]>>,
    /// The walls it was drawn from (centreline ends, thickness): where their lines end.
    walls: Vec<(Vec2, Vec2, f64)>,
}

impl Floors {
    /// The floor of the storey the walls (centreline ends and thickness) stand on inside its shell
    /// (rectangles), less what is `taken` (its circulation's rectangles). None for a hostile or
    /// vast plan.
    #[cfg(test)]
    pub(crate) fn new(walls: &[(Vec2, Vec2, f64)], shell: &[[Vec2; 2]], upf: f64, taken: &[[Vec2; 2]]) -> Option<Floors> {
        Self::with_openings(walls, shell, upf, taken, &[])
    }

    /// The floor of the storey the walls (centreline ends and thickness) stand on inside its shell
    /// (rectangles), less what is `taken` (its circulation's rectangles), with its doors and
    /// windows (`shut`: each drawn across its opening, a door's leaf shut, a window's pane;
    /// centreline ends and thickness): the outside comes in through no opening they close (the
    /// floor it reaches is no room's, [`exterior_of`]). None for a hostile or vast plan.
    pub(crate) fn with_openings(
        walls: &[(Vec2, Vec2, f64)],
        shell: &[[Vec2; 2]],
        upf: f64,
        taken: &[[Vec2; 2]],
        shut: &[(Vec2, Vec2, f64)],
    ) -> Option<Floors> {
        if shell.is_empty() || !(upf.is_finite() && upf > 0.0) {
            return None;
        }
        let lo = Vec2::new(shell.iter().map(|r| r[0].x).fold(f64::INFINITY, f64::min), shell.iter().map(|r| r[0].y).fold(f64::INFINITY, f64::min));
        let hi =
            Vec2::new(shell.iter().map(|r| r[1].x).fold(f64::NEG_INFINITY, f64::max), shell.iter().map(|r| r[1].y).fold(f64::NEG_INFINITY, f64::max));
        let (w, h) = (hi.x - lo.x, hi.y - lo.y);
        if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
            return None;
        }
        let cell = (CELL_FT * upf).max((w * h / MAX_CELLS).sqrt());
        let (nx, ny) = ((w / cell).ceil() as usize + 4, (h / cell).ceil() as usize + 4);
        if nx as f64 * ny as f64 > MAX_CELLS * 1.5 {
            return None;
        }
        let origin = Vec2::new(lo.x - 2.0 * cell, lo.y - 2.0 * cell);
        let wall = raster(walls, origin, cell, nx, ny)?;
        let inside = |p: Vec2, rects: &[[Vec2; 2]]| rects.iter().any(|[a, b]| p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y);
        let blocked: Vec<bool> = (0..nx * ny)
            .map(|k| {
                let p = Vec2::new(origin.x + ((k % nx) as f64 + 0.5) * cell, origin.y + ((k / nx) as f64 + 0.5) * cell);
                wall.get(k).copied().unwrap_or(true) || !inside(p, shell) || inside(p, taken)
            })
            .collect();
        let r = (DOOR_FT * upf / cell).ceil() as usize;
        let grown = grow(&blocked, nx, ny, r);
        // The outside: off the shell, not a wall. What keeps it out: the walls, the circulation
        // and the doors and windows drawn shut.
        let outside: Vec<bool> = (0..nx * ny)
            .map(|k| {
                let p = Vec2::new(origin.x + ((k % nx) as f64 + 0.5) * cell, origin.y + ((k / nx) as f64 + 0.5) * cell);
                !wall.get(k).copied().unwrap_or(true) && !inside(p, shell)
            })
            .collect();
        let shut = raster(shut, origin, cell, nx, ny)?;
        let keeps_out: Vec<bool> = (0..nx * ny)
            .map(|k| {
                let p = Vec2::new(origin.x + ((k % nx) as f64 + 0.5) * cell, origin.y + ((k / nx) as f64 + 0.5) * cell);
                wall.get(k).copied().unwrap_or(true) || shut.get(k).copied().unwrap_or(false) || inside(p, taken)
            })
            .collect();
        let exterior = exterior_of(&outside, &keeps_out, &blocked, nx, ny, r);
        Some(Floors { nx, ny, cell, origin, upf, blocked, grown, exterior, owner: vec![0; nx * ny], rooms: Vec::new(), walls: walls.to_vec() })
    }

    /// The room whose floor holds `at` (a room label): which one (traced in order) and its
    /// rectangles, traced the first time a label is on it. Why not, for a label on a wall, outside
    /// the shell or on the circulation, and for a trace smaller or bigger than a room ([`ROOM_SF`]).
    pub(crate) fn room_at(&mut self, at: Vec2) -> Result<(usize, &[[Vec2; 2]]), String> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let (i0, j0) = ((at.x - self.origin.x) / cell, (at.y - self.origin.y) / cell);
        if !(i0 >= 0.0 && j0 >= 0.0 && (i0 as usize) < nx && (j0 as usize) < ny) {
            return Err("outside the shell".into());
        }
        let k0 = j0 as usize * nx + i0 as usize;
        if self.blocked.get(k0).copied().unwrap_or(true) {
            return Err("on a wall, the circulation or outside the shell".into());
        }
        let known = |owner: &[u32], k: usize| owner.get(k).copied().filter(|o| *o > 0).map(|o| o as usize - 1);
        if let Some(n) = known(&self.owner, k0) {
            return Ok((n, &self.rooms[n]));
        }
        let r = (DOOR_FT * self.upf / cell).ceil() as usize;
        let reach = (LABEL_REACH_FT * self.upf / cell).ceil() as usize;
        let Some(start) = nearest(&self.blocked, &self.grown, nx, ny, k0, reach) else {
            return Err(format!("no floor within {LABEL_REACH_FT}' (walls closer than a door's width)"));
        };
        if let Some(n) = known(&self.owner, start) {
            return Ok((n, &self.rooms[n]));
        }
        let mut floor = vec![false; nx * ny];
        let mut queue = VecDeque::from([start]);
        floor[start] = true;
        while let Some(k) = queue.pop_front() {
            let (i, j) = (k % nx, k / nx);
            for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                let q = b.wrapping_mul(nx).wrapping_add(a);
                if a < nx && b < ny && !self.grown[q] && !floor[q] {
                    floor[q] = true;
                    queue.push_back(q);
                }
            }
        }
        // Back out to the walls' faces; a cell another room already has stays its. The outside
        // the trace got into (through a door gap wider than it closes, onto a recessed entry or a
        // canopy the shell took in) is no room's: unless the label stands on it (a patio's own
        // label, or a room open to the outside wider than a door: nothing tells them apart).
        let outdoors = self.exterior.get(start).copied().unwrap_or(false);
        let floor: Vec<bool> = grow(&floor, nx, ny, r)
            .into_iter()
            .enumerate()
            .map(|(k, f)| {
                f && !self.blocked.get(k).copied().unwrap_or(true)
                    && self.owner.get(k) == Some(&0)
                    && (outdoors || !self.exterior.get(k).copied().unwrap_or(false))
            })
            .collect();
        let area = floor.iter().filter(|f| **f).count() as f64 * cell * cell / (self.upf * self.upf);
        if !(ROOM_SF.0..=ROOM_SF.1).contains(&area) {
            return Err(format!("traced {area:.0} sf, not {:.0}–{:.0} sf", ROOM_SF.0, ROOM_SF.1));
        }
        let (ox, oy) = (self.origin.x, self.origin.y);
        let rects = rects_of(&floor, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell).ok_or("too many pieces")?;
        let n = self.rooms.len();
        let id = u32::try_from(n + 1).map_err(|_| "too many rooms".to_string())?;
        for (o, f) in self.owner.iter_mut().zip(&floor) {
            if *f {
                *o = id;
            }
        }
        self.rooms.push(rects);
        Ok((n, &self.rooms[n]))
    }

    /// The floor no label traced, once every label is: each pocket of it (open floor between the
    /// walls, its door gaps not closed) that touches one traced room only, holds none of
    /// `keep_out` (labels that traced nothing: a room of their own) and is no bigger than
    /// [`POCKET_SF`] joins that room — a guest room's bath behind its door, its entry the closing
    /// of a narrow passage cut off. Each changed room (which one, its rectangles now) (Q6160).
    pub(crate) fn join_pockets(&mut self, keep_out: &[Vec2]) -> Vec<(usize, &[[Vec2; 2]])> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let max_cells = (POCKET_SF * self.upf * self.upf / (cell * cell)).ceil() as usize;
        let kept: std::collections::HashSet<usize> = self.cells_of(keep_out).into_iter().collect();
        let sliver = grow(&self.blocked, nx, ny, POCKET_SLIVER_CELLS);
        let mut seen = vec![false; nx * ny];
        let mut changed: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        for k0 in 0..nx * ny {
            if seen.get(k0).copied().unwrap_or(true) || !self.wide(&sliver, k0) {
                continue;
            }
            let (pocket, neighbours) = self.pocket_from(k0, &sliver, &mut seen);
            let [only] = neighbours.into_iter().collect::<Vec<_>>()[..] else { continue };
            // A pocket open to the outside (a recessed entry, a canopy outside a storefront) is
            // outdoors, not the room's.
            if pocket.len() > max_cells || pocket.iter().any(|k| kept.contains(k) || self.exterior.get(*k).copied().unwrap_or(false)) {
                continue;
            }
            self.take_in(&pocket, only);
            changed.insert(only as usize - 1);
        }
        self.rects_now(changed)
    }

    /// The floor no label traced that holds a door mark of a traced room (`marks`: which room,
    /// where the mark stands). A door is numbered after its room (`N` or `NA` for room `N`), so
    /// each pocket of it (as [`Floors::join_pockets`] finds them) holding the marks of one room
    /// only, touching that room, holding none of `keep_out` and open to the outside nowhere joins
    /// that room, whatever other rooms it touches: a kitchen's dish area and back corridor, open
    /// to it through passages the trace closed as door gaps, the kitchen's back door in them. A
    /// mark stands in its pocket or within [`LABEL_REACH_FT`] of it (on the wall beside its door),
    /// on no other room's floor. No pocket bigger than a room ([`ROOM_SF`]). Each changed room
    /// (which one, its rectangles now) (Q6857).
    pub(crate) fn join_marked(&mut self, marks: &[(usize, Vec2)], keep_out: &[Vec2]) -> Vec<(usize, &[[Vec2; 2]])> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let max_cells = (ROOM_SF.1 * self.upf * self.upf / (cell * cell)).ceil() as usize;
        let reach = (LABEL_REACH_FT * self.upf / cell).ceil() as usize;
        let kept: std::collections::HashSet<usize> = self.cells_of(keep_out).into_iter().collect();
        let sliver = grow(&self.blocked, nx, ny, POCKET_SLIVER_CELLS);
        let mut seen = vec![false; nx * ny];
        // Each pocket a mark finds: its cells, the rooms round it, the rooms whose marks are in it.
        type Pocket = (Vec<usize>, std::collections::BTreeSet<u32>, std::collections::BTreeSet<u32>);
        let mut pockets: Vec<Pocket> = Vec::new();
        let mut pocket_of: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for &(n, at) in marks.iter().take(MAX_MARKS) {
            let Ok(id) = u32::try_from(n + 1) else { continue };
            if self.rooms.get(n).is_none() {
                continue;
            }
            let Some(k0) = self.cells_of(&[at]).into_iter().next() else { continue };
            // On another room's floor: that room's mark, or a note in it.
            if self.owner.get(k0).is_some_and(|o| *o != 0 && *o != id) {
                continue;
            }
            let Some(start) = self.nearest_pocket(k0, reach, &sliver) else { continue };
            let p = match pocket_of.get(&start) {
                Some(p) => *p,
                None if seen.get(start) == Some(&false) => {
                    let (cells, neighbours) = self.pocket_from(start, &sliver, &mut seen);
                    let p = pockets.len();
                    for k in &cells {
                        pocket_of.insert(*k, p);
                    }
                    pockets.push((cells, neighbours, std::collections::BTreeSet::new()));
                    p
                }
                None => continue,
            };
            if let Some(entry) = pockets.get_mut(p) {
                entry.2.insert(id);
            }
        }
        let mut changed: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        for (cells, neighbours, marked) in &pockets {
            let [only] = marked.iter().copied().collect::<Vec<_>>()[..] else { continue };
            if !neighbours.contains(&only)
                || cells.len() > max_cells
                || cells.iter().any(|k| kept.contains(k) || self.exterior.get(*k).copied().unwrap_or(false))
            {
                continue;
            }
            self.take_in(cells, only);
            changed.insert(only as usize - 1);
        }
        self.rects_now(changed)
    }

    /// The cells holding each point (none for a point off the grid).
    fn cells_of(&self, at: &[Vec2]) -> Vec<usize> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        at.iter()
            .filter_map(|p| {
                let (i, j) = ((p.x - self.origin.x) / cell, (p.y - self.origin.y) / cell);
                (i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny).then(|| j as usize * nx + i as usize)
            })
            .collect()
    }

    /// Open floor no room has, clear of the walls by more than a sliver (`sliver`: the walls
    /// grown by [`POCKET_SLIVER_CELLS`]): pockets meet through openings, not through a sliver of
    /// floor a cell or two wide left along a wall (between a wall and the corridor traced beside
    /// it), which joins every unit's bath along the corridor into one pocket.
    fn wide(&self, sliver: &[bool], k: usize) -> bool {
        !self.blocked.get(k).copied().unwrap_or(true) && self.owner.get(k) == Some(&0) && !sliver.get(k).copied().unwrap_or(true)
    }

    /// The pocket of [`Floors::wide`] floor holding `k0` (its cells, marked `seen`) and the rooms
    /// (1-based) round it.
    fn pocket_from(&self, k0: usize, sliver: &[bool], seen: &mut [bool]) -> (Vec<usize>, std::collections::BTreeSet<u32>) {
        let (nx, ny) = (self.nx, self.ny);
        let mut pocket = vec![k0];
        let mut neighbours: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
        let mut queue = VecDeque::from([k0]);
        if let Some(s) = seen.get_mut(k0) {
            *s = true;
        }
        while let Some(k) = queue.pop_front() {
            let (i, j) = (k % nx, k / nx);
            for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if a >= nx || b >= ny {
                    continue;
                }
                let q = b * nx + a;
                match self.owner.get(q).copied() {
                    Some(o) if o > 0 => {
                        neighbours.insert(o);
                    }
                    _ if self.wide(sliver, q) && seen.get(q) == Some(&false) => {
                        if let Some(s) = seen.get_mut(q) {
                            *s = true;
                        }
                        pocket.push(q);
                        queue.push_back(q);
                    }
                    _ => {}
                }
            }
        }
        (pocket, neighbours)
    }

    /// The [`Floors::wide`] cell nearest `k0` within `reach` cells each way, through floor no
    /// room has and across walls (a mark may stand on the wall beside its door).
    fn nearest_pocket(&self, k0: usize, reach: usize, sliver: &[bool]) -> Option<usize> {
        let (nx, ny) = (self.nx, self.ny);
        let (i0, j0) = (k0 % nx, k0 / nx);
        let mut seen = std::collections::HashSet::from([k0]);
        let mut queue = VecDeque::from([k0]);
        while let Some(k) = queue.pop_front() {
            if self.wide(sliver, k) {
                return Some(k);
            }
            let (i, j) = (k % nx, k / nx);
            for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if a < nx && b < ny && a.abs_diff(i0).max(b.abs_diff(j0)) <= reach {
                    let q = b * nx + a;
                    if self.owner.get(q) == Some(&0) && seen.insert(q) {
                        queue.push_back(q);
                    }
                }
            }
        }
        None
    }

    /// A pocket's cells, and the floor along its walls the sliver test left out, given to room
    /// `id` (1-based).
    fn take_in(&mut self, pocket: &[usize], id: u32) {
        let (nx, ny) = (self.nx, self.ny);
        let mut mine = vec![false; nx * ny];
        for k in pocket {
            if let Some(m) = mine.get_mut(*k) {
                *m = true;
            }
        }
        let reach = grow(&mine, nx, ny, POCKET_SLIVER_CELLS);
        for (k, o) in self.owner.iter_mut().enumerate() {
            if *o == 0 && reach.get(k).copied().unwrap_or(false) && !self.blocked.get(k).copied().unwrap_or(true) {
                *o = id;
            }
        }
    }

    /// Each of the `changed` rooms read again off the grid: which one, its rectangles now.
    fn rects_now(&mut self, changed: std::collections::BTreeSet<usize>) -> Vec<(usize, &[[Vec2; 2]])> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let (ox, oy) = (self.origin.x, self.origin.y);
        let mut done = Vec::new();
        for n in changed {
            let Ok(id) = u32::try_from(n + 1) else { continue };
            let fill: Vec<bool> = self.owner.iter().map(|o| *o == id).collect();
            if let (Some(rects), Some(slot)) = (rects_of(&fill, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell), self.rooms.get_mut(n)) {
                *slot = rects;
                done.push(n);
            }
        }
        done.into_iter().filter_map(|n| self.rooms.get(n).map(|r| (n, r.as_slice()))).collect()
    }

    /// A traced room's rectangles now.
    pub(crate) fn rects(&self, n: usize) -> Option<&[[Vec2; 2]]> {
        self.rooms.get(n).map(Vec::as_slice)
    }

    /// The part of traced room `n` inside `outline` (a closed room the trace got into: its own
    /// walls drawn, its door gap wider than the trace closes) made a room of its own: which one.
    /// None when either part would be smaller than a room ([`ROOM_SF`]); nothing changes then.
    pub(crate) fn carve(&mut self, n: usize, outline: &[Vec2]) -> Option<usize> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let id = u32::try_from(n + 1).ok()?;
        let new = self.rooms.len();
        let new_id = u32::try_from(new + 1).ok()?;
        if self.rooms.get(n).is_none() || outline.len() < 3 {
            return None;
        }
        let centre = |k: usize| Vec2::new(self.origin.x + ((k % nx) as f64 + 0.5) * cell, self.origin.y + ((k / nx) as f64 + 0.5) * cell);
        let moved: Vec<usize> =
            (0..nx * ny).filter(|&k| self.owner.get(k) == Some(&id) && cadaddy_geom::point_in_polygon(outline, centre(k))).collect();
        let kept = self.owner.iter().filter(|o| **o == id).count().saturating_sub(moved.len());
        let sf = cell * cell / (self.upf * self.upf);
        if (moved.len() as f64 * sf) < ROOM_SF.0 || (kept as f64 * sf) < ROOM_SF.0 {
            return None;
        }
        let (ox, oy) = (self.origin.x, self.origin.y);
        let mut fill_new = vec![false; nx * ny];
        for &k in &moved {
            if let Some(f) = fill_new.get_mut(k) {
                *f = true;
            }
        }
        let fill_old: Vec<bool> = self.owner.iter().enumerate().map(|(k, o)| *o == id && !fill_new.get(k).copied().unwrap_or(false)).collect();
        let rects_new = rects_of(&fill_new, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell)?;
        let rects_old = rects_of(&fill_old, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell)?;
        for &k in &moved {
            if let Some(o) = self.owner.get_mut(k) {
                *o = new_id;
            }
        }
        if let Some(slot) = self.rooms.get_mut(n) {
            *slot = rects_old;
        }
        self.rooms.push(rects_new);
        Some(new)
    }

    /// Traced room `n` parted where one of its walls stops short of the next wall across its open
    /// floor (no farther than `reach`, sheet units): the wall's line run on across the opening, as
    /// a room separation line closes an open side (and area measurement runs it). The part that
    /// holds `at` and none of `others` (the room's other labels) becomes a room of its own: the
    /// smallest such part, each part at least a room ([`ROOM_SF`]). Which one; None when no one
    /// line parts them (nothing changes then) (Q6487).
    pub(crate) fn split_open(&mut self, n: usize, at: Vec2, others: &[Vec2], reach: f64) -> Option<usize> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let id = u32::try_from(n + 1).ok()?;
        let new_id = u32::try_from(self.rooms.len() + 1).ok()?;
        if self.rooms.get(n).is_none() || !(reach.is_finite() && reach > 0.0 && cell > 0.0) {
            return None;
        }
        let cell_of = |p: Vec2| {
            let (i, j) = ((p.x - self.origin.x) / cell, (p.y - self.origin.y) / cell);
            (i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny).then(|| j as usize * nx + i as usize)
        };
        let mine = |k: usize| self.owner.get(k) == Some(&id);
        let start = cell_of(at).filter(|k| mine(*k))?;
        let theirs: Vec<usize> = others.iter().filter_map(|p| cell_of(*p)).filter(|k| mine(*k) && *k != start).collect();
        if theirs.is_empty() {
            return None;
        }
        let total = self.owner.iter().filter(|o| **o == id).count();
        let sf = cell * cell / (self.upf * self.upf);
        // The best part so far: its cells.
        let mut best: Option<Vec<usize>> = None;
        let mut floods = 0usize;
        for (a, b, t) in self.walls.iter().take(MAX_SPLIT_WALLS) {
            let len = a.dist(*b);
            if !(len.is_finite() && len > 0.0 && t.is_finite()) {
                continue;
            }
            for (end, from) in [(*a, *b), (*b, *a)] {
                let dir = (end - from) * (1.0 / len);
                // Out of the wall's own end (and a wall it meets there), then across open floor of
                // this room only, to the next wall within reach.
                let step = cell * 0.5;
                let (mut s, mut cut, mut hit, mut left_wall) = (0.0, Vec::new(), false, false);
                while s <= reach + t.abs() {
                    let Some(k) = cell_of(end + dir * s) else { break };
                    let wall = self.blocked.get(k).copied().unwrap_or(true);
                    if !left_wall {
                        if !wall {
                            left_wall = true;
                        } else if s > t.abs() + 2.0 * cell {
                            break;
                        }
                    }
                    if left_wall {
                        if wall {
                            hit = true;
                            break;
                        }
                        if !mine(k) {
                            break;
                        }
                        if cut.last() != Some(&k) {
                            cut.push(k);
                        }
                    }
                    s += step;
                }
                if !hit || cut.is_empty() {
                    continue;
                }
                // The part on the label's side of the line.
                let cuts: std::collections::HashSet<usize> = cut.iter().copied().collect();
                if cuts.contains(&start) || floods >= MAX_SPLIT_FLOODS {
                    continue;
                }
                floods += 1;
                let mut part: std::collections::HashSet<usize> = std::collections::HashSet::from([start]);
                let mut queue = VecDeque::from([start]);
                let mut cells = vec![start];
                while let Some(k) = queue.pop_front() {
                    let (i, j) = (k % nx, k / nx);
                    for (x, y) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                        if x >= nx || y >= ny {
                            continue;
                        }
                        let q = y * nx + x;
                        if mine(q) && !cuts.contains(&q) && part.insert(q) {
                            cells.push(q);
                            queue.push_back(q);
                        }
                    }
                }
                let kept = total.saturating_sub(cells.len());
                if theirs.iter().any(|k| part.contains(k))
                    || (cells.len() as f64 * sf) < ROOM_SF.0
                    || (kept as f64 * sf) < ROOM_SF.0
                    || best.as_ref().is_some_and(|b| b.len() <= cells.len())
                {
                    continue;
                }
                best = Some(cells);
            }
        }
        let moved = best?;
        let mut fill_new = vec![false; nx * ny];
        for &k in &moved {
            if let Some(f) = fill_new.get_mut(k) {
                *f = true;
            }
        }
        let fill_old: Vec<bool> = self.owner.iter().enumerate().map(|(k, o)| *o == id && !fill_new.get(k).copied().unwrap_or(false)).collect();
        let (ox, oy) = (self.origin.x, self.origin.y);
        let rects_new = rects_of(&fill_new, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell)?;
        let rects_old = rects_of(&fill_old, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell)?;
        for &k in &moved {
            if let Some(o) = self.owner.get_mut(k) {
                *o = new_id;
            }
        }
        if let Some(slot) = self.rooms.get_mut(n) {
            *slot = rects_old;
        }
        self.rooms.push(rects_new);
        Some(self.rooms.len() - 1)
    }

    /// Traced room `n` divided among the room tags standing on it (`seeds`: where each is, the
    /// room's own first): rooms open to each other with no door or wall across (a dining room
    /// and its servery, a kitchen's work areas) traced as one floor. Each part is the floor
    /// nearer its tag than the others' through the room, the parts meeting at the narrowest
    /// place between the tags ([`divide_cells`]): where a room separation line closes an
    /// opening. Room `n` keeps the first seed's part; the others become rooms of their own. For
    /// each seed its room (None: a tag off the room's floor, on the same spot as another, or
    /// whose part would be smaller than a room ([`ROOM_SF`])); empty when nothing changed.
    ///
    /// `printed`: the area each seed's room prints (square feet; None: none printed), `gap` the
    /// most a part may be off its share of them (a fraction). Where every tag of a floor prints
    /// one, a narrowing parts them only where its parts agree with their printed areas, and tags
    /// no such narrowing parts are parted by straight lines across the open floor, each part as
    /// near its printed share of the floor as the lines can make it ([`cut_to_printed`], Q6856).
    pub(crate) fn divide(&mut self, n: usize, seeds: &[Vec2], printed: &[Option<f64>], gap: f64) -> Vec<Option<usize>> {
        let (nx, ny, cell) = (self.nx, self.ny, self.cell);
        let Ok(id) = u32::try_from(n + 1) else { return Vec::new() };
        if self.rooms.get(n).is_none() || seeds.len() < 2 || seeds.len() > MAX_DIVIDE_SEEDS || cell.is_nan() || cell <= 0.0 {
            return Vec::new();
        }
        // The room's cells in its own box (one cell more each way).
        let (mut i0, mut j0, mut i1, mut j1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for (k, o) in self.owner.iter().enumerate() {
            if *o == id {
                let (i, j) = (k % nx, k / nx);
                (i0, j0, i1, j1) = (i0.min(i), j0.min(j), i1.max(i), j1.max(j));
            }
        }
        if i0 > i1 || j0 > j1 {
            return Vec::new();
        }
        let (i0, j0) = (i0.saturating_sub(1), j0.saturating_sub(1));
        let (i1, j1) = ((i1 + 1).min(nx - 1), (j1 + 1).min(ny - 1));
        let (w, h) = (i1 - i0 + 1, j1 - j0 + 1);
        let global = |l: usize| (j0 + l / w) * nx + i0 + l % w;
        let room: Vec<bool> = (0..w * h).map(|l| self.owner.get(global(l)) == Some(&id)).collect();
        // Each seed's cell on the room: the one it stands on, else the nearest within reach.
        let reach = (LABEL_REACH_FT * self.upf / cell).ceil() as isize;
        let local = |p: Vec2| -> Option<usize> {
            let (fi, fj) = (((p.x - self.origin.x) / cell).floor(), ((p.y - self.origin.y) / cell).floor());
            if !(fi.is_finite() && fj.is_finite()) {
                return None;
            }
            let (ci, cj) = (fi as isize - i0 as isize, fj as isize - j0 as isize);
            let mut best: Option<(isize, usize)> = None;
            for dj in -reach..=reach {
                for di in -reach..=reach {
                    let (x, y) = (ci + di, cj + dj);
                    if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                        continue;
                    }
                    let l = y as usize * w + x as usize;
                    let d2 = di * di + dj * dj;
                    if room.get(l).copied().unwrap_or(false) && best.is_none_or(|(b, _)| d2 < b) {
                        best = Some((d2, l));
                    }
                }
            }
            best.map(|(_, l)| l)
        };
        let mut starts: Vec<Option<usize>> = Vec::with_capacity(seeds.len());
        for p in seeds {
            let l = local(*p).filter(|l| !starts.contains(&Some(*l)));
            starts.push(l);
        }
        let Some(Some(_)) = starts.first() else { return Vec::new() };
        let sf = cell * cell / (self.upf * self.upf);
        let min_cells = (ROOM_SF.0 / sf).ceil() as usize;
        let max_r = (DIVIDE_MAX_FT * self.upf / cell).ceil().max(1.0) as usize;
        // The tags that part it: a part smaller than a room gives its tag up (its floor goes to
        // the others), and the rest are divided again.
        let mut part = Vec::new();
        for _ in 0..seeds.len() {
            let live: Vec<usize> = starts.iter().flatten().copied().collect();
            if live.len() < 2 {
                return Vec::new();
            }
            let shares: Vec<Option<f64>> =
                starts.iter().enumerate().filter(|(_, s)| s.is_some()).map(|(i, _)| printed.get(i).copied().flatten()).collect();
            part = divide_cells(&room, w, h, &live, max_r, &Printed { sf: &shares, gap });
            let mut sizes = vec![0usize; live.len()];
            for p in part.iter().flatten() {
                if let Some(s) = sizes.get_mut(*p) {
                    *s += 1;
                }
            }
            // The smallest part under a room's size, not the room's own: its tag dropped.
            let small = sizes.iter().enumerate().skip(1).filter(|(_, s)| **s < min_cells).min_by_key(|(_, s)| **s).map(|(i, _)| i);
            if sizes.first().is_some_and(|s| *s < min_cells) {
                return Vec::new();
            }
            let Some(small) = small else { break };
            let Some(gone) = live.get(small) else { return Vec::new() };
            for s in starts.iter_mut() {
                if *s == Some(*gone) {
                    *s = None;
                }
            }
        }
        let live: Vec<usize> = starts.iter().flatten().copied().collect();
        if live.len() < 2 || part.len() != w * h {
            return Vec::new();
        }
        // Each part's rectangles; the room's own first.
        let (ox, oy) = (self.origin.x, self.origin.y);
        let mut fills: Vec<Vec<bool>> = vec![vec![false; nx * ny]; live.len()];
        for (l, p) in part.iter().enumerate() {
            if let Some(f) = p.and_then(|p| fills.get_mut(p)).and_then(|f| f.get_mut(global(l))) {
                *f = true;
            }
        }
        let mut rects = Vec::with_capacity(live.len());
        for f in &fills {
            let Some(r) = rects_of(f, nx, ny, |i| ox + i as f64 * cell, |j| oy + j as f64 * cell) else { return Vec::new() };
            rects.push(r);
        }
        let first_new = self.rooms.len();
        if u32::try_from(first_new + live.len()).is_err() {
            return Vec::new();
        }
        for (l, p) in part.iter().enumerate() {
            let Some(p) = *p else { continue };
            if p == 0 {
                continue;
            }
            if let Some(o) = self.owner.get_mut(global(l)) {
                *o = (first_new + p) as u32;
            }
        }
        let mut rects = rects.into_iter();
        if let (Some(own), Some(slot)) = (rects.next(), self.rooms.get_mut(n)) {
            *slot = own;
        }
        self.rooms.extend(rects);
        starts
            .iter()
            .map(|s| {
                let p = live.iter().position(|l| Some(*l) == *s)?;
                Some(if p == 0 { n } else { first_new + p - 1 })
            })
            .collect()
    }
}

/// Most walls whose ends [`Floors::split_open`] tries, and most lines it parts the room along
/// (hostile plans).
const MAX_SPLIT_WALLS: usize = 20_000;
const MAX_SPLIT_FLOODS: usize = 64;

/// The open floor (`blocked` clear) that the `outside` reaches through gaps in `keeps_out`
/// wider than `r` cells each side: the outside flooded through what the grown `keeps_out` leaves
/// open, then grown back by `r` to the walls' faces.
fn exterior_of(outside: &[bool], keeps_out: &[bool], blocked: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    let held = grow(keeps_out, nx, ny, r);
    let open = |k: usize| outside.get(k).copied().unwrap_or(false) || !held.get(k).copied().unwrap_or(true);
    let mut reached: Vec<bool> = outside.to_vec();
    let mut queue: VecDeque<usize> = (0..nx * ny).filter(|&k| outside.get(k).copied().unwrap_or(false)).collect();
    while let Some(k) = queue.pop_front() {
        let (i, j) = (k % nx, k / nx);
        for (a, b) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
            let q = b.wrapping_mul(nx).wrapping_add(a);
            if a < nx && b < ny && open(q) && reached.get(q) == Some(&false) {
                if let Some(c) = reached.get_mut(q) {
                    *c = true;
                }
                queue.push_back(q);
            }
        }
    }
    // Only the floor inside the shell the flood got onto, grown back to the walls' faces.
    let inner: Vec<bool> = reached.iter().zip(outside).map(|(r, o)| *r && !*o).collect();
    grow(&inner, nx, ny, r).into_iter().zip(blocked).map(|(e, b)| e && !*b).collect()
}

/// The widest opening (feet) a room divided among its tags ([`Floors::divide`]) is parted at:
/// openings up to twice this wide are weighed as the places rooms meet; past it the tags'
/// parts meet halfway between them (an open hall the plan tags as two rooms).
const DIVIDE_MAX_FT: f64 = 8.0;

/// Tags one room is divided among at most.
const MAX_DIVIDE_SEEDS: usize = 64;

/// A room's cells (`room`, a `w` x `h` grid) divided among its tags (`starts`: each tag's cell on
/// it): for each cell, which tag's part (index into `starts`); None off the room. The parts meet
/// at the narrowest places between the tags: the room is narrowed from its walls one cell at a
/// time (up to `max_r`), and at the first width that leaves tags on separate pieces, each piece
/// with tags takes the floor nearest it through the room (the narrowed floor between them shared
/// out from both sides), each part divided again until one tag is left on it. Tags no width
/// parts share their floor out by distance through the room.
///
/// Where every tag of a part prints its room's area (`printed`), a width parts them only where
/// each piece's floor is within half the gap ([`NARROW_FIT`]) of the tags' printed share of the
/// part, and tags no width parts that way are parted by straight lines to their printed shares
/// ([`cut_to_printed`]).
fn divide_cells(room: &[bool], w: usize, h: usize, starts: &[usize], max_r: usize, printed: &Printed) -> Vec<Option<usize>> {
    let n = w * h;
    let mut out: Vec<Option<usize>> = vec![None; n];
    if room.len() != n || starts.is_empty() {
        return out;
    }
    // Each cell's clearance: how many cells to the nearest one off the room (8 ways round).
    let mut clear = vec![0usize; n];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for (k, c) in clear.iter_mut().enumerate() {
        let (i, j) = (k % w, k / w);
        let edge = i == 0 || j == 0 || i + 1 == w || j + 1 == h;
        if room.get(k).copied().unwrap_or(false) && !edge {
            *c = usize::MAX;
        } else if room.get(k).copied().unwrap_or(false) {
            *c = 1;
            queue.push_back(k);
        } else {
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let (i, j) = (k % w, k / w);
        let next = clear.get(k).copied().unwrap_or(0).saturating_add(1);
        for dj in [-1isize, 0, 1] {
            for di in [-1isize, 0, 1] {
                let (x, y) = (i as isize + di, j as isize + dj);
                if (di == 0 && dj == 0) || x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                    continue;
                }
                let q = y as usize * w + x as usize;
                if let Some(c) = clear.get_mut(q)
                    && *c > next
                {
                    *c = next;
                    queue.push_back(q);
                }
            }
        }
    }
    let near = |k: usize| {
        let (i, j) = (k % w, k / w);
        [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)].into_iter().filter(|(x, y)| *x < w && *y < h).map(|(x, y)| y * w + x)
    };
    // Floods `cells` (a mask) from `sources` (cell, part) through the mask, breadth first: each
    // cell the part that reaches it first.
    let flood = |mask: &[bool], sources: &[(usize, usize)]| -> Vec<Option<usize>> {
        let mut got: Vec<Option<usize>> = vec![None; n];
        let mut q: VecDeque<usize> = VecDeque::new();
        for &(k, p) in sources {
            if mask.get(k).copied().unwrap_or(false) && got.get(k).is_some_and(Option::is_none) {
                got[k] = Some(p);
                q.push_back(k);
            }
        }
        while let Some(k) = q.pop_front() {
            let p = got.get(k).copied().flatten();
            for x in near(k) {
                if mask.get(x).copied().unwrap_or(false) && got.get(x).is_some_and(Option::is_none) {
                    got[x] = p;
                    q.push_back(x);
                }
            }
        }
        got
    };
    // Parts still to divide: their cells and their tags (indices into `starts`).
    let mut todo: Vec<(Vec<bool>, Vec<usize>)> = vec![(room.to_vec(), (0..starts.len()).collect())];
    let mut rounds = 0usize;
    while let Some((mask, tags)) = todo.pop() {
        rounds += 1;
        if tags.len() == 1 || rounds > 4 * starts.len() + 4 {
            let p = tags.first().copied();
            for (k, m) in mask.iter().enumerate() {
                if *m && let Some(o) = out.get_mut(k) {
                    *o = p;
                }
            }
            continue;
        }
        let mut parted: Option<Vec<Option<usize>>> = None;
        for r in 1..=max_r {
            // The floor wider than 2r: its pieces.
            let core: Vec<bool> = mask.iter().zip(&clear).map(|(m, c)| *m && *c > r).collect();
            let mut piece: Vec<Option<usize>> = vec![None; n];
            let mut pieces = 0usize;
            for k0 in 0..n {
                if !core[k0] || piece[k0].is_some() {
                    continue;
                }
                piece[k0] = Some(pieces);
                let mut q = VecDeque::from([k0]);
                while let Some(k) = q.pop_front() {
                    for x in near(k) {
                        if core.get(x).copied().unwrap_or(false) && piece.get(x).is_some_and(Option::is_none) {
                            piece[x] = Some(pieces);
                            q.push_back(x);
                        }
                    }
                }
                pieces += 1;
            }
            if pieces < 2 {
                if pieces == 0 {
                    break;
                }
                continue;
            }
            // Each tag's piece: the nearest piece through the part.
            let to_piece = flood(&mask, &(0..n).filter_map(|k| piece[k].map(|p| (k, p))).collect::<Vec<_>>());
            let of: Vec<Option<usize>> = tags.iter().map(|t| starts.get(*t).and_then(|k| to_piece.get(*k).copied().flatten())).collect();
            let mut kinds: Vec<usize> = of.iter().flatten().copied().collect();
            kinds.sort_unstable();
            kinds.dedup();
            if kinds.len() < 2 {
                continue;
            }
            // Each piece with tags shares the part out from its floor; the pieces with none
            // join the nearest.
            let sources: Vec<(usize, usize)> =
                (0..n).filter_map(|k| piece[k].and_then(|p| kinds.iter().position(|x| *x == p)).map(|g| (k, g))).collect();
            let shared = flood(&mask, &sources);
            // Printed areas on every tag: a narrowing whose pieces disagree with them is no
            // place the rooms meet (a counter, an island, equipment the floor goes round).
            if let Some(sf) = printed.of(&tags) {
                let total: f64 = tags.iter().zip(&of).zip(&sf).filter(|((_, o), _)| o.is_some()).map(|(_, v)| *v).sum();
                let cells = shared.iter().filter(|x| x.is_some()).count() as f64;
                let agree = kinds.iter().enumerate().all(|(g, kind)| {
                    let want: f64 = of.iter().zip(&sf).filter(|(o, _)| **o == Some(*kind)).map(|(_, v)| *v).sum::<f64>() / total * cells;
                    let got = shared.iter().filter(|x| **x == Some(g)).count() as f64;
                    (got - want).abs() <= NARROW_FIT * printed.gap * want
                });
                if !agree {
                    continue;
                }
            }
            parted = Some(shared);
            for (g, kind) in kinds.iter().enumerate() {
                let group: Vec<usize> = tags.iter().zip(&of).filter(|(_, o)| **o == Some(*kind)).map(|(t, _)| *t).collect();
                let sub: Vec<bool> = parted.as_ref().map(|pp| pp.iter().map(|x| *x == Some(g)).collect()).unwrap_or_default();
                todo.push((sub, group));
            }
            // A tag that reached no piece (on a sliver the narrowing took): the nearest tag's.
            break;
        }
        if parted.is_none()
            && let Some(sf) = printed.of(&tags)
        {
            // No width parts them, and every tag prints its area: straight lines across the
            // floor to their printed shares.
            let at: Vec<(usize, usize, f64)> = tags.iter().zip(&sf).filter_map(|(t, v)| starts.get(*t).map(|k| (*t, *k, *v))).collect();
            for (k, g) in cut_to_printed(&mask, w, h, &at).iter().enumerate() {
                if let (Some(o), Some(g)) = (out.get_mut(k), g) {
                    *o = Some(*g);
                }
            }
        } else if parted.is_none() {
            // No width parts them: by distance through the part from each tag.
            let sources: Vec<(usize, usize)> = tags.iter().filter_map(|t| starts.get(*t).map(|k| (*k, *t))).collect();
            let got = flood(&mask, &sources);
            for (k, g) in got.iter().enumerate() {
                if let (Some(o), Some(g)) = (out.get_mut(k), g) {
                    *o = Some(*g);
                }
            }
        }
    }
    out
}

/// The areas a floor's tags print, for [`divide_cells`]: each tag's square feet (None: none
/// printed) and how far off its share a part may be (a fraction).
struct Printed<'a> {
    sf: &'a [Option<f64>],
    gap: f64,
}

impl Printed<'_> {
    /// The printed area of each of `tags` (indices into the tags), when every one prints one.
    fn of(&self, tags: &[usize]) -> Option<Vec<f64>> {
        if !(self.gap.is_finite() && self.gap > 0.0) {
            return None;
        }
        tags.iter().map(|t| self.sf.get(*t).copied().flatten().filter(|v| v.is_finite() && *v > 0.0)).collect()
    }
}

/// The part of the printed-area gap a narrowing's pieces may be off their tags' printed shares
/// and still be where the rooms meet ([`divide_cells`]): half, so a room fitted to its walls'
/// faces afterwards stays within the gap.
const NARROW_FIT: f64 = 0.5;

/// How far off its share of the floor (a fraction of the smaller side's share) a straight cut
/// may leave its two sides and still count as fitting the printed areas ([`cut_to_printed`]).
const CUT_FIT: f64 = 0.05;

/// A floor (`mask`, a `w` x `h` grid) shared out among tags that each print their room's area
/// (`tags`: tag, its cell, its printed square feet) where nothing narrows between them: parted
/// by straight lines across it, one at a time, each line along a row or column of cells between
/// the tags on its two sides, where the floor on each side comes nearest the printed share of
/// the tags there. Of the lines that fit (within [`CUT_FIT`] of the smaller side's share), the
/// one farthest from the tags nearest it (a room's tag stands in its middle); none fitting, the
/// nearest.
/// Each side is parted again until one tag is left on it. A side's floor the line cuts off its
/// tag (round a corner) goes to the part it touches. For each cell, which tag's part (None: off
/// the floor).
fn cut_to_printed(mask: &[bool], w: usize, h: usize, tags: &[(usize, usize, f64)]) -> Vec<Option<usize>> {
    let n = w * h;
    let mut out: Vec<Option<usize>> = vec![None; n];
    if mask.len() != n || tags.is_empty() {
        return out;
    }
    let mut todo: Vec<(Vec<bool>, Vec<(usize, usize, f64)>)> = vec![(mask.to_vec(), tags.to_vec())];
    let mut rounds = 0usize;
    while let Some((m, ts)) = todo.pop() {
        rounds += 1;
        let cells = m.iter().filter(|x| **x).count();
        let total: f64 = ts.iter().map(|t| t.2).sum();
        // (fits, clearance, -error, axis, line, the tags below it)
        let mut best: Option<(bool, usize, f64, usize, usize, Vec<usize>)> = None;
        if ts.len() > 1 && rounds <= 4 * tags.len() + 4 && cells > 0 && total.is_finite() && total > 0.0 {
            for axis in 0..2 {
                let (len, coord) = if axis == 0 { (w, 0usize) } else { (h, 1usize) };
                let at = |k: usize| if coord == 0 { k % w } else { k / w };
                // Cells of the floor below each line (coordinate < c).
                let mut below = vec![0usize; len + 1];
                for (k, x) in m.iter().enumerate() {
                    if *x && let Some(b) = below.get_mut(at(k) + 1) {
                        *b += 1;
                    }
                }
                for c in 1..below.len() {
                    let prev = below.get(c - 1).copied().unwrap_or(0);
                    if let Some(b) = below.get_mut(c) {
                        *b += prev;
                    }
                }
                let mut order: Vec<usize> = (0..ts.len()).collect();
                order.sort_by_key(|i| ts.get(*i).map_or(0, |t| at(t.1)));
                for split in 1..order.len() {
                    let (lo, hi) = order.split_at(split);
                    let a = lo.iter().filter_map(|i| ts.get(*i)).map(|t| at(t.1)).max().unwrap_or(0);
                    let b = hi.iter().filter_map(|i| ts.get(*i)).map(|t| at(t.1)).min().unwrap_or(0);
                    if a >= b {
                        continue;
                    }
                    let want = lo.iter().filter_map(|i| ts.get(*i)).map(|t| t.2).sum::<f64>() / total * cells as f64;
                    let smaller = want.min(cells as f64 - want).max(1.0);
                    for c in a + 1..=b {
                        let err = (below.get(c).copied().unwrap_or(0) as f64 - want).abs() / smaller;
                        let clear = (c - a).min(b + 1 - c);
                        let cand = (err <= CUT_FIT, clear, -err, axis, c, lo.to_vec());
                        let better = best.as_ref().is_none_or(|bb| match (cand.0, bb.0) {
                            (true, false) => true,
                            (false, true) => false,
                            (true, true) => (cand.1, cand.2) > (bb.1, bb.2),
                            (false, false) => cand.2 > bb.2,
                        });
                        if better {
                            best = Some(cand);
                        }
                    }
                }
            }
        }
        let Some((_, _, _, axis, c, lo)) = best else {
            let t = ts.first().map(|t| t.0);
            for (k, x) in m.iter().enumerate() {
                if *x && let Some(o) = out.get_mut(k) {
                    *o = t;
                }
            }
            continue;
        };
        let side = |k: usize| (if axis == 0 { k % w } else { k / w }) < c;
        let low: Vec<bool> = m.iter().enumerate().map(|(k, x)| *x && side(k)).collect();
        let high: Vec<bool> = m.iter().enumerate().map(|(k, x)| *x && !side(k)).collect();
        let tl: Vec<(usize, usize, f64)> = ts.iter().enumerate().filter(|(i, _)| lo.contains(i)).map(|(_, t)| *t).collect();
        let th: Vec<(usize, usize, f64)> = ts.iter().enumerate().filter(|(i, _)| !lo.contains(i)).map(|(_, t)| *t).collect();
        todo.push((low, tl));
        todo.push((high, th));
    }
    // Each part keeps the floor joined to its tag; the floor a line cut off it goes to the part
    // it touches.
    let near = |k: usize| {
        let (i, j) = (k % w, k / w);
        [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)].into_iter().filter(|(x, y)| *x < w && *y < h).map(|(x, y)| y * w + x)
    };
    let mut kept = vec![false; n];
    for &(t, k0, _) in tags {
        if out.get(k0).copied().flatten() != Some(t) || kept.get(k0).copied().unwrap_or(true) {
            continue;
        }
        kept[k0] = true;
        let mut q = VecDeque::from([k0]);
        while let Some(k) = q.pop_front() {
            for x in near(k) {
                if out.get(x).copied().flatten() == Some(t) && kept.get(x) == Some(&false) {
                    kept[x] = true;
                    q.push_back(x);
                }
            }
        }
    }
    let mut q: VecDeque<usize> = (0..n).filter(|k| kept.get(*k).copied().unwrap_or(false)).collect();
    for (k, o) in out.iter_mut().enumerate() {
        if !kept.get(k).copied().unwrap_or(false) {
            *o = None;
        }
    }
    while let Some(k) = q.pop_front() {
        let p = out.get(k).copied().flatten();
        for x in near(k) {
            if mask.get(x).copied().unwrap_or(false) && out.get(x).is_some_and(Option::is_none) {
                out[x] = p;
                q.push_back(x);
            }
        }
    }
    out
}

/// Cells a pocket's floor must keep from the walls to reach on ([`Floors::join_pockets`]).
const POCKET_SLIVER_CELLS: usize = 2;

/// The biggest pocket of untraced floor a room takes in ([`Floors::join_pockets`]), square feet:
/// a bath, an entry, a closet or a vestibule; more is a room the labels missed.
const POCKET_SF: f64 = 150.0;

/// The most door marks [`Floors::join_marked`] looks at.
const MAX_MARKS: usize = 10_000;

/// The cell nearest `k0` (within `reach` cells, through open cells) that is open once the gaps
/// are closed (`grown` clear).
fn nearest(blocked: &[bool], grown: &[bool], nx: usize, ny: usize, k0: usize, reach: usize) -> Option<usize> {
    let (i0, j0) = (k0 % nx, k0 / nx);
    let mut seen = std::collections::HashSet::from([k0]);
    let mut queue = VecDeque::from([k0]);
    while let Some(k) = queue.pop_front() {
        if !grown.get(k).copied().unwrap_or(true) {
            return Some(k);
        }
        let (i, j) = (k % nx, k / nx);
        let near = [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)];
        for (a, b) in near {
            if a < nx && b < ny && a.abs_diff(i0).max(b.abs_diff(j0)) <= reach {
                let q = b * nx + a;
                if !blocked.get(q).copied().unwrap_or(true) && seen.insert(q) {
                    queue.push_back(q);
                }
            }
        }
    }
    None
}

/// The cells whose centre lies within a wall (or the most of a cell from its line, so a thin
/// wall still shows); none past [`MAX_TESTS`] cells looked at.
fn raster(walls: &[(Vec2, Vec2, f64)], origin: Vec2, cell: f64, nx: usize, ny: usize) -> Option<Vec<bool>> {
    let mut g = vec![false; nx * ny];
    let mut tests = 0usize;
    for &(a, b, t) in walls {
        let len = a.dist(b);
        if !(len > 1e-9 && t.is_finite() && t >= 0.0) {
            continue;
        }
        let r = (t / 2.0).max(0.75 * cell);
        let idx = |v: f64, o: f64, n: usize| ((v - o) / cell).floor().clamp(0.0, n.saturating_sub(1) as f64) as usize;
        let (i0, i1) = (idx(a.x.min(b.x) - r, origin.x, nx), idx(a.x.max(b.x) + r, origin.x, nx));
        let (j0, j1) = (idx(a.y.min(b.y) - r, origin.y, ny), idx(a.y.max(b.y) + r, origin.y, ny));
        let u = (b - a) * (1.0 / len);
        tests = tests.saturating_add((i1 - i0 + 1).saturating_mul(j1 - j0 + 1));
        if tests > MAX_TESTS {
            return None;
        }
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = Vec2::new(origin.x + (i as f64 + 0.5) * cell, origin.y + (j as f64 + 0.5) * cell);
                let s = (p - a).dot(u).clamp(0.0, len);
                if p.dist(a + u * s) <= r
                    && let Some(c) = g.get_mut(j * nx + i)
                {
                    *c = true;
                }
            }
        }
    }
    Some(g)
}

/// The cells inside the walls once their gaps up to `r` cells each side are closed: the walls
/// grown by `r`, the outside flooded from the border, the outside grown back by `r`.
fn enclosed(wall: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    let grown = grow(wall, nx, ny, r);
    let mut outside = vec![false; nx * ny];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let seed = |k: usize, outside: &mut Vec<bool>, queue: &mut VecDeque<usize>| {
        if !grown.get(k).copied().unwrap_or(true)
            && let Some(o) = outside.get_mut(k)
            && !*o
        {
            *o = true;
            queue.push_back(k);
        }
    };
    for i in 0..nx {
        seed(i, &mut outside, &mut queue);
        seed((ny.saturating_sub(1)) * nx + i, &mut outside, &mut queue);
    }
    for j in 0..ny {
        seed(j * nx, &mut outside, &mut queue);
        seed(j * nx + nx.saturating_sub(1), &mut outside, &mut queue);
    }
    while let Some(k) = queue.pop_front() {
        let (i, j) = (k % nx, k / nx);
        if i > 0 {
            seed(k - 1, &mut outside, &mut queue);
        }
        if i + 1 < nx {
            seed(k + 1, &mut outside, &mut queue);
        }
        if j > 0 {
            seed(k - nx, &mut outside, &mut queue);
        }
        if j + 1 < ny {
            seed(k + nx, &mut outside, &mut queue);
        }
    }
    grow(&outside, nx, ny, r).into_iter().map(|o| !o).collect()
}

/// Walls this close to square with the axes (sine of the angle) have their faces snapped to.
const FACE_AXIS_SIN: f64 = 0.01;
/// Most faces snapped to.
const MAX_FACES: usize = 200_000;

/// The walls' faces square with the axes: the x of each north–south wall's two faces and the y
/// of each east–west wall's, sorted.
fn faces_of(walls: &[(Vec2, Vec2, f64)]) -> (Vec<f64>, Vec<f64>) {
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &(a, b, t) in walls.iter().take(MAX_FACES / 2) {
        let len = a.dist(b);
        if !(len > 1e-9 && t.is_finite() && t > 0.0) {
            continue;
        }
        let u = (b - a) * (1.0 / len);
        if u.x.abs() <= FACE_AXIS_SIN {
            let x = (a.x + b.x) / 2.0;
            xs.extend([x - t / 2.0, x + t / 2.0]);
        } else if u.y.abs() <= FACE_AXIS_SIN {
            let y = (a.y + b.y) / 2.0;
            ys.extend([y - t / 2.0, y + t / 2.0]);
        }
    }
    for v in [&mut xs, &mut ys] {
        v.retain(|f| f.is_finite());
        v.sort_by(f64::total_cmp);
    }
    (xs, ys)
}

/// Each of a grid's `n + 1` lines (from `o`, `cell` apart) on the nearest of `faces` within a
/// cell of it, else where it is; inside `lo`–`hi`, and never before the line before it.
fn snapped(faces: &[f64], o: f64, cell: f64, n: usize, lo: f64, hi: f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let g = o + i as f64 * cell;
        let k = faces.partition_point(|f| *f < g);
        let near = [k.checked_sub(1).and_then(|k| faces.get(k)), faces.get(k)]
            .into_iter()
            .flatten()
            .copied()
            .filter(|f| (f - g).abs() <= cell + 1e-9)
            .min_by(|a, b| (a - g).abs().total_cmp(&(b - g).abs()));
        let v = near.unwrap_or(g).clamp(lo, hi);
        out.push(out.last().map_or(v, |p| v.max(*p)));
    }
    out
}

/// The share of the plate's boundary (cell sides with no plate across them) with no wall cell
/// beside it: what a trace bridged.
fn bridged_share(fill: &[bool], wall: &[bool], nx: usize, ny: usize) -> f64 {
    let near = grow(wall, nx, ny, 1);
    let on = |i: usize, j: usize| i < nx && j < ny && fill.get(j * nx + i).copied().unwrap_or(false);
    let (mut sides, mut open) = (0usize, 0usize);
    for j in 0..ny {
        for i in 0..nx {
            if !on(i, j) {
                continue;
            }
            let out = [i == 0 || !on(i - 1, j), !on(i + 1, j), j == 0 || !on(i, j - 1), !on(i, j + 1)].iter().filter(|o| **o).count();
            sides += out;
            if !near.get(j * nx + i).copied().unwrap_or(false) {
                open += out;
            }
        }
    }
    if sides == 0 { 1.0 } else { open as f64 / sides as f64 }
}

/// `g` grown by `r` cells in every direction (a square), by a summed-area table.
fn grow(g: &[bool], nx: usize, ny: usize, r: usize) -> Vec<bool> {
    let w = nx + 1;
    let mut sum = vec![0u32; w * (ny + 1)];
    for j in 0..ny {
        let mut row = 0u32;
        for i in 0..nx {
            row += u32::from(g.get(j * nx + i).copied().unwrap_or(false));
            let above = sum.get(j * w + i + 1).copied().unwrap_or(0);
            if let Some(s) = sum.get_mut((j + 1) * w + i + 1) {
                *s = above + row;
            }
        }
    }
    let at = |i: usize, j: usize| sum.get(j * w + i).copied().unwrap_or(0);
    let mut out = vec![false; nx * ny];
    for j in 0..ny {
        let (j0, j1) = (j.saturating_sub(r), (j + r + 1).min(ny));
        for i in 0..nx {
            let (i0, i1) = (i.saturating_sub(r), (i + r + 1).min(nx));
            let n = (at(i1, j1) + at(i0, j0)).saturating_sub(at(i0, j1) + at(i1, j0));
            if n > 0
                && let Some(o) = out.get_mut(j * nx + i)
            {
                *o = true;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walls 6" thick round a closed loop of corners (feet, 12 units per foot), on their
    /// centrelines 3" in from the outside faces given.
    fn ring(pts: &[(f64, f64)]) -> Vec<(Vec2, Vec2, f64)> {
        let n = pts.len();
        (0..n).map(|k| (pts[k], pts[(k + 1) % n])).map(|(a, b)| (Vec2::new(a.0 * 12.0, a.1 * 12.0), Vec2::new(b.0 * 12.0, b.1 * 12.0), 6.0)).collect()
    }

    fn sf(o: &Outline) -> f64 {
        o.area() / 144.0
    }

    #[test]
    fn an_l_plan_is_its_l_not_its_extents() {
        // Centrelines of an L: 100' × 40' with a 40' × 60' leg; outside faces 3" out.
        let walls = ring(&[(0.25, 0.25), (99.75, 0.25), (99.75, 39.75), (39.75, 39.75), (39.75, 99.75), (0.25, 99.75)]);
        let o = building(&walls, Vec2::new(0.0, 0.0), Vec2::new(1200.0, 1200.0), 12.0).unwrap();
        let want = 100.0 * 40.0 + 40.0 * 60.0;
        assert!((sf(&o) - want).abs() < 0.01 * want, "{} sf, want {want} (extents 10000)", sf(&o));
        // The boundary runs round the L: its length is the L's perimeter.
        let perim: f64 = o.edges.iter().map(|(a, b)| a.dist(*b)).sum::<f64>() / 12.0;
        assert!((perim - 400.0).abs() < 4.0, "{perim}");
    }

    #[test]
    fn the_plate_ends_at_the_walls_faces_not_a_cell_past_them() {
        // The L above, each wall run past its corners by half its thickness (to the outside
        // corner, as a plan's face pairs build it): the plate ends at the outside faces, to the
        // inch, not the cell its walls' ends reach into.
        let ext = |(a, b, t): (Vec2, Vec2, f64)| {
            let u = (b - a) * (1.0 / a.dist(b));
            (a - u * (t / 2.0), b + u * (t / 2.0), t)
        };
        let walls: Vec<(Vec2, Vec2, f64)> =
            ring(&[(0.25, 0.25), (99.75, 0.25), (99.75, 39.75), (39.75, 39.75), (39.75, 99.75), (0.25, 99.75)]).into_iter().map(ext).collect();
        let (lo, hi) = faces(&walls);
        let o = building(&walls, lo, hi, 12.0).unwrap();
        let k = 1e-6;
        for [a, b] in &o.rects {
            let inside = a.x >= -k && a.y >= -k && ((b.x <= 1200.0 + k && b.y <= 480.0 + k) || (b.x <= 480.0 + k && b.y <= 1200.0 + k));
            assert!(inside, "{a:?}–{b:?} past the L's faces");
        }
        let want = 100.0 * 40.0 + 40.0 * 60.0;
        assert!((sf(&o) - want).abs() < 0.002 * want, "{} sf, want {want}", sf(&o));
        // The grid's lines: on a face within a cell, never out of order.
        let xs = snapped(&[10.1, 10.2, 30.0], 0.0, 1.0, 40, 0.0, 40.0);
        assert!(xs.windows(2).all(|w| w[0] <= w[1]), "{xs:?}");
        assert_eq!((xs[10], xs[11], xs[29], xs[31], xs[20]), (10.1, 10.2, 30.0, 30.0, 20.0));
        assert_eq!(snapped(&[f64::NAN], 0.0, 1.0, 2, 0.0, 2.0).len(), 3);
    }

    #[test]
    fn an_entry_with_no_wall_across_it_is_bridged_not_the_extents() {
        // A 100' × 40' body with a 30' × 4' entry projection off its south side (x 35–65'), its
        // storefront drawn with no wall across it: gaps up to a door's don't close round the
        // building; the plate is still the body and the projection, never their extents (the
        // strips beside the projection, 2 × 35' × 4', stay out).
        let mut walls = vec![
            wall((0.25, 4.25), (35.0, 4.25)),
            wall((65.0, 4.25), (99.75, 4.25)),
            wall((35.0, 4.25), (35.0, 0.25)),
            wall((65.0, 4.25), (65.0, 0.25)),
        ];
        walls.extend([wall((99.75, 4.25), (99.75, 44.0)), wall((99.75, 44.0), (0.25, 44.0)), wall((0.25, 44.0), (0.25, 4.25))]);
        let (lo, hi) = faces(&walls);
        let (o, tally) = building_open(&walls, lo, hi, 12.0, &OpenBelow::default());
        let o = o.expect("traced across the entry");
        assert!(tally.bridged && !tally.on_extents, "{tally:?}");
        let want = 100.0 * 40.0 + 30.0 * 4.0;
        assert!((sf(&o) - want).abs() < 0.02 * want, "{} sf, want {want} (extents {})", sf(&o), 100.0 * 44.0);
        // Nothing of the plate in the strips beside the projection.
        let beside = |x: f64, y: f64| y < 3.5 * 12.0 && !(34.5 * 12.0..=65.5 * 12.0).contains(&x);
        assert!(o.rects.iter().all(|[a, b]| !beside((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)), "{:?}", o.rects);
        // A plan whose walls close with a door's gap closed is traced as before, not bridged.
        walls.push(wall((35.0, 0.25), (48.0, 0.25)));
        walls.push(wall((51.0, 0.25), (65.0, 0.25)));
        let (o, tally) = building_open(&walls, lo, hi, 12.0, &OpenBelow::default());
        assert!(o.is_some() && !tally.bridged, "{tally:?}");
        // Walls that close round nothing even across the widest bridged gap: none.
        assert!(building(&[wall((0.0, 0.0), (50.0, 0.0))], Vec2::new(0.0, -3.0), Vec2::new(600.0, 3.0), 12.0).is_none());
    }

    #[test]
    fn a_door_gap_in_the_wall_is_closed_but_a_court_stays_open() {
        // A U: 120' × 80' round a 40' wide court open to the north, with a 3' door gap in the
        // south wall.
        let mut walls =
            ring(&[(0.25, 0.25), (119.75, 0.25), (119.75, 79.75), (80.25, 79.75), (80.25, 30.25), (39.75, 30.25), (39.75, 79.75), (0.25, 79.75)]);
        let (a, b, t) = walls[0];
        walls[0] = (a, Vec2::new(58.0 * 12.0, b.y), t);
        walls.push((Vec2::new(61.0 * 12.0, a.y), b, t));
        let o = building(&walls, Vec2::new(0.0, 0.0), Vec2::new(1440.0, 960.0), 12.0).unwrap();
        let want = 120.0 * 80.0 - 40.0 * 49.5;
        assert!((sf(&o) - want).abs() < 0.01 * want, "{} sf, want {want}", sf(&o));
    }

    #[test]
    fn the_whole_building_holds_its_corridor_open_at_both_ends() {
        // Two rows of rooms 200' × 30', a 6' corridor between them open at both ends.
        let mut walls = ring(&[(0.25, 0.25), (199.75, 0.25), (199.75, 29.75), (0.25, 29.75)]);
        walls.extend(ring(&[(0.25, 36.25), (199.75, 36.25), (199.75, 65.75), (0.25, 65.75)]));
        let (lo, hi) = (Vec2::new(0.0, 0.0), Vec2::new(2400.0, 792.0));
        let slab = building(&walls, lo, hi, 12.0).unwrap();
        let whole = building_whole(&walls, lo, hi, 12.0).unwrap();
        // The slab is the two rows; the whole building has the corridor between them too.
        assert!(sf(&slab) < 200.0 * 61.0, "{} sf", sf(&slab));
        let want = 200.0 * 66.0;
        assert!((sf(&whole) - want).abs() < 0.02 * want, "{} sf, want {want}", sf(&whole));
    }

    /// 6" walls on centrelines (feet, 12 units per foot).
    fn wall(a: (f64, f64), b: (f64, f64)) -> (Vec2, Vec2, f64) {
        (Vec2::new(a.0 * 12.0, a.1 * 12.0), Vec2::new(b.0 * 12.0, b.1 * 12.0), 6.0)
    }

    /// The lower-left of a plate's rectangles (what the storeys were stacked by before Q6735).
    fn rect_corner(o: &Outline) -> Vec2 {
        o.rects.iter().fold(Vec2::new(f64::INFINITY, f64::INFINITY), |c, [a, b]| Vec2::new(c.x.min(a.x).min(b.x), c.y.min(a.y).min(b.y)))
    }

    /// A 60' x 200' shell (6" walls, outside faces at 0 and 60' / 200') with a row of rooms along
    /// its north side, its demising walls teed into the shell.
    fn shell_60_by_200() -> Vec<(Vec2, Vec2, f64)> {
        let mut walls = ring(&[(0.25, 0.25), (199.75, 0.25), (199.75, 59.75), (0.25, 59.75)]);
        walls.push(wall((0.25, 35.0), (199.75, 35.0)));
        for k in 1..10 {
            let x = 20.0 * f64::from(k);
            walls.push(wall((x, 35.0), (x, 59.75)));
        }
        walls
    }

    /// The extents of the walls' faces, sheet units.
    fn faces(walls: &[(Vec2, Vec2, f64)]) -> (Vec2, Vec2) {
        walls.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), (a, b, t)| {
            let r = t / 2.0;
            (
                Vec2::new(lo.x.min(a.x - r).min(b.x - r), lo.y.min(a.y - r).min(b.y - r)),
                Vec2::new(hi.x.max(a.x + r).max(b.x + r), hi.y.max(a.y + r).max(b.y + r)),
            )
        })
    }

    #[test]
    fn stray_pieces_outside_the_face_leave_the_stacking_corner_on_the_loop() {
        let shell = shell_60_by_200();
        let (lo, hi) = faces(&shell);
        let c = loop_corner(&shell, lo, hi, 12.0).expect("a closed loop");
        assert!(c.x.abs() < 3.1 && c.y.abs() < 3.1, "{c:?}");
        // Q6735: three short 6 7/8" pieces 6' outside the south face (a canopy, a symbol), and
        // one 2' piece 3' out: the whole plate's corner moves out with them, the loop's doesn't.
        for stray in [
            vec![
                (Vec2::new(40.0 * 12.0, -6.0 * 12.0), Vec2::new(44.0 * 12.0, -6.0 * 12.0)),
                (Vec2::new(50.0 * 12.0, -6.0 * 12.0), Vec2::new(54.0 * 12.0, -6.0 * 12.0)),
                (Vec2::new(60.0 * 12.0, -6.0 * 12.0), Vec2::new(64.0 * 12.0, -6.0 * 12.0)),
            ],
            vec![(Vec2::new(-3.0 * 12.0, 20.0 * 12.0), Vec2::new(-3.0 * 12.0, 22.0 * 12.0))],
        ] {
            let mut walls = shell.clone();
            walls.extend(stray.iter().map(|(a, b)| (*a, *b, 6.875)));
            let (lo, hi) = faces(&walls);
            let whole = building_whole(&walls, lo, hi, 12.0).expect("whole");
            let old = rect_corner(&whole);
            assert!(old.x < -24.0 || old.y < -24.0, "the stray pulls the plate's corner: {old:?}");
            let c = loop_corner(&walls, lo, hi, 12.0).expect("a closed loop");
            assert!(c.x.abs() < 3.1 && c.y.abs() < 3.1, "{c:?} (the plate's {old:?})");
        }
        // The south face broken by 3' openings into pieces no other wall touches: they are in
        // line with the loop, so still its; the canopy's pieces still aren't.
        let mut broken: Vec<(Vec2, Vec2, f64)> = shell.iter().skip(1).copied().collect();
        let mut x0 = 0.25;
        for x1 in [40.0, 80.0, 120.0, 160.0, 199.75] {
            broken.push(wall((x0, 0.25), (x1, 0.25)));
            x0 = x1 + 3.0;
        }
        let c = loop_corner(&broken, Vec2::new(0.0, 0.0), Vec2::new(2400.0, 720.0), 12.0).expect("a closed loop");
        assert!(c.x.abs() < 3.1 && c.y.abs() < 3.1, "{c:?}");
        broken.extend([50.0, 100.0, 150.0].map(|x| (Vec2::new(x * 12.0, -2.5 * 12.0), Vec2::new(x * 12.0, -6.5 * 12.0), 6.875)));
        let (lo, hi) = faces(&broken);
        assert!(rect_corner(&building_whole(&broken, lo, hi, 12.0).expect("whole")).y < -60.0);
        let c = loop_corner(&broken, lo, hi, 12.0).expect("a closed loop");
        assert!(c.x.abs() < 3.1 && c.y.abs() < 3.1, "{c:?}");
        // A 4' piece hung off the south face by one end (a wing wall) is no part of the loop
        // either.
        let mut walls = shell.clone();
        walls.push(wall((100.0, 0.25), (100.0, -4.0)));
        let (lo, hi) = faces(&walls);
        let c = loop_corner(&walls, lo, hi, 12.0).expect("a closed loop");
        assert!(c.y.abs() < 3.1, "{c:?}");
        // Two rows of rooms either side of a corridor open at both ends (two groups of walls of
        // a size): both are the building.
        let mut walls = ring(&[(0.25, 0.25), (199.75, 0.25), (199.75, 29.75), (0.25, 29.75)]);
        walls.extend(ring(&[(0.25, 36.25), (199.75, 36.25), (199.75, 65.75), (0.25, 65.75)]));
        let c = loop_corner(&walls, Vec2::new(0.0, 0.0), Vec2::new(2400.0, 792.0), 12.0).expect("whole");
        assert!(c.x.abs() < 3.1 && c.y.abs() < 3.1, "{c:?}");
        // Walls that don't close round anything: none.
        assert!(loop_corner(&[wall((0.0, 0.0), (50.0, 0.0))], Vec2::new(0.0, -3.0), Vec2::new(600.0, 3.0), 12.0).is_none());
    }

    #[test]
    fn a_mezzanine_plate_leaves_out_the_space_open_to_below() {
        // A mezzanine plan drawn on the whole building, 60' × 40': the mezzanine is the east 20',
        // behind a guardrail wall at x = 40' with a 3' gate; the rest is labelled open to below.
        let mut walls = ring(&[(0.25, 0.25), (59.75, 0.25), (59.75, 39.75), (0.25, 39.75)]);
        walls.push(wall((40.0, 0.25), (40.0, 18.0)));
        walls.push(wall((40.0, 21.0), (40.0, 39.75)));
        let (lo, hi) = (Vec2::new(0.0, 0.0), Vec2::new(720.0, 480.0));
        let whole = building(&walls, lo, hi, 12.0).unwrap();
        let label = [Vec2::new(20.0 * 12.0, 20.0 * 12.0)];
        let (plate, tally) = building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &label, edges: &[] });
        let plate = plate.unwrap();
        assert_eq!(tally, OpenTally { carved: 1, missed: 0, on_extents: false, bridged: false });
        assert!((sf(&whole) - 2400.0).abs() < 30.0, "{} sf", sf(&whole));
        // The mezzanine's floor: its 20' (and the guardrail's and outer wall's width), no more.
        assert!(sf(&plate) > 19.0 * 40.0 && sf(&plate) < 21.0 * 40.0, "{} sf", sf(&plate));
        // Its boundary runs round the mezzanine only (the outside wall's stub at the guardrail
        // kept): the outside wall along the open space went with it.
        assert!(plate.edges.iter().all(|(a, b)| a.x >= 38.0 * 12.0 && b.x >= 38.0 * 12.0), "{:?}", plate.edges);
        // A label in a space whose edge is drawn not at all (the trace gets out to the whole
        // plate) leaves the plate whole and is counted untraced; a label off the plate is no
        // space's, and no label leaves nothing out.
        let open_ring = ring(&[(0.25, 0.25), (59.75, 0.25), (59.75, 39.75), (0.25, 39.75)]);
        let (p, t) = building_open(&open_ring, lo, hi, 12.0, &OpenBelow { at: &label, edges: &[] });
        assert_eq!(t, OpenTally { carved: 0, missed: 1, on_extents: false, bridged: false });
        assert!((sf(&p.unwrap()) - 2400.0).abs() < 30.0);
        let (p, t) = building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &[Vec2::new(-500.0, 240.0)], edges: &[] });
        assert_eq!(t, OpenTally::default());
        assert!((sf(&p.unwrap()) - 2400.0).abs() < 30.0);
        assert_eq!(building_open(&walls, lo, hi, 12.0, &OpenBelow::default()).1, OpenTally::default());
    }

    /// Feet → a line's ends in sheet units (12 per foot).
    fn edge(a: (f64, f64), b: (f64, f64)) -> (Vec2, Vec2) {
        (Vec2::new(a.0 * 12.0, a.1 * 12.0), Vec2::new(b.0 * 12.0, b.1 * 12.0))
    }

    #[test]
    fn an_open_space_edged_by_a_guardrail_line_is_left_out() {
        // The same 60' × 40' plan, the mezzanine's edge at x = 40' a guardrail drawn as a line
        // (no wall), and a line across the open space that edges nothing (a dimension's, the
        // floor under it drawn through): the space west of the rail is left out, that line too.
        let walls = ring(&[(0.25, 0.25), (59.75, 0.25), (59.75, 39.75), (0.25, 39.75)]);
        let (lo, hi) = (Vec2::new(0.0, 0.0), Vec2::new(720.0, 480.0));
        let edges = [edge((40.0, 0.5), (40.0, 39.5)), edge((10.0, 30.0), (30.0, 30.0))];
        let label = [Vec2::new(20.0 * 12.0, 20.0 * 12.0)];
        let (plate, tally) = building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &label, edges: &edges });
        let plate = plate.unwrap();
        assert_eq!(tally, OpenTally { carved: 1, missed: 0, on_extents: false, bridged: false });
        assert!(sf(&plate) > 19.0 * 40.0 && sf(&plate) < 21.0 * 40.0, "{} sf", sf(&plate));
        assert!(plate.rects.iter().all(|[a, _]| a.x >= 38.0 * 12.0), "no strip of slab along the stray line: {:?}", plate.rects);
        // A second label in the same space is that space's.
        let two = [label[0], Vec2::new(20.0 * 12.0, 10.0 * 12.0)];
        assert_eq!(building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &two, edges: &edges }).1.carved, 1);
        assert_eq!(building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &two, edges: &edges }).1.missed, 0);
        // Lines that leave no space round the label (a hatch's, 2' apart) fall back to the walls'
        // trace: here it gets out to the whole plate, so the label is untraced.
        let hatch: Vec<(Vec2, Vec2)> = (1..20).map(|k| edge((2.0 * k as f64, 0.5), (2.0 * k as f64, 39.5))).collect();
        let (_, t) = building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &label, edges: &hatch });
        assert_eq!(t, OpenTally { carved: 0, missed: 1, on_extents: false, bridged: false });
    }

    #[test]
    fn walls_that_do_not_close_give_their_extents_less_the_open_space() {
        // The plan's walls on the north, east and south only (its west side open), the
        // mezzanine's edge a guardrail line at x = 40': its extents less the space west of it.
        let walls = vec![wall((0.0, 0.25), (59.75, 0.25)), wall((59.75, 0.25), (59.75, 39.75)), wall((59.75, 39.75), (0.0, 39.75))];
        let (lo, hi) = (Vec2::new(0.0, 0.0), Vec2::new(720.0, 480.0));
        assert!(building(&walls, lo, hi, 12.0).is_none());
        let edges = [edge((40.0, 0.5), (40.0, 39.5))];
        let label = [Vec2::new(20.0 * 12.0, 20.0 * 12.0)];
        let (plate, tally) = building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &label, edges: &edges });
        assert_eq!(tally, OpenTally { carved: 1, missed: 0, on_extents: true, bridged: false });
        let plate = plate.unwrap();
        assert!(sf(&plate) > 19.0 * 40.0 && sf(&plate) < 21.0 * 40.0, "{} sf", sf(&plate));
        // No space left out (no edge drawn): no plate, the build's extents as before (a side of
        // the plan missing is no entry to bridge, Q6845).
        assert!(building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &label, edges: &[] }).0.is_none());
        // Nor without a label.
        assert!(building_open(&walls, lo, hi, 12.0, &OpenBelow { at: &[], edges: &edges }).0.is_none());
    }

    /// A storey 130' × 46': a stair (0–10') behind a 3' door at the west end of a 6' corridor
    /// (y 20–26') between two rows of rooms with 3' doors onto it, a second stair (10–20') beside
    /// the corridor with its landing open onto it, the corridor open at its east end into a lobby
    /// (100–130'), and an 8' × 8' hoistway in the lobby with a 4' door and its car drawn inside
    /// (2" lines).
    fn storey() -> (Vec<(Vec2, Vec2, f64)>, Vec<[Vec2; 2]>) {
        let mut w = ring(&[(0.0, 0.0), (130.0, 0.0), (130.0, 46.0), (0.0, 46.0)]);
        // The corridor's walls, broken for the rooms' doors.
        w.extend([wall((10.0, 20.0), (30.0, 20.0)), wall((33.0, 20.0), (60.0, 20.0)), wall((63.0, 20.0), (100.0, 20.0))]);
        // None between the corridor and the second stair.
        w.extend([wall((20.0, 26.0), (40.0, 26.0)), wall((43.0, 26.0), (100.0, 26.0)), wall((20.0, 26.0), (20.0, 46.0))]);
        // The car: 2" lines 1' in from the shaft's walls.
        let car = |a: (f64, f64), b: (f64, f64)| (Vec2::new(a.0 * 12.0, a.1 * 12.0), Vec2::new(b.0 * 12.0, b.1 * 12.0), 2.0);
        w.extend([
            car((111.0, 31.0), (117.0, 31.0)),
            car((117.0, 31.0), (117.0, 37.0)),
            car((117.0, 37.0), (111.0, 37.0)),
            car((111.0, 37.0), (111.0, 31.0)),
        ]);
        // The rooms' party walls.
        for x in [40.0, 70.0] {
            w.push(wall((x, 0.0), (x, 20.0)));
            w.push(wall((x, 26.0), (x, 46.0)));
        }
        // The stair's wall and its door onto the corridor; the lobby's walls stop at the corridor.
        w.extend([wall((10.0, 0.0), (10.0, 21.5)), wall((10.0, 24.5), (10.0, 46.0))]);
        w.extend([wall((100.0, 0.0), (100.0, 20.0)), wall((100.0, 26.0), (100.0, 46.0))]);
        // The hoistway: its door (4') on the north side.
        w.extend([wall((110.0, 30.0), (118.0, 30.0)), wall((110.0, 30.0), (110.0, 38.0)), wall((118.0, 30.0), (118.0, 38.0))]);
        w.extend([wall((110.0, 38.0), (112.0, 38.0)), wall((116.0, 38.0), (118.0, 38.0))]);
        (w, vec![[Vec2::new(-3.0, -3.0), Vec2::new(130.0 * 12.0 + 3.0, 46.0 * 12.0 + 3.0)]])
    }

    fn sf_of(rects: &[[Vec2; 2]]) -> f64 {
        rects.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / 144.0
    }

    fn extents(rects: &[[Vec2; 2]]) -> [f64; 4] {
        rects.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |m, [a, b]| {
            [m[0].min(a.x / 12.0), m[1].min(a.y / 12.0), m[2].max(b.x / 12.0), m[3].max(b.y / 12.0)]
        })
    }

    #[test]
    fn the_stair_and_hoistway_close_at_their_doors_and_the_corridor_runs_between_its_walls() {
        let (walls, shell) = storey();
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let labels = [
            (CirculationKind::Corridor, p(50.0, 23.0)),
            (CirculationKind::Stair, p(5.0, 10.0)),
            (CirculationKind::Hoistway, p(114.0, 34.0)),
            (CirculationKind::Stair, p(15.0, 40.0)),
        ];
        let found = spaces(&walls, &shell, 12.0, &labels);
        let [Ok(corridor), Ok(stair), Ok(hoistway), Ok(open_stair)] = &found[..] else { panic!("{found:?}") };
        // The stair open onto the corridor: its own enclosure (9.5' × 19.75' less the corridor's
        // 1' of give), not the corridor.
        let want = 9.5 * 18.75;
        assert!((sf_of(open_stair) - want).abs() < 0.1 * want, "open stair {} sf, want {want}", sf_of(open_stair));
        assert!(extents(open_stair)[1] > 26.0, "{:?}", extents(open_stair));
        // The stair: inside its walls (9.5' × 45.5'), the door onto the corridor closed.
        let want = 9.5 * 45.5;
        assert!((sf_of(stair) - want).abs() < 0.05 * want, "stair {} sf, want {want}", sf_of(stair));
        // The hoistway: 7.5' × 7.5' inside its shaft's walls (not the car), its door closed (the
        // lobby is not in it).
        let want = 7.5 * 7.5;
        assert!((sf_of(hoistway) - want).abs() < 0.1 * want, "hoistway {} sf, want {want}", sf_of(hoistway));
        // The corridor: from the stair's door to the lobby's far wall along its band, the rooms'
        // doors closed, not spread across the lobby.
        let e = extents(corridor);
        assert!(e[0] > 9.0 && e[0] < 11.5 && e[2] > 128.0, "corridor {e:?}");
        assert!(e[1] > 18.5 && e[3] < 27.5, "corridor {e:?}");
        assert!(sf_of(corridor) < 120.0 * 7.5, "corridor {} sf", sf_of(corridor));
    }

    #[test]
    fn a_room_is_its_floor_inside_its_walls_and_two_labels_in_it_find_it_once() {
        let (walls, shell) = storey();
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let corridor = spaces(&walls, &shell, 12.0, &[(CirculationKind::Corridor, p(50.0, 23.0))]);
        let taken = corridor[0].clone().unwrap();
        let mut f = Floors::new(&walls, &shell, 12.0, &taken).unwrap();
        // A guest room between the party walls at 40' and 70', its door onto the corridor closed.
        let (a, rects) = f.room_at(p(55.0, 10.0)).unwrap();
        let want = 29.5 * 19.5;
        assert!((sf_of(rects) - want).abs() < 0.05 * want, "room {} sf, want {want}", sf_of(rects));
        // Its number elsewhere in it finds it again; the next room is its own; the corridor is taken.
        assert_eq!(f.room_at(p(65.0, 5.0)).unwrap().0, a);
        let (b, _) = f.room_at(p(85.0, 10.0)).unwrap();
        assert_ne!(a, b);
        assert!(f.room_at(p(50.0, 23.0)).is_err());
    }

    #[test]
    fn a_label_on_a_wall_or_in_a_space_already_traced_traces_nothing() {
        let (walls, shell) = storey();
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let labels = [
            // On the stair's wall: a tag, not the stair's label.
            (CirculationKind::Stair, p(10.0, 30.0)),
            (CirculationKind::Stair, p(5.0, 10.0)),
            // The stair labelled twice.
            (CirculationKind::Stair, p(5.0, 40.0)),
            // A "corridor" label in a guest room is a room 30' × 20': it traces the room whole,
            // not a band (wider than a corridor), and is a corridor's size.
            (CirculationKind::Hoistway, p(55.0, 10.0)),
        ];
        let found = spaces(&walls, &shell, 12.0, &labels);
        assert!(found[1].is_ok(), "{found:?}");
        assert_eq!(
            (found[0].as_ref().err().map(String::as_str), found[2].as_ref().err().map(String::as_str)),
            (Some("on a wall"), Some("in a space already traced"))
        );
        // A "hoistway" the size of a guest room is no hoistway.
        assert!(found[3].as_ref().is_err_and(|e| e.starts_with("traced 5")), "{:?}", found[3].as_ref().map(|r| sf_of(r)));
    }

    #[test]
    fn walls_that_enclose_nothing_give_no_outline() {
        let walls = vec![(Vec2::new(0.0, 0.0), Vec2::new(1200.0, 0.0), 6.0), (Vec2::new(0.0, 600.0), Vec2::new(1200.0, 600.0), 6.0)];
        assert!(building(&walls, Vec2::new(0.0, -3.0), Vec2::new(1200.0, 603.0), 12.0).is_none());
    }

    #[test]
    fn hostile_numbers_do_not_panic() {
        let walls = vec![(Vec2::new(f64::NAN, 0.0), Vec2::new(1e300, 1.0), f64::INFINITY), (Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), -1.0)];
        assert!(building(&walls, Vec2::new(0.0, 0.0), Vec2::new(1e300, 1e300), 12.0).is_none());
        assert!(building(&walls, Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), f64::NAN).is_none());
        // A vast plan gets coarser cells, not a vast grid.
        let big = ring(&[(0.0, 0.0), (1e6, 0.0), (1e6, 1e6), (0.0, 1e6)]);
        assert!(building(&big, Vec2::new(-3.0, -3.0), Vec2::new(1.2e7 + 3.0, 1.2e7 + 3.0), 12.0).is_some());
    }

    /// A room 30' × 20' (6" walls, feet × 12 units) with a bath 8' × 8' in its corner behind
    /// a 3' door gap, and, when `passage`, a 4' passage between it and a second room.
    fn bath_plan(passage: bool) -> (Vec<(Vec2, Vec2, f64)>, Vec<[Vec2; 2]>) {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let mut walls = ring(&[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)]);
        // The bath: its wall at x 22 with the door gap from y 3 to y 6, its top at y 8.
        walls.push((p(22.0, 0.0), p(22.0, 3.0), 6.0));
        walls.push((p(22.0, 6.0), p(22.0, 8.0), 6.0));
        walls.push((p(22.0, 8.0), p(30.0, 8.0), 6.0));
        if passage {
            // Two rooms each side of a passage 4' wide (x 11–15), each with a door onto it.
            for x in [11.0, 15.0] {
                walls.push((p(x, 0.0), p(x, 9.0), 6.0));
                walls.push((p(x, 12.0), p(x, 20.0), 6.0));
            }
        }
        (walls, vec![[p(0.0, 0.0), p(30.0, 20.0)]])
    }

    #[test]
    fn a_room_takes_in_its_bath_behind_its_door() {
        let (walls, shell) = bath_plan(false);
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (n, rects) = f.room_at(p(10.0, 12.0)).unwrap();
        let before = sf_of(rects);
        // The door gap closed: the room stops at the bath's walls (its 64 sf out).
        assert!(before < 30.0 * 20.0 - 50.0, "{before} sf");
        let joined = f.join_pockets(&[]);
        let [(m, rects)] = joined[..] else { panic!("one room changed: {joined:?}") };
        assert_eq!(m, n);
        let after = sf_of(rects);
        assert!(after > before + 50.0 && after < 30.0 * 20.0, "{before} → {after} sf");
        // The bath is the room's now: its label there finds the room.
        assert_eq!(f.room_at(p(26.0, 4.0)).unwrap().0, n);
    }

    #[test]
    fn a_closet_the_trace_got_into_is_carved_out_of_the_room() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // A room 30' × 20' with a closet (x 22–30, y 0–8) whose opening (y 2–8, 6') is wider
        // than the trace closes: the room's trace takes the closet in.
        let mut walls = ring(&[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)]);
        walls.push((p(22.0, 0.0), p(22.0, 2.0), 6.0));
        walls.push((p(22.0, 8.0), p(30.0, 8.0), 6.0));
        let shell = vec![[p(0.0, 0.0), p(30.0, 20.0)]];
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (n, rects) = f.room_at(p(10.0, 12.0)).unwrap();
        let before = sf_of(rects);
        assert_eq!(f.room_at(p(26.0, 4.0)).unwrap().0, n, "the closet is in the room's trace");
        // Its drawn outline carved out: a room of its own, the room's floor less it.
        let closet = [p(22.0, 0.0), p(30.0, 0.0), p(30.0, 8.0), p(22.0, 8.0)];
        let c = f.carve(n, &closet).expect("carved");
        assert_ne!(c, n);
        let (room, cl) = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(c).unwrap()));
        assert!((40.0..=64.0).contains(&cl), "closet {cl} sf");
        assert!((room + cl - before).abs() < 1.0 && room < before - 40.0, "{before} → {room} + {cl}");
        assert_eq!(f.room_at(p(26.0, 4.0)).unwrap().0, c, "its label finds the closet");
        assert_eq!(f.room_at(p(10.0, 12.0)).unwrap().0, n);
        // Carving all of a room, or a sliver smaller than a room, changes nothing.
        let all = [p(-1.0, -1.0), p(31.0, -1.0), p(31.0, 21.0), p(-1.0, 21.0)];
        assert_eq!(f.carve(n, &all), None);
        let sliver = [p(1.0, 10.0), p(3.0, 10.0), p(3.0, 12.0), p(1.0, 12.0)];
        assert_eq!(f.carve(n, &sliver), None);
        assert!((sf_of(f.rects(n).unwrap()) - room).abs() < 1e-9);
    }

    /// Q6487: a room open to the next one along one side (its wall stops 10' short of the far
    /// wall) is in that room's trace; with a label of its own there it is parted along its wall's
    /// line, and with no other label in the trace nothing changes.
    #[test]
    fn a_room_open_on_one_side_is_parted_along_its_walls_line() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // 40' x 20'; a wall at y 12 from x 14 to 40: the strip above it (y 12-20) is open to the
        // rest between x 0 and 14.
        let mut walls = ring(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        walls.push((p(14.0, 12.0), p(40.0, 12.0), 6.0));
        let shell = vec![[p(0.0, 0.0), p(40.0, 20.0)]];
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (main, at_main) = (p(20.0, 5.0), p(28.0, 16.0));
        let (n, rects) = f.room_at(main).unwrap();
        let before = sf_of(rects);
        assert_eq!(f.room_at(at_main).unwrap().0, n, "the strip is in the room's trace");
        // Too short a reach: nothing changes.
        assert_eq!(f.split_open(n, at_main, &[main], 8.0 * 12.0), None);
        // No other label in the room: nothing to part.
        assert_eq!(f.split_open(n, at_main, &[], 16.0 * 12.0), None);
        let s = f.split_open(n, at_main, &[main], 16.0 * 12.0).expect("parted");
        assert_ne!(s, n);
        let (room, strip) = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(s).unwrap()));
        // The strip: 40' x 8' less the walls' halves (about 39.5' x 7.5').
        assert!((260.0..=310.0).contains(&strip), "strip {strip} sf");
        assert!((room + strip - before).abs() <= 10.0 && room > strip, "{before} → {room} + {strip}");
        assert_eq!(f.room_at(at_main).unwrap().0, s, "its label finds the strip");
        assert_eq!(f.room_at(main).unwrap().0, n);
        // Hostile reaches change nothing.
        assert_eq!(f.split_open(n, main, &[at_main], f64::NAN), None);
        assert_eq!(f.split_open(n, main, &[at_main], -1.0), None);
    }

    /// Q6708: two rooms open to each other through a 5'-6" gap (no door, no wall across) trace as
    /// one floor. Divided between their tags, each is its own room up to the opening wherever in
    /// it its tag stands: a tag beside the opening takes none of the far room's floor (as it
    /// would by distance alone), and the parts add up to the floor.
    #[test]
    fn a_floor_two_rooms_share_through_an_opening_is_divided_at_the_opening() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // 60' x 20': a wall at x 20 from the north wall down to y 6, the west room (20' x 20')
        // open to the east one (40' x 20') below it.
        let mut walls = ring(&[(0.0, 0.0), (60.0, 0.0), (60.0, 20.0), (0.0, 20.0)]);
        walls.push((p(20.0, 6.0), p(20.0, 20.0), 6.0));
        let shell = vec![[p(0.0, 0.0), p(60.0, 20.0)]];
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (west, east) = (p(18.0, 4.0), p(58.0, 18.0));
        let (n, rects) = f.room_at(west).unwrap();
        let whole = sf_of(rects);
        assert_eq!(f.room_at(east).unwrap().0, n, "one floor");
        // One tag, or tags on one spot: nothing to divide.
        assert!(f.divide(n, &[west], &[], 0.0).is_empty());
        assert!(f.divide(n, &[west, west], &[], 0.0).is_empty());
        assert_eq!(sf_of(f.rects(n).unwrap()), whole);
        let got = f.divide(n, &[west, east], &[], 0.0);
        assert_eq!(got.first().copied().flatten(), Some(n), "{got:?}");
        let e = got.get(1).copied().flatten().expect("the east room");
        let (w_sf, e_sf) = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(e).unwrap()));
        // About 19'-6" x 19'-6" and 39'-6" x 19'-6" inside the walls.
        assert!((340.0..=410.0).contains(&w_sf), "west {w_sf} sf");
        assert!((730.0..=800.0).contains(&e_sf), "east {e_sf} sf");
        assert!((w_sf + e_sf - whole).abs() < 1e-6, "{w_sf} + {e_sf} of {whole}");
        let reach = f.rects(n).unwrap().iter().map(|r| r[1].x).fold(f64::NEG_INFINITY, f64::max);
        assert!(reach <= p(20.5, 0.0).x, "the west room reaches x {} over the opening", reach / 12.0);
        assert_eq!(f.room_at(east).unwrap().0, e);
        assert_eq!(f.room_at(west).unwrap().0, n);
        // Hostile tags change nothing.
        let before = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(e).unwrap()));
        assert!(f.divide(n, &[Vec2::new(f64::NAN, 0.0), east], &[], 0.0).is_empty());
        assert!(f.divide(99, &[west, east], &[], 0.0).is_empty());
        assert_eq!((sf_of(f.rects(n).unwrap()), sf_of(f.rects(e).unwrap())), before);
    }

    /// Q6708: a tag whose part of the floor would be smaller than a room (it stands between two
    /// others a few inches either side) makes no room; the rest are divided without it, their
    /// parts still the whole floor.
    #[test]
    fn a_tag_whose_part_is_smaller_than_a_room_makes_none() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let walls = ring(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let shell = vec![[p(0.0, 0.0), p(40.0, 20.0)]];
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (a, b, c, d) = (p(10.0, 10.0), p(29.6, 10.0), p(30.0, 10.0), p(30.4, 10.0));
        let (n, rects) = f.room_at(a).unwrap();
        let whole = sf_of(rects);
        let got = f.divide(n, &[a, b, c, d], &[], 0.0);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got.first().copied().flatten(), Some(n));
        assert_eq!(got.get(2).copied().flatten(), None, "c's part is a sliver: {got:?}");
        let parts: Vec<f64> = got.iter().flatten().map(|m| sf_of(f.rects(*m).unwrap())).collect();
        assert_eq!(parts.len(), 3, "{got:?}");
        assert!(parts.iter().all(|x| *x >= ROOM_SF.0), "{parts:?}");
        assert!((parts.iter().sum::<f64>() - whole).abs() < 1e-6, "{parts:?} of {whole}");
    }

    /// Q6856: two rooms open to each other where nothing narrows between them (one open hall)
    /// each print their area. The floor is parted by a straight line where each part comes
    /// nearest its printed share, not halfway between the tags (by distance each would be about
    /// half). Without printed areas, by distance as before.
    #[test]
    fn rooms_printing_their_areas_are_parted_to_them_where_nothing_narrows() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let walls = ring(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        let shell = vec![[p(0.0, 0.0), p(40.0, 20.0)]];
        let (a, b) = (p(8.0, 10.0), p(32.0, 10.0));
        // By distance: about half each.
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (n, rects) = f.room_at(a).unwrap();
        let whole = sf_of(rects);
        let got = f.divide(n, &[a, b], &[Some(250.0), None], 0.15);
        let m = got.get(1).copied().flatten().expect("b's room");
        let (sa, sb) = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(m).unwrap()));
        assert!((sa - sb).abs() < 0.1 * whole, "one printed area divides by distance: {sa} / {sb}");
        // Both printed (250 and 550 of the 800 the plan prints): parted to them.
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (n, _) = f.room_at(a).unwrap();
        let got = f.divide(n, &[a, b], &[Some(250.0), Some(550.0)], 0.15);
        let m = got.get(1).copied().flatten().expect("b's room");
        let (sa, sb) = (sf_of(f.rects(n).unwrap()), sf_of(f.rects(m).unwrap()));
        assert!((sa + sb - whole).abs() < 1e-6, "{sa} + {sb} of {whole}");
        for (got, printed) in [(sa, 250.0), (sb, 550.0)] {
            let want = printed / 800.0 * whole;
            assert!((got - want).abs() <= 0.05 * want, "{got} sf, its share {want:.0}: {sa} / {sb}");
        }
        // A straight line across: each part one rectangle, the full depth of the hall.
        assert_eq!(f.rects(n).unwrap().len(), 1, "{:?}", f.rects(n));
        assert_eq!(f.rects(m).unwrap().len(), 1, "{:?}", f.rects(m));
        assert_eq!(f.room_at(a).unwrap().0, n);
        assert_eq!(f.room_at(b).unwrap().0, m);
    }

    /// Q6856: a counter's ends narrow a floor near one tag (a 7' pass between two stubs) that the
    /// printed areas say is no place the rooms meet: the floor is parted to the printed areas
    /// instead. Where the narrowing's parts agree with the printed areas, it is kept.
    #[test]
    fn a_narrowing_the_printed_areas_disagree_with_is_not_where_rooms_meet() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let mut walls = ring(&[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)]);
        walls.push((p(10.0, 0.0), p(10.0, 6.5), 6.0));
        walls.push((p(10.0, 13.5), p(10.0, 20.0), 6.0));
        let shell = vec![[p(0.0, 0.0), p(40.0, 20.0)]];
        let (a, b) = (p(5.0, 10.0), p(32.0, 10.0));
        let divided = |printed: [f64; 2]| {
            let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
            let (n, rects) = f.room_at(a).unwrap();
            let whole = sf_of(rects);
            let got = f.divide(n, &[a, b], &printed.map(Some), 0.15);
            let m = got.get(1).copied().flatten().expect("b's room");
            let reach = f.rects(n).unwrap().iter().map(|r| r[1].x).fold(f64::NEG_INFINITY, f64::max) / 12.0;
            (sf_of(f.rects(n).unwrap()), sf_of(f.rects(m).unwrap()), whole, reach)
        };
        // The stubs' line: about 10' x 19' west of it.
        let (sa, sb, whole, reach) = divided([190.0, 570.0]);
        assert!(reach <= 10.5, "printed areas that agree keep the narrowing: west reaches {reach}' ({sa} / {sb})");
        assert!((sa + sb - whole).abs() < 1e-6);
        // 500 / 260: the west room runs past the stubs, to about 25'.
        let (sa, sb, whole, reach) = divided([500.0, 260.0]);
        assert!((sa + sb - whole).abs() < 1e-6, "{sa} + {sb} of {whole}");
        for (got, printed) in [(sa, 500.0), (sb, 260.0)] {
            let want = printed / 760.0 * whole;
            assert!((got - want).abs() <= 0.075 * want, "{got} sf, its share {want:.0}: {sa} / {sb}");
        }
        assert!(reach > 20.0, "the west room stops at the stubs ({reach}'): {sa} / {sb}");
    }

    /// Q6856: straight cuts on an L-shaped floor, four tags printing their areas: each part
    /// keeps the floor joined to its tag, and each is within a few percent of its share.
    #[test]
    fn straight_cuts_share_an_l_shaped_floor_to_printed_areas() {
        // 40 x 30 cells: the top 12 rows the full width, below them the west 20 columns only.
        let (w, h) = (40usize, 30usize);
        let mask: Vec<bool> = (0..w * h).map(|k| k / w >= 18 || k % w < 20).collect();
        let cells = mask.iter().filter(|x| **x).count() as f64;
        let at = |i: usize, j: usize| j * w + i;
        let tags = [(0usize, at(32, 24), 300.0), (1, at(6, 26), 350.0), (2, at(3, 4), 90.0), (3, at(14, 4), 160.0)];
        let total: f64 = tags.iter().map(|t| t.2).sum();
        let out = cut_to_printed(&mask, w, h, &tags);
        for (k, m) in mask.iter().enumerate() {
            assert_eq!(out.get(k).copied().flatten().is_some(), *m, "cell {k}");
        }
        for (t, k0, sf) in tags {
            let got = out.iter().filter(|o| **o == Some(t)).count() as f64;
            let want = sf / total * cells;
            assert!((got - want).abs() <= 0.08 * want, "tag {t}: {got} cells, its share {want:.0}");
            assert_eq!(out.get(k0).copied().flatten(), Some(t), "its own cell");
        }
        // Hostile input: nothing.
        assert!(cut_to_printed(&mask, w + 1, h, &tags).iter().all(Option::is_none));
        assert!(cut_to_printed(&mask, w, h, &[]).iter().all(Option::is_none));
    }

    #[test]
    fn a_pocket_with_its_own_label_or_two_rooms_round_it_stays_out() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // A label in the bath that traced nothing keeps it out of the room.
        let (walls, shell) = bath_plan(false);
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        f.room_at(p(10.0, 12.0)).unwrap();
        assert!(f.join_pockets(&[p(26.0, 4.0)]).is_empty());
        // A passage between two rooms is neither's.
        let (walls, shell) = bath_plan(true);
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (a, _) = f.room_at(p(5.0, 10.0)).unwrap();
        let (b, before) = f.room_at(p(18.0, 15.0)).unwrap();
        let before = sf_of(before);
        assert_ne!(a, b);
        let joined = f.join_pockets(&[]);
        // The right room takes its bath only; the passage stays out of both.
        assert!(joined.iter().all(|(m, _)| *m == b), "{joined:?}");
        let after = joined.first().map_or(before, |(_, r)| sf_of(r));
        assert!(after < before + 8.0 * 8.0 + 10.0, "{before} → {after}: the passage went in too");
        assert!(f.room_at(p(13.0, 4.0)).is_err() || f.room_at(p(13.0, 4.0)).is_ok_and(|(m, _)| m != a && m != b));
    }

    /// A 30' × 20' building (6" walls, feet × 12 units): room A west of a partition at x 14
    /// with a 3'-6" open passage (y 2–5.5); east of it room B north of a wall at y 12 with a 3'
    /// door gap (x 16–19), and south of that wall floor no label traces (16' × 12').
    fn back_corridor_plan() -> Floors {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let mut walls = ring(&[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)]);
        walls.push((p(14.0, 0.0), p(14.0, 2.0), 4.0));
        walls.push((p(14.0, 5.5), p(14.0, 20.0), 4.0));
        walls.push((p(14.0, 12.0), p(16.0, 12.0), 4.0));
        walls.push((p(19.0, 12.0), p(30.0, 12.0), 4.0));
        Floors::new(&walls, &[[p(0.0, 0.0), p(30.0, 20.0)]], 12.0, &[]).unwrap()
    }

    #[test]
    fn untraced_floor_holding_a_rooms_door_mark_is_that_rooms() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let mut f = back_corridor_plan();
        let (a, rects) = f.room_at(p(6.0, 10.0)).unwrap();
        let before = sf_of(rects);
        let (b, _) = f.room_at(p(24.0, 16.0)).unwrap();
        assert_ne!(a, b);
        // Two rooms round it, bigger than a bath: the pocket pass leaves it out.
        assert!(f.join_pockets(&[]).iter().all(|(m, r)| *m != a || sf_of(r) < before + 10.0));
        let before = sf_of(f.rects(a).unwrap());
        // A's door mark by the floor: it is A's.
        let joined = f.join_marked(&[(a, p(28.0, 3.0))], &[]);
        let [(m, rects)] = joined[..] else { panic!("one room changed: {joined:?}") };
        assert_eq!(m, a);
        let after = sf_of(rects);
        assert!(after > before + 0.8 * 16.0 * 12.0 && after < before + 16.0 * 12.0 + 10.0, "{before} → {after} sf");
        assert_eq!(f.room_at(p(22.0, 6.0)).unwrap().0, a);
    }

    #[test]
    fn untraced_floor_with_its_own_label_or_two_rooms_marks_stays_out() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let traced = |f: &mut Floors| (f.room_at(p(6.0, 10.0)).unwrap().0, f.room_at(p(24.0, 16.0)).unwrap().0);
        // A label of its own there (one that traced nothing).
        let mut f = back_corridor_plan();
        let (a, _) = traced(&mut f);
        assert!(f.join_marked(&[(a, p(28.0, 3.0))], &[p(22.0, 6.0)]).is_empty());
        // Both rooms' doors marked in it: a corridor serving both, neither's.
        let mut f = back_corridor_plan();
        let (a, b) = traced(&mut f);
        assert!(f.join_marked(&[(a, p(28.0, 3.0)), (b, p(25.0, 3.0))], &[]).is_empty());
        // A's mark standing on B's floor marks nothing here; no mark, nothing.
        let mut f = back_corridor_plan();
        let (a, _) = traced(&mut f);
        assert!(f.join_marked(&[(a, p(24.0, 13.0))], &[]).is_empty());
        assert!(f.join_marked(&[], &[]).is_empty());
        // A room the grid doesn't have, a mark off the grid or NaN: nothing, no panic.
        assert!(f.join_marked(&[(99, p(28.0, 3.0)), (a, p(-500.0, 3.0)), (a, Vec2::new(f64::NAN, 3.0))], &[]).is_empty());
    }

    /// A 60' × 30' building (6" walls, feet × 12 units) whose north side steps in round a
    /// storefront: a notch 18' wide (x 20–38) and 6' deep (y 24–30) open to the north (a canopy
    /// over the entry), its storefront wall along y 24 with a `door`-wide gap from x 27. The
    /// shell as the build makes it ([`building_whole`]: the notch's 18' closed, so it is in).
    fn storefront_notch(door: f64) -> (Vec<(Vec2, Vec2, f64)>, Vec<[Vec2; 2]>) {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let w = |a: (f64, f64), b: (f64, f64)| (p(a.0, a.1), p(b.0, b.1), 6.0);
        let walls = vec![
            w((0.0, 0.0), (60.0, 0.0)),
            w((60.0, 0.0), (60.0, 30.0)),
            w((60.0, 30.0), (38.0, 30.0)),
            w((38.0, 30.0), (38.0, 24.0)),
            w((38.0, 24.0), (27.0 + door, 24.0)),
            w((27.0, 24.0), (20.0, 24.0)),
            w((20.0, 24.0), (20.0, 30.0)),
            w((20.0, 30.0), (0.0, 30.0)),
            w((0.0, 30.0), (0.0, 0.0)),
        ];
        let shell = building_whole(&walls, p(-0.25, -0.25), p(60.25, 30.25), 12.0).expect("a shell").rects;
        (walls, shell)
    }

    /// The building's floor inside its walls (6"), less the notch: the room's floor.
    const INSIDE_SF: f64 = 59.5 * 23.5 + 19.5 * 6.0 + 21.5 * 6.0;

    #[test]
    fn a_canopy_notch_outside_a_storefront_is_no_rooms_pocket() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        let (walls, shell) = storefront_notch(3.5);
        let notch = p(29.0, 27.0);
        // The shell took the notch in (its 18' closed): nothing but the walls tells it outside.
        assert!(shell.iter().any(|[a, b]| notch.x > a.x && notch.x < b.x && notch.y > a.y && notch.y < b.y), "{shell:?}");
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let (n, rects) = f.room_at(p(10.0, 10.0)).unwrap();
        let before = sf_of(rects);
        assert!((before - INSIDE_SF).abs() < 15.0, "{before} sf, not {INSIDE_SF}");
        // The notch behind the 3'-6" door is floor no label traced, 108 sf, touching the room
        // only: a pocket. It is outdoors (open to the north), so the room doesn't take it in.
        let joined = f.join_pockets(&[]);
        assert!(joined.iter().all(|(m, r)| *m != n || sf_of(r) < INSIDE_SF + 15.0), "the notch went in: {joined:?}");
        assert!(sf_of(f.rects(n).unwrap()) < INSIDE_SF + 15.0);
        // Its own label (a patio's) traces it: outdoors, not the room.
        assert!(f.room_at(notch).map(|r| r.0) != Ok(n));
    }

    #[test]
    fn a_storefront_door_wider_than_the_trace_closes_keeps_the_canopy_out() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // A 6' pair of doors: the trace gets through the gap into the notch.
        let (walls, shell) = storefront_notch(6.0);
        let shut = [(p(27.0, 24.0), p(33.0, 24.0), 2.0)];
        let mut f = Floors::with_openings(&walls, &shell, 12.0, &[], &shut).unwrap();
        let (n, rects) = f.room_at(p(10.0, 10.0)).unwrap();
        let area = sf_of(rects);
        // Shut, the doors keep the outside out: the room is its floor, the notch no part of it.
        assert!((area - INSIDE_SF).abs() < 20.0, "{area} sf, not {INSIDE_SF}");
        assert!(f.room_at(p(29.0, 27.5)).map(|r| r.0) != Ok(n));
        // Its doors not known, nothing tells the room from the outside it opens onto: traced
        // as before (the notch in).
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let area = sf_of(f.room_at(p(10.0, 10.0)).unwrap().1);
        assert!(area > INSIDE_SF + 80.0, "{area} sf");
    }

    #[test]
    fn a_room_with_a_window_gap_in_its_outside_wall_keeps_its_floor() {
        let p = |x: f64, y: f64| Vec2::new(x * 12.0, y * 12.0);
        // A room 30' × 20' whose south wall has an 8' gap (a window the plan draws no pane in).
        let mut walls = ring(&[(0.0, 20.0), (0.0, 0.0), (10.0, 0.0)]);
        walls.pop();
        walls.extend([(p(18.0, 0.0), p(30.0, 0.0), 6.0), (p(30.0, 0.0), p(30.0, 20.0), 6.0), (p(30.0, 20.0), p(0.0, 20.0), 6.0)]);
        let shell = building_whole(&walls, p(-0.25, -0.25), p(30.25, 20.25), 12.0).expect("a shell").rects;
        let mut f = Floors::new(&walls, &shell, 12.0, &[]).unwrap();
        let area = sf_of(f.room_at(p(15.0, 10.0)).unwrap().1);
        assert!((area - 29.5 * 19.5).abs() < 10.0, "{area} sf");
    }
}
