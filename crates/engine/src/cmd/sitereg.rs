//! A trade's site plan laid on the site by what it shares with the civil sheets (Q6785).
//!
//! A trade's plan of the site prints a building outline, but that outline is often a background
//! left from an earlier footprint (shorter at one end, a wing narrower). Laid by it, every pole,
//! sign, transformer and buried run on the sheet moves with its error. The site itself is defined
//! by the civil sheets: their utility mains, property lines and corners, curbs and paving edges.
//! A site sheet draws the same site (its background is the civil base), so it is laid by those
//! shared features:
//!
//! - [`site_ref`]: a civil sheet laid on the building (by its own outline or linework), its long
//!   lines on the model: the site's lines.
//! - [`by_site`]: the trade sheet's long lines (its own building outline left out) matched to the
//!   site's lines running along them: searched around where its outline puts it, then fitted by
//!   least squares (its scale and turn free within limits once the matched lines spread wide).
//!   It counts only when two or more lines in two directions agree, within the residual, and no
//!   other place matches nearly as well. The building outline then only confirms it: corners off
//!   the building's walls by more than a few inches are an outline the sheet carries from an
//!   older footprint, which is said (asked) and not used to place anything.
//!
//! Every limit is in `sitereg.json` (rules data, with its source).

use std::collections::HashMap;

use cadaddy_walk3d::BuildingSpec;
use cadaddy_walk3d::levels::SheetRegistration;
use serde::Deserialize;

use super::sitework::{self, Fit, SiteRead};

const RULES: &str = include_str!("sitereg.json");

/// Grid cells one line set fills, at most (hostile input).
const MAX_CELLS: usize = 2_000_000;
/// Lines grouped into features, at most.
const MAX_FEATURE_LINES: usize = 2_000;
/// The method a sheet laid by its site's features carries.
pub(crate) const METHOD: &str = "site features";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub min_line_ft: f64,
    pub sample_ft: f64,
    pub max_samples: usize,
    pub max_ref_segs: usize,
    pub max_ref_sheets: usize,
    pub outline_skip_ft: f64,
    pub search_ft: f64,
    pub step_ft: f64,
    pub starts: usize,
    pub icp_tol_ft: Vec<f64>,
    pub icp_rounds: usize,
    pub match_ft: f64,
    pub parallel_cos: f64,
    pub min_features: usize,
    pub feature_min_ft: f64,
    pub cross_min: f64,
    pub margin: f64,
    pub other_ft: f64,
    pub residual_max_in: f64,
    pub similarity_extent_ft: f64,
    pub scale_change_max: f64,
    pub turn_max_deg: f64,
    pub max_move_ft: f64,
    pub agree_in: f64,
    pub source: String,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// A civil sheet's long lines on the model (model units), laid by its own fit.
#[derive(Clone, Debug, Default)]
pub(crate) struct SiteRef {
    pub sheet: String,
    pub segs: Vec<([f64; 2], [f64; 2])>,
}

/// How a trade's site sheet was laid by its site's features: kept on its fit, said on what it
/// places and asked when its outline is stale.
#[derive(Clone, Debug, Default)]
pub(crate) struct SiteCheck {
    /// The civil sheets whose lines it matched.
    pub refs: Vec<String>,
    /// The lines (features) matched, each along at least the rule's length, and their length.
    pub features: usize,
    pub matched_ft: f64,
    /// The matched lines' root-mean-square distance from the civil sheets' (inches).
    pub residual_in: f64,
    /// Where its building outline alone put it (the design's placement), and how.
    pub outline_reg: Option<SheetRegistration>,
    pub outline_method: String,
    /// Its building outline off the building's walls (inches; the worst side's), laid by the
    /// site; none when it draws no outline.
    pub outline_off_in: Option<f64>,
    /// The outline disagrees with the building while the site agrees: an older footprint.
    pub stale: bool,
}

impl SiteCheck {
    /// How far the outline alone would have put a point of the sheet from where the site puts it
    /// (model units).
    pub(crate) fn shift(&self, reg: &SheetRegistration, p: [f64; 2]) -> Option<f64> {
        self.outline_reg.as_ref().map(|o| sitework::dist(o.to_project(p), reg.to_project(p)))
    }
}

fn upf_of(sp: &BuildingSpec) -> f64 {
    if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 }
}

fn len(a: [f64; 2], b: [f64; 2]) -> f64 {
    sitework::dist(a, b)
}

