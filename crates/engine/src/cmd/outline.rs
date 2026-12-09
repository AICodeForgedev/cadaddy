//! A plan's outline, for registering a trade plan onto its level (Q6933).
//!
//! A trade's plan of a floor or of the roof draws the building's outline as the architect's does
//! (the floor's exterior walls, the roof's edge and parapet), whatever else it leaves out or draws
//! differently inside: its own background (another prototype's room layout), its equipment, its
//! hatching. The outline is the drawing's cells that face the outside: occupied cells reached
//! from the drawing's border through empty cells. A trade plan laid on its level's outline by its
//! own outline registers where its interior lines can't tell (a sparse roof power plan on a
//! hatched roof plan, a low-voltage plan whose interior differs from the architect's).

use cadaddy_geom::Vec2;
use cadaddy_mepfix::tagid::Sim;

/// Cells a raster holds at most (a wider drawing gets bigger cells).
const MAX_RASTER_CELLS: usize = 4_000_000;
/// Cells across a raster's longer side at most (bigger cells for a big building's plan).
const MAX_SPAN_CELLS: f64 = 600.0;
/// A placement this far (feet) from the best is another placement, for the margin.
const APART_FT: f64 = 10.0;
/// Offsets an outline fit weighs at most.
const MAX_OFFSETS: usize = 250_000;
/// Outline points an outline keeps at most (thinned evenly).
const MAX_OUTLINE_POINTS: usize = 20_000;

/// A grid of the cells a drawing's lines pass through, over a rectangle.
pub(crate) struct Raster {
    origin: Vec2,
    cell: f64,
    w: usize,
    h: usize,
    bits: Vec<bool>,
}

impl Raster {
    /// An empty raster over `rect` at cells of about `cell` drawing units (bigger for a big
    /// rectangle: [`MAX_SPAN_CELLS`], [`MAX_RASTER_CELLS`]); `None` for a rectangle that isn't one.
    pub(crate) fn new(rect: [f64; 4], cell: f64) -> Option<Raster> {
        let (w0, h0) = (rect[2] - rect[0], rect[3] - rect[1]);
        if !(w0.is_finite() && h0.is_finite() && w0 > 0.0 && h0 > 0.0 && cell.is_finite() && cell > 0.0) {
            return None;
        }
        let mut cell = cell.max(w0.max(h0) / MAX_SPAN_CELLS);
        if (w0 / cell + 3.0) * (h0 / cell + 3.0) > MAX_RASTER_CELLS as f64 {
            cell = ((w0 * h0) / MAX_RASTER_CELLS as f64).sqrt().max(cell) * 1.01;
        }
        // One empty cell all round, so the outside joins up round the drawing.
        let w = (w0 / cell).ceil() as usize + 3;
        let h = (h0 / cell).ceil() as usize + 3;
        if w.saturating_mul(h) > MAX_RASTER_CELLS + 4 * (w + h) {
            return None;
        }
        Some(Raster { origin: Vec2::new(rect[0] - cell, rect[1] - cell), cell, w, h, bits: vec![false; w * h] })
    }

