//! Planar regions: find the closed boundary around a point from a soup of curves (HATCH pick
//! points, BOUNDARY, REGION).
//!
//! The curves arrive as polylines. Segments are split at every crossing, vertices merged within
//! a tolerance, and the face to the left of the edge hit by a ray from the point is traced by
//! always taking the sharpest left turn.
//!
//! Islands are the connected groups of curves that lie inside that face without touching its
//! boundary; each one contributes the outline of its outside (traced the same way, clockwise
//! around the group), so a square drawn as four separate lines is as much an island as a closed
//! polyline.

use std::collections::HashMap;

use crate::{Bounds2, Line, Vec2, line_line, point_in_polygon, shoelace};

/// Upper bound on input segments (keeps the quadratic split bounded on hostile input).
pub const MAX_SEGMENTS: usize = 60_000;

/// Most candidate pairs visited in the crossing search: every visit counts, also a pair skipped
/// because its boxes don't meet or because it is tested in another cell. Many segments crowded
/// into one grid cell (a dense detail far from the rest of a drawing) are otherwise visited
/// pair by pair without a test being counted (CWE-407).
const MAX_PAIR_VISITS: u64 = 60_000_000;

/// Upper bound on islands reported for one boundary (hostile input with many tiny shapes).
pub const MAX_ISLANDS: usize = 4096;

/// Upper bound on open curve ends considered for closing gaps, and on the pairs compared.
const MAX_GAP_ENDS: usize = 50_000;
const MAX_GAP_PAIRS: usize = 5_000_000;

/// The closed boundary around a point and the islands inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Boundary {
    /// Counter-clockwise outer loop.
    pub outer: Vec<Vec2>,
    /// Groups of curves inside `outer` that don't touch it and don't surround the point.
    pub islands: Vec<Island>,
    /// Indices into the input polylines that make up `outer`, ascending.
    pub outer_sources: Vec<usize>,
    /// How `outer` runs along the input polylines, in order: each stretch traced along one of
    /// them (its parameter range is the stretch of points), so an exact curve can be rebuilt
    /// between the stretch's ends instead of keeping the chords.
    pub outer_runs: Vec<Run>,
}

/// A stretch of a traced loop that follows one input polyline.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The input polyline, `None` for a bridged gap.
    pub source: Option<usize>,
    /// First point of the stretch, an index into the loop.
    pub from: usize,
    /// Last point of the stretch: an index into the loop counted on past its length when the
    /// stretch wraps round to the start (`to % len`); `to - from` is the stretch's edge count.
    pub to: usize,
}

impl Run {
    /// The loop's points along the stretch, first to last.
    pub fn points<'a>(&self, outer: &'a [Vec2]) -> impl Iterator<Item = Vec2> + 'a {
        let n = outer.len().max(1);
        (self.from..=self.to).filter_map(move |i| outer.get(i % n).copied())
    }
}

/// One island: the outside outline of a connected group of curves.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    /// Counter-clockwise outline (dangling ends removed).
    pub outline: Vec<Vec2>,
    /// Indices into the input polylines that make up the group, ascending.
    pub sources: Vec<usize>,
}

fn key(p: Vec2, origin: Vec2, q: f64) -> (i64, i64) {
    // The drawing may be georeferenced far from (0, 0). Quantizing absolute
    // coordinates saturates i64 and aliases distinct vertices into one key.
    // Shift to the bounds origin before converting to tolerance-sized bins.
    (((p.x - origin.x) / q).round() as i64, ((p.y - origin.y) / q).round() as i64)
}

#[derive(Debug)]
struct Graph {
    pts: Vec<Vec2>,
    adj: Vec<Vec<usize>>,
    /// (graph vertex, input polyline) for every input segment: which curve touches which group.
    src: Vec<(usize, usize)>,
    /// The input polyline of every edge (lower vertex index first).
    edge_src: HashMap<(usize, usize), usize>,
}

/// Why no graph was built: nothing to build from, or too much (the work caps were reached).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fail {
    Empty,
    Complex,
}

fn build_r(polys: &[Vec<Vec2>], tol: f64) -> Result<Graph, Fail> {
    let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    for (k, pl) in polys.iter().enumerate() {
        for w in pl.windows(2) {
            if let [a, b] = w
                && a.is_finite()
                && b.is_finite()
                && !a.near(*b, tol)
            {
                segs.push((*a, *b));
                owner.push(k);
            }
        }
        if segs.len() > MAX_SEGMENTS {
            return Err(Fail::Complex);
        }
    }
    if segs.is_empty() {
        return Err(Fail::Empty);
    }
    // Split points per segment (parameters), found with a uniform grid.
    let bb = Bounds2::from_points(segs.iter().flat_map(|(a, b)| [*a, *b]));
    let n = segs.len();
    let cells = ((n as f64).sqrt().ceil() as usize).clamp(1, 512);
    let cw = (bb.width() / cells as f64).max(1e-12);
    let ch = (bb.height() / cells as f64).max(1e-12);
    let cell = |p: Vec2| {
        (
            ((p.x - bb.min.x) / cw).floor().clamp(0.0, (cells - 1) as f64) as usize,
            ((p.y - bb.min.y) / ch).floor().clamp(0.0, (cells - 1) as f64) as usize,
        )
    };
    let mut grid: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    // Segments registered along their path rather than in every cell of their box.
    let mut long = vec![false; n];
    for (i, (a, b)) in segs.iter().enumerate() {
        let (x0, y0) = cell(a.min(*b));
        let (x1, y1) = cell(a.max(*b));
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 4096 {
            if let Some(l) = long.get_mut(i) {
                *l = true;
            }
            // A long segment: the cells along it (not its whole box), every one of them; a cell
            // skipped would miss a crossing there and leave two edges crossing without a vertex.
            let steps = (((b.x - a.x).abs() / cw).max((b.y - a.y).abs() / ch) * 2.0).ceil().clamp(1.0, 8192.0) as usize;
            let mut last = None;
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let (cx, cy) = cell(*a + (*b - *a) * t);
                for gx in cx.saturating_sub(1)..=(cx + 1).min(cells - 1) {
                    for gy in cy.saturating_sub(1)..=(cy + 1).min(cells - 1) {
                        if last != Some((gx, gy, i)) {
                            let l = grid.entry((gx, gy)).or_default();
                            if l.last() != Some(&i) {
                                l.push(i);
                            }
                        }
                        last = Some((gx, gy, i));
                    }
                }
            }
            continue;
        }
        for gx in x0..=x1 {
            for gy in y0..=y1 {
                grid.entry((gx, gy)).or_default().push(i);
            }
        }
    }
    let mut splits: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; n];
    // A short segment is in every cell of its box, so two of them share exactly the cells from
    // the larger of their lowest cells up: the pair is tested once, in that first shared cell. A
    // long segment isn't in all the cells of its box, so pairs with one are remembered instead.
    let boxes: Vec<Bounds2> = segs.iter().map(|(a, b)| Bounds2::new(*a, *b).expand(tol)).collect();
    let lowest: Vec<(usize, usize)> = segs.iter().map(|(a, b)| cell(a.min(*b))).collect();
    let mut tested = std::collections::HashSet::new();
    let mut tests = 0usize;
    let mut visits = 0u64;
    for (&here, list) in &grid {
        for (k, &i) in list.iter().enumerate() {
            for &j in list.iter().skip(k + 1) {
                visits += 1;
                if visits > MAX_PAIR_VISITS {
                    return Err(Fail::Complex);
                }
                if i == j {
                    continue;
                }
                let (Some(bi), Some(bj)) = (boxes.get(i), boxes.get(j)) else { continue };
                if !bi.intersects(bj) {
                    continue;
                }
                if long.get(i).copied().unwrap_or(true) || long.get(j).copied().unwrap_or(true) {
                    if !tested.insert((i.min(j), i.max(j))) {
                        continue;
                    }
                } else {
                    let (Some(li), Some(lj)) = (lowest.get(i), lowest.get(j)) else { continue };
                    if (li.0.max(lj.0), li.1.max(lj.1)) != here {
                        continue;
                    }
                }
                tests += 1;
                let (Some(si), Some(sj)) = (segs.get(i), segs.get(j)) else { continue };
                let li = Line::new(si.0, si.1);
                let lj = Line::new(sj.0, sj.1);
                if let Some(x) = line_line(&li, &lj) {
                    if let Some(v) = splits.get_mut(i) {
                        v.push(li.param_of(x).clamp(0.0, 1.0));
                    }
                    if let Some(v) = splits.get_mut(j) {
                        v.push(lj.param_of(x).clamp(0.0, 1.0));
                    }
                } else {
                    // Collinear overlap (double-line walls traced from a PDF): each splits where
                    // the other ends on it, so the shared stretch becomes shared edges.
                    for (l, m, k) in [(&li, &lj, i), (&lj, &li, j)] {
                        for q in [m.a, m.b] {
                            let t = l.param_of(q);
                            if t > 0.0
                                && t < 1.0
                                && l.at(t).dist(q) <= tol
                                && let Some(v) = splits.get_mut(k)
                            {
                                v.push(t);
                            }
                        }
                    }
                }
                if tests > 20_000_000 || tested.len() > 20_000_000 {
                    return Err(Fail::Complex);
                }
            }
        }
    }
    let mut g = Graph { pts: Vec::new(), adj: Vec::new(), src: Vec::with_capacity(n), edge_src: HashMap::new() };
    let mut index: HashMap<(i64, i64), usize> = HashMap::new();
    let mut vid = |p: Vec2, g: &mut Graph| -> usize {
        let k = key(p, bb.min, tol);
        *index.entry(k).or_insert_with(|| {
            g.pts.push(p);
            g.adj.push(Vec::new());
            g.pts.len() - 1
        })
    };
    for (i, (a, b)) in segs.iter().enumerate() {
        let mut ts = splits.get(i).cloned().unwrap_or_default();
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() < 1e-12);
        let line = Line::new(*a, *b);
        let first = vid(*a, &mut g);
        if let Some(k) = owner.get(i) {
            g.src.push((first, *k));
        }
        for w in ts.windows(2) {
            if let [t0, t1] = w {
                let u = vid(line.at(*t0), &mut g);
                let v = vid(line.at(*t1), &mut g);
                if u != v {
                    if let Some(k) = owner.get(i) {
                        g.edge_src.entry((u.min(v), u.max(v))).or_insert(*k);
                    }
                    if let Some(l) = g.adj.get_mut(u)
                        && !l.contains(&v)
                    {
                        l.push(v);
                    }
                    if let Some(l) = g.adj.get_mut(v)
                        && !l.contains(&u)
                    {
                        l.push(u);
                    }
                }
            }
        }
    }
    Ok(g)
}