/// A piece lying along the outline (both ends and its middle within `tol` of its edges).
fn on_outline(poly: &[[f64; 2]], a: [f64; 2], b: [f64; 2], tol: f64) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let near = |p: [f64; 2]| sitework::nearest_on(poly, p).is_some_and(|q| sitework::dist(p, q) <= tol);
    near(a) && near(b) && near([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
}

/// A civil sheet's long lines on the model, laid by its fit; none unless the fit laid it on the
/// building as built: by the building's walls on its linework, or by a building outline every
/// side of which lies on the walls (within `agree_in`; an outline of another size is an older
/// footprint, and a sheet laid by it shares its error). Its own building outline is left out:
/// the site's lines are what the sheets share.
pub(crate) fn site_ref(read: &SiteRead, fit: &Fit, sp: &BuildingSpec, slab: &str) -> Option<SiteRef> {
    let r = rules();
    let upf = upf_of(sp);
    let by_walls = match fit.method {
        "building linework" => true,
        "building outline" => outline_off(sp, slab, &fit.outline, upf).is_some_and(|v| v / upf * 12.0 <= r.agree_in),
        _ => false,
    };
    if !by_walls {
        return None;
    }
    let k = fit.reg.scale();
    if !(k.is_finite() && k > 0.0) {
        return None;
    }
    let min_len = r.min_line_ft.max(0.0) * upf / k;
    let skip = r.outline_skip_ft.max(0.0) * upf / k;
    let segs: Vec<([f64; 2], [f64; 2])> = read
        .segs
        .iter()
        .chain(&read.edges)
        .filter(|s| len(s.a, s.b) >= min_len && !on_outline(&fit.sheet_outline, s.a, s.b, skip))
        .take(r.max_ref_segs.max(1))
        .map(|s| (fit.to_model(s.a), fit.to_model(s.b)))
        .filter(|(a, b)| a.iter().chain(b.iter()).all(|v| v.is_finite()))
        .collect();
    (!segs.is_empty()).then(|| SiteRef { sheet: read.sheet.clone(), segs })
}

/// The site's lines in cells (model units), for "the line running along here".
struct Grid {
    size: f64,
    map: HashMap<(i64, i64), Vec<u32>>,
    /// Each line, its civil sheet by index.
    segs: Vec<([f64; 2], [f64; 2], usize)>,
}

fn key(p: [f64; 2], size: f64) -> (i64, i64) {
    ((p[0] / size).floor() as i64, (p[1] / size).floor() as i64)
}

/// The site's line nearest a point: its distance, its unit normal, the normal's offset (`n·q`
/// for a point `q` on it) and its sheet.
#[derive(Clone, Copy, Debug)]
struct Hit {
    d: f64,
    n: [f64; 2],
    c: f64,
    sheet: usize,
}

impl Grid {
    fn new(refs: &[SiteRef], size: f64, max: usize) -> Grid {
        let mut map: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        let mut segs = Vec::new();
        let mut cells = 0usize;
        'all: for (si, sr) in refs.iter().enumerate() {
            for (a, b) in &sr.segs {
                if segs.len() >= max || segs.len() >= u32::MAX as usize {
                    break 'all;
                }
                let i = segs.len() as u32;
                segs.push((*a, *b, si));
                let l = len(*a, *b);
                let n = ((l / size).ceil() as usize).clamp(1, 10_000);
                let mut last = None;
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let c = key([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])], size);
                    if last != Some(c) {
                        map.entry(c).or_default().push(i);
                        last = Some(c);
                        cells += 1;
                    }
                }
                if cells >= MAX_CELLS {
                    break 'all;
                }
            }
        }
        Grid { size, map, segs }
    }

    /// The nearest line within `tol` of `p` running along `dir` (within the cosine `cos_min`).
    fn nearest(&self, p: [f64; 2], dir: [f64; 2], tol: f64, cos_min: f64) -> Option<Hit> {
        let (kx, ky) = key(p, self.size);
        let reach = ((tol / self.size).ceil() as i64).clamp(1, 4);
        let mut best: Option<Hit> = None;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                let Some(list) = self.map.get(&(kx.saturating_add(dx), ky.saturating_add(dy))) else { continue };
                for i in list {
                    let Some((a, b, sheet)) = self.segs.get(*i as usize) else { continue };
                    let l = len(*a, *b);
                    if l <= 1e-9 {
                        continue;
                    }
                    let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
                    if (u[0] * dir[0] + u[1] * dir[1]).abs() < cos_min {
                        continue;
                    }
                    let d = sitework::seg_dist(p, *a, *b);
                    if d <= tol && best.is_none_or(|h| d < h.d) {
                        let n = [-u[1], u[0]];
                        best = Some(Hit { d, n, c: n[0] * a[0] + n[1] * a[1], sheet: *sheet });
                    }
                }
            }
        }
        best
    }
}

/// A point along one of the trade sheet's long lines (sheet units), its line's direction and
/// which line.
#[derive(Clone, Copy, Debug)]
struct Sample {
    x: [f64; 2],
    d: [f64; 2],
    line: usize,
}

fn dir_on(reg: &SheetRegistration, d: [f64; 2]) -> [f64; 2] {
    let v = [reg.a * d[0] - reg.b * d[1], reg.b * d[0] + reg.a * d[1]];
    let l = v[0].hypot(v[1]);
    if l > 1e-12 { [v[0] / l, v[1] / l] } else { [1.0, 0.0] }
}

/// Points every step along the trade sheet's long lines, its own building outline's pieces left
/// out. Returns the samples and the model length each stands for.
fn samples(read: &SiteRead, fit: &Fit, upf: f64) -> (Vec<Sample>, f64) {
    let r = rules();
    let k = fit.reg.scale();
    if !(k.is_finite() && k > 0.0) {
        return (Vec::new(), 0.0);
    }
    let min_len = r.min_line_ft.max(0.0) * upf / k;
    let skip = r.outline_skip_ft.max(0.0) * upf / k;
    let lines: Vec<([f64; 2], [f64; 2])> = read
        .segs
        .iter()
        .chain(&read.edges)
        .filter(|s| s.a.iter().chain(s.b.iter()).all(|v| v.is_finite()))
        .filter(|s| len(s.a, s.b) >= min_len && !on_outline(&fit.sheet_outline, s.a, s.b, skip))
        .take(400_000)
        .map(|s| (s.a, s.b))
        .collect();
    let total: f64 = lines.iter().map(|(a, b)| len(*a, *b)).sum();
    let max = r.max_samples.max(16);
    let step = (r.sample_ft.max(0.1) * upf / k).max(total / max as f64);
    if !(step.is_finite() && step > 0.0) {
        return (Vec::new(), 0.0);
    }
    let mut out = Vec::new();
    for (i, (a, b)) in lines.iter().enumerate() {
        let l = len(*a, *b);
        let n = ((l / step).floor() as usize).clamp(1, 10_000);
        let d = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        for j in 0..n {
            let t = (j as f64 + 0.5) / n as f64;
            out.push(Sample { x: [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])], d, line: i });
            if out.len() >= 2 * max {
                return (out, step * k);
            }
        }
    }
    (out, step * k)
}

/// One sample matched to a site line: the sample, the line's normal and offset, its sheet.
#[derive(Clone, Copy, Debug)]
struct Match {
    s: Sample,
    hit: Hit,
}

fn matches(grid: &Grid, samples: &[Sample], reg: &SheetRegistration, tol: f64, cos_min: f64) -> Vec<Match> {
    samples.iter().filter_map(|s| grid.nearest(reg.to_project(s.x), dir_on(reg, s.d), tol, cos_min).map(|hit| Match { s: *s, hit })).collect()
}