    fn index(&self, p: Vec2) -> Option<usize> {
        let (x, y) = ((p.x - self.origin.x) / self.cell, (p.y - self.origin.y) / self.cell);
        if !(x.is_finite() && y.is_finite()) || x < 0.0 || y < 0.0 {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        (x < self.w && y < self.h).then_some(y * self.w + x)
    }

    /// Marks the cell holding `p` (nothing outside the raster).
    pub(crate) fn mark(&mut self, p: Vec2) {
        if let Some(i) = self.index(p)
            && let Some(b) = self.bits.get_mut(i)
        {
            *b = true;
        }
    }

    /// Marks every cell the segment `a`-`b` passes through (sampled at half a cell).
    pub(crate) fn mark_segment(&mut self, a: Vec2, b: Vec2) {
        let n = ((a.dist(b) / (0.5 * self.cell)).ceil() as usize).clamp(1, 4 * (self.w + self.h));
        for k in 0..=n {
            self.mark(a + (b - a) * (k as f64 / n as f64));
        }
    }

    /// The outline: the middles of the marked cells that touch an empty cell reached from the
    /// raster's border through empty cells (a drawing's outer edge; through a gap in its walls
    /// the outside reaches in, and the walls' inner faces count too).
    pub(crate) fn outline(&self) -> Outline {
        let mut outside = vec![false; self.bits.len()];
        let mut stack: Vec<usize> = Vec::new();
        let seed = |i: usize, outside: &mut Vec<bool>, stack: &mut Vec<usize>| {
            if !self.bits.get(i).copied().unwrap_or(true) && outside.get(i).is_some_and(|o| !*o) {
                if let Some(o) = outside.get_mut(i) {
                    *o = true;
                }
                stack.push(i);
            }
        };
        for x in 0..self.w {
            seed(x, &mut outside, &mut stack);
            seed((self.h - 1) * self.w + x, &mut outside, &mut stack);
        }
        for y in 0..self.h {
            seed(y * self.w, &mut outside, &mut stack);
            seed(y * self.w + self.w - 1, &mut outside, &mut stack);
        }
        while let Some(i) = stack.pop() {
            let (x, y) = (i % self.w, i / self.w);
            if x > 0 {
                seed(i - 1, &mut outside, &mut stack);
            }
            if x + 1 < self.w {
                seed(i + 1, &mut outside, &mut stack);
            }
            if y > 0 {
                seed(i - self.w, &mut outside, &mut stack);
            }
            if y + 1 < self.h {
                seed(i + self.w, &mut outside, &mut stack);
            }
        }
        let out = |i: usize| outside.get(i).copied().unwrap_or(false);
        let mut pts = Vec::new();
        for (i, b) in self.bits.iter().enumerate() {
            if !*b {
                continue;
            }
            let (x, y) = (i % self.w, i / self.w);
            let faces_out =
                (x > 0 && out(i - 1)) || (x + 1 < self.w && out(i + 1)) || (y > 0 && out(i - self.w)) || (y + 1 < self.h && out(i + self.w));
            if faces_out {
                pts.push(Vec2::new(self.origin.x + (x as f64 + 0.5) * self.cell, self.origin.y + (y as f64 + 0.5) * self.cell));
            }
        }
        let stride = pts.len().div_ceil(MAX_OUTLINE_POINTS).max(1);
        Outline { pts: pts.into_iter().step_by(stride).collect(), cell: self.cell }
    }

    /// Every marked cell's middle (the drawing's lines, inside and out, none left out: what
    /// another outline is laid on, Q6940).
    pub(crate) fn lines(&self) -> Outline {
        let pts = self
            .bits
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(|(i, _)| Vec2::new(self.origin.x + ((i % self.w) as f64 + 0.5) * self.cell, self.origin.y + ((i / self.w) as f64 + 0.5) * self.cell))
            .collect();
        Outline { pts, cell: self.cell }
    }
}

/// A drawing's outline: the middles of its cells that face the outside ([`Raster::outline`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Outline {
    pub(crate) pts: Vec<Vec2>,
    pub(crate) cell: f64,
}

impl Outline {
    /// The outline of the union of `rects` (a level's shell: its floor inside its exterior walls)
    /// at cells of about `cell`.
    pub(crate) fn of_rects(rects: &[[Vec2; 2]], cell: f64) -> Option<Outline> {
        let b = cadaddy_geom::Bounds2::from_points(rects.iter().flat_map(|r| r.iter().copied()));
        if b.is_empty() {
            return None;
        }
        let mut r = Raster::new([b.min.x, b.min.y, b.max.x, b.max.y], cell)?;
        let c = r.cell;
        for [a, z] in rects {
            let (x0, x1, y0, y1) = (a.x.min(z.x), a.x.max(z.x), a.y.min(z.y), a.y.max(z.y));
            let (nx, ny) = (((x1 - x0) / c).ceil() as usize, ((y1 - y0) / c).ceil() as usize);
            if nx.saturating_mul(ny) > MAX_RASTER_CELLS {
                return None;
            }
            for i in 0..=nx {
                for j in 0..=ny {
                    r.mark(Vec2::new((x0 + i as f64 * c).min(x1), (y0 + j as f64 * c).min(y1)));
                }
            }
        }
        let o = r.outline();
        (!o.pts.is_empty()).then_some(o)
    }