/// The graph of the curves with gaps of up to `gap` between open ends bridged: each open end
/// joins the nearest other open end within reach.
fn build_gap(polys: &[Vec<Vec2>], tol: f64, gap: f64) -> Option<Graph> {
    build_gap_r(polys, tol, gap).ok()
}

fn build_gap_r(polys: &[Vec<Vec2>], tol: f64, gap: f64) -> Result<Graph, Fail> {
    let mut g = build_r(polys, tol.max(1e-12))?;
    if !(gap.is_finite() && gap > tol) {
        return Ok(g);
    }
    let mut ends: Vec<(Vec2, usize)> =
        g.adj.iter().enumerate().filter(|(_, ns)| ns.len() == 1).filter_map(|(u, _)| Some((*g.pts.get(u)?, u))).take(MAX_GAP_ENDS).collect();
    ends.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let mut joined = vec![false; ends.len()];
    let mut budget = MAX_GAP_PAIRS;
    for i in 0..ends.len() {
        let (Some(&(pu, u)), Some(false)) = (ends.get(i), joined.get(i).copied()) else { continue };
        let lo = ends.partition_point(|e| e.0.x < pu.x - gap);
        let mut best: Option<(f64, usize)> = None;
        for (j, &(pv, v)) in ends.iter().enumerate().skip(lo) {
            if pv.x > pu.x + gap || budget == 0 {
                break;
            }
            budget -= 1;
            if j == i || joined.get(j).copied().unwrap_or(true) || g.adj.get(u).is_some_and(|l| l.contains(&v)) {
                continue;
            }
            let d = pu.dist(pv);
            if d <= gap && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, j));
            }
        }
        let Some((_, j)) = best else { continue };
        let Some(&(_, v)) = ends.get(j) else { continue };
        let owner = g.adj.get(u).and_then(|l| l.first()).and_then(|w| g.edge_src.get(&(u.min(*w), u.max(*w))).copied());
        if let Some(l) = g.adj.get_mut(u) {
            l.push(v);
        }
        if let Some(l) = g.adj.get_mut(v) {
            l.push(u);
        }
        if let Some(k) = owner {
            g.edge_src.insert((u.min(v), u.max(v)), k);
        }
        if let Some(f) = joined.get_mut(i) {
            *f = true;
        }
        if let Some(f) = joined.get_mut(j) {
            *f = true;
        }
    }
    Ok(g)
}

/// Trace the face left of half-edge u→v (vertex indices), giving up after `max_steps` edges.
fn trace(g: &Graph, u0: usize, v0: usize, max_steps: usize) -> Option<Vec<usize>> {
    let (mut u, mut v) = (u0, v0);
    let mut out = vec![u];
    for _ in 0..max_steps {
        out.push(v);
        let pv = *g.pts.get(v)?;
        let back = (*g.pts.get(u)? - pv).angle();
        let mut best: Option<(f64, usize)> = None;
        for &w in g.adj.get(v)? {
            if w == u && g.adj.get(v).is_some_and(|l| l.len() > 1) {
                continue;
            }
            let a = (*g.pts.get(w)? - pv).angle();
            let mut cw = crate::norm_angle(back - a);
            if cw < 1e-12 {
                cw = crate::TAU;
            }
            if best.is_none_or(|(b, _)| cw < b) {
                best = Some((cw, w));
            }
        }
        let (_, w) = best?;
        u = v;
        v = w;
        if u == u0 && v == v0 {
            out.pop();
            return Some(out);
        }
    }
    None
}

fn points(g: &Graph, ids: &[usize]) -> Option<Vec<Vec2>> {
    ids.iter().map(|&i| g.pts.get(i).copied()).collect()
}

/// The face around `p`, as vertex indices (counter-clockwise).
fn outer_face(g: &Graph, p: Vec2) -> Option<Vec<usize>> {
    // Try hits along a ray to +X from nearest outward, so nested faces resolve to the innermost.
    let mut hits: Vec<(f64, usize, usize)> = Vec::new();
    for (u, ns) in g.adj.iter().enumerate() {
        for &v in ns {
            if u >= v {
                continue;
            }
            let (Some(a), Some(b)) = (g.pts.get(u), g.pts.get(v)) else { continue };
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y);
                if x > p.x {
                    hits.push((x, u, v));
                }
            }
        }
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    let max_steps = g.pts.len().saturating_mul(2).max(16);
    for (_, a, b) in hits.into_iter().take(64) {
        let (pa, pb) = (*g.pts.get(a)?, *g.pts.get(b)?);
        let (u, v) = if (pb - pa).cross(p - pa) > 0.0 { (a, b) } else { (b, a) };
        if let Some(ids) = trace(g, u, v, max_steps)
            && ids.len() >= 3
            && let Some(lp) = points(g, &ids)
            && shoelace(&lp) > 0.0
            && point_in_polygon(&lp, p)
        {
            return Some(ids);
        }
    }
    None
}