/// `A x = b` for a small square system by elimination with partial pivoting; none when it is
/// singular.
fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    let scale = (0..N).filter_map(|i| a.get(i).and_then(|r| r.get(i))).fold(0.0f64, |m, v| m.max(v.abs()));
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    for col in 0..N {
        let piv = (col..N).max_by(|x, y| {
            let vx = a.get(*x).and_then(|r| r.get(col)).map_or(0.0, |v| v.abs());
            let vy = a.get(*y).and_then(|r| r.get(col)).map_or(0.0, |v| v.abs());
            vx.total_cmp(&vy)
        })?;
        a.swap(col, piv);
        b.swap(col, piv);
        let p = *a.get(col)?.get(col)?;
        if p.abs() <= 1e-12 * scale || !p.is_finite() {
            return None;
        }
        for row in 0..N {
            if row == col {
                continue;
            }
            let f = a.get(row)?.get(col)? / p;
            if f == 0.0 {
                continue;
            }
            let pivot_row = *a.get(col)?;
            let bc = *b.get(col)?;
            let target = a.get_mut(row)?;
            for (t, v) in target.iter_mut().zip(pivot_row.iter()) {
                *t -= f * v;
            }
            *b.get_mut(row)? -= f * bc;
        }
    }
    let mut x = [0.0; N];
    for (i, xi) in x.iter_mut().enumerate() {
        *xi = b.get(i)? / a.get(i)?.get(i)?;
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// One row of a least-squares problem into its normal equations: `row·δ = −res`.
fn accumulate<const N: usize>(a: &mut [[f64; N]; N], b: &mut [f64; N], row: [f64; N], res: f64) {
    for (ai, (bi, ri)) in a.iter_mut().zip(b.iter_mut().zip(row.iter())) {
        for (aij, rj) in ai.iter_mut().zip(row.iter()) {
            *aij += ri * rj;
        }
        *bi -= ri * res;
    }
}

/// Each diagonal raised by `share` of the largest: a direction nothing fixes stays put.
fn ridge<const N: usize>(a: &mut [[f64; N]; N], share: f64) {
    let top = a.iter().enumerate().filter_map(|(i, r)| r.get(i)).fold(0.0f64, |m, v| m.max(v.abs()));
    for (i, r) in a.iter_mut().enumerate() {
        if let Some(v) = r.get_mut(i) {
            *v += share * top;
        }
    }
}

/// The least-squares move of `reg` putting the matched points on their lines: its place only.
fn fit_translation(m: &[Match], reg: &SheetRegistration) -> Option<SheetRegistration> {
    let (mut a, mut b) = ([[0.0; 2]; 2], [0.0; 2]);
    for x in m {
        let p = reg.to_project(x.s.x);
        let n = x.hit.n;
        accumulate(&mut a, &mut b, n, n[0] * p[0] + n[1] * p[1] - x.hit.c);
    }
    // A small ridge: a direction no line fixes stays where it was.
    ridge(&mut a, 1e-9);
    let d = solve(a, b)?;
    Some(SheetRegistration { tx: reg.tx + d[0], ty: reg.ty + d[1], ..reg.clone() })
}

/// The least-squares similarity putting the matched points on their lines: its scale, turn and
/// place.
fn fit_similarity(m: &[Match], reg: &SheetRegistration) -> Option<SheetRegistration> {
    let k = m.len().max(1) as f64;
    let c = m.iter().fold([0.0, 0.0], |acc, x| [acc[0] + x.s.x[0] / k, acc[1] + x.s.x[1] / k]);
    let (mut a, mut b) = ([[0.0; 4]; 4], [0.0; 4]);
    for x in m {
        let q = [x.s.x[0] - c[0], x.s.x[1] - c[1]];
        let p = reg.to_project(x.s.x);
        let n = x.hit.n;
        let res = n[0] * p[0] + n[1] * p[1] - x.hit.c;
        let row = [n[0] * q[0] + n[1] * q[1], n[1] * q[0] - n[0] * q[1], n[0], n[1]];
        accumulate(&mut a, &mut b, row, res);
    }
    ridge(&mut a, 1e-9);
    let d = solve(a, b)?;
    // Centred: p = R·(x − c) + t′, with t′ = R·c + t.
    let tc = [reg.a * c[0] - reg.b * c[1] + reg.tx + d[2], reg.b * c[0] + reg.a * c[1] + reg.ty + d[3]];
    let (na, nb) = (reg.a + d[0], reg.b + d[1]);
    let out = SheetRegistration { a: na, b: nb, tx: tc[0] - (na * c[0] - nb * c[1]), ty: tc[1] - (nb * c[0] + na * c[1]), ..reg.clone() };
    [out.a, out.b, out.tx, out.ty].iter().all(|v| v.is_finite()).then_some(out)
}

/// The smaller eigenvalue of the matched lines' normals' spread over the larger: near 0 when
/// they all run one way (nothing fixes the sheet along them), up to 1 when evenly two ways.
fn cross(m: &[Match]) -> f64 {
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for x in m {
        xx += x.hit.n[0] * x.hit.n[0];
        xy += x.hit.n[0] * x.hit.n[1];
        yy += x.hit.n[1] * x.hit.n[1];
    }
    let tr = xx + yy;
    let det = xx * yy - xy * xy;
    let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
    let (hi, lo) = (tr / 2.0 + disc, tr / 2.0 - disc);
    if hi > 0.0 { (lo / hi).max(0.0) } else { 0.0 }
}

/// The matched lines grouped into features (collinear pieces one line), each with its matched
/// length (model units): the features at least `min` long.
fn features(m: &[Match], reg: &SheetRegistration, per: f64, tol: f64, cos_min: f64, min: f64) -> Vec<f64> {
    // Each line's matched samples: its direction and offset on the model.
    let mut lines: Vec<(usize, [f64; 2], [f64; 2], usize)> = Vec::new(); // line, dir, a point, count
    for x in m {
        if let Some(l) = lines.iter_mut().find(|l| l.0 == x.s.line) {
            l.3 += 1;
        } else if lines.len() < MAX_FEATURE_LINES {
            lines.push((x.s.line, dir_on(reg, x.s.d), reg.to_project(x.s.x), 1));
        }
    }
    let n = lines.len();
    let mut group: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in (i + 1)..n {
            let (Some(a), Some(b)) = (lines.get(i), lines.get(j)) else { continue };
            let parallel = (a.1[0] * b.1[0] + a.1[1] * b.1[1]).abs() >= cos_min;
            let nrm = [-a.1[1], a.1[0]];
            let off = (nrm[0] * (b.2[0] - a.2[0]) + nrm[1] * (b.2[1] - a.2[1])).abs();
            if parallel && off <= tol {
                let (gi, gj) = (group.get(i).copied().unwrap_or(i), group.get(j).copied().unwrap_or(j));
                if gi != gj {
                    for g in group.iter_mut() {
                        if *g == gj {
                            *g = gi;
                        }
                    }
                }
            }
        }
    }
    let mut lengths: HashMap<usize, f64> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        *lengths.entry(group.get(i).copied().unwrap_or(i)).or_default() += l.3 as f64 * per;
    }
    let mut out: Vec<f64> = lengths.into_values().filter(|v| *v >= min).collect();
    out.sort_by(|a, b| b.total_cmp(a));
    out
}

