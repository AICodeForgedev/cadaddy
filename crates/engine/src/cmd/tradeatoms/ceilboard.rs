//! Ceiling board: one layout per ceiling plane (Q6778). The gypsum ceilings of a level that hang at
//! one height with one board build-up and meet (side by side, or across a partition that stops
//! under them) are one plane: each board layer is one grid of sheets over all of it, run across
//! the framing over it (along it on channel, which runs across the framing), each row's end
//! offcut starting the next row (staggered joints) and the offcuts hung where they fit before
//! a sheet is bought. A sheet is one piece: its body the parts cut from it, its area what they
//! cover. A wall built past the ceiling cuts the plane; an area drawn twice (a ceiling inside
//! another of the same plane) is boarded once.

use super::rooms::{marker, plate};
use super::*;

/// Most parts one layer of one plane is cut into, and most sheets one build buys (hostile models).
const MAX_PARTS: usize = 50_000;
const MAX_SHEETS: usize = 400_000;
/// Most sample points along one ceiling's outline looked at for a neighbour.
const MAX_SAMPLES: usize = 2_000;
/// Two ceilings hang at one height within this, inches.
const SAME_Z_IN: f64 = 0.5;
/// A wall cuts a ceiling where it rises past it by more than this, inches.
const WALL_PAST_IN: f64 = 1.0;

/// A gypsum ceiling to board: the built ceiling element, its faces and its board layers.
pub(super) struct BoardCeiling<'a> {
    pub host: Handle,
    pub level: String,
    pub room: String,
    /// Its underside (sheet units).
    pub z: f64,
    pub polys: Vec<Vec<Vec2>>,
    /// Its area, sq ft.
    pub area: f64,
    /// Its outline's length, ft, and a point to put its tape, compound and screws at.
    pub per: f64,
    pub c0: Vec2,
    /// Board layers from the room up: material, thickness (inches), source.
    pub layers: Vec<(String, f64, Source)>,
    /// Its type hangs the board on channel or furring (which runs across the framing).
    pub channel: bool,
    /// Layer 1's top over a plan box (sheet units) where it follows the framing over it
    /// (Q6776); None: `z` everywhere.
    pub top: Option<Box<dyn Fn(Vec2, Vec2) -> f64 + 'a>>,
    /// What every sheet of it carries besides (how it hangs, its built height: Q6776).
    pub extra: Vec<(&'static str, String, Source)>,
}

impl BoardCeiling<'_> {
    /// What makes two ceilings one plane besides meeting: level, board build-up.
    fn key(&self) -> String {
        let layers: Vec<String> = self.layers.iter().map(|(m, t, _)| format!("{}@{}", m.trim().to_ascii_uppercase(), num_text(*t))).collect();
        format!("{}|{}|{}", self.level.to_ascii_uppercase(), layers.join("+"), self.channel)
    }
}

/// A horizontal face of a wall built above a ceiling: its plan polygon, box and height.
struct WallFace {
    poly: Vec<Vec2>,
    lo: Vec2,
    hi: Vec2,
    z: f64,
}

/// The walls' horizontal faces by level (their tops: a wall's top over a door's head covers its
/// opening too).
fn wall_faces(d: &Drawing) -> BTreeMap<String, Vec<WallFace>> {
    let mut out: BTreeMap<String, Vec<WallFace>> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(400_000) {
        let EntityKind::Mesh(own) = &e.kind else { continue };
        let Some(level) = super::super::bspec::made_level(e) else { continue };
        // Its body without the cuts of things set through it (Q6989).
        let filled = super::walls::recut::layout_mesh(e);
        let faces = super::geo::flat_faces(filled.as_ref().unwrap_or(own));
        let Some(bottom) = faces.iter().map(|f| f.1).reduce(f64::min) else { continue };
        let v = out.entry(level.to_ascii_uppercase()).or_default();
        for (poly, z) in faces.into_iter().filter(|f| f.1 > bottom + 1e-6).take(256) {
            let b = cadaddy_geom::Bounds2::from_points(poly.iter().copied());
            if !b.is_empty() {
                v.push(WallFace { poly, lo: b.min, hi: b.max, z });
            }
        }
    }
    out
}

/// Whether a wall stands at `p` rising past `z` (sheet units).
fn wall_past(faces: Option<&Vec<WallFace>>, p: Vec2, z: f64) -> bool {
    faces
        .into_iter()
        .flatten()
        .any(|f| f.z > z && p.x >= f.lo.x && p.x <= f.hi.x && p.y >= f.lo.y && p.y <= f.hi.y && cadaddy_geom::point_in_polygon(&f.poly, p))
}