/// Connected component id of every vertex.
fn components(g: &Graph) -> Vec<usize> {
    let mut comp = vec![usize::MAX; g.pts.len()];
    let mut next = 0;
    let mut stack = Vec::new();
    for start in 0..g.pts.len() {
        if comp.get(start).is_none_or(|c| *c != usize::MAX) {
            continue;
        }
        stack.push(start);
        while let Some(u) = stack.pop() {
            match comp.get_mut(u) {
                Some(c) if *c == usize::MAX => *c = next,
                _ => continue,
            }
            stack.extend(g.adj.get(u).into_iter().flatten().copied());
        }
        next += 1;
    }
    comp
}

/// The graph without dangling ends: vertices of degree one are removed until none remain, so
/// only edges on cycles are left.
fn prune(g: &Graph) -> Graph {
    let mut adj = g.adj.clone();
    let mut stack: Vec<usize> = (0..adj.len()).filter(|&u| adj.get(u).is_some_and(|l| l.len() == 1)).collect();
    while let Some(u) = stack.pop() {
        let Some(l) = adj.get_mut(u) else { continue };
        if l.len() != 1 {
            continue;
        }
        let ns = std::mem::take(l);
        for v in ns {
            if let Some(lv) = adj.get_mut(v) {
                lv.retain(|&w| w != u);
                if lv.len() == 1 {
                    stack.push(v);
                }
            }
        }
    }
    Graph { pts: g.pts.clone(), adj, src: Vec::new(), edge_src: HashMap::new() }
}

/// The outline of the outside of a group of curves on cycles, traced counter-clockwise from its
/// leftmost (then lowest) vertex `u`, giving up after `steps` edges.
fn outside(core: &Graph, u: usize, steps: usize) -> Option<Vec<Vec2>> {
    let pu = *core.pts.get(u)?;
    // Every neighbour lies to the right of the leftmost vertex; the one turned furthest
    // counter-clockwise has the outside of the group on its left.
    let signed = |w: &usize| {
        core.pts.get(*w).map(|q| {
            let a = (*q - pu).angle();
            if a > crate::PI { a - crate::TAU } else { a }
        })
    };
    let w = core.adj.get(u).into_iter().flatten().filter_map(|w| Some((signed(w)?, *w))).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, w)| w)?;
    let mut lp = trace(core, u, w, steps).and_then(|ids| points(core, &ids))?;
    lp.reverse();
    Some(lp)
}

/// Outlines of the groups of curves inside the face `outer` (vertex indices into `g`).
fn islands(g: &Graph, outer: &[usize], p: Vec2) -> Vec<Island> {
    let comp = components(g);
    let outer_comp: std::collections::HashSet<usize> = outer.iter().filter_map(|&i| comp.get(i).copied()).collect();
    let Some(outer_pts) = points(g, outer) else { return Vec::new() };
    let ob = Bounds2::from_points(outer_pts.iter().copied());
    let core = prune(g);
    // Leftmost (then lowest) vertex still on a cycle, per component.
    let mut start: HashMap<usize, usize> = HashMap::new();
    let mut edges: HashMap<usize, usize> = HashMap::new();
    for (u, ns) in core.adj.iter().enumerate() {
        let (Some(&c), Some(q)) = (comp.get(u), core.pts.get(u)) else { continue };
        if ns.is_empty() || outer_comp.contains(&c) {
            continue;
        }
        *edges.entry(c).or_default() += ns.len();
        let e = start.entry(c).or_insert(u);
        if let Some(b) = core.pts.get(*e)
            && (q.x < b.x || (q.x == b.x && q.y < b.y))
        {
            *e = u;
        }
    }
    let mut sources: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(v, k) in &g.src {
        if let Some(&c) = comp.get(v)
            && start.contains_key(&c)
        {
            sources.entry(c).or_default().push(k);
        }
    }
    let mut starts: Vec<(usize, usize)> = start.into_iter().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    for (c, u) in starts {
        if out.len() >= MAX_ISLANDS {
            break;
        }
        let Some(&pu) = core.pts.get(u) else { continue };
        if !ob.contains(pu) || !point_in_polygon(&outer_pts, pu) {
            continue;
        }
        let steps = edges.get(&c).copied().unwrap_or(0).saturating_add(4);
        let Some(lp) = outside(&core, u, steps) else { continue };
        let area = shoelace(&lp);
        let ib = Bounds2::from_points(lp.iter().copied());
        if lp.len() < 3 || !area.is_finite() || area <= 0.0 || !ob.contains_box(&ib) || point_in_polygon(&lp, p) {
            continue;
        }
        let mut src = sources.remove(&c).unwrap_or_default();
        src.sort_unstable();
        src.dedup();
        out.push(Island { outline: lp, sources: src });
    }
    out
}

/// The curves with each open end that stops within `snap` of another curve moved onto that
/// curve (which gains a vertex there), so the two meet exactly. A curve that is flattened
/// into chords (an ellipse, a spline) lies up to the flattening tolerance off the true curve,
/// so a line that ends on the true curve can stop just short of the chords.
pub fn snap_ends(polys: &[Vec<Vec2>], snap: f64, tol: f64) -> Vec<Vec<Vec2>> {
    snap_ends_within(polys, snap, tol, MAX_GAP_PAIRS)
}

/// [`snap_ends`] with every end snapped: the budget counts the (end, segment) pairs actually
/// compared (the segments near each end), not every segment of every other curve. So an end is
/// snapped the same way among any curves that hold all those within `snap` of it: a search
/// window's ends as a larger window's (whose pairwise budget runs out on a dense plan's first few
/// hundred ends, leaving the rest unsnapped). None when even these pairs run past the budget.
pub fn snap_ends_local(polys: &[Vec<Vec2>], snap: f64, tol: f64) -> Option<Vec<Vec<Vec2>>> {
    let (out, complete) = snap_ends_budget(polys, snap, tol, MAX_GAP_PAIRS, true);
    complete.then_some(out)
}

/// [`snap_ends`], comparing at most `budget` (end, segment) pairs. Each end is compared with
/// the segments near it only (a grid of the segments' boxes), in curve and segment order, but
/// counted against the budget as one pair per segment of every other curve: what comparing it
/// with all of them cost. So the ends snapped, and where, are those a comparison of every pair
/// gives. (Comparing every pair took 0.6 ms a search window on a 550-curve plan, and a room trace
/// searches thousands of windows: 6 s of every trace.)
fn snap_ends_within(polys: &[Vec<Vec2>], snap: f64, tol: f64, budget: usize) -> Vec<Vec<Vec2>> {
    snap_ends_budget(polys, snap, tol, budget, false).0
}