/// How far a building outline (model) is off the building's outside walls: the boundary of its
/// shells' boxes taken together (wall boxes or floor strips alike), else its footprint's sides,
/// sampled every 3 in. Along each of the outline's sides (every 2 ft), the middle of its points'
/// distances to that boundary (a door's gap is no offset); the worst side's. A side shorter than
/// 2 ft is left out; none without a side or a building.
pub(crate) fn outline_off(sp: &BuildingSpec, slab: &str, outline: &[[f64; 2]], upf: f64) -> Option<f64> {
    let n = outline.len();
    if n < 3 {
        return None;
    }
    let fp = super::ugplan::slab_box(sp, slab)?;
    let perimeter = 2.0 * ((fp[2] - fp[0]).abs() + (fp[3] - fp[1]).abs());
    let walls: Vec<[f64; 2]> =
        super::civilsvc::wall_samples(sp, slab, fp, (0.25 * upf).max(perimeter / 4_000.0), 0.1 * upf).into_iter().map(|(p, _)| p).collect();
    if walls.is_empty() {
        return None;
    }
    let cell = 4.0 * upf;
    let mut grid: HashMap<(i64, i64), Vec<[f64; 2]>> = HashMap::new();
    for p in &walls {
        grid.entry(key(*p, cell)).or_default().push(*p);
    }
    // The nearest boundary point: the cells round `p`, ring by ring, until one holds a point
    // (and the next ring can hold no nearer one).
    let to_walls = |p: [f64; 2]| -> f64 {
        let (kx, ky) = key(p, cell);
        let mut best = f64::INFINITY;
        for ring in 0i64..64 {
            for dx in -ring..=ring {
                for dy in -ring..=ring {
                    if dx.abs() != ring && dy.abs() != ring {
                        continue;
                    }
                    if let Some(list) = grid.get(&(kx.saturating_add(dx), ky.saturating_add(dy))) {
                        for q in list {
                            best = best.min(sitework::dist(*q, p));
                        }
                    }
                }
            }
            if best <= ring as f64 * cell {
                break;
            }
        }
        best
    };
    let mut worst: Option<f64> = None;
    for i in 0..n.min(10_000) {
        let (Some(a), Some(b)) = (outline.get(i), outline.get((i + 1) % n)) else { continue };
        let l = len(*a, *b);
        if !(l.is_finite() && l >= 2.0 * upf) {
            continue;
        }
        let k = ((l / (2.0 * upf)).ceil() as usize).clamp(4, 200);
        let mut d: Vec<f64> = (0..=k)
            .map(|j| {
                let t = j as f64 / k as f64;
                to_walls([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])])
            })
            .filter(|v| v.is_finite())
            .collect();
        d.sort_by(f64::total_cmp);
        if let Some(mid) = d.get(d.len() / 2) {
            worst = Some(worst.map_or(*mid, |w: f64| w.max(*mid)));
        }
    }
    worst
}

