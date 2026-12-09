//! Scheduled storefront types no plan tags, set by their width (Q6955).
//!
//! A set may schedule a storefront type (its row, its elevation) and draw it on the
//! plans only as the outside wall it stands in: no tag, no gap, at most its panes drawn as lines
//! inside the wall's faces. The field builds it anyway, where the elevations show
//! it: in the run of outside wall as long as the type is wide. The rule (trade practice, rule
//! data `storefront.json`):
//! - a type is placed this way only when it is a storefront (its type or frame says so, a
//!   storefront mark, or wider than a window unit: `storefront_min_ft`), no plan tags its mark
//!   anywhere, and only as many times as the schedule calls for it (`qty`, else one) less the
//!   windows of its mark the level has; a window type no tag was read for stays listed short
//!   (its tag missed is likelier than a window drawn as plain wall);
//! - a run is the outside wall's pieces lying end to end on one line with no gap between them,
//!   with no opening (door, window, cut) in it, a wall across its line at one end at least (a
//!   facade's side, from a corner); its length is the clear span from the face of a wall across
//!   it, or the wall's own end where none is (the opening the frame fills);
//! - a type goes into a run whose length is its width within
//!   [`super::storefront::Rules::untagged_type_run_tol_in`] (1'-0"): a run the plan draws panes
//!   in first (a line along it well inside its faces, broken at the mullions, over half its
//!   length), then the nearest length, each run once;
//! - the window is inferred: its basis says it came from the schedule by width, not a tag, so it
//!   is reviewed against the elevations.

use super::{Leaf, PlanWall};
use cadaddy_geom::Vec2;

/// Runs kept on one level, at most (hostile drawings).
const MAX_RUNS: usize = 20_000;
/// Wall pieces looked at for runs, at most.
const MAX_PIECES: usize = 20_000;
/// Lines looked at for panes, at most (only lines a pane's length or longer, only for runs a
/// type's width matches: [`pane_lines`]).
const MAX_PANE_LINES: usize = 4_000_000;
/// A wall is across a run's line when its direction is at least 30° off the run's.
const ACROSS_COS: f64 = 0.866;
/// A pane line runs within 5° of the wall.
const PANE_COS: f64 = 0.996;
/// A pane line is at least this long (inches), and this far inside the wall's faces (a face's
/// finish or furring line is no pane).
pub(super) const PANE_MIN_IN: f64 = 6.0;
const PANE_INSET_IN: f64 = 1.5;
/// Lines along the wall within this of one offset (inches) are one line of panes.
const PANE_TRACK_IN: f64 = 0.25;
/// The panes cover at least this share of the run.
const PANE_SHARE: f64 = 0.5;

/// A run of outside wall: its ends on the walls' centreline (the faces of the walls across it,
/// or a wall's own end), how thick, and how many panes the plan draws in it (0: none).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    pub a: Vec2,
    pub b: Vec2,
    pub thickness: f64,
    pub panes: usize,
}

impl Run {
    pub fn len(&self) -> f64 {
        self.a.dist(self.b)
    }
    pub fn mid(&self) -> Vec2 {
        (self.a + self.b) * 0.5
    }
}