/// [`snap_ends_within`]; `local`: each end costs the pairs it compares ([`snap_ends_local`]).
/// Whether every end was looked at (the budget held).
fn snap_ends_budget(polys: &[Vec<Vec2>], snap: f64, tol: f64, budget: usize, local: bool) -> (Vec<Vec<Vec2>>, bool) {
    let mut out: Vec<Vec<Vec2>> = polys.to_vec();
    if !(snap.is_finite() && snap > tol) {
        return (out, true);
    }
    // build() refuses this input anyway; don't spend ends x segments work on it.
    let total: usize = polys.iter().map(|p| p.len().saturating_sub(1)).sum();
    if total > MAX_SEGMENTS {
        return (out, false);
    }
    let grid = SegmentGrid::new(polys, snap);
    // (target polyline, segment index, parameter on it, the point) for every vertex to insert.
    let mut inserts: Vec<(usize, usize, f64, Vec2)> = Vec::new();
    let mut budget = budget;
    let mut complete = true;
    let mut near: Vec<(u32, u32)> = Vec::new();
    'ends: for (i, pl) in polys.iter().enumerate() {
        let (Some(&first), Some(&last)) = (pl.first(), pl.last()) else { continue };
        if pl.len() < 2 || first.near(last, tol) {
            continue;
        }
        // The pairs this end costs: every segment of every other curve.
        let cost = total - pl.len().saturating_sub(1);
        for at_end in [false, true] {
            let e = if at_end { last } else { first };
            if !e.is_finite() {
                continue;
            }
            if !local {
                // Out of pairs part way through this end: neither it nor any later end is snapped.
                if cost > budget {
                    complete = false;
                    break 'ends;
                }
                budget -= cost;
            }
            grid.near(e, &mut near);
            if local {
                if near.len() > budget {
                    complete = false;
                    break 'ends;
                }
                budget -= near.len();
            }
            let mut best: Option<(f64, usize, usize, f64, Vec2)> = None;
            let mut touching = false;
            for &(j, k) in &near {
                let (j, k) = (j as usize, k as usize);
                if j == i {
                    continue;
                }
                let Some([a, b]) = polys.get(j).and_then(|o| o.get(k..k + 2)) else { continue };
                if !(a.is_finite() && b.is_finite())
                    || e.x < a.x.min(b.x) - snap
                    || e.x > a.x.max(b.x) + snap
                    || e.y < a.y.min(b.y) - snap
                    || e.y > a.y.max(b.y) + snap
                {
                    continue;
                }
                let line = Line::new(*a, *b);
                let t = line.param_of(e).clamp(0.0, 1.0);
                let q = line.at(t);
                let d = q.dist(e);
                if d <= tol {
                    touching = true;
                } else if d <= snap && best.is_none_or(|(bd, ..)| d < bd) {
                    best = Some((d, j, k, t, q));
                }
            }
            let Some((_, j, k, t, q)) = best.filter(|_| !touching) else { continue };
            let Some(slot) = out.get_mut(i).and_then(|v| if at_end { v.last_mut() } else { v.first_mut() }) else { continue };
            *slot = q;
            let ends = polys.get(j).and_then(|o| o.get(k).zip(o.get(k + 1)));
            if let Some((&a, &b)) = ends
                && !q.near(a, tol)
                && !q.near(b, tol)
            {
                inserts.push((j, k, t, q));
            }
        }
    }
    // Later segments and larger parameters first, so earlier indices stay valid.
    inserts.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)).then(y.2.total_cmp(&x.2)));
    for (j, k, _, q) in inserts {
        if let Some(v) = out.get_mut(j)
            && k < v.len()
        {
            v.insert(k + 1, q);
        }
    }
    (out, complete)
}

/// The segments of a set of curves by the cells of a uniform grid, each in every cell its box
/// grown by the reach meets (one over many cells kept aside, offered for every point): which
/// segments may come within the reach of a point.
struct SegmentGrid {
    origin: Vec2,
    cell: f64,
    side: usize,
    cells: Vec<Vec<(u32, u32)>>,
    everywhere: Vec<(u32, u32)>,
}

impl SegmentGrid {
    /// Most cells a side, and most cells one segment is filed in.
    const SIDE: usize = 512;
    const WIDE: usize = 64;

    fn new(polys: &[Vec<Vec2>], reach: f64) -> SegmentGrid {
        let segments = || {
            polys.iter().enumerate().flat_map(|(j, p)| {
                p.windows(2).enumerate().filter_map(move |(k, w)| match w {
                    [a, b] if a.is_finite() && b.is_finite() => Some((j, k, *a, *b)),
                    _ => None,
                })
            })
        };
        let mut ext = Bounds2::EMPTY;
        let mut n = 0usize;
        for (_, _, a, b) in segments() {
            ext.add(a);
            ext.add(b);
            n += 1;
        }
        let empty = SegmentGrid { origin: Vec2::ZERO, cell: 1.0, side: 1, cells: vec![Vec::new()], everywhere: Vec::new() };
        if ext.is_empty() {
            return empty;
        }
        let (origin, span) = (ext.min - Vec2::new(reach, reach), ext.width().max(ext.height()) + 2.0 * reach);
        let side = ((n as f64).sqrt().ceil() as usize).clamp(1, Self::SIDE);
        let cell = span / side as f64;
        if !(cell.is_finite() && cell > 0.0) {
            // One point (or overflowing extents): every segment for every end.
            return SegmentGrid {
                everywhere: segments().filter_map(|(j, k, ..)| Some((u32::try_from(j).ok()?, u32::try_from(k).ok()?))).collect(),
                ..empty
            };
        }
        let mut g = SegmentGrid { origin, cell, side, cells: vec![Vec::new(); side * side], everywhere: Vec::new() };
        for (j, k, a, b) in segments() {
            let (Ok(j), Ok(k)) = (u32::try_from(j), u32::try_from(k)) else { continue };
            let (x0, x1) = (g.cell_of(a.x.min(b.x) - reach, origin.x), g.cell_of(a.x.max(b.x) + reach, origin.x));
            let (y0, y1) = (g.cell_of(a.y.min(b.y) - reach, origin.y), g.cell_of(a.y.max(b.y) + reach, origin.y));
            if (x1 - x0 + 1) * (y1 - y0 + 1) > Self::WIDE {
                g.everywhere.push((j, k));
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if let Some(c) = g.cells.get_mut(y * side + x) {
                        c.push((j, k));
                    }
                }
            }
        }
        g
    }

    /// The cell (column or row) a coordinate is in, clamped to the grid.
    fn cell_of(&self, v: f64, origin: f64) -> usize {
        ((v - origin) / self.cell).floor().clamp(0.0, (self.side - 1) as f64) as usize
    }

    /// The segments that may come within the reach of `p`, in curve and segment order, into `out`.
    fn near(&self, p: Vec2, out: &mut Vec<(u32, u32)>) {
        out.clear();
        out.extend_from_slice(&self.everywhere);
        // A point off the grid is beyond every segment's reach: its edge cell offers a few more.
        let (x, y) = (self.cell_of(p.x, self.origin.x), self.cell_of(p.y, self.origin.y));
        if let Some(c) = self.cells.get(y * self.side + x) {
            out.extend_from_slice(c);
        }
        out.sort_unstable();
    }
}

/// The closed loop enclosing `p`, counter-clockwise, or `None`.
pub fn enclosing_loop(polys: &[Vec<Vec2>], p: Vec2, tol: f64) -> Option<Vec<Vec2>> {
    enclosing_loop_gap(polys, p, tol, 0.0)
}

/// [`enclosing_loop`], with gaps of up to `gap` between curve ends closed (HPGAPTOL).
pub fn enclosing_loop_gap(polys: &[Vec<Vec2>], p: Vec2, tol: f64, gap: f64) -> Option<Vec<Vec2>> {
    let g = build_gap(polys, tol, gap)?;
    points(&g, &outer_face(&g, p)?)
}

/// The closed loop enclosing `p` plus the islands inside it, or `None` when `p` isn't enclosed.
pub fn boundary_at(polys: &[Vec<Vec2>], p: Vec2, tol: f64) -> Option<Boundary> {
    boundary_at_gap(polys, p, tol, 0.0)
}

/// [`boundary_at`], with gaps of up to `gap` between curve ends closed (HPGAPTOL).
/// What a boundary search around a point found.
#[derive(Clone, Debug, PartialEq)]
pub enum Search {
    Found(Boundary),
    /// No closed boundary around the point among these curves.
    Missing,
    /// Too many curves (or crossings) to search; a larger set of curves would be too.
    TooComplex,
}