    /// The outline's extent, `[min x, min y, max x, max y]`.
    pub(crate) fn bounds(&self) -> Option<[f64; 4]> {
        let b = cadaddy_geom::Bounds2::from_points(self.pts.iter().copied());
        (!b.is_empty()).then_some([b.min.x, b.min.y, b.max.x, b.max.y])
    }
}

/// An outline's cells, and the cells next to them, as a bitmap: where another outline's points
/// land on it (within a cell).
struct Near {
    origin: Vec2,
    cell: f64,
    w: i64,
    h: i64,
    bits: Vec<bool>,
}

impl Near {
    fn new(o: &Outline) -> Option<Near> {
        let b = o.bounds()?;
        let cell = o.cell;
        if !(cell.is_finite() && cell > 0.0) {
            return None;
        }
        let w = ((b[2] - b[0]) / cell).ceil() as i64 + 3;
        let h = ((b[3] - b[1]) / cell).ceil() as i64 + 3;
        if w <= 0 || h <= 0 || (w as usize).saturating_mul(h as usize) > MAX_RASTER_CELLS {
            return None;
        }
        let mut n = Near { origin: Vec2::new(b[0] - cell, b[1] - cell), cell, w, h, bits: vec![false; (w * h) as usize] };
        for p in &o.pts {
            let (x, y) = n.cell_of(*p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(i) = n.index(x + dx, y + dy)
                        && let Some(b) = n.bits.get_mut(i)
                    {
                        *b = true;
                    }
                }
            }
        }
        Some(n)
    }

    fn cell_of(&self, p: Vec2) -> (i64, i64) {
        let f = |v: f64| if v.is_finite() { v.floor().clamp(-1.0e9, 1.0e9) as i64 } else { i64::MIN / 4 };
        (f((p.x - self.origin.x) / self.cell), f((p.y - self.origin.y) / self.cell))
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }

    fn on(&self, x: i64, y: i64) -> bool {
        self.index(x, y).and_then(|i| self.bits.get(i).copied()).unwrap_or(false)
    }
}

/// A trade plan laid on its level's outline by its own ([`fit`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OutlineFit {
    pub(crate) sim: Sim,
    /// The share of the plan's outline on the level's.
    pub(crate) score: f64,
    /// Over the best placement [`APART_FT`] or more away.
    pub(crate) margin: f64,
}

/// A level's outline made ready for laying plans on it: its cells and the cells next to them.
pub(crate) struct Target {
    pub(crate) outline: Outline,
    near: Near,
}

impl Target {
    pub(crate) fn new(outline: Outline) -> Option<Target> {
        let near = Near::new(&outline)?;
        Some(Target { outline, near })
    }

    /// The share of `src`'s outline that `m` puts on the level's (within a cell); 0 with nothing
    /// to weigh.
    pub(crate) fn share(&self, src: &Outline, m: &Sim) -> f64 {
        if src.pts.is_empty() {
            return 0.0;
        }
        let on = src
            .pts
            .iter()
            .filter(|p| {
                let q = m.apply([p.x, p.y]);
                let (x, y) = self.near.cell_of(Vec2::new(q[0], q[1]));
                self.near.on(x, y)
            })
            .count();
        on as f64 / src.pts.len() as f64
    }
}

/// Whether an outline `src` (at the ratio `ratio`) draws the whole of `tgt`'s: each way at least
/// `lo` and at most `hi` times its size (a part of the floor, an enlarged view, is no outline of
/// it; a plan with its tags and leaders round it is a little bigger).
pub(crate) fn spans_alike(src: &Outline, tgt: &Outline, ratio: f64, lo: f64, hi: f64) -> bool {
    let (Some(s), Some(t)) = (src.bounds(), tgt.bounds()) else { return false };
    let (sw, sh, tw, th) = ((s[2] - s[0]) * ratio, (s[3] - s[1]) * ratio, t[2] - t[0], t[3] - t[1]);
    tw > 0.0 && th > 0.0 && sw >= lo * tw && sw <= hi * tw && sh >= lo * th && sh <= hi * th
}

