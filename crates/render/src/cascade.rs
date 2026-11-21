//! Cascaded shadow maps for the sun (the Realistic style, the CPU raster and the GPU alike): what
//! the view sees of the scene (its box cut by the view's sides) is split along the view's depth
//! into [`CASCADES`] slices, the nearer ones thinner, and each slice gets its own square shadow
//! map fitted round the part of the scene it holds. Shadows near the front of the view are then
//! as sharp as a map allows whatever the size of the model; one map over a whole hotel spreads
//! each texel over a hand's width.
//!
//! The maps' squares are snapped (sides in quarter octaves, corners to a sixteenth of the side)
//! and an earlier fit is kept while it still holds its slice ([`fit`]'s `keep`), so a view that
//! pans or zooms a little draws into the same maps and the GPU can keep them.

use cadaddy_geom::Vec3;

use crate::shade::ShadeView;

/// Slices along the view's depth, each with its own map.
pub const CASCADES: usize = 3;
/// How the slices' far ends blend splits growing by a constant ratio (thin near the front) with
/// even ones (1: all by ratio).
const LAMBDA: f64 = 0.75;
/// Where the ratio splits start: this share of the view's depth.
const NEAR_SHARE: f64 = 0.01;
/// The share of a map's side a slice may fill (the rest is slack for snapping and keeping).
const FILL: f64 = 0.8;

/// One slice's shadow map: the sun's view of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// Across the sun's view (`u`, `v`) and towards the sun (`d`); unit.
    pub u: Vec3,
    pub v: Vec3,
    pub d: Vec3,
    /// The map's square: its low corner along `u` and `v`, and its side (world units).
    pub lo: (f64, f64),
    pub side: f64,
    /// The depths towards the sun it holds (`p · d`): the whole scene's, so every caster counts.
    pub zlo: f64,
    pub zhi: f64,
    /// Where its slice ends: depth from the front of what the view sees (world units).
    pub far: f64,
}

impl Cascade {
    /// Point `p` on the map, as fractions of its side (0 … 1 inside it).
    pub fn at(&self, p: Vec3) -> (f64, f64) {
        ((p.dot(self.u) - self.lo.0) / self.side, (p.dot(self.v) - self.lo.1) / self.side)
    }

    /// Whether the map holds point `p`.
    pub fn holds(&self, p: Vec3) -> bool {
        let (x, y) = self.at(p);
        (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)
    }

    /// A map texel's side in world units, for a map `texels` on a side.
    pub fn texel(&self, texels: u32) -> f64 {
        self.side / f64::from(texels.max(1))
    }
}

/// The cascades of one view and sun.
#[derive(Clone, Debug, PartialEq)]
pub struct Cascades {
    /// The view's direction (towards the viewer) and the depth (`p · dir`) of the front of what
    /// it sees: slices are measured back from there.
    pub dir: Vec3,
    pub front: f64,
    pub list: Vec<Cascade>,
}

impl Cascades {
    /// The cascade that shades point `p`: the first whose slice reaches back to it and whose map
    /// holds it (past the last slice, the last that holds it).
    pub fn pick(&self, p: Vec3) -> Option<usize> {
        let depth = self.front - p.dot(self.dir);
        let last = self.list.len().checked_sub(1)?;
        let mut held = None;
        for (i, c) in self.list.iter().enumerate() {
            if !c.holds(p) {
                continue;
            }
            if depth <= c.far || i == last {
                return Some(i);
            }
            held = Some(i);
        }
        held
    }
}

/// A half-space `n · x ≤ c`.
type Half = (Vec3, f64);

/// The corners of the convex body the half-spaces bound (every three planes' meeting point that
/// lies in all of them); `tol` is the slack a corner may stand outside a plane by.
fn corners(halves: &[Half], tol: f64) -> Vec<Vec3> {
    let mut out = Vec::new();
    for i in 0..halves.len() {
        for j in i + 1..halves.len() {
            for k in j + 1..halves.len() {
                let ((a, ca), (b, cb), (c, cc)) = (halves[i], halves[j], halves[k]);
                let bc = b.cross(c);
                let det = a.dot(bc);
                if !(det.is_finite() && det.abs() > 1e-12) {
                    continue;
                }
                let x = (bc * ca + c.cross(a) * cb + a.cross(b) * cc) * (1.0 / det);
                if x.is_finite() && halves.iter().all(|(n, c)| n.dot(x) <= c + tol) {
                    out.push(x);
                }
            }
        }
    }
    out
}