/// [`boundary_at_gap`], telling a search that gave up on the work caps apart from one that
/// found nothing.
pub fn search_at_gap(polys: &[Vec<Vec2>], p: Vec2, tol: f64, gap: f64) -> Search {
    Searcher::new(polys, tol, gap).at(p)
}

/// The curves made ready for boundary searches at many points: [`search_at_gap`] at each point
/// without splitting, merging and bridging the same curves again for each (that is most of a
/// search's work, and none of it depends on the point).
#[derive(Debug)]
pub struct Searcher(Result<Graph, Fail>);

impl Searcher {
    pub fn new(polys: &[Vec<Vec2>], tol: f64, gap: f64) -> Searcher {
        Searcher(build_gap_r(polys, tol, gap))
    }

    /// Whether the curves were too many to search ([`Search::TooComplex`] at every point).
    pub fn is_complex(&self) -> bool {
        matches!(self.0, Err(Fail::Complex))
    }

    /// What [`search_at_gap`] finds at `p` among these curves.
    pub fn at(&self, p: Vec2) -> Search {
        match &self.0 {
            Err(Fail::Complex) => Search::TooComplex,
            Err(Fail::Empty) => Search::Missing,
            Ok(g) => boundary_in(g, p).map_or(Search::Missing, Search::Found),
        }
    }
}

pub fn boundary_at_gap(polys: &[Vec<Vec2>], p: Vec2, tol: f64, gap: f64) -> Option<Boundary> {
    boundary_in(&build_gap(polys, tol, gap)?, p)
}

fn boundary_in(g: &Graph, p: Vec2) -> Option<Boundary> {
    let ids = outer_face(g, p)?;
    let outer = points(g, &ids)?;
    let islands = islands(g, &ids, p);
    let mut outer_sources: Vec<usize> =
        ids.iter().zip(ids.iter().cycle().skip(1)).filter_map(|(&u, &v)| g.edge_src.get(&(u.min(v), u.max(v))).copied()).collect();
    outer_sources.sort_unstable();
    outer_sources.dedup();
    let outer_runs = runs(g, &ids);
    Some(Boundary { outer, islands, outer_sources, outer_runs })
}

/// The stretches of the traced loop `ids` that follow one input polyline each.
fn runs(g: &Graph, ids: &[usize]) -> Vec<Run> {
    let n = ids.len();
    let src: Vec<Option<usize>> = ids.iter().zip(ids.iter().cycle().skip(1)).map(|(&u, &v)| g.edge_src.get(&(u.min(v), u.max(v))).copied()).collect();
    // Start where the source changes; a loop of one source is a single stretch all the way round.
    let Some(start) = (0..n).find(|&i| src.get(i) != src.get((i + n - 1) % n.max(1))) else {
        return src.first().map(|&source| Run { source, from: 0, to: n }).into_iter().collect();
    };
    let mut out: Vec<Run> = Vec::new();
    for k in 0..n {
        let i = (start + k) % n;
        let Some(&source) = src.get(i) else { continue };
        match out.last_mut() {
            Some(r) if r.source == source => r.to += 1,
            _ => out.push(Run { source, from: i, to: i + 1 }),
        }
    }
    out
}

/// The outside outline of curves that together enclose an area (counter-clockwise, dangling
/// ends removed), or `None` when they enclose nothing or form more than one separate group.
/// Gaps of up to `gap` between curve ends are closed (HPGAPTOL).
pub fn outline(polys: &[Vec<Vec2>], tol: f64, gap: f64) -> Option<Vec<Vec2>> {
    let g = build_gap(polys, tol, gap)?;
    let core = prune(&g);
    let comp = components(&core);
    let mut start: Option<usize> = None;
    let mut group: Option<usize> = None;
    let mut edges = 0usize;
    for (u, ns) in core.adj.iter().enumerate() {
        if ns.is_empty() {
            continue;
        }
        let c = comp.get(u).copied()?;
        if group.is_some_and(|g| g != c) {
            return None;
        }
        group = Some(c);
        edges = edges.saturating_add(ns.len());
        let q = core.pts.get(u)?;
        if start.and_then(|s| core.pts.get(s)).is_none_or(|b| q.x < b.x || (q.x == b.x && q.y < b.y)) {
            start = Some(u);
        }
    }
    let lp = outside(&core, start?, edges.saturating_add(4))?;
    (lp.len() >= 3 && shoelace(&lp) > 0.0).then_some(lp)
}