/// `src`'s outline laid on `tgt`'s at the ratio `ratio` (never turned, never scaled off it): the
/// offset putting the most of it on `tgt`'s, weighed cell by cell over offsets that keep the two
/// about one another (`upf` drawing units per foot, for the margin's distance); `None` with
/// nothing to weigh.
pub(crate) fn fit(src: &Outline, tgt: &Target, ratio: f64, upf: f64) -> Option<OutlineFit> {
    let near = &tgt.near;
    let (s, t) = (src.bounds()?, tgt.outline.bounds()?);
    if src.pts.is_empty() || !(ratio.is_finite() && ratio > 0.0) {
        return None;
    }
    let c = near.cell;
    let (sw, sh, tw, th) = ((s[2] - s[0]) * ratio, (s[3] - s[1]) * ratio, t[2] - t[0], t[3] - t[1]);
    // Middles laid on each other, then shifted up to 30% of the level's size and the difference
    // of the two sizes.
    let t0 = Vec2::new(0.5 * (t[0] + t[2]) - 0.5 * (s[0] + s[2]) * ratio, 0.5 * (t[1] + t[3]) - 0.5 * (s[1] + s[3]) * ratio);
    let rx = ((0.3 * tw + 0.5 * (sw - tw).abs()) / c).ceil() as i64 + 2;
    let ry = ((0.3 * th + 0.5 * (sh - th).abs()) / c).ceil() as i64 + 2;
    if !((2 * rx + 1) as usize).saturating_mul((2 * ry + 1) as usize).le(&MAX_OFFSETS) {
        return None;
    }
    let cells: Vec<(i64, i64)> = src.pts.iter().map(|p| near.cell_of(*p * ratio + t0)).collect();
    let mut scores: Vec<(usize, i64, i64)> = Vec::with_capacity(((2 * rx + 1) * (2 * ry + 1)) as usize);
    for ox in -rx..=rx {
        for oy in -ry..=ry {
            let n = cells.iter().filter(|(x, y)| near.on(x + ox, y + oy)).count();
            scores.push((n, ox, oy));
        }
    }
    let best = scores.iter().copied().max_by(|a, b| a.0.cmp(&b.0).then(b.1.abs().cmp(&a.1.abs())).then(b.2.abs().cmp(&a.2.abs())))?;
    let apart = APART_FT * upf / c;
    let next = scores.iter().filter(|(_, x, y)| (((x - best.1).pow(2) + (y - best.2).pow(2)) as f64).sqrt() >= apart).map(|s| s.0).max().unwrap_or(0);
    let n = src.pts.len() as f64;
    let sim = Sim::scale_offset(ratio, [t0.x + best.1 as f64 * c, t0.y + best.2 as f64 * c]);
    sim.is_finite().then_some(OutlineFit { sim, score: best.0 as f64 / n, margin: (best.0 as f64 - next as f64) / n })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// A floor's shell (a long room with a wider bay at one end) as rectangles.
    fn shell() -> Vec<[Vec2; 2]> {
        vec![[v(0.0, 40.0), v(660.0, 244.0)], [v(0.0, 0.0), v(108.0, 288.0)]]
    }

    /// A trade plan of that floor drawn `at` on its page: its exterior walls (two faces 6" apart),
    /// an interior of its own (another layout's rooms) and tags outside the walls on leaders.
    fn trade_plan(at: Vec2) -> Outline {
        let mut r = Raster::new([at.x - 120.0, at.y - 120.0, at.x + 780.0, at.y + 400.0], 3.0).unwrap_or_else(|| panic!("no raster"));
        let ring = [v(0.0, 0.0), v(108.0, 0.0), v(108.0, 40.0), v(660.0, 40.0), v(660.0, 244.0), v(108.0, 244.0), v(108.0, 288.0), v(0.0, 288.0)];
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            r.mark_segment(a + at, b + at);
        }
        let inner = [v(6.0, 6.0), v(102.0, 6.0), v(102.0, 46.0), v(654.0, 46.0), v(654.0, 238.0), v(102.0, 238.0), v(102.0, 282.0), v(6.0, 282.0)];
        for k in 0..inner.len() {
            let (a, b) = (inner[k], inner[(k + 1) % inner.len()]);
            r.mark_segment(a + at, b + at);
        }
        for x in [200.0, 330.0, 470.0, 590.0] {
            r.mark_segment(v(x, 46.0) + at, v(x, 238.0) + at);
        }
        r.mark_segment(v(102.0, 150.0) + at, v(654.0, 150.0) + at);
        // Tags: a box 5' out with its leader to the wall.
        for (x, y) in [(700.0, 120.0), (300.0, 300.0)] {
            let (bx, by) = (x + at.x, y + at.y);
            r.mark_segment(v(bx, by), v(bx + 20.0, by));
            r.mark_segment(v(bx + 20.0, by), v(bx + 20.0, by + 20.0));
            r.mark_segment(v(bx + 20.0, by + 20.0), v(bx, by + 20.0));
            r.mark_segment(v(bx, by + 20.0), v(bx, by));
        }
        r.outline()
    }

    #[test]
    fn a_trade_plan_lies_on_its_floors_shell_by_its_outline() {
        let tgt = Target::new(Outline::of_rects(&shell(), 3.0).unwrap_or_else(|| panic!("no shell outline"))).unwrap_or_else(|| panic!("no target"));
        let src = trade_plan(v(5000.0, 900.0));
        assert!(spans_alike(&src, &tgt.outline, 1.0, 0.8, 1.6));
        let f = fit(&src, &tgt, 1.0, 12.0).unwrap_or_else(|| panic!("no fit"));
        assert!((f.sim.tx + 5000.0).abs() <= 6.0 && (f.sim.ty + 900.0).abs() <= 6.0, "{f:?}");
        assert!(f.score >= 0.3 && f.margin >= 0.1, "{f:?}");
        // The same plan laid 8' off both ways lies on little of the shell.
        let off = Sim::scale_offset(1.0, [-5000.0 + 96.0, -900.0 + 96.0]);
        assert!(tgt.share(&src, &off) + 0.15 <= f.score, "{} vs {}", tgt.share(&src, &off), f.score);
    }

    #[test]
    fn a_plan_of_part_of_the_floor_is_no_outline_of_it() {
        let tgt = Target::new(Outline::of_rects(&shell(), 3.0).unwrap_or_else(|| panic!("no shell outline"))).unwrap_or_else(|| panic!("no target"));
        let mut r = Raster::new([0.0, 0.0, 300.0, 200.0], 3.0).unwrap_or_else(|| panic!("no raster"));
        for (a, b) in [(v(0.0, 0.0), v(240.0, 0.0)), (v(240.0, 0.0), v(240.0, 150.0)), (v(240.0, 150.0), v(0.0, 150.0)), (v(0.0, 150.0), v(0.0, 0.0))]
        {
            r.mark_segment(a, b);
        }
        assert!(!spans_alike(&r.outline(), &tgt.outline, 1.0, 0.8, 1.6));
    }

    #[test]
    fn the_outline_is_the_outer_edge_not_the_rooms_inside() {
        let mut r = Raster::new([0.0, 0.0, 120.0, 120.0], 3.0).unwrap_or_else(|| panic!("no raster"));
        for (a, b) in [(v(0.0, 0.0), v(120.0, 0.0)), (v(120.0, 0.0), v(120.0, 120.0)), (v(120.0, 120.0), v(0.0, 120.0)), (v(0.0, 120.0), v(0.0, 0.0))]
        {
            r.mark_segment(a, b);
        }
        r.mark_segment(v(60.0, 0.0), v(60.0, 120.0));
        let o = r.outline();
        assert!(!o.pts.is_empty());
        assert!(
            o.pts.iter().all(|p| (p.x - 60.0).abs() > 3.0 || p.y < 4.0 || p.y > 116.0),
            "{:?}",
            o.pts.iter().filter(|p| (p.x - 60.0).abs() <= 3.0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn hostile_sizes_make_no_raster_or_fit() {
        assert!(Raster::new([0.0, 0.0, f64::NAN, 1.0], 3.0).is_none());
        assert!(Raster::new([0.0, 0.0, 1.0e12, 1.0e12], 0.001).is_some_and(|r| r.w * r.h <= MAX_RASTER_CELLS + 4 * (r.w + r.h)));
        assert!(Outline::of_rects(&[], 3.0).is_none());
        let tgt = Target::new(Outline::of_rects(&shell(), 3.0).unwrap_or_else(|| panic!("no shell outline"))).unwrap_or_else(|| panic!("no target"));
        assert!(fit(&Outline::default(), &tgt, 1.0, 12.0).is_none());
        assert!(fit(&trade_plan(v(0.0, 0.0)), &tgt, f64::NAN, 12.0).is_none());
    }
}