/// The smallest snapped side holding `need` world units: quarter octaves.
fn snapped_side(need: f64) -> f64 {
    2f64.powf((need.log2() * 4.0).ceil() / 4.0)
}

/// The cascades for `view` lit by the sun from `sun` (towards it) over a scene whose box is
/// `lo` … `hi`, for maps `texels` on a side. `keep`: the last frame's, whose squares stay where
/// they still hold their slices. `None` when the view sees none of the box (or the input isn't
/// finite).
pub fn fit(view: &ShadeView, sun: Vec3, lo: Vec3, hi: Vec3, texels: u32, keep: Option<&Cascades>) -> Option<Cascades> {
    if !(sun.is_finite() && sun.len() > 1e-12) {
        return None;
    }
    let (dir, right, up) = (view.dir.normalized(), view.right.normalized(), view.up.normalized());
    let d = sun.normalized();
    if !(dir.is_finite() && right.is_finite() && up.is_finite() && d.is_finite() && lo.is_finite() && hi.is_finite()) {
        return None;
    }
    let hh = view.height / 2.0;
    let hw = hh * f64::from(view.width_px.max(1)) / f64::from(view.height_px.max(1));
    if !(hh.is_finite() && hh > 0.0) {
        return None;
    }
    // A whisker of room, so a flat scene (a floor) still makes a body.
    let scale = lo.len().max(hi.len()).max((hi - lo).len()).max(1e-9);
    let pad = (hi - lo).len().max(1e-9) * 1e-6;
    let (lo, hi) = (lo - Vec3::new(pad, pad, pad), hi + Vec3::new(pad, pad, pad));
    let mut seen: Vec<Half> = vec![
        (Vec3::new(1.0, 0.0, 0.0), hi.x),
        (Vec3::new(-1.0, 0.0, 0.0), -lo.x),
        (Vec3::new(0.0, 1.0, 0.0), hi.y),
        (Vec3::new(0.0, -1.0, 0.0), -lo.y),
        (Vec3::Z, hi.z),
        (-Vec3::Z, -lo.z),
        (right, view.center.x + hw),
        (-right, -(view.center.x - hw)),
        (up, view.center.y + hh),
        (-up, -(view.center.y - hh)),
    ];
    let tol = scale * 1e-9;
    let body = corners(&seen, tol);
    if body.is_empty() {
        return None;
    }
    let front = body.iter().map(|p| p.dot(dir)).fold(f64::NEG_INFINITY, f64::max);
    let back = body.iter().map(|p| p.dot(dir)).fold(f64::INFINITY, f64::min);
    let range = (front - back).max(scale * 1e-9);
    let near = range * NEAR_SHARE;
    // The sun's view.
    let helper = if d.z.abs() < 0.9 { Vec3::Z } else { Vec3::new(1.0, 0.0, 0.0) };
    let u = helper.cross(d).normalized();
    let v = d.cross(u).normalized();
    let box_corners: Vec<Vec3> = (0..8u8)
        .map(|i| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }))
        .collect();
    let zlo = box_corners.iter().map(|p| p.dot(d)).fold(f64::INFINITY, f64::min);
    let zhi = box_corners.iter().map(|p| p.dot(d)).fold(f64::NEG_INFINITY, f64::max);
    let zpad = (zhi - zlo).max(scale * 1e-9) * 0.01;
    let (zlo, zhi) = (zlo - zpad, zhi + zpad);
    let n = CASCADES as f64;
    let mut list = Vec::with_capacity(CASCADES);
    let mut start = 0.0;
    for i in 1..=CASCADES {
        let t = i as f64 / n;
        let far = if i == CASCADES { range } else { LAMBDA * near * (range / near).powf(t) + (1.0 - LAMBDA) * range * t };
        // The slice: what the view sees from `start` to `far` back from its front.
        seen.truncate(10);
        seen.push((dir, front - start + tol));
        seen.push((-dir, -(front - far) + tol));
        let mut part = corners(&seen, tol);
        if part.is_empty() {
            part = body.clone();
        }
        let (mut a0, mut a1, mut b0, mut b1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &part {
            let (a, b) = (p.dot(u), p.dot(v));
            (a0, a1, b0, b1) = (a0.min(a), a1.max(a), b0.min(b), b1.max(b));
        }
        let span = (a1 - a0).max(b1 - b0).max(scale * 1e-9);
        // Room for the filter's reach (a few texels) besides the snapping slack.
        let side = snapped_side(span / FILL * (1.0 + 8.0 / f64::from(texels.max(16))));
        let kept = keep
            .and_then(|k| k.list.get(i - 1))
            .filter(|c| c.d == d && c.side == side && c.lo.0 <= a0 && c.lo.1 <= b0 && c.lo.0 + c.side >= a1 && c.lo.1 + c.side >= b1);
        let corner = match kept {
            Some(c) => c.lo,
            None => {
                let grid = side / 16.0;
                (((a0 + a1 - side) / 2.0 / grid).floor() * grid, ((b0 + b1 - side) / 2.0 / grid).floor() * grid)
            }
        };
        list.push(Cascade { u, v, d, lo: corner, side, zlo, zhi, far });
        start = far;
    }
    Some(Cascades { dir, front, list })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    /// A view looking down at 30° over a 200 m square ground, 16 m across.
    fn view() -> ShadeView {
        let dir = Vec3::new(0.0, -(30f64.to_radians().cos()), 30f64.to_radians().sin()).normalized();
        let right = Vec3::new(1.0, 0.0, 0.0);
        let up = dir.cross(right).normalized();
        let up = if up.z < 0.0 { -up } else { up };
        ShadeView { dir, right, up, center: Vec2::new(0.0, 0.0), height: 9.0, width_px: 1600, height_px: 900, eye: None }
    }

    #[test]
    fn slices_grow_along_the_view_and_hold_what_it_sees() {
        let (lo, hi) = (Vec3::new(-100.0, -100.0, 0.0), Vec3::new(100.0, 100.0, 3.0));
        let sun = Vec3::new(0.3, -0.5, 0.8);
        let c = fit(&view(), sun, lo, hi, 2048, None).unwrap();
        assert_eq!(c.list.len(), CASCADES);
        // Slices end further and further back; the maps grow with them.
        let fars: Vec<f64> = c.list.iter().map(|x| x.far).collect();
        assert!(fars.windows(2).all(|w| w[0] < w[1]), "{fars:?}");
        assert!(c.list.windows(2).all(|w| w[0].side <= w[1].side), "{:?}", c.list.iter().map(|x| x.side).collect::<Vec<_>>());
        // The nearest map's texels are far finer than one map over the whole 200 m ground.
        let whole = 200.0 * 2f64.sqrt() / 2048.0;
        assert!(c.list[0].texel(2048) * 10.0 < whole, "{} vs {whole}", c.list[0].texel(2048));
        // Every point the view sees of the ground is in a map.
        for x in [-7.9, 0.0, 7.9] {
            for y in [-15.0, -5.0, 0.0, 5.0, 8.0] {
                let p = Vec3::new(x, y, 0.0);
                let s = view();
                let (a, b) = (p.dot(s.right) - s.center.x, p.dot(s.up) - s.center.y);
                if a.abs() > 8.0 || b.abs() > 4.5 {
                    continue;
                }
                assert!(c.pick(p).is_some(), "{p:?}");
            }
        }
        // Panning a little keeps the maps.
        let mut moved = view();
        moved.center.x += 0.05;
        let again = fit(&moved, sun, lo, hi, 2048, Some(&c)).unwrap();
        for (a, b) in c.list.iter().zip(&again.list) {
            assert_eq!((a.lo, a.side), (b.lo, b.side));
        }
        // A view that sees none of the scene has none; nor does a broken sun.
        let mut away = view();
        away.center.x += 1000.0;
        assert!(fit(&away, sun, lo, hi, 2048, None).is_none());
        assert!(fit(&view(), Vec3::new(f64::NAN, 0.0, 1.0), lo, hi, 2048, None).is_none());
    }
}