/// A point strictly inside a closed polygon (either orientation), for re-finding the face a
/// loop encloses: the middle of the widest span of a horizontal line through it.
pub fn interior_point(poly: &[Vec2]) -> Option<Vec2> {
    let b = Bounds2::from_points(poly.iter().copied().filter(|p| p.is_finite()));
    if poly.len() < 3 || b.is_empty() || b.height() <= 0.0 {
        return None;
    }
    let mut best: Option<(f64, Vec2)> = None;
    for f in [0.5, 0.381_966, 0.618_034, 0.25, 0.75] {
        let y = b.min.y + b.height() * f;
        let mut xs: Vec<f64> = Vec::new();
        for (a, c) in poly.iter().zip(poly.iter().cycle().skip(1)) {
            if (a.y > y) != (c.y > y) {
                xs.push(a.x + (c.x - a.x) * (y - a.y) / (c.y - a.y));
            }
        }
        xs.sort_by(f64::total_cmp);
        for [x0, x1] in xs.as_chunks::<2>().0 {
            let width = x1 - x0;
            if width.is_finite() && best.is_none_or(|(bw, _)| width > bw) {
                best = Some((width, Vec2::new((x0 + x1) / 2.0, y)));
            }
        }
    }
    best.filter(|(w, _)| *w > 0.0).map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thousands of small segments that don't touch, crowded into one grid cell by one far
    /// segment, are visited pair by pair: the search stops at its visit budget instead of
    /// visiting tens of millions of pairs it never tests (upstream #2436).
    #[test]
    fn crowded_disjoint_segments_stop_at_the_visit_budget() {
        let mut polys: Vec<Vec<Vec2>> = (0..12_000)
            .map(|i| (i % 110, i / 110))
            .map(|(x, y)| vec![Vec2::new(f64::from(x) * 0.01, f64::from(y) * 0.01), Vec2::new(f64::from(x) * 0.01 + 0.004, f64::from(y) * 0.01)])
            .collect();
        polys.push(vec![Vec2::new(1.0e6, 1.0e6), Vec2::new(1.0e6 + 1.0, 1.0e6)]);
        assert!(matches!(build_r(&polys, 1e-9), Err(Fail::Complex)));
    }

    fn square(x0: f64, y0: f64, s: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x0 + s, y0), Vec2::new(x0 + s, y0 + s), Vec2::new(x0, y0 + s), Vec2::new(x0, y0)]
    }

    #[test]
    fn the_traced_loop_records_which_curve_each_stretch_follows() {
        // Four separate sides: four stretches of one edge each, every side once.
        let sides = [
            vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)],
            vec![Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)],
            vec![Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)],
            vec![Vec2::new(0.0, 10.0), Vec2::new(0.0, 0.0)],
        ];
        let b = boundary_at(&sides, Vec2::new(5.0, 5.0), 1e-9).unwrap();
        assert_eq!(b.outer_runs.len(), 4, "{:?}", b.outer_runs);
        let mut seen: Vec<usize> = b.outer_runs.iter().filter_map(|r| r.source).collect();
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
        for r in &b.outer_runs {
            let pts: Vec<Vec2> = r.points(&b.outer).collect();
            let side = &sides[r.source.unwrap()];
            assert_eq!(pts.len(), 2);
            assert!(pts.iter().all(|p| side.iter().any(|q| q.near(*p, 1e-9))), "{pts:?} vs {side:?}");
        }
        // One closed polyline split in the middle by a second curve: the long side wraps round.
        let outline = square(0.0, 0.0, 10.0);
        let b = boundary_at(&[outline, vec![Vec2::new(5.0, 0.0), Vec2::new(5.0, 10.0)]], Vec2::new(2.0, 5.0), 1e-9).unwrap();
        let total: usize = b.outer_runs.iter().map(|r| r.to - r.from).sum();
        assert_eq!(total, b.outer.len(), "{:?}", b.outer_runs);
        assert!(b.outer_runs.iter().any(|r| r.source == Some(1)));
        assert!(b.outer_runs.iter().any(|r| r.source == Some(0) && r.to >= b.outer.len()), "wrapping stretch: {:?}", b.outer_runs);
        // A single closed polyline: one stretch all the way round.
        let b = boundary_at(&[square(0.0, 0.0, 10.0)], Vec2::new(5.0, 5.0), 1e-9).unwrap();
        assert_eq!(b.outer_runs, [Run { source: Some(0), from: 0, to: b.outer.len() }]);
    }

    #[test]
    fn finds_square_around_point() {
        let l = enclosing_loop(&[square(0.0, 0.0, 10.0)], Vec2::new(5.0, 5.0), 1e-9).unwrap();
        assert!((shoelace(&l) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn boundaries_at_large_world_coordinates_keep_distinct_vertices() {
        // Absolute-position / tolerance is beyond i64::MAX for this normal
        // georeferenced drawing; the old key collapsed every square corner.
        let origin = 1e12;
        let outline = square(origin, origin, 100.0);
        let picked = Vec2::new(origin + 50.0, origin + 50.0);
        let found = enclosing_loop(&[outline], picked, 1e-9).expect("large-coordinate boundary");
        assert_eq!(found.len(), 4);
        assert!((shoelace(&found) - 10_000.0).abs() < 1e-5);

        // Island detection uses the same graph and must preserve its loop.
        let result = boundary_at(&[square(origin, origin, 100.0)], picked, 1e-9).expect("boundary with islands");
        assert_eq!(result.outer.len(), 4);
        assert!(result.islands.is_empty());
    }

    #[test]
    fn crossing_lines_make_faces() {
        // A square cut by a diagonal: the face is a triangle.
        let polys = vec![square(0.0, 0.0, 10.0), vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)]];
        let l = enclosing_loop(&polys, Vec2::new(7.0, 2.0), 1e-9).unwrap();
        assert!((shoelace(&l) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn overlapping_separate_lines() {
        // Four separate lines that overshoot each other (typical hand drafting).
        let polys = vec![
            vec![Vec2::new(-1.0, 0.0), Vec2::new(11.0, 0.0)],
            vec![Vec2::new(10.0, -1.0), Vec2::new(10.0, 6.0)],
            vec![Vec2::new(11.0, 5.0), Vec2::new(-1.0, 5.0)],
            vec![Vec2::new(0.0, 6.0), Vec2::new(0.0, -1.0)],
        ];
        let l = enclosing_loop(&polys, Vec2::new(3.0, 3.0), 1e-9).unwrap();
        assert!((shoelace(&l) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn open_shape_has_no_boundary() {
        let polys = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)]];
        assert!(enclosing_loop(&polys, Vec2::new(5.0, 2.0), 1e-9).is_none());
        assert!(enclosing_loop(&[], Vec2::ZERO, 1e-9).is_none());
    }

    #[test]
    fn innermost_of_nested() {
        let polys = vec![square(0.0, 0.0, 10.0), square(2.0, 2.0, 2.0)];
        let l = enclosing_loop(&polys, Vec2::new(3.0, 3.0), 1e-9).unwrap();
        assert!((shoelace(&l) - 4.0).abs() < 1e-9);
        let outer = enclosing_loop(&polys, Vec2::new(8.0, 8.0), 1e-9).unwrap();
        assert!((shoelace(&outer) - 100.0).abs() < 1e-9);
    }

    fn lines_of(poly: &[Vec2]) -> Vec<Vec<Vec2>> {
        poly.windows(2).map(|w| w.to_vec()).collect()
    }

    #[test]
    fn island_from_separate_lines() {
        // Issue #106: a square drawn as four separate lines inside a rectangle is an island.
        let mut polys = vec![square(0.0, 0.0, 20.0)];
        polys.extend(lines_of(&square(5.0, 5.0, 5.0)));
        let b = boundary_at(&polys, Vec2::new(2.0, 2.0), 1e-9).unwrap();
        assert!((shoelace(&b.outer) - 400.0).abs() < 1e-9);
        assert_eq!(b.islands.len(), 1);
        let isl = &b.islands[0];
        assert!((shoelace(&isl.outline) - 25.0).abs() < 1e-9, "counter-clockwise square");
        assert_eq!(isl.outline.len(), 4);
        assert_eq!(isl.sources, vec![1, 2, 3, 4]);
        // The same square as one closed polyline: same island.
        let b2 = boundary_at(&[square(0.0, 0.0, 20.0), square(5.0, 5.0, 5.0)], Vec2::new(2.0, 2.0), 1e-9).unwrap();
        assert_eq!(b2.islands.len(), 1);
        assert_eq!(b2.islands[0].sources, vec![1]);
        // Picking inside the square gives the square, with no islands.
        let inner = boundary_at(&polys, Vec2::new(7.0, 7.0), 1e-9).unwrap();
        assert!((shoelace(&inner.outer) - 25.0).abs() < 1e-9);
        assert!(inner.islands.is_empty());
    }

    #[test]
    fn island_outline_ignores_dangling_ends_and_inner_edges() {
        let mut polys = vec![square(0.0, 0.0, 20.0)];
        polys.extend(lines_of(&square(5.0, 5.0, 5.0)));
        polys.push(vec![Vec2::new(10.0, 10.0), Vec2::new(13.0, 12.0)]); // tail sticking out
        polys.push(vec![Vec2::new(5.0, 5.0), Vec2::new(10.0, 10.0)]); // diagonal inside
        let b = boundary_at(&polys, Vec2::new(2.0, 2.0), 1e-9).unwrap();
        assert_eq!(b.islands.len(), 1);
        assert!((shoelace(&b.islands[0].outline) - 25.0).abs() < 1e-9);
        assert_eq!(b.islands[0].sources, vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn open_curves_and_attached_lines_are_not_islands() {
        let polys = vec![
            square(0.0, 0.0, 20.0),
            // An open U inside the region.
            vec![Vec2::new(5.0, 10.0), Vec2::new(5.0, 5.0), Vec2::new(10.0, 5.0), Vec2::new(10.0, 10.0)],
            // A closed shape touching the outer boundary is part of the boundary, not an island.
            vec![Vec2::new(20.0, 15.0), Vec2::new(15.0, 15.0), Vec2::new(15.0, 20.0)],
        ];
        let b = boundary_at(&polys, Vec2::new(2.0, 2.0), 1e-9).unwrap();
        assert!(b.islands.is_empty());
        assert!((shoelace(&b.outer) - 375.0).abs() < 1e-9);
    }

    #[test]
    fn nested_islands_and_outside_curves() {
        let mut polys = vec![square(0.0, 0.0, 20.0)];
        polys.extend(lines_of(&square(4.0, 4.0, 10.0)));
        polys.extend(lines_of(&square(6.0, 6.0, 2.0)));
        polys.extend(lines_of(&square(30.0, 0.0, 5.0))); // outside the region
        let b = boundary_at(&polys, Vec2::new(2.0, 2.0), 1e-9).unwrap();
        let mut areas: Vec<f64> = b.islands.iter().map(|i| shoelace(&i.outline)).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas.len(), 2);
        assert!((areas[0] - 4.0).abs() < 1e-9 && (areas[1] - 100.0).abs() < 1e-9);
        // Between the island and the nested one: the island is the boundary, the nested square
        // its island.
        let mid = boundary_at(&polys, Vec2::new(5.0, 5.0), 1e-9).unwrap();
        assert!((shoelace(&mid.outer) - 100.0).abs() < 1e-9);
        assert_eq!(mid.islands.len(), 1);
    }

    #[test]
    fn hostile_input_does_not_panic() {
        let nan = Vec2::new(f64::NAN, 0.0);
        let inf = Vec2::new(f64::INFINITY, 1.0);
        let mut polys = vec![square(0.0, 0.0, 20.0), vec![nan, inf, Vec2::new(5.0, 5.0)], vec![Vec2::new(3.0, 3.0); 3]];
        polys.extend(lines_of(&square(5.0, 5.0, 5.0)));
        let b = boundary_at(&polys, Vec2::new(2.0, 2.0), 1e-9).unwrap();
        assert_eq!(b.islands.len(), 1);
        assert!(boundary_at(&polys, Vec2::new(f64::NAN, 2.0), 1e-9).is_none());
        // Many islands stay bounded.
        let mut many = vec![square(-1.0, -1.0, 200.0)];
        for i in 0..80 {
            for j in 0..80 {
                many.push(square(f64::from(i) * 2.0, f64::from(j) * 2.0, 1.0));
            }
        }
        let b = boundary_at(&many, Vec2::new(-0.5, -0.5), 1e-9).unwrap();
        assert!(b.islands.len() <= MAX_ISLANDS);
    }

    #[test]
    fn outer_sources_outline_and_interior_point() {
        // A square cut by a diagonal: the triangle picked is made of the square and the diagonal;
        // a far-away line takes no part.
        let polys = vec![square(0.0, 0.0, 10.0), vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)], vec![Vec2::new(30.0, 0.0), Vec2::new(40.0, 0.0)]];
        let b = boundary_at(&polys, Vec2::new(7.0, 2.0), 1e-9).unwrap();
        assert_eq!(b.outer_sources, vec![0, 1]);
        // Four separate lines: one outline; an open U and two separate squares have none.
        let l = outline(&lines_of(&square(5.0, 5.0, 5.0)), 1e-9, 0.0).unwrap();
        assert!((shoelace(&l) - 25.0).abs() < 1e-9);
        assert!(outline(&[vec![Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0)]], 1e-9, 0.0).is_none());
        assert!(outline(&[square(0.0, 0.0, 1.0), square(5.0, 5.0, 1.0)], 1e-9, 0.0).is_none());
        // An L shape: the point is inside, also for a clockwise loop.
        let l_shape =
            vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 1.0), Vec2::new(1.0, 1.0), Vec2::new(1.0, 10.0), Vec2::new(0.0, 10.0)];
        let p = interior_point(&l_shape).unwrap();
        assert!(point_in_polygon(&l_shape, p));
        let rev: Vec<Vec2> = l_shape.iter().rev().copied().collect();
        assert!(point_in_polygon(&rev, interior_point(&rev).unwrap()));
        assert!(interior_point(&[Vec2::ZERO, Vec2::new(1.0, 0.0)]).is_none());
        assert!(interior_point(&[Vec2::new(f64::NAN, 0.0); 4]).is_none());
    }

    #[test]
    fn overlapping_collinear_wall_pieces_close_a_room() {
        // Walls traced from a PDF come as overlapping collinear pieces (0..60 and 40..100) that
        // share no end: each splits where the other ends on it, so the room closes (converted
        // hotel plans failed to hatch).
        let polys = vec![
            vec![Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)],
            vec![Vec2::new(40.0, 0.0), Vec2::new(100.0, 0.0)],
            vec![Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)],
            vec![Vec2::new(100.0, 100.0), Vec2::new(30.0, 100.0)],
            vec![Vec2::new(70.0, 100.0), Vec2::new(0.0, 100.0)],
            vec![Vec2::new(0.0, 100.0), Vec2::new(0.0, 0.0)],
        ];
        let p = Vec2::new(50.0, 50.0);
        let b = boundary_at(&polys, p, 1e-6).expect("the room closes");
        assert!((shoelace(&b.outer) - 10_000.0).abs() < 1e-6, "{}", shoelace(&b.outer));
    }

    #[test]
    fn gap_tolerance_closes_small_gaps() {
        // Four lines with 0.5 gaps at two corners.
        let polys = vec![
            vec![Vec2::new(0.0, 0.0), Vec2::new(9.5, 0.0)],
            vec![Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)],
            vec![Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)],
            vec![Vec2::new(0.0, 10.0), Vec2::new(0.0, 0.5)],
        ];
        let p = Vec2::new(5.0, 5.0);
        assert!(enclosing_loop(&polys, p, 1e-9).is_none());
        assert!(enclosing_loop_gap(&polys, p, 1e-9, 0.25).is_none(), "gap larger than the tolerance");
        let l = enclosing_loop_gap(&polys, p, 1e-9, 0.6).unwrap();
        assert!((shoelace(&l) - 100.0).abs() < 1e-9, "{}", shoelace(&l));
        let b = boundary_at_gap(&polys, p, 1e-9, 0.6).unwrap();
        assert_eq!(b.outer_sources, vec![0, 1, 2, 3]);
        assert!(outline(&polys, 1e-9, 0.6).is_some());
        // Hostile gaps.
        assert!(enclosing_loop_gap(&polys, p, 1e-9, f64::NAN).is_none());
        assert!(enclosing_loop_gap(&polys, p, 1e-9, f64::INFINITY).is_none());
    }

    #[test]
    fn line_ending_just_short_of_a_chord_is_joined_to_it() {
        // A strip between two verticals and a flattened arc that bows below the ends of the
        // verticals by 0.05 (the verticals stop on the true curve, the chord is lower).
        let top = vec![Vec2::new(0.0, 10.0), Vec2::new(2.0, 10.0)];
        let left = vec![Vec2::new(0.0, 10.0), Vec2::new(0.0, 0.05)];
        let right = vec![Vec2::new(2.0, 10.0), Vec2::new(2.0, 0.05)];
        let chord = vec![Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0)];
        let polys = vec![top, left, right, chord];
        let p = Vec2::new(1.0, 5.0);
        assert!(enclosing_loop(&polys, p, 1e-9).is_none());
        let snapped = snap_ends(&polys, 0.1, 1e-9);
        let l = enclosing_loop(&snapped, p, 1e-9).unwrap();
        assert!((shoelace(&l) - 20.0).abs() < 1e-6, "{}", shoelace(&l));
        // Too far away: left alone.
        assert_eq!(snap_ends(&polys, 0.01, 1e-9), polys);
    }

    /// The pairwise [`snap_ends_within`] (every end against every segment of every other curve,
    /// one pair off the budget each): what the grid's answer must equal.
    fn snap_ends_pairwise(polys: &[Vec<Vec2>], snap: f64, tol: f64, budget: usize) -> Vec<Vec<Vec2>> {
        let mut out: Vec<Vec<Vec2>> = polys.to_vec();
        if !(snap.is_finite() && snap > tol) {
            return out;
        }
        let mut inserts: Vec<(usize, usize, f64, Vec2)> = Vec::new();
        let mut budget = budget;
        'ends: for (i, pl) in polys.iter().enumerate() {
            let (Some(&first), Some(&last)) = (pl.first(), pl.last()) else { continue };
            if pl.len() < 2 || first.near(last, tol) {
                continue;
            }
            for at_end in [false, true] {
                let e = if at_end { last } else { first };
                if !e.is_finite() {
                    continue;
                }
                let mut best: Option<(f64, usize, usize, f64, Vec2)> = None;
                let mut touching = false;
                for (j, other) in polys.iter().enumerate() {
                    if j == i {
                        continue;
                    }
                    for (k, w) in other.windows(2).enumerate() {
                        if budget == 0 {
                            break 'ends;
                        }
                        budget -= 1;
                        let [a, b] = w else { continue };
                        if !(a.is_finite() && b.is_finite())
                            || e.x < a.x.min(b.x) - snap
                            || e.x > a.x.max(b.x) + snap
                            || e.y < a.y.min(b.y) - snap
                            || e.y > a.y.max(b.y) + snap
                        {
                            continue;
                        }
                        let line = Line::new(*a, *b);
                        let t = line.param_of(e).clamp(0.0, 1.0);
                        let q = line.at(t);
                        let d = q.dist(e);
                        if d <= tol {
                            touching = true;
                        } else if d <= snap && best.is_none_or(|(bd, ..)| d < bd) {
                            best = Some((d, j, k, t, q));
                        }
                    }
                }
                let Some((_, j, k, t, q)) = best.filter(|_| !touching) else { continue };
                let Some(slot) = out.get_mut(i).and_then(|v| if at_end { v.last_mut() } else { v.first_mut() }) else { continue };
                *slot = q;
                let ends = polys.get(j).and_then(|o| o.get(k).zip(o.get(k + 1)));
                if let Some((&a, &b)) = ends
                    && !q.near(a, tol)
                    && !q.near(b, tol)
                {
                    inserts.push((j, k, t, q));
                }
            }
        }
        inserts.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)).then(y.2.total_cmp(&x.2)));
        for (j, k, _, q) in inserts {
            if let Some(v) = out.get_mut(j)
                && k < v.len()
            {
                v.insert(k + 1, q);
            }
        }
        out
    }

    #[test]
    fn snapping_ends_by_the_grid_gives_what_comparing_every_pair_gives() {
        // Seeded curve soups: short wall-like strokes with ends near others (some touching, some
        // a hair short, ties at equal distance), long strokes over many cells, a far-off speck,
        // points off any finite place, and budgets that run out part way.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut snapped_any = 0;
        for case in 0..60 {
            let n = 5 + (next() * 120.0) as usize;
            let mut polys: Vec<Vec<Vec2>> = Vec::new();
            for _ in 0..n {
                let grid = |v: f64| (v * 40.0).round() / 4.0;
                let a = Vec2::new(grid(next()), grid(next()));
                let mut pl = vec![a];
                for _ in 0..1 + (next() * 4.0) as usize {
                    let last = *pl.last().unwrap();
                    let step = if next() < 0.1 { 6.0 } else { 0.8 };
                    // Some ends stop just short of where another stroke lies.
                    let short = if next() < 0.4 { 0.02 * (next() - 0.5) } else { 0.0 };
                    pl.push(Vec2::new(last.x + step * (next() - 0.5) + short, last.y + step * (next() - 0.5)));
                }
                if next() < 0.1 {
                    let first = pl[0];
                    pl.push(first);
                }
                polys.push(pl);
            }
            if case % 7 == 0 {
                polys.push(vec![Vec2::new(1e6, 1e6), Vec2::new(1e6 + 0.01, 1e6)]);
            }
            if case % 11 == 0 {
                polys.push(vec![Vec2::new(f64::NAN, 0.0), Vec2::new(1.0, 1.0), Vec2::new(f64::INFINITY, 2.0)]);
                polys.push(vec![Vec2::new(3.0, 3.0)]);
                polys.push(Vec::new());
            }
            let total: usize = polys.iter().map(|p| p.len().saturating_sub(1)).sum();
            for (snap, tol) in [(0.05, 1e-9), (0.3, 1e-6), (2.0, 1e-3)] {
                for budget in [MAX_GAP_PAIRS, total * 3, total + 1, total.saturating_sub(1), 0] {
                    // Bit for bit (a NaN point equals itself).
                    let bits =
                        |v: &[Vec<Vec2>]| v.iter().map(|p| p.iter().map(|q| (q.x.to_bits(), q.y.to_bits())).collect::<Vec<_>>()).collect::<Vec<_>>();
                    let got = bits(&snap_ends_within(&polys, snap, tol, budget));
                    assert_eq!(got, bits(&snap_ends_pairwise(&polys, snap, tol, budget)), "case {case}, snap {snap}, budget {budget}");
                    snapped_any += usize::from(got != bits(&polys));
                }
            }
        }
        assert!(snapped_any > 100, "the cases snap ends ({snapped_any})");
    }

    /// A dense plan's window: 2,500 strokes each stopping a hair short of one long line. The
    /// pairwise budget runs out part way (the later strokes stay short); the local one snaps every
    /// end, each as it snaps among only the curves near it, and agrees with the pairwise one where
    /// that has budget left.
    #[test]
    fn snapping_ends_locally_snaps_every_end_as_any_window_holding_its_neighbours_does() {
        let n = 2500;
        let mut polys: Vec<Vec<Vec2>> = vec![vec![Vec2::new(-1.0, 0.0), Vec2::new(n as f64 + 1.0, 0.0)]];
        for i in 0..n {
            let x = i as f64 + 0.5;
            polys.push(vec![Vec2::new(x, 0.02), Vec2::new(x, 0.8)]);
        }
        let (snap, tol) = (0.05, 1e-9);
        let pairwise = snap_ends(&polys, snap, tol);
        let local = snap_ends_local(&polys, snap, tol).expect("within the budget");
        let snapped = |v: &[Vec<Vec2>]| v.iter().skip(1).filter(|p| p.first().is_some_and(|q| q.y == 0.0)).count();
        assert!(snapped(&pairwise) < n / 2, "the pairwise budget runs out: {}", snapped(&pairwise));
        assert_eq!(snapped(&local), n);
        // Where the pairwise budget held, the same strokes (the long line gains a vertex at
        // every end snapped onto it).
        let held = snapped(&pairwise);
        assert_eq!(pairwise.get(1..=held), local.get(1..=held));
        // A window of the long line and 40 of the strokes: those strokes as in the whole.
        let few: Vec<Vec<Vec2>> = polys.iter().take(1).chain(polys.iter().skip(1001).take(40)).cloned().collect();
        let few_local = snap_ends_local(&few, snap, tol).expect("within the budget");
        assert_eq!(few_local.get(1..), local.get(1001..1041));
        // Small inputs: what the pairwise snap gives.
        let small: Vec<Vec<Vec2>> = polys.iter().take(30).cloned().collect();
        assert_eq!(snap_ends_local(&small, snap, tol), Some(snap_ends(&small, snap, tol)));
        // Over the segment cap: no answer.
        let many: Vec<Vec<Vec2>> = (0..=MAX_SEGMENTS).map(|i| vec![Vec2::new(i as f64, 0.0), Vec2::new(i as f64, 1.0)]).collect();
        assert_eq!(snap_ends_local(&many, snap, tol), None);
    }

    #[test]
    fn snap_ends_skips_input_over_the_segment_cap() {
        let mut polys: Vec<Vec<Vec2>> = (0..=MAX_SEGMENTS)
            .map(|i| {
                let x = i as f64 * 10.0;
                vec![Vec2::new(x, 0.0), Vec2::new(x, 1.0)]
            })
            .collect();
        polys.push(vec![Vec2::new(0.0, 1.05), Vec2::new(5.0, 1.05)]);
        assert_eq!(snap_ends(&polys, 0.1, 1e-9), polys);
    }
}