/// The point of the segment `a`–`b` nearest `p`.
fn closest(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if !len2.is_finite() || len2 <= 1e-18 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

/// The level's outside wall runs with no opening in them ([`Run`]): the walls' pieces end to
/// end on one line (each gap no wider than `joint`, drawing units), a wall across the line at
/// one end at least, none of them cut, no door or window leaf on them, `outside` at the run's
/// middle (a point, the wall's normal there, its thickness). Their panes are counted later, only
/// for the runs a type's width matches ([`pane_lines`]).
pub(super) fn open_runs(walls: &[PlanWall], leaves: &[Leaf], joint: f64, outside: &dyn Fn(Vec2, Vec2, f64) -> bool) -> Vec<Run> {
    let unit = |w: &PlanWall| {
        let len = w.a.dist(w.b);
        (len.is_finite() && len > 1e-9).then(|| (w.b - w.a) * (1.0 / len))
    };
    let pieces: Vec<&PlanWall> = walls.iter().take(MAX_PIECES).collect();
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for (i, w) in pieces.iter().enumerate() {
        if used.get(i).copied().unwrap_or(true) || out.len() >= MAX_RUNS {
            continue;
        }
        let Some(u) = unit(w) else { continue };
        // The pieces on its line: parallel, both ends within half the thinner wall of it, each
        // with its stretch along it.
        let mut line: Vec<(usize, f64, f64)> = pieces
            .iter()
            .enumerate()
            .filter_map(|(j, o)| {
                let ou = unit(o)?;
                let side = |p: Vec2| u.perp().dot(p - w.a).abs();
                if u.perp().dot(ou).abs() > 0.01 || side(o.a).max(side(o.b)) > w.thickness.min(o.thickness) / 2.0 {
                    return None;
                }
                let (s0, s1) = (u.dot(o.a - w.a), u.dot(o.b - w.a));
                Some((j, s0.min(s1), s0.max(s1)))
            })
            .collect();
        line.sort_by(|x, y| x.1.total_cmp(&y.1));
        // The stretch of pieces end to end that holds this one.
        let mut groups: Vec<(f64, f64, Vec<usize>)> = Vec::new();
        for (j, s0, s1) in line {
            match groups.last_mut() {
                Some(g) if s0 <= g.1 + joint => {
                    g.1 = g.1.max(s1);
                    g.2.push(j);
                }
                _ => groups.push((s0, s1, vec![j])),
            }
        }
        let Some((lo, hi, members)) = groups.into_iter().find(|g| g.2.contains(&i)) else { continue };
        for j in &members {
            if let Some(x) = used.get_mut(*j) {
                *x = true;
            }
        }
        let thickness = members.iter().filter_map(|j| pieces.get(*j)).map(|p| p.thickness).fold(0.0, f64::max);
        // The wall across the line at an end (where its centreline crosses, how thick).
        let across = |s: f64| -> Option<(f64, f64)> {
            let end = w.a + u * s;
            pieces
                .iter()
                .enumerate()
                .filter(|(j, _)| !members.contains(j))
                .filter_map(|(_, o)| {
                    let ou = unit(o)?;
                    if u.dot(ou).abs() > ACROSS_COS {
                        return None;
                    }
                    let q = closest(end, o.a, o.b);
                    (q.dist(end) <= (o.thickness + thickness) / 2.0 + joint).then(|| (u.dot(q - w.a), o.thickness))
                })
                .min_by(|x, y| (x.0 - s).abs().total_cmp(&(y.0 - s).abs()))
        };
        let (at_lo, at_hi) = (across(lo), across(hi));
        if at_lo.is_none() && at_hi.is_none() {
            continue;
        }
        // From the face of the wall across each end, else the wall's own end.
        let f0 = at_lo.map_or(lo, |(s, t)| (s + t / 2.0).max(lo));
        let f1 = at_hi.map_or(hi, |(s, t)| (s - t / 2.0).min(hi));
        if f1 - f0 <= joint {
            continue;
        }
        let (a, b) = (w.a + u * f0, w.a + u * f1);
        let cut = members.iter().filter_map(|j| pieces.get(*j)).any(|p| !p.cuts.is_empty());
        let leaf_on = leaves.iter().any(|l| super::seg_dist((l.a + l.b) * 0.5, a, b) <= thickness.max(l.thickness));
        if cut || leaf_on || !outside((a + b) * 0.5, u.perp(), thickness) {
            continue;
        }
        out.push(Run { a, b, thickness, panes: 0 });
    }
    out
}

/// The panes a plan draws in the wall line `a`–`b` (`thickness` thick, drawing units; `inch`
/// drawing units per inch): the lines along it at least [`PANE_MIN_IN`] long lying well inside
/// its faces ([`PANE_INSET_IN`]), each line of panes (the lines at one offset from its middle)
/// its own: a line broken into two or more pieces (a pane's line, broken at the mullions)
/// covering [`PANE_SHARE`] of it counts its pieces; one line the whole way (a liner, a sill) and
/// the faces count none. The most pieces any one line has; 0 when none.
pub(super) fn pane_lines(lines: &[(Vec2, Vec2)], a: Vec2, b: Vec2, thickness: f64, inch: f64) -> usize {
    let len = a.dist(b);
    if !(len > 1e-9 && thickness.is_finite() && thickness > 0.0) {
        return 0;
    }
    let u = (b - a) * (1.0 / len);
    let inner = thickness / 2.0 - PANE_INSET_IN * inch;
    // Each line along it inside: its offset from the wall's middle and its stretch along it.
    let mut along: Vec<(f64, f64, f64)> = lines
        .iter()
        .take(MAX_PANE_LINES)
        .filter_map(|(p, q)| {
            let l = p.dist(*q);
            if !(l >= PANE_MIN_IN * inch && l.is_finite()) || u.dot((*q - *p) * (1.0 / l)).abs() < PANE_COS {
                return None;
            }
            let (np, nq) = (u.perp().dot(*p - a), u.perp().dot(*q - a));
            let (sp, sq) = (u.dot(*p - a), u.dot(*q - a));
            let (s0, s1) = (sp.min(sq).max(0.0), sp.max(sq).min(len));
            (np.abs() < inner && nq.abs() < inner && s1 > s0).then_some((0.5 * (np + nq), s0, s1))
        })
        .collect();
    along.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
    // The lines at one offset (within a quarter inch): one line of panes.
    let mut best = 0usize;
    let mut i = 0usize;
    while i < along.len() {
        let n0 = along.get(i).map_or(0.0, |x| x.0);
        let mut spans: Vec<(f64, f64)> = along.iter().skip(i).take_while(|x| x.0 - n0 <= PANE_TRACK_IN * inch).map(|x| (x.1, x.2)).collect();
        i += spans.len().max(1);
        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (s0, s1) in spans {
            match merged.last_mut() {
                Some(m) if s0 <= m.1 => m.1 = m.1.max(s1),
                _ => merged.push((s0, s1)),
            }
        }
        let covered: f64 = merged.iter().map(|(s0, s1)| s1 - s0).sum();
        if merged.len() >= 2 && covered >= PANE_SHARE * len {
            best = best.max(merged.len());
        }
    }
    best
}

/// Which type goes into which run: each type (its width, how many still to place) against the
/// runs, the pairs whose length and width agree within `tol`; a run with panes drawn in it
/// first, then the nearest, each run once and each type as many times as it still needs.
/// (type index, run index), in that order.
pub(super) fn assign(types: &[(f64, usize)], runs: &[Run], tol: f64) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(bool, f64, usize, usize)> = Vec::new();
    for (ti, (w, _)) in types.iter().enumerate() {
        if !(w.is_finite() && *w > 0.0) {
            continue;
        }
        for (ri, r) in runs.iter().enumerate() {
            let off = (r.len() - w).abs();
            if off <= tol {
                pairs.push((r.panes == 0, off, ti, ri));
            }
        }
    }
    pairs.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)).then(x.3.cmp(&y.3)));
    let mut left: Vec<usize> = types.iter().map(|t| t.1).collect();
    let mut taken = vec![false; runs.len()];
    let mut out = Vec::new();
    for (_, _, ti, ri) in pairs {
        let (Some(n), Some(t)) = (left.get_mut(ti), taken.get_mut(ri)) else { continue };
        if *n == 0 || *t {
            continue;
        }
        *n -= 1;
        *t = true;
        out.push((ti, ri));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x0: f64, x1: f64, panes: usize) -> Run {
        Run { a: Vec2::new(x0, 0.0), b: Vec2::new(x1, 0.0), thickness: 6.0, panes }
    }

    /// The nearest length takes the type, a run with panes drawn in it before one without, each
    /// run once, each type its count.
    #[test]
    fn types_take_the_nearest_runs_each_once() {
        // Runs 330", 198", 340" long; a 329" type (one), a 185" type (two), a 24" type (one).
        let runs = [run(0.0, 330.0, 0), run(0.0, 198.0, 0), run(0.0, 340.0, 0)];
        let types = [(329.0, 1), (185.0, 2), (24.0, 1)];
        // 329 takes the 330" run (1" off), not the 340" one (11" off); 185 takes the 198" run
        // (13" off: past 12", none); the 24" type has no run.
        assert_eq!(assign(&types, &runs, 12.0), vec![(0, 0)]);
        assert_eq!(assign(&types, &runs, 14.0), vec![(0, 0), (1, 1)]);
        // Two of a type: two runs that fit.
        let runs = [run(0.0, 120.0, 0), run(0.0, 121.0, 0), run(0.0, 400.0, 0)];
        assert_eq!(assign(&[(120.0, 2)], &runs, 12.0), vec![(0, 0), (0, 1)]);
        // Nothing still to place, a bad width: nothing.
        assert!(assign(&[(120.0, 0), (f64::NAN, 1)], &runs, 12.0).is_empty());
        // The run the plan draws panes in wins over a nearer plain one.
        let runs = [run(0.0, 185.0, 0), run(0.0, 181.0, 3)];
        assert_eq!(assign(&[(185.0, 1)], &runs, 12.0), vec![(0, 1)]);
    }

    /// Panes: a line along the wall well inside its faces, broken at the mullions, over half of
    /// it; the faces, a finish line by a face, a liner the whole way, a hatch, a short stroke:
    /// none.
    #[test]
    fn panes_drawn_in_a_wall_line() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0));
        let pane = |x0: f64, x1: f64, y: f64| (Vec2::new(x0, y), Vec2::new(x1, y));
        // Three panes, each drawn as two lines 1" apart, broken 2" at each mullion.
        let mut lines = vec![pane(1.0, 79.0, -0.5), pane(1.0, 79.0, 0.5), pane(81.0, 159.0, -0.5), pane(81.0, 159.0, 0.5)];
        lines.extend([pane(161.0, 239.0, -0.5), pane(161.0, 239.0, 0.5)]);
        // The wall's two faces, a finish line just inside one, a liner the whole way down the
        // middle, a hatch stroke, a short stroke: none of them panes (and the liner, drawn over
        // the panes, doesn't join them into one).
        let others = [
            pane(0.0, 240.0, -3.0),
            pane(0.0, 240.0, 3.0),
            pane(0.0, 100.0, 2.5),
            pane(110.0, 240.0, 2.5),
            pane(0.0, 240.0, 0.0),
            (Vec2::new(10.0, -3.0), Vec2::new(16.0, 3.0)),
            pane(100.0, 103.0, 0.2),
        ];
        lines.extend(others);
        assert_eq!(pane_lines(&lines, a, b, 6.0, 1.0), 3);
        assert_eq!(pane_lines(&others, a, b, 6.0, 1.0), 0);
        // One line the whole way (a liner), and panes over under half the run: none.
        assert_eq!(pane_lines(&[pane(0.0, 240.0, 0.0)], a, b, 6.0, 1.0), 0);
        assert_eq!(pane_lines(&[pane(1.0, 40.0, 0.0), pane(42.0, 80.0, 0.0)], a, b, 6.0, 1.0), 0);
        assert_eq!(pane_lines(&lines, a, a, 6.0, 1.0), 0);
    }
}