fn seg_nearest(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-12 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    a + ab * t
}

/// The nearest point of `polys`' outlines to `p`.
fn nearest_on(polys: &[Vec<Vec2>], p: Vec2) -> Option<Vec2> {
    let mut best: Option<(f64, Vec2)> = None;
    for poly in polys {
        let n = poly.len();
        for i in 0..n {
            let (Some(a), Some(b)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
            let q = seg_nearest(p, *a, *b);
            let dd = q.dist(p);
            if best.is_none_or(|(bd, _)| dd < bd) {
                best = Some((dd, q));
            }
        }
    }
    best.map(|b| b.1)
}

fn inside_any(polys: &[Vec<Vec2>], p: Vec2) -> bool {
    polys.iter().any(|poly| cadaddy_geom::point_in_polygon(poly, p))
}

/// The edges of a set of faces that are their outline: an edge two faces share (a seam of a
/// triangulated ceiling) is inside it.
fn outline_edges(polys: &[Vec<Vec2>]) -> Vec<(Vec2, Vec2)> {
    let key = |p: Vec2| ((p.x * 64.0).round() as i64, (p.y * 64.0).round() as i64);
    let mut edges: BTreeMap<((i64, i64), (i64, i64)), (usize, Vec2, Vec2)> = BTreeMap::new();
    for poly in polys.iter().take(20_000) {
        let n = poly.len();
        for i in 0..n {
            let (Some(a), Some(c)) = (poly.get(i).copied(), poly.get((i + 1) % n).copied()) else { continue };
            let (ka, kc) = (key(a), key(c));
            if ka == kc {
                continue;
            }
            let e = edges.entry(if ka <= kc { (ka, kc) } else { (kc, ka) }).or_insert((0, a, c));
            e.0 += 1;
        }
    }
    edges.into_values().filter(|e| e.0 == 1).map(|e| (e.1, e.2)).collect()
}

/// Points along a ceiling's outline (a foot or so apart, never its corners).
fn samples(polys: &[Vec<Vec2>], upf: f64) -> Vec<Vec2> {
    let mut out = Vec::new();
    for (a, b) in outline_edges(polys) {
        let k = ((a.dist(b) / upf).ceil() as usize).clamp(1, 200);
        for j in 0..k {
            if out.len() >= MAX_SAMPLES {
                return out;
            }
            out.push(a + (b - a) * ((j as f64 + 0.5) / k as f64));
        }
    }
    out
}

/// Whether ceiling `a` meets ceiling `b` as one plane: they overlap, or some point of one's
/// outline is within `gap` of the other's with no wall rising past them anywhere between.
fn meet(a: &BoardCeiling, b: &BoardCeiling, gap: f64, faces: Option<&Vec<WallFace>>, past: f64, upf: f64) -> bool {
    let z = a.z.max(b.z) + past;
    for (x, y) in [(a, b), (b, a)] {
        for p in samples(&x.polys, upf) {
            let Some(q) = nearest_on(&y.polys, p) else { continue };
            let dd = q.dist(p);
            // A wall anywhere across the gap between them parts them.
            if dd <= gap && !(1..16).any(|t| wall_past(faces, p + (q - p) * (t as f64 / 16.0), z)) {
                return true;
            }
            if inside_any(&y.polys, p) {
                return true;
            }
        }
    }
    false
}

/// Whether ceiling `inner` lies inside ceiling `outer` (drawn twice: once on its own, once as
/// part of the bigger area).
fn within(inner: &BoardCeiling, outer: &BoardCeiling) -> bool {
    if inner.area > outer.area * 1.001 {
        return false;
    }
    inner.polys.iter().all(|poly| {
        let c = poly.iter().fold(Vec2::ZERO, |s, p| s + *p) * (1.0 / poly.len().max(1) as f64);
        poly.iter().all(|p| inside_any(&outer.polys, *p + (c - *p) * 1e-3))
    })
}

/// The planes: groups of the ceilings (indices) boarded as one, and which ceilings another of
/// their plane holds (drawn twice: boarded with it).
fn planes(cs: &[BoardCeiling], d: &Drawing, gap: f64, upf: f64) -> (Vec<Vec<usize>>, Vec<bool>) {
    let faces = wall_faces(d);
    let tol = SAME_Z_IN / 12.0 * upf;
    let past = WALL_PAST_IN / 12.0 * upf;
    let keys: Vec<String> = cs.iter().map(BoardCeiling::key).collect();
    let boxes: Vec<cadaddy_geom::Bounds2> = cs.iter().map(|c| cadaddy_geom::Bounds2::from_points(c.polys.iter().flatten().copied())).collect();
    // Biggest first: a ceiling inside another is the other's.
    let mut order: Vec<usize> = (0..cs.len()).collect();
    order.sort_by(|a, b| cs.get(*b).map_or(0.0, |c| c.area).total_cmp(&cs.get(*a).map_or(0.0, |c| c.area)));
    let mut parent: Vec<usize> = (0..cs.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        let mut n = 0;
        while let Some(&p) = parent.get(i) {
            if p == i || n > 100_000 {
                break;
            }
            i = p;
            n += 1;
        }
        i
    }
    let mut dropped = vec![false; cs.len()];
    for (oi, &i) in order.iter().enumerate() {
        let (Some(a), Some(ba)) = (cs.get(i), boxes.get(i)) else { continue };
        if dropped.get(i).copied().unwrap_or(true) {
            continue;
        }
        for &j in order.iter().skip(oi + 1) {
            let (Some(b), Some(bb)) = (cs.get(j), boxes.get(j)) else { continue };
            if keys.get(i) != keys.get(j) || (a.z - b.z).abs() > tol || dropped.get(j).copied().unwrap_or(true) {
                continue;
            }
            if !ba.expand(gap).intersects(bb) {
                continue;
            }
            let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
            if within(b, a) {
                if let Some(x) = dropped.get_mut(j) {
                    *x = true;
                }
                if let Some(p) = parent.get_mut(rj) {
                    *p = ri;
                }
                continue;
            }
            if ri != rj
                && meet(a, b, gap, faces.get(&a.level.to_ascii_uppercase()), past, upf)
                && let Some(p) = parent.get_mut(rj)
            {
                *p = ri;
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..cs.len() {
        let r = root(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    (groups.into_values().collect(), dropped)
}

/// A piece of board left from a cut sheet (its width and length, sheet units) and the sheet.
#[derive(Clone, Copy, Debug)]
struct Offcut {
    sheet: usize,
    w: f64,
    l: f64,
}

/// One part of a sheet hung on the plane: the sheet it is cut from, its polygons as kept (in the
/// layout's frame), what it covers (sheet units²) and the ceiling it is most over.
struct Part {
    sheet: usize,
    polys: Vec<Vec<Vec2>>,
    area: f64,
    owner: usize,
}

/// The offcut pool of one board on one level, and the sheets bought for it so far.
#[derive(Clone, Default)]
struct Stock {
    offcuts: Vec<Offcut>,
    sheets: usize,
}

/// Sizes of a layout (sheet units): the sheet's width and length, the smallest offcut kept (its
/// length, its width), the gap a row runs on over.
#[derive(Clone, Copy)]
struct Sizes {
    w: f64,
    l: f64,
    min_l: f64,
    min_w: f64,
    gap: f64,
}

impl Stock {
    /// A part `w` x `l` from a new sheet (`fresh`) or the offcut that fits it best: the sheet.
    fn take(&mut self, w: f64, l: f64, sz: Sizes, fresh: bool) -> usize {
        let eps = 1e-6 * sz.l.max(1.0);
        let best = if fresh {
            None
        } else {
            self.offcuts
                .iter()
                .enumerate()
                .filter(|(_, o)| o.w >= w - eps && o.l >= l - eps)
                .min_by(|a, b| (a.1.w * a.1.l).total_cmp(&(b.1.w * b.1.l)))
                .map(|(i, _)| i)
        };
        let o = match best {
            Some(i) => self.offcuts.swap_remove(i),
            None => {
                self.sheets += 1;
                Offcut { sheet: self.sheets - 1, w: sz.w, l: sz.l }
            }
        };
        self.cut(o, w, l, sz);
        o.sheet
    }

    /// What is left of `o` after a part `w` x `l` is cut from it: back in the pool if big enough.
    fn cut(&mut self, o: Offcut, w: f64, l: f64, sz: Sizes) {
        if self.offcuts.len() >= 4_096 {
            return;
        }
        if o.l - l >= sz.min_l {
            self.offcuts.push(Offcut { sheet: o.sheet, w: o.w, l: o.l - l });
        }
        if o.w - w >= sz.min_w && l >= sz.min_l {
            self.offcuts.push(Offcut { sheet: o.sheet, w: o.w - w, l });
        }
    }

    /// The longest offcut at least `w` wide (to start a row with: its joint falls elsewhere).
    fn carry(&mut self, w: f64, sz: Sizes) -> Option<Offcut> {
        let eps = 1e-6 * sz.l.max(1.0);
        let i = self.offcuts.iter().enumerate().filter(|(_, o)| o.w >= w - eps && o.l >= sz.min_l).max_by(|a, b| a.1.l.total_cmp(&b.1.l))?.0;
        Some(self.offcuts.swap_remove(i))
    }
}

/// Where a line across the frame at `t` is inside the polygons: the spans along it.
fn spans_at(polys: &[(usize, Vec<Vec2>)], t: f64, out: &mut Vec<(f64, f64)>) {
    for (_, poly) in polys {
        let n = poly.len();
        let mut xs: Vec<f64> = Vec::new();
        for i in 0..n {
            let (Some(p), Some(q)) = (poly.get(i), poly.get((i + 1) % n)) else { continue };
            if (p.y <= t) != (q.y <= t) {
                let x = p.x + (t - p.y) / (q.y - p.y) * (q.x - p.x);
                if x.is_finite() {
                    xs.push(x);
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for c in xs.chunks(2) {
            if let [a, b] = c {
                out.push((*a, *b));
            }
        }
    }
}

/// One board layer laid over a plane (its polygons in the layout's frame, each with the ceiling
/// it belongs to): rows `sz.w` wide across it, each run along from its start, the first part of
/// a row an offcut where one is left, then whole sheets, the last cut to length. The parts.
fn lay(polys: &[(usize, Vec<Vec2>)], sz: Sizes, stock: &mut Stock) -> Vec<Part> {
    let mut out = Vec::new();
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flat_map(|p| p.1.iter().copied()));
    if b.is_empty() || !(sz.w > 0.0 && sz.l > 0.0) || (b.height() / sz.w) > 20_000.0 || (b.width() / sz.l) > 20_000.0 {
        return out;
    }
    let eps = 1e-6 * sz.l.max(1.0);
    let mut t0 = b.min.y;
    while t0 < b.max.y - eps && out.len() < MAX_PARTS && stock.sheets < MAX_SHEETS {
        let t1 = (t0 + sz.w).min(b.max.y);
        let rw = t1 - t0;
        // The row's runs: where the plane is across it (sampled through its width), joined over
        // gaps a partition under the ceiling leaves.
        let mut sp: Vec<(f64, f64)> = Vec::new();
        for f in [0.02, 0.25, 0.5, 0.75, 0.98] {
            spans_at(polys, t0 + rw * f, &mut sp);
        }
        sp.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut runs: Vec<(f64, f64)> = Vec::new();
        for (a, c) in sp {
            match runs.last_mut() {
                Some(last) if a <= last.1 + sz.gap => last.1 = last.1.max(c),
                _ => runs.push((a, c)),
            }
        }
        for (a, c) in runs {
            let mut s = a;
            let mut first = true;
            while s < c - eps && out.len() < MAX_PARTS && stock.sheets < MAX_SHEETS {
                let left = c - s;
                // The part's sheet: the row's start takes the longest offcut left (staggering the
                // joints), a whole length takes a new sheet, the rest the best-fitting offcut.
                let (sheet, len, o) = match first.then(|| stock.carry(rw, sz)).flatten() {
                    Some(o) => (o.sheet, o.l.min(left), Some(o)),
                    None if left >= sz.l - eps => (usize::MAX, sz.l, None),
                    None => (usize::MAX, left, None),
                };
                first = false;
                let (lo, hi) = (Vec2::new(s, t0), Vec2::new(s + len, t1));
                let kept: Vec<(usize, Vec<Vec2>, f64)> = polys
                    .iter()
                    .map(|(i, p)| {
                        let k = super::floors::clip_box(p, lo, hi);
                        let ar = cadaddy_geom::shoelace(&k).abs();
                        (*i, k, ar)
                    })
                    .filter(|k| k.1.len() >= 3 && k.2 > 1e-9)
                    .collect();
                let area = kept.iter().map(|k| k.2).sum::<f64>().min(len * rw);
                if area <= 1e-4 * sz.w * sz.w {
                    // Nothing of the plane under it (a notch, a gap): nothing cut; an offcut taken
                    // goes back.
                    if let Some(o) = o {
                        stock.offcuts.push(o);
                    }
                    s += len;
                    continue;
                }
                let sheet = match o {
                    Some(o) => {
                        stock.cut(o, rw, len, sz);
                        sheet
                    }
                    None => stock.take(rw, len, sz, len >= sz.l - eps),
                };
                let owner = kept.iter().max_by(|x, y| x.2.total_cmp(&y.2)).map_or(0, |k| k.0);
                out.push(Part { sheet, polys: kept.into_iter().map(|k| k.1).collect(), area, owner });
                s += len;
            }
        }
        t0 = t1;
    }
    out
}

/// The way the board runs over a plane (a unit vector in plan) and why: across the framing the
/// model has over it (along it on channel), else the way that buys the fewest sheets.
fn run_of(batch: &Batch, cs: &[&BoardCeiling], polys: &[(usize, Vec<Vec2>)], sz: Sizes, stock: &Stock, upf: f64) -> (Vec2, String) {
    let Some(first) = cs.first() else { return (Vec2::X, String::new()) };
    let b = cadaddy_geom::Bounds2::from_points(polys.iter().flat_map(|p| p.1.iter().copied()));
    let z = first.z;
    let channel = first.channel;
    // The framing over it: the joists or trusses whose underside is within a storey above it.
    let (mut c2, mut s2) = (0.0, 0.0);
    for p in batch.pieces.iter().filter(|p| matches!(p.kind, "joist" | "truss")).take(400_000) {
        for bl in p.blocks.iter().take(64) {
            let m = (bl.a + bl.b) * 0.5;
            if bl.z0 < z - upf || bl.z0 > z + 6.0 * upf || !b.contains(m) {
                continue;
            }
            let v = bl.b - bl.a;
            let (l, ang) = (v.len(), v.y.atan2(v.x));
            if l.is_finite() && l > 0.0 {
                c2 += l * (2.0 * ang).cos();
                s2 += l * (2.0 * ang).sin();
            }
        }
    }
    if c2.hypot(s2) > upf {
        let f = Vec2::from_angle(s2.atan2(c2) / 2.0);
        return if channel {
            (f, "trade practice (GA-216): on channel run across the framing over it, the board runs along the framing".into())
        } else {
            (f.perp(), "trade practice (GA-216): the board runs across the framing over it".into())
        };
    }
    // No framing in the model over it: the plane's longest outline edge (not a seam between
    // the faces of a triangulated ceiling: an edge two faces share) or across it, whichever buys
    // fewer sheets (a tie: the long way along its longer side).
    let faces: Vec<Vec<Vec2>> = polys.iter().map(|p| p.1.clone()).collect();
    let axis = outline_edges(&faces)
        .into_iter()
        .max_by(|x, y| x.0.dist(x.1).total_cmp(&y.0.dist(y.1)))
        .map(|e| (e.1 - e.0).normalized())
        .filter(|u| u.len() > 0.5)
        .unwrap_or(Vec2::X);
    let mut best: Option<(usize, f64, Vec2)> = None;
    for u in [axis, axis.perp()] {
        let f = frame(polys, u);
        let mut st = stock.clone();
        let before = st.sheets;
        lay(&f, sz, &mut st);
        let n = st.sheets - before;
        let fb = cadaddy_geom::Bounds2::from_points(f.iter().flat_map(|p| p.1.iter().copied()));
        let along = fb.width() - fb.height();
        if best.is_none_or(|(bn, ba, _)| n < bn || (n == bn && along > ba + 1e-9)) {
            best = Some((n, along, u));
        }
    }
    let u = best.map_or(axis, |b| b.2);
    (u, "no framing over it in the model: the board runs the way that takes the fewest sheets".into())
}

/// The polygons in the frame whose x runs along `u`.
fn frame(polys: &[(usize, Vec<Vec2>)], u: Vec2) -> Vec<(usize, Vec<Vec2>)> {
    let v = u.perp();
    polys.iter().map(|(i, p)| (*i, p.iter().map(|q| Vec2::new(q.dot(u), q.dot(v))).collect())).collect()
}

/// A sheet bought: its parts on the ceilings (plan polygons, their heights) and where it is.
struct Bought {
    material: String,
    ty: String,
    th: f64,
    src: Source,
    level: String,
    room: String,
    host: Handle,
    layer: usize,
    parts: Vec<(Vec<Vec2>, f64)>,
    /// How many pieces it is cut into.
    cuts: usize,
    area: f64,
    basis: String,
    extra: Vec<(&'static str, String, Source)>,
}

/// Board every gypsum ceiling: the planes' sheets, and each ceiling's tape, compound and screws
/// (a ceiling drawn inside another of its plane is boarded with it). How many sheets.
pub(super) fn board(d: &Drawing, cs: &[BoardCeiling], r: &Rules, batch: &mut Batch, upf: f64, k: f64) -> usize {
    let lengths = r.nums("drywall.sheet_lengths_ft");
    let sl = lengths.iter().copied().fold(8.0f64, f64::max);
    let sw = r.num("drywall.sheet_width_ft", 4.0).clamp(1.0, 12.0);
    let gap = r.num("drywall.ceiling_join_gap_in", 12.0).clamp(0.0, 48.0) / 12.0 * upf;
    let sz = Sizes {
        w: sw * upf,
        l: sl * upf,
        min_l: r.num("drywall.offcut_min_ft", 2.0).clamp(0.25, 48.0) * upf,
        min_w: r.num("drywall.offcut_min_width_ft", 1.0).clamp(0.25, 12.0) * upf,
        gap,
    };
    let (groups, dropped) = planes(cs, d, gap, upf);
    // Each board layer's stock on its level: the offcuts of one room are hung in the next.
    let mut stocks: BTreeMap<String, Stock> = BTreeMap::new();
    let mut bought: BTreeMap<(String, usize), Bought> = BTreeMap::new();
    for g in &groups {
        let members: Vec<&BoardCeiling> = g.iter().filter(|i| !dropped.get(**i).copied().unwrap_or(true)).filter_map(|i| cs.get(*i)).collect();
        let Some(first) = members.first() else { continue };
        let polys: Vec<(usize, Vec<Vec2>)> = g
            .iter()
            .filter(|i| !dropped.get(**i).copied().unwrap_or(true))
            .filter_map(|i| Some((*i, cs.get(*i)?.polys.clone())))
            .flat_map(|(i, ps)| ps.into_iter().map(move |p| (i, p)))
            .collect();
        let z = members.iter().map(|c| c.z).fold(f64::INFINITY, f64::min);
        for (li, (material, th, src)) in first.layers.iter().enumerate() {
            // One stock per layer: a sheet is hung in one layer (its offcuts in the same layer's
            // next rows and rooms).
            let key = format!("{}|{}|{}|{}", first.level.to_ascii_uppercase(), li + 1, material.trim().to_ascii_uppercase(), num_text(*th));
            let stock = stocks.entry(key.clone()).or_default();
            let (u, why) = run_of(batch, &members, &polys, sz, stock, upf);
            let v = u.perp();
            let parts = lay(&frame(&polys, u), sz, stock);
            let zl = z - th / 12.0 * upf * (li as f64 + 1.0);
            let ty = super::walls::board_type(r, material);
            for p in parts {
                let owner = cs.get(p.owner).unwrap_or(*first);
                let e = bought.entry((key.clone(), p.sheet)).or_insert_with(|| Bought {
                    material: material.clone(),
                    ty: ty.clone(),
                    th: *th,
                    src: src.clone(),
                    level: owner.level.clone(),
                    room: owner.room.clone(),
                    host: owner.host,
                    layer: li + 1,
                    parts: Vec::new(),
                    cuts: 0,
                    area: 0.0,
                    basis: why.clone(),
                    extra: owner.extra.clone(),
                });
                e.area += p.area;
                e.cuts += 1;
                for poly in p.polys.into_iter().take(64) {
                    if e.parts.len() < 512 {
                        let plan: Vec<Vec2> = poly.iter().map(|q| u * q.x + v * q.y).collect();
                        // Under the framing over this part where its ceiling follows it (Q6776).
                        let zp = match &owner.top {
                            Some(top) => {
                                let b = cadaddy_geom::Bounds2::from_points(plan.iter().copied());
                                top(b.min, b.max) - th / 12.0 * upf * (li as f64 + 1.0)
                            }
                            None => zl,
                        };
                        e.parts.push((plan, zp));
                    }
                }
            }
        }
    }
    let n = bought.len();
    for b in bought.into_values() {
        let full = sw * sl * upf * upf;
        let mut p = Piece::new("drywall", "sheet", format!("{}, {}x{}", b.material, num_text(sw), num_text(sl)), &b.level, b.src.clone());
        p.host = Some(b.host);
        p.room = b.room;
        p.ty = b.ty;
        p.size = inches_text(b.th);
        p.area_sf = b.area / (upf * upf);
        p = p
            .with("sheet_ft", format!("{}x{}", num_text(sw), num_text(sl)), r.source("drywall.sheet_lengths_ft"))
            .computed("cut", if b.cuts > 1 || b.area < full * 0.999 { "true" } else { "false" })
            .computed("face", "ceiling")
            .computed("layer", b.layer.to_string())
            .computed("run", b.basis);
        if b.cuts > 1 {
            p = p.computed("parts", b.cuts.to_string());
        }
        for (key, v, src) in b.extra {
            p = p.with(key, v, src);
        }
        let mut m = super::super::wallgen::empty_mesh();
        for (poly, z) in &b.parts {
            let pl = plate(poly, *z, b.th / 12.0 * upf);
            let base = u32::try_from(m.vertices.len()).unwrap_or(0);
            m.vertices.extend(pl.vertices);
            m.faces.extend(pl.faces.into_iter().map(|f| cadaddy_doc::MeshFace { v: f.v.iter().map(|i| i + base).collect(), hidden: f.hidden }));
        }
        p.custom = Some(m);
        batch.push(p);
    }
    // Each ceiling's tape, compound and screws (the joints its layout makes: 4' and the sheet
    // length apart); one drawn inside another of its plane has the other's.
    for (c, _) in cs.iter().zip(dropped.iter()).filter(|(_, x)| !**x) {
        let area = c.area;
        let mut tp = Piece::new("drywall", "tape", r.text("drywall.tape_item"), &c.level, r.source("drywall.tape_item"));
        tp.host = Some(c.host);
        tp.room = c.room.clone();
        tp.length_ft = area / sw + area / sl + c.per;
        tp = tp.computed("at", "the ceiling sheets' joints and its edges");
        tp.blocks.push(marker(c.c0, 1.0 * k, c.z - 3.0 * k, 1.0 * k));
        batch.push(tp);
        let mut mud = Piece::new("drywall", "compound", r.text("drywall.compound_item"), &c.level, r.source("drywall.compound_lb_per_sf"));
        mud.host = Some(c.host);
        mud.room = c.room.clone();
        mud.weight_lb = area * r.num("drywall.compound_lb_per_sf", 0.14);
        mud.extra.push(("finished_sf", num_text(area), Source::computed()));
        mud.blocks.push(marker(c.c0 + Vec2::new(3.0 * k, 0.0), 1.0 * k, c.z - 3.0 * k, 1.0 * k));
        batch.push(mud);
        let mut sc = Piece::new("drywall", "screws", r.text("drywall.screw_item"), &c.level, r.source("drywall.screws_per_sf"));
        sc.host = Some(c.host);
        sc.room = c.room.clone();
        sc.qty = (area * c.layers.len() as f64 * r.num("drywall.screws_per_sf", 1.0)).round().max(1.0);
        sc.blocks.push(marker(c.c0 - Vec2::new(3.0 * k, 0.0), 1.0 * k, c.z - 3.0 * k, 1.0 * k));
        batch.push(sc);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sz() -> Sizes {
        Sizes { w: 48.0, l: 144.0, min_l: 24.0, min_w: 12.0, gap: 12.0 }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    #[test]
    fn a_row_end_offcut_starts_the_next_row() {
        // 25' x 12' run the long way: three rows of 12' + 12' + 1', the 11' left starting the
        // next row: 7 sheets, not 9.
        let mut st = Stock::default();
        let parts = lay(&[(0, rect(0.0, 0.0, 300.0, 144.0))], sz(), &mut st);
        assert_eq!(st.sheets, 7);
        let area: f64 = parts.iter().map(|p| p.area).sum();
        assert!((area - 300.0 * 144.0).abs() < 1e-6);
        // The rows' joints don't line up: the second row starts with the first row's offcut.
        let starts: Vec<f64> = parts.iter().map(|p| p.polys.iter().flatten().map(|q| q.x).fold(f64::INFINITY, f64::min)).collect();
        assert!(starts.contains(&0.0) && starts.iter().any(|s| (s - 132.0).abs() < 1e-6), "{starts:?}");
    }

    #[test]
    fn a_partition_gap_is_run_over_and_a_notch_is_not_boarded() {
        let mut st = Stock::default();
        // Two rooms 5" apart: one run per row.
        let parts = lay(&[(0, rect(0.0, 0.0, 60.0, 48.0)), (1, rect(65.0, 0.0, 300.0, 48.0))], sz(), &mut st);
        assert!(parts.iter().any(|p| p.polys.len() == 2), "a sheet over both rooms");
        let area: f64 = parts.iter().map(|p| p.area).sum();
        assert!((area - (60.0 + 235.0) * 48.0).abs() < 1e-6);
        // An L: nothing laid in the notch.
        let mut st = Stock::default();
        let l = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(300.0, 0.0),
            Vec2::new(300.0, 48.0),
            Vec2::new(48.0, 48.0),
            Vec2::new(48.0, 144.0),
            Vec2::new(0.0, 144.0),
        ];
        let parts = lay(&[(0, l)], sz(), &mut st);
        let area: f64 = parts.iter().map(|p| p.area).sum();
        assert!((area - (300.0 * 48.0 + 48.0 * 96.0)).abs() < 1e-6, "{area}");
        assert!(st.sheets <= 4, "{}", st.sheets);
    }

    #[test]
    fn a_triangulated_ceiling_runs_along_its_sides() {
        // A 25' x 12' ceiling as two triangles: its seam is no edge of it; 7 sheets the long way.
        let (a, b, c, d) = (Vec2::new(0.0, 0.0), Vec2::new(300.0, 0.0), Vec2::new(300.0, 144.0), Vec2::new(0.0, 144.0));
        let cs = BoardCeiling {
            host: Handle(1),
            level: "1".into(),
            room: String::new(),
            z: 108.0,
            polys: vec![vec![a, b, c], vec![a, c, d]],
            area: 300.0,
            per: 74.0,
            c0: Vec2::ZERO,
            layers: Vec::new(),
            channel: false,
            top: None,
            extra: Vec::new(),
        };
        let polys: Vec<(usize, Vec<Vec2>)> = cs.polys.iter().map(|p| (0, p.clone())).collect();
        let (u, why) = run_of(&Batch::default(), &[&cs], &polys, sz(), &Stock::default(), 12.0);
        assert!(u.y.abs() < 1e-9 || u.x.abs() < 1e-9, "{u:?}");
        assert!(why.contains("fewest"), "{why}");
        let mut st = Stock::default();
        let parts = lay(&frame(&polys, u), sz(), &mut st);
        assert_eq!(st.sheets, 7);
        assert!((parts.iter().map(|p| p.area).sum::<f64>() - 300.0 * 144.0).abs() < 1e-6);
    }

    fn ceiling(x0: f64, x1: f64) -> BoardCeiling<'static> {
        let (a, b, c, d) = (Vec2::new(x0, 7.25), Vec2::new(x1, 7.25), Vec2::new(x1, 151.25), Vec2::new(x0, 151.25));
        BoardCeiling {
            host: Handle(1),
            level: "1".into(),
            room: String::new(),
            z: 108.0,
            polys: vec![vec![a, b, c], vec![a, c, d]],
            area: (x1 - x0) * 144.0 / 144.0,
            per: 0.0,
            c0: Vec2::ZERO,
            layers: Vec::new(),
            channel: false,
            top: None,
            extra: Vec::new(),
        }
    }

    #[test]
    fn a_wall_past_the_ceiling_parts_two_ceilings_one_under_it_does_not() {
        for (top, joined) in [(118.8, false), (108.0, true)] {
            let mut d = Drawing::default();
            let mut m = super::super::super::wallgen::empty_mesh();
            super::super::super::wallgen::add_box(&mut m, Vec2::new(67.25, 0.0), Vec2::new(67.25, 158.5), 4.875, 0.0, top);
            let mut xdata = vec![RawTag { code: 1001, value: super::super::super::wallgen::APP.into() }];
            xdata.extend(["wall", "1", "100"].iter().map(|v| RawTag { code: 1000, value: (*v).into() }));
            let _ = d.add(&Space::Model, Common { xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m));
            let cs = [ceiling(7.25, 64.8125), ceiling(69.6875, 307.25)];
            let (groups, dropped) = planes(&cs, &d, 12.0, 12.0);
            assert!(dropped.iter().all(|x| !x));
            assert_eq!(groups.len() == 1, joined, "wall top {top}: {groups:?}");
        }
    }

    #[test]
    fn the_board_runs_across_the_joists_over_it_and_along_them_on_channel() {
        // Joists 16" apart running north-south (along y) over a 25' x 12' ceiling at 108.
        let mut batch = Batch::default();
        let mut j = Piece::new("framing", "joist", "joist", "1", Source::computed());
        for i in 0..19 {
            let x = 16.0 * f64::from(i);
            j.blocks.push(Block::new(Vec2::new(x, 0.0), Vec2::new(x, 144.0), 1.5, 109.0, 120.0));
        }
        batch.push(j);
        let mut cs = ceiling(0.0, 300.0);
        cs.polys = vec![vec![Vec2::new(0.0, 0.0), Vec2::new(300.0, 0.0), Vec2::new(300.0, 144.0), Vec2::new(0.0, 144.0)]];
        cs.z = 108.0;
        let polys: Vec<(usize, Vec<Vec2>)> = cs.polys.iter().map(|p| (0, p.clone())).collect();
        let (u, why) = run_of(&batch, &[&cs], &polys, sz(), &Stock::default(), 12.0);
        assert!(u.y.abs() < 1e-9 && u.x.abs() > 0.99, "across the joists: {u:?}");
        assert!(why.contains("across the framing"), "{why}");
        cs.channel = true;
        let (u, why) = run_of(&batch, &[&cs], &polys, sz(), &Stock::default(), 12.0);
        assert!(u.x.abs() < 1e-9 && u.y.abs() > 0.99, "along the joists on channel: {u:?}");
        assert!(why.contains("channel"), "{why}");
    }
}