/// The trade site sheet laid by the features it shares with the civil sheets (`refs`), its
/// building outline's fit (`fit`) the place the search starts from and the check it confirms.
/// An error says why the site's features don't place it (the outline's fit then stands).
pub(crate) fn by_site(read: &SiteRead, fit: &Fit, refs: &[SiteRef], sp: &BuildingSpec, slab: &str) -> Result<Fit, String> {
    let r = rules();
    let upf = upf_of(sp);
    if fit.method == "none" {
        return Err("not laid at all".into());
    }
    let refs: Vec<SiteRef> = refs.iter().filter(|x| !x.sheet.eq_ignore_ascii_case(&read.sheet)).take(r.max_ref_sheets.max(1)).cloned().collect();
    if refs.is_empty() {
        return Err("no civil sheet laid on the building to share its site with".into());
    }
    let (samples, per) = samples(read, fit, upf);
    if samples.len() < 8 {
        return Err("it draws no long site lines besides its building outline".into());
    }
    let coarse = if r.step_ft.is_finite() && r.step_ft > 0.0 { r.step_ft * upf } else { 2.0 * upf };
    let tols: Vec<f64> = r.icp_tol_ft.iter().filter(|v| v.is_finite() && **v > 0.0).map(|v| v * upf).collect();
    let cell = tols.iter().copied().fold(coarse, f64::max).max(1e-6);
    let grid = Grid::new(&refs, cell, r.max_ref_segs.max(1));
    let cos_min = r.parallel_cos.clamp(0.0, 1.0);
    let base = &fit.reg;
    let model: Vec<([f64; 2], [f64; 2])> = samples.iter().map(|s| (base.to_project(s.x), dir_on(base, s.d))).collect();
    let score = |t: [f64; 2]| model.iter().filter(|(p, d)| grid.nearest([p[0] + t[0], p[1] + t[1]], *d, coarse, cos_min).is_some()).count();
    // (1) Where its lines lie on the site's, around where its outline puts it: the places that
    // match best, each apart from the others.
    let n = ((r.search_ft.max(0.0) * upf / coarse).ceil() as i64).clamp(0, 40);
    let mut map: Vec<(usize, [f64; 2])> = Vec::new();
    for i in -n..=n {
        for j in -n..=n {
            let t = [i as f64 * coarse, j as f64 * coarse];
            map.push((score(t), t));
        }
    }
    map.sort_by(|a, b| b.0.cmp(&a.0).then(a.1[0].hypot(a.1[1]).total_cmp(&b.1[0].hypot(b.1[1]))));
    if map.first().is_none_or(|x| x.0 == 0) {
        return Err("none of its long lines lies on the civil sheets' lines".into());
    }
    let apart = r.other_ft.max(0.0) * upf;
    let mut starts: Vec<[f64; 2]> = Vec::new();
    for (v, t) in &map {
        if *v == 0 || starts.len() >= r.starts.clamp(1, 20) {
            break;
        }
        if starts.iter().all(|x| sitework::dist(*x, *t) > apart) {
            starts.push(*t);
        }
    }
    // (2) Each fitted: its lines on the site's by least squares, the tolerance narrowing, its
    // scale and turn free once the matched lines spread wide.
    let match_tol = r.match_ft.max(0.01) * upf;
    let icp = |t: [f64; 2]| -> Option<(SheetRegistration, usize)> {
        let mut reg = SheetRegistration { tx: base.tx + t[0], ty: base.ty + t[1], ..base.clone() };
        let (s0, turn0) = (base.scale(), base.b.atan2(base.a));
        for it in 0..r.icp_rounds.clamp(1, 50) {
            let tol = tols.get(it).or(tols.last()).copied().unwrap_or(match_tol).max(match_tol);
            let m = matches(&grid, &samples, &reg, tol, cos_min);
            if m.len() < 8 {
                return None;
            }
            let pts: Vec<[f64; 2]> = m.iter().map(|x| reg.to_project(x.s.x)).collect();
            let b = sitework::bbox_of(&pts);
            let wide = (b[2] - b[0]).hypot(b[3] - b[1]) >= r.similarity_extent_ft.max(0.0) * upf && cross(&m) >= r.cross_min;
            let sim = if wide {
                fit_similarity(&m, &reg).filter(|x| {
                    (x.scale() / s0 - 1.0).abs() <= r.scale_change_max.max(0.0)
                        && angle_diff(x.b.atan2(x.a), turn0).abs() <= r.turn_max_deg.max(0.0).to_radians()
                })
            } else {
                None
            };
            let next = sim.or_else(|| fit_translation(&m, &reg))?;
            let moved = m.iter().map(|x| sitework::dist(next.to_project(x.s.x), reg.to_project(x.s.x))).fold(0.0, f64::max);
            reg = next;
            if it + 1 >= tols.len() && moved < 0.001 * upf {
                break;
            }
        }
        let n = matches(&grid, &samples, &reg, match_tol, cos_min).len();
        Some((reg, n))
    };
    let mut fitted: Vec<(SheetRegistration, usize)> = starts.iter().filter_map(|t| icp(*t)).collect();
    fitted.sort_by_key(|x| std::cmp::Reverse(x.1));
    let Some((reg, top)) = fitted.first().cloned() else {
        return Err("too few of its lines lie on the civil sheets' to fit it".into());
    };
    // Another place its lines lie on the site's nearly as well: the site doesn't say where it is.
    let span = sitework::bbox_of(&samples.iter().map(|x| x.x).collect::<Vec<_>>());
    let corners = [[span[0], span[1]], [span[2], span[1]], [span[2], span[3]], [span[0], span[3]]];
    let other = fitted
        .iter()
        .filter(|(x, _)| corners.iter().map(|p| sitework::dist(x.to_project(*p), reg.to_project(*p))).fold(0.0, f64::max) > apart)
        .map(|x| x.1)
        .max()
        .unwrap_or(0);
    if (top as f64) < (1.0 + r.margin.max(0.0)) * other as f64 {
        return Err(format!(
            "its lines lie on the civil sheets' about as well at another place ({top} against {other} points, {} ft or more away): the site doesn't say where it is",
            r.other_ft
        ));
    }
    // (3) Checked: two or more lines in two directions, within the residual.
    let m = matches(&grid, &samples, &reg, match_tol, cos_min);
    let feats = features(&m, &reg, per, match_tol, cos_min, r.feature_min_ft.max(0.0) * upf);
    let spread = cross(&m);
    let rms = if m.is_empty() {
        f64::INFINITY
    } else {
        (m.iter()
            .map(|x| {
                let p = reg.to_project(x.s.x);
                (x.hit.n[0] * p[0] + x.hit.n[1] * p[1] - x.hit.c).powi(2)
            })
            .sum::<f64>()
            / m.len() as f64)
            .sqrt()
    };
    let rms_in = rms / upf * 12.0;
    if feats.len() < r.min_features.max(2) {
        return Err(format!("only {} of its lines lie on the civil sheets' ({} needed)", feats.len(), r.min_features.max(2)));
    }
    if spread < r.cross_min {
        return Err("the lines it shares with the civil sheets all run one way: they don't fix it along them".into());
    }
    if !rms_in.is_finite() || rms_in > r.residual_max_in {
        return Err(format!("its shared lines stay {rms_in:.1} in off the civil sheets' ({} in allowed)", r.residual_max_in));
    }
    // (4) Its outline only confirms it.
    let corners: Vec<[f64; 2]> = fit.sheet_outline.clone();
    let moved = corners
        .iter()
        .chain([[read.area[0], read.area[1]], [read.area[2], read.area[3]]].iter())
        .map(|p| sitework::dist(reg.to_project(*p), base.to_project(*p)))
        .fold(0.0, f64::max);
    if fit.fitted() && moved > r.max_move_ft.max(0.0) * upf {
        return Err(format!(
            "its shared lines would move it {:.1} ft from where its building outline (on the building's walls) puts it: more than {} ft, not taken",
            moved / upf,
            r.max_move_ft
        ));
    }
    let outline_off = outline_off(sp, slab, &corners.iter().map(|p| reg.to_project(*p)).collect::<Vec<_>>(), upf).map(|v| v / upf * 12.0);
    let stale = outline_off.is_some_and(|v| v > r.agree_in);
    let mut used: Vec<String> = Vec::new();
    for x in &m {
        if let Some(sr) = refs.get(x.hit.sheet)
            && !used.contains(&sr.sheet)
        {
            used.push(sr.sheet.clone());
        }
    }
    let matched_ft = m.len() as f64 * per / upf;
    let outline_says = match outline_off {
        None => "it draws no building outline".to_string(),
        Some(v) if stale => format!(
            "its building outline is {v:.0} in off the building's walls where the site puts it: an older footprint than the building's (asked), not used to place anything (by it alone, {})",
            fit.method
        ),
        Some(v) => format!("its building outline confirms it (its sides within {v:.0} in of the building's walls)"),
    };
    let why = format!(
        "laid on {slab} by the site it shares with {}: {} of its lines ({matched_ft:.0} ft) on theirs within {rms_in:.1} in, running two ways, turned {:.1} deg at {:.4} units a unit; {outline_says} ({})",
        used.join(", "),
        feats.len(),
        reg.b.atan2(reg.a).to_degrees(),
        reg.scale(),
        r.source.split(':').next().unwrap_or_default()
    );
    let check = SiteCheck {
        refs: used,
        features: feats.len(),
        matched_ft,
        residual_in: rms_in,
        outline_reg: Some(base.clone()),
        outline_method: fit.method.to_string(),
        outline_off_in: outline_off,
        stale,
    };
    let reg = SheetRegistration { method: METHOD.into(), matched: m.len(), residual: Some(rms), ..reg };
    let outline: Vec<[f64; 2]> = fit.sheet_outline.iter().map(|p| reg.to_project(*p)).collect();
    Ok(Fit { reg, method: METHOD, why, outline, sheet_outline: fit.sheet_outline.clone(), site: Some(Box::new(check)) })
}

fn angle_diff(a: f64, b: f64) -> f64 {
    let mut d = a - b;
    while d > std::f64::consts::PI {
        d -= std::f64::consts::TAU;
    }
    while d < -std::f64::consts::PI {
        d += std::f64::consts::TAU;
    }
    d
}

/// What a site sheet's placement says on each thing it places: how it was laid, its residual,
/// and where its building outline alone would have put the thing (`p`, sheet units) when the
/// site's features moved it.
pub(crate) fn note(fit: &Fit, p: Option<[f64; 2]>, upf: f64) -> String {
    let resid = |v: Option<f64>| v.map(|x| format!("{:.1} in", x / upf * 12.0)).unwrap_or_else(|| "not measured".into());
    match &fit.site {
        Some(c) => {
            let mut s = format!("{METHOD} shared with {}: residual {:.1} in", c.refs.join(", "), c.residual_in);
            if let Some(d) = p.and_then(|p| c.shift(&fit.reg, p)) {
                s.push_str(&format!("; its building outline ({}) would put it {:.0} in away", c.outline_method, d / upf * 12.0));
            }
            if c.stale {
                s.push_str("; the outline is stale (asked)");
            }
            s
        }
        None => format!("{}: residual {}", fit.method, resid(fit.reg.residual)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Common, Drawing, EntityKind, HAlign, Line, LwPolyline, Space, Text, VAlign};
    use cadaddy_geom::{PolyVertex, Vec2, Vec3};
    use std::collections::BTreeSet;

    fn add(d: &mut Drawing, layer: &str, kind: EntityKind) {
        let _ = d.add(&Space::Model, Common { layer: layer.into(), ..Common::default() }, kind);
    }
    fn text(d: &mut Drawing, s: &str, at: [f64; 2], h: f64) {
        let t = Text {
            insert: Vec3::new(at[0], at[1], 0.0),
            align_pt: None,
            height: h,
            value: s.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        };
        add(d, "TEXT", EntityKind::Text(t));
    }
    fn pline(d: &mut Drawing, layer: &str, pts: &[[f64; 2]], closed: bool) {
        let vertices = pts.iter().map(|p| PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
        add(d, layer, EntityKind::LwPolyline(LwPolyline { vertices, closed, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }
    fn line(d: &mut Drawing, layer: &str, a: [f64; 2], b: [f64; 2]) {
        add(d, layer, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
    }

    /// The building's walls: 100 x 60 ft, its south-west corner at (100, 100) in.
    pub(crate) fn spec() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        let level: cadaddy_walk3d::Level = serde_json::from_value(
            serde_json::json!({"name": "Level 1", "elevation_ft": 0.0, "height_ft": 12.0, "region": [0.0, 0.0, 2_000.0, 1_500.0]}),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        sp.levels.push(level);
        sp.shells.insert(
            "Level 1".into(),
            vec![[100.0, 100.0, 1_300.0, 106.0], [100.0, 814.0, 1_300.0, 820.0], [100.0, 100.0, 106.0, 820.0], [1_294.0, 100.0, 1_300.0, 820.0]],
        );
        sp.mep.fixture_schedule.push(cadaddy_walk3d::FixtureType {
            tag: "SL1".into(),
            description: "LED AREA LIGHT MOUNTED ON 25' POLE".into(),
            source: "E-501 LIGHT FIXTURE SCHEDULE".into(),
            ..cadaddy_walk3d::FixtureType::default()
        });
        sp
    }

    /// The pole the electrical site plan draws, site feet from the building's south-west corner:
    /// 20 ft off its far (north-east) corner.
    pub(crate) const POLE_FT: [f64; 2] = [120.0, 80.0];

    /// What the sheets share: the water main along the street and the curb in front of the
    /// building (east-west), and the property lines (both ways).
    pub(crate) struct Site {
        pub main: bool,
        pub property: bool,
    }

    /// The civil plan, at 1" = 20' on paper (3.6 points a foot), its building drawn as the
    /// building is: the property as one closed line, a sewer only it draws.
    pub(crate) fn civil(d: &mut Drawing, site: &Site) -> [f64; 4] {
        let (o, k) = ([200.0, 250.0], 3.6);
        let at = |p: [f64; 2]| [o[0] + p[0] * k, o[1] + p[1] * k];
        pline(d, "C-BLDG", &[at([0.0, 0.0]), at([100.0, 0.0]), at([100.0, 60.0]), at([0.0, 60.0])], true);
        if site.main {
            line(d, "C-WATR", at([-50.0, -30.0]), at([200.0, -30.0]));
            line(d, "C-CURB", at([0.0, -12.0]), at([100.0, -12.0]));
        }
        if site.property {
            pline(d, "C-PROP", &[at([-40.0, -50.0]), at([180.0, -50.0]), at([180.0, 140.0]), at([-40.0, 140.0])], true);
        }
        line(d, "C-SSWR", at([-20.0, 100.0]), at([150.0, 100.0]));
        text(d, "8\" WATER MAIN", at([20.0, -27.0]), 7.2);
        text(d, "PROPERTY LINE", at([20.0, 143.0]), 7.2);
        [0.0, 0.0, 1_000.0, 800.0]
    }

    /// The electrical site plan, at 1" = 30' (2.4 points a foot) elsewhere on the paper: the civil
    /// base under it (the property in pieces), its building outline `east_ft` long (an older
    /// footprint when short), the pole light.
    pub(crate) fn electrical(d: &mut Drawing, site: &Site, east_ft: f64) -> [f64; 4] {
        let (o, k) = ([2_200.0, 250.0], 2.4);
        let at = |p: [f64; 2]| [o[0] + p[0] * k, o[1] + p[1] * k];
        pline(d, "E-BLDG", &[at([0.0, 0.0]), at([east_ft, 0.0]), at([east_ft, 60.0]), at([0.0, 60.0])], true);
        if site.main {
            line(d, "X-CIVIL", at([-50.0, -30.0]), at([200.0, -30.0]));
            line(d, "X-CIVIL", at([0.0, -12.0]), at([100.0, -12.0]));
        }
        if site.property {
            for (a, b) in [
                ([-40.0, -50.0], [-40.0, 140.0]),
                ([-40.0, 140.0], [180.0, 140.0]),
                ([180.0, 140.0], [180.0, -50.0]),
                ([180.0, -50.0], [-40.0, -50.0]),
            ] {
                line(d, "X-CIVIL", at(a), at(b));
            }
        }
        let p = at(POLE_FT);
        pline(d, "E-LGHT", &[[p[0] - 3.0, p[1] - 3.0], [p[0] + 3.0, p[1] - 3.0], [p[0] + 3.0, p[1] + 3.0], [p[0] - 3.0, p[1] + 3.0]], true);
        text(d, "SL1", [p[0] + 6.0, p[1] - 2.0], 7.2);
        [2_000.0, 0.0, 3_000.0, 800.0]
    }

    fn laid(d: &Drawing, sheet: &str, area: [f64; 4], sp: &BuildingSpec) -> (SiteRead, Fit) {
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let read = sitework::read(sheet, d, area, &types, 12.0);
        let fit = sitework::register(&read, sp, "Level 1", false);
        (read, fit)
    }

    pub(crate) fn pole_model() -> [f64; 2] {
        [100.0 + POLE_FT[0] * 12.0, 100.0 + POLE_FT[1] * 12.0]
    }

    /// Q6785: the electrical site plan's building outline is 4 ft short at its east end (an older
    /// footprint), its site lines the civil plan's. By its outline the pole lands feet off; by the
    /// site it shares with the civil plan, on its spot, and the outline is said to be stale.
    #[test]
    fn a_site_plan_with_a_stale_outline_is_laid_by_the_site_it_shares_with_the_civil_plan() {
        let sp = spec();
        let site = Site { main: true, property: true };
        let mut d = Drawing::default();
        let c_area = civil(&mut d, &site);
        let e_area = electrical(&mut d, &site, 96.0);
        let (c_read, c_fit) = laid(&d, "C-101", c_area, &sp);
        assert_eq!(c_fit.method, "building outline", "{}", c_fit.why);
        let refs: Vec<SiteRef> = site_ref(&c_read, &c_fit, &sp, "Level 1").into_iter().collect();
        assert!(refs.first().is_some_and(|r| r.segs.len() >= 6), "{refs:?}");
        let (e_read, e_fit) = laid(&d, "E-001", e_area, &sp);
        // By its outline alone (the fault): laid, but the pole feet off its spot.
        assert_eq!(e_fit.method, "building outline", "{}", e_fit.why);
        let light = e_read.lights.first().map(|l| l.at).unwrap_or_default();
        let by_outline = sitework::dist(e_fit.to_model(light), pole_model());
        assert!(by_outline > 24.0, "the outline alone puts the pole {by_outline:.1} in off");
        // By the site it shares with the civil plan: within 2 in, the outline said stale.
        let fit = by_site(&e_read, &e_fit, &refs, &sp, "Level 1").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(fit.method, METHOD);
        assert!(fit.fitted());
        let off = sitework::dist(fit.to_model(light), pole_model());
        assert!(off <= 2.0, "the pole {off:.2} in off; {}", fit.why);
        let c = fit.site.as_deref().unwrap_or_else(|| panic!("no site check"));
        assert!(c.stale && c.outline_off_in.is_some_and(|v| v > 40.0), "{c:?}");
        assert!(c.features >= 3 && c.residual_in <= 2.0 && c.refs == ["C-101"], "{c:?}");
        assert!(fit.why.contains("older footprint") && fit.why.contains("C-101"), "{}", fit.why);
        // Each thing it places says so: the residual and where the outline alone put it.
        let said = note(&fit, Some(light), 12.0);
        assert!(said.contains("residual") && said.contains("would put it") && said.contains("stale"), "{said}");
        // read_laid lays it the same.
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let (_, again) = sitework::read_laid("E-001", &d, e_area, &types, &sp, "Level 1", None, &refs);
        assert_eq!(again.method, METHOD, "{}", again.why);
    }

    /// Q6785, the job: the electrical site plan laid by the civil plan's site, its pole on its
    /// spot carrying the residual, the stale outline asked once (a rerun asks the same item).
    #[test]
    fn the_job_lays_a_site_plan_by_its_site_and_asks_about_its_stale_outline() {
        use super::super::guided::{GuidedJob, JobGoal, SheetRegion, site_work_step};
        let mut s = crate::Session::new();
        let site = Site { main: true, property: true };
        let mut d = Drawing::default();
        let c_area = civil(&mut d, &site);
        let e_area = electrical(&mut d, &site, 96.0);
        if let Ok(doc) = s.doc_mut() {
            for e in d.model.iter() {
                let _ = doc.add(&Space::Model, e.common.clone(), e.kind.clone());
            }
            doc.building_spec = Some(spec().to_json()).into();
        }
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff);
        let region = |number: &str, discipline: &str, rect: [f64; 4]| SheetRegion {
            number: number.into(),
            level: sitework::SITE_LEVEL.into(),
            discipline: discipline.into(),
            kind: "plan".into(),
            rect,
            area: Some(rect),
            title_block: None,
            not_built: "site/civil".into(),
            levels: Vec::new(),
            view: None,
        };
        job.sheet_regions = vec![region("E-001", "E", e_area), region("C-101", "C", c_area)];
        for _ in 0..2 {
            let mut result = serde_json::json!({});
            site_work_step(&mut s, &mut job, &mut result).unwrap_or_else(|e| panic!("{e}"));
            let w = &result["site_work"];
            assert!(
                w["sheets"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str().is_some_and(|t| t.starts_with("E-001 (site features)")))),
                "{w:#}"
            );
            assert_eq!(w["stale_outlines"].as_array().map(Vec::len), Some(1), "{w:#}");
            let (sp, _) = super::super::bspec::current(&s, "test").unwrap_or_else(|e| panic!("{e}"));
            let pole = sp.mep.equipment.iter().find(|e| e.kind == "pole").unwrap_or_else(|| panic!("no pole: {:?}", sp.mep.equipment));
            let at = [(pole.min[0] + pole.max[0]) / 2.0, (pole.min[1] + pole.max[1]) / 2.0];
            let off = sitework::dist(at, pole_model());
            assert!(off <= 2.0, "the pole {off:.2} in off");
            assert!(pole.properties.get("REGISTRATION").is_some_and(|v| v.contains("residual") && v.contains("C-101")), "{:?}", pole.properties);
            let asked: Vec<_> = sp.rfis.iter().filter(|r| r.topic == "site: building outline").collect();
            assert_eq!(asked.len(), 1, "{:?}", sp.rfis);
            assert!(asked.iter().all(|r| r.sides.len() == 3 && r.issue.contains("older footprint")), "{asked:?}");
        }
        assert!(job.findings.iter().any(|f| f.description.contains("older building outline")), "{:#?}", job.findings);
    }

    /// The outline drawn as the building is: the site still lays it, the outline confirming it.
    #[test]
    fn a_site_plan_whose_outline_agrees_is_confirmed_by_it() {
        let sp = spec();
        let site = Site { main: true, property: true };
        let mut d = Drawing::default();
        let c_area = civil(&mut d, &site);
        let e_area = electrical(&mut d, &site, 100.0);
        let (c_read, c_fit) = laid(&d, "C-101", c_area, &sp);
        let refs: Vec<SiteRef> = site_ref(&c_read, &c_fit, &sp, "Level 1").into_iter().collect();
        let (e_read, e_fit) = laid(&d, "E-001", e_area, &sp);
        let fit = by_site(&e_read, &e_fit, &refs, &sp, "Level 1").unwrap_or_else(|e| panic!("{e}"));
        let c = fit.site.as_deref().unwrap_or_else(|| panic!("no site check"));
        assert!(!c.stale && c.outline_off_in.is_some_and(|v| v <= 1.0), "{c:?}");
        assert!(fit.why.contains("confirms"), "{}", fit.why);
        let light = e_read.lights.first().map(|l| l.at).unwrap_or_default();
        assert!(sitework::dist(fit.to_model(light), pole_model()) <= 2.0);
    }

    /// Lines shared one way only (the main and the curb, both east-west) fix nothing along them:
    /// no check. The outline's fit stands and says why.
    #[test]
    fn site_lines_running_one_way_do_not_lay_the_sheet() {
        let sp = spec();
        let site = Site { main: true, property: false };
        let mut d = Drawing::default();
        let c_area = civil(&mut d, &site);
        let e_area = electrical(&mut d, &site, 96.0);
        let (c_read, c_fit) = laid(&d, "C-101", c_area, &sp);
        let refs: Vec<SiteRef> = site_ref(&c_read, &c_fit, &sp, "Level 1").into_iter().collect();
        let (e_read, e_fit) = laid(&d, "E-001", e_area, &sp);
        let err = by_site(&e_read, &e_fit, &refs, &sp, "Level 1").err().unwrap_or_default();
        assert!(err.contains("one way") || err.contains("another place") || err.contains("only"), "{err}");
        let types: BTreeSet<String> = ["SL1".to_string()].into_iter().collect();
        let (_, fit) = sitework::read_laid("E-001", &d, e_area, &types, &sp, "Level 1", None, &refs);
        assert_eq!(fit.method, "building outline");
        assert!(fit.why.contains("not laid by the civil sheets' site lines"), "{}", fit.why);
        // No civil sheet: nothing said, nothing changed.
        let (_, plain) = sitework::read_laid("E-001", &d, e_area, &types, &sp, "Level 1", None, &[]);
        assert!(plain.site.is_none() && !plain.why.contains("civil"), "{}", plain.why);
    }

    /// A sheet laid by an outline of an older footprint (10 ft short: at paper size its scale is
    /// solved to the footprint's size, so a side still lands feet off) shares that error: it
    /// defines no site for another sheet to be laid by. Laid by an outline on every wall, it does.
    #[test]
    fn a_sheet_laid_by_a_stale_outline_defines_no_site() {
        let sp = spec();
        let site = Site { main: true, property: true };
        for (east, defines) in [(90.0, false), (100.0, true)] {
            let mut d = Drawing::default();
            let area = electrical(&mut d, &site, east);
            let (read, fit) = laid(&d, "C-102", area, &sp);
            assert_eq!(fit.method, "building outline", "{}", fit.why);
            assert_eq!(site_ref(&read, &fit, &sp, "Level 1").is_some(), defines, "{east} ft");
        }
    }

    /// Hostile lines (not finite, huge) neither panic nor place anything.
    #[test]
    fn hostile_site_lines_do_not_panic() {
        let sp = spec();
        let site = Site { main: true, property: true };
        let mut d = Drawing::default();
        let e_area = electrical(&mut d, &site, 96.0);
        let (e_read, e_fit) = laid(&d, "E-001", e_area, &sp);
        let refs = vec![SiteRef {
            sheet: "C-9".into(),
            segs: vec![([f64::NAN, 0.0], [1.0, f64::INFINITY]), ([0.0, 0.0], [1e300, 1e300]), ([-1e300, 5.0], [1e300, 5.0])],
        }];
        assert!(by_site(&e_read, &e_fit, &refs, &sp, "Level 1").is_err());
        let mut bad = e_read.clone();
        bad.segs.push(sitework::Seg { a: [f64::NAN, 0.0], b: [0.0, f64::NAN], layer: 0 });
        bad.segs.push(sitework::Seg { a: [-1e300, 0.0], b: [1e300, 0.0], layer: 0 });
        let _ = by_site(&bad, &e_fit, &refs, &sp, "Level 1");
        assert_eq!(solve([[0.0, 0.0], [0.0, 0.0]], [1.0, 1.0]), None);
    }
}
