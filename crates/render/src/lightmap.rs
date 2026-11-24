//! Baked indirect light (LIGHTBAKE): every triangle of the scene's objects gets a square cell of
//! texels in one atlas; each texel holds the light that reaches its point of the surface from all
//! around it — sky through openings and light bounced off other surfaces — path traced with the
//! RENDER tracer and filtered within its cell. The Realistic style then lights surfaces with it
//! in place of its uniform sky ambient, so rooms are dark in their corners and bright by their
//! windows, at full frame rate.
//!
//! Each side of a triangle has its own cell (a wall's room side and its outside see different
//! light). A cell is `n × n` texels with a one-texel border (copies of its edge texels, so
//! filtering at the cell's edge doesn't bleed in its neighbour). Texel `(i, j)` stands for the
//! barycentric point `((i + ½)/n, (j + ½)/n)` (pulled onto the triangle where that is past its
//! long edge). Each object keeps its cells in triangle order, and a hash of what it is (its
//! geometry, layer, colour and material) so a rebake redoes only what changed.
//!
//! Stored as an RGBM PNG (colour × alpha × [`RANGE`]) and an index beside the drawing (written
//! and read by the engine's LIGHTBAKE).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use cadaddy_doc::{Drawing, Entity, Handle};
use cadaddy_geom::{Vec2, Vec3};

use crate::light::Lighting;
use crate::shade::{Scene, ShadeView};
use crate::trace::{Render, Rng, TraceOptions};

/// RGBM range: a texel's light up to this.
pub const RANGE: f32 = 8.0;
/// Most texels an atlas holds (4096 × 4096).
pub const MAX_TEXELS: usize = 4096 * 4096;
/// Texels across a triangle's cell, at most and at least.
pub const MAX_CELL: u32 = 32;
pub const MIN_CELL: u32 = 2;
/// The atlas's width.
const ATLAS_W: u32 = 2048;

/// Where a triangle's texels are: the top-left texel of its cell (inside the border) and its
/// size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
    pub n: u32,
}

/// One object's cells, triangle by triangle, and what it was when baked.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectCells {
    pub hash: u64,
    pub cells: Vec<Cell>,
}

/// A baked atlas.
#[derive(Clone, Debug, PartialEq)]
pub struct Lightmap {
    pub width: u32,
    pub height: u32,
    /// Linear light per texel (as radiance: irradiance / π), row by row.
    pub texels: Vec<[f32; 3]>,
    pub objects: BTreeMap<Handle, ObjectCells>,
    /// What lit it (the sun, the sky, the lights): a change rebakes everything.
    pub lighting: u64,
}

/// How to bake.
#[derive(Clone, Copy, Debug)]
pub struct BakeOptions {
    /// Paths per texel.
    pub samples: u32,
    pub bounces: u32,
    /// Texel size in drawing units.
    pub texel: f64,
    pub seed: u64,
}

/// What a bake did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BakeReport {
    pub objects: usize,
    pub baked: usize,
    pub kept: usize,
    pub texels: usize,
    pub seconds: f64,
}

/// The scene's surfaces don't fit one atlas even with every cell at its smallest: nothing was
/// baked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow {
    /// Triangles to bake (each takes two cells: its front and its back).
    pub triangles: usize,
    /// Most triangles one atlas holds at the smallest cells.
    pub most: usize,
}

impl std::fmt::Display for Overflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} triangles of surfaces don't fit one lightmap, which holds at most {} at the smallest cells", self.triangles, self.most)
    }
}

/// Most triangles an atlas of `texels` holds with every cell at its smallest (two cells each).
pub fn most_triangles(texels: usize) -> usize {
    let s = (MIN_CELL + 2) as usize;
    (ATLAS_W as usize / s) * (texels / ATLAS_W as usize / s) / 2
}

/// FNV-1a.
fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

/// What an object is, for the bake: its geometry, layer, colour and material.
pub fn object_hash(d: &Drawing, e: &Entity) -> u64 {
    let mut h = fnv(format!("{:?}", e.kind).as_bytes(), FNV0);
    h = fnv(e.common.layer.as_bytes(), h);
    h = fnv(format!("{:?}", e.common.color).as_bytes(), h);
    let mat = d.material_of(e, None).map(|m| format!("{:?}", m)).unwrap_or_default();
    fnv(mat.as_bytes(), h)
}

/// What lights a drawing's space, for the bake: everything the bake's paths read of `lit` — the
/// sun (and its size, which softens what it casts), the sky, the lights, and the environment map
/// (IBL) that every ray leaving the scene sees in place of the sky ([`crate::light::env_or_sky`]).
pub fn lighting_hash(lit: &Lighting) -> u64 {
    let mut h = fnv(format!("{:?}", lit.sun).as_bytes(), FNV0);
    h = fnv(format!("{:?}", lit.sky).as_bytes(), h);
    h = fnv(format!("{:?}", lit.lights).as_bytes(), h);
    h = fnv(&lit.sun_size.to_le_bytes(), h);
    match &lit.env_map {
        Some(env) => env_hash(env, fnv(b"env", h)),
        None => h,
    }
}

/// An environment map's content (not where it was read from): its size, up to 65,536 of its
/// values spread over it, and the sum of all of them.
fn env_hash(env: &crate::hdr::HdrImage, h: u64) -> u64 {
    let mut h = fnv(&env.width.to_le_bytes(), h);
    h = fnv(&env.height.to_le_bytes(), h);
    for v in env.data.iter().step_by((env.data.len() / 65_536).max(1)) {
        h = fnv(&v.to_bits().to_le_bytes(), h);
    }
    let sum: f64 = env.data.iter().map(|v| f64::from(*v)).sum();
    fnv(&sum.to_bits().to_le_bytes(), h)
}

/// The cells each object's triangles have in the scene (ordinal within the object → scene
/// triangle index).
fn object_tris(scene: &Scene) -> BTreeMap<Handle, Vec<usize>> {
    let mut m: BTreeMap<Handle, Vec<usize>> = BTreeMap::new();
    for (i, h) in scene.owners.iter().enumerate().take(scene.tris.len()) {
        m.entry(*h).or_default().push(i);
    }
    m
}

/// A triangle's cell size for a texel size.
fn cell_size(p: &[Vec3; 3], texel: f64) -> u32 {
    let longest = [(p[0] - p[1]).len(), (p[1] - p[2]).len(), (p[2] - p[0]).len()].into_iter().fold(0.0, f64::max);
    let n = (longest / texel.max(1e-12)).ceil();
    if n.is_finite() { (n as u32).clamp(MIN_CELL, MAX_CELL) } else { MIN_CELL }
}

/// The barycentric point texel `(i, j)` of an `n` cell stands for.
fn texel_point(i: u32, j: u32, n: u32) -> (f64, f64) {
    let nf = f64::from(n);
    let (mut u, mut v) = ((f64::from(i) + 0.5) / nf, (f64::from(j) + 0.5) / nf);
    let s = u + v;
    // On or past the long edge: half a texel inside it, as the texels along the other two edges
    // are. On the edge itself a floor's point lies in the wall standing on it, and half its paths
    // would leave through the wall and see the sky.
    let most = 1.0 - 0.5 / nf;
    if s > most {
        u *= most / s;
        v *= most / s;
    }
    (u, v)
}

/// Shelf-pack cells of the given sizes (border included) into at most `most` texels; `None` when
/// they don't fit.
fn pack(sizes: &[u32], most: usize) -> Option<(Vec<Cell>, u32, u32)> {
    let mut cells = Vec::with_capacity(sizes.len());
    let (mut x, mut y, mut shelf) = (0u32, 0u32, 0u32);
    for &n in sizes {
        let s = n + 2;
        if x + s > ATLAS_W {
            x = 0;
            y = y.checked_add(shelf)?;
            shelf = 0;
        }
        cells.push(Cell { x: x + 1, y: y + 1, n });
        x += s;
        shelf = shelf.max(s);
    }
    let h = y.checked_add(shelf)?.max(1);
    ((ATLAS_W as usize) * (h as usize) <= most).then_some((cells, ATLAS_W, h))
}

/// Bake `scene`'s objects (all, or with `previous`, only those changed or near a change), lit by
/// `lit`. `hashes`: each object's [`object_hash`] now. [`Overflow`] when the cells can't fit one
/// atlas ([`MAX_TEXELS`]) even at their smallest: then nothing is baked.
pub fn bake(
    scene: &Scene,
    lit: &Lighting,
    hashes: &HashMap<Handle, u64>,
    previous: Option<&Lightmap>,
    o: &BakeOptions,
) -> Result<(Lightmap, BakeReport), Overflow> {
    bake_within(scene, lit, hashes, previous, o, MAX_TEXELS)
}

/// [`bake`] into an atlas of at most `most` texels.
fn bake_within(
    scene: &Scene,
    lit: &Lighting,
    hashes: &HashMap<Handle, u64>,
    previous: Option<&Lightmap>,
    o: &BakeOptions,
    most: usize,
) -> Result<(Lightmap, BakeReport), Overflow> {
    #[cfg(not(target_arch = "wasm32"))]
    let started = web_time::Instant::now();
    let tris = object_tris(scene);
    let light_hash = lighting_hash(lit);
    let prev = previous.filter(|p| p.lighting == light_hash);
    // What must be baked again: new or changed objects, and those whose bounds come within a
    // room's reach (3 m) of a changed one (their light changes with it).
    let bounds = |idx: &[usize]| {
        let mut lo = Vec3::new(f64::MAX, f64::MAX, f64::MAX);
        let mut hi = Vec3::new(f64::MIN, f64::MIN, f64::MIN);
        for p in idx.iter().filter_map(|i| scene.tris.get(*i)).flat_map(|t| t.p) {
            lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        (lo, hi)
    };
    let fits = |h: &Handle, idx: &Vec<usize>| {
        prev.and_then(|p| p.objects.get(h)).is_some_and(|c| Some(&c.hash) == hashes.get(h) && c.cells.len() == idx.len() * 2)
    };
    let changed: Vec<(Vec3, Vec3)> = tris.iter().filter(|(h, idx)| !fits(h, idx)).map(|(_, idx)| bounds(idx)).collect();
    // Removed objects change their room too.
    let removed: Vec<Handle> = prev.map(|p| p.objects.keys().filter(|h| !tris.contains_key(h)).copied().collect()).unwrap_or_default();
    let reach = 3.0 / lit.unit_m.max(1e-9);
    let near = |b: (Vec3, Vec3), c: &(Vec3, Vec3)| {
        b.0.x <= c.1.x + reach
            && b.1.x >= c.0.x - reach
            && b.0.y <= c.1.y + reach
            && b.1.y >= c.0.y - reach
            && b.0.z <= c.1.z + reach
            && b.1.z >= c.0.z - reach
    };
    let redo: HashSet<Handle> = tris
        .iter()
        .filter(|(h, idx)| {
            !fits(h, idx) || {
                let b = bounds(idx);
                changed.iter().any(|c| near(b, c))
            }
        })
        .map(|(h, _)| *h)
        .collect();
    let mut redo = if removed.is_empty() { redo } else { tris.keys().copied().collect() };

    // Cell sizes: kept objects keep theirs; the texel grows until everything fits. Once every cell
    // being baked is at its smallest, the kept objects are baked again too (their cells can then
    // shrink); if that doesn't fit either, nothing is baked.
    let mut texel = o.texel.max(1e-9);
    let (order, cells, w, h) = loop {
        let mut order: Vec<(Handle, usize)> = Vec::new();
        let mut sizes = Vec::new();
        for (hd, idx) in &tris {
            let old = prev.and_then(|p| p.objects.get(hd)).filter(|_| !redo.contains(hd));
            // Two cells a triangle: its front (as its corners turn) and its back.
            for slot in 0..idx.len() * 2 {
                let n = match old.and_then(|c| c.cells.get(slot)) {
                    Some(c) => c.n,
                    None => idx.get(slot / 2).and_then(|ti| scene.tris.get(*ti)).map_or(MIN_CELL, |t| cell_size(&t.p, texel)),
                };
                order.push((*hd, slot));
                sizes.push(n);
            }
        }
        if let Some((cells, w, h)) = pack(&sizes, most) {
            break (order, cells, w, h);
        }
        let shrinks = sizes.iter().zip(&order).any(|(n, (hd, _))| *n > MIN_CELL && redo.contains(hd));
        if shrinks && texel < 1e12 {
            texel *= 1.5;
        } else if redo.len() < tris.len() {
            redo = tris.keys().copied().collect();
        } else {
            return Err(Overflow { triangles: tris.values().map(Vec::len).sum(), most: most_triangles(most) });
        }
    };
    let mut lm =
        Lightmap { width: w, height: h, texels: vec![[0.0; 3]; (w as usize) * (h as usize)], objects: BTreeMap::new(), lighting: light_hash };
    for ((hd, _), c) in order.iter().zip(&cells) {
        lm.objects.entry(*hd).or_insert_with(|| ObjectCells { hash: hashes.get(hd).copied().unwrap_or(0), cells: Vec::new() }).cells.push(*c);
    }
    // The tracer, over the whole scene.
    let view = ShadeView::new(None, Vec2::ZERO, 1.0, 1, 1);
    let tracer = Render::new(scene.clone(), view, lit.clone(), TraceOptions { bounces: o.bounces.max(1), denoise: false, crop: None, seed: o.seed });
    let eps = tracer.epsilon().max(1e-9) * 10.0;
    let samples = o.samples.max(1);
    // Every texel to bake: (cell, triangle, i, j).
    let mut jobs: Vec<(Cell, usize, bool, u32, u32)> = Vec::new();
    let mut report = BakeReport { objects: tris.len(), ..BakeReport::default() };
    for ((hd, k), c) in order.iter().zip(&cells) {
        let Some(ti) = tris.get(hd).and_then(|v| v.get(*k / 2)).copied() else { continue };
        if redo.contains(hd) {
            for j in 0..c.n {
                for i in 0..c.n {
                    jobs.push((*c, ti, *k % 2 == 1, i, j));
                }
            }
        } else if let Some(old) = prev.and_then(|p| p.objects.get(hd)).and_then(|oc| oc.cells.get(*k))
            && let Some(p) = prev
        {
            // Kept: copy its texels across.
            for j in 0..c.n {
                for i in 0..c.n {
                    let src = p.texels.get(((old.y + j) * p.width + old.x + i) as usize).copied().unwrap_or([0.0; 3]);
                    if let Some(t) = lm.texels.get_mut(((c.y + j) * lm.width + c.x + i) as usize) {
                        *t = src;
                    }
                }
            }
        }
    }
    report.baked = redo.len();
    report.kept = tris.len().saturating_sub(redo.len());
    report.texels = jobs.len();
    let values = crate::trace::par_map(0..jobs.len(), |q| {
        let Some(&(c, ti, back, i, j)) = jobs.get(q) else { return [0.0; 3] };
        let Some(t) = scene.tris.get(ti) else { return [0.0; 3] };
        let (u, v) = texel_point(i, j, c.n);
        let p = t.p[0] + (t.p[1] - t.p[0]) * u + (t.p[2] - t.p[0]) * v;
        let ng = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).normalized();
        if !ng.is_finite() {
            return [0.0; 3];
        }
        let n = if back { ng * -1.0 } else { ng };
        let mut rng = Rng::new(o.seed ^ ((ti as u64) << 21) ^ (u64::from(back) << 20) ^ u64::from(j * c.n + i), 0x5eed);
        let mut sum = [0.0f32; 3];
        for _ in 0..samples {
            let d = crate::trace::cosine_dir(n, rng.f(), rng.f());
            let l = tracer.radiance(p + n * eps, d, &mut rng);
            for k in 0..3 {
                sum[k] += l[k];
            }
        }
        sum.map(|x| x / samples as f32)
    });
    for (&(c, _, _, i, j), v) in jobs.iter().zip(values) {
        if let Some(t) = lm.texels.get_mut(((c.y + j) * lm.width + c.x + i) as usize) {
            *t = v.map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 });
        }
    }
    // Filter the baked cells (3 × 3 within the cell, twice), then copy their edges into the borders.
    let redo_cells: Vec<Cell> = order.iter().zip(&cells).filter(|((hd, _), _)| redo.contains(hd)).map(|(_, c)| *c).collect();
    for c in redo_cells.iter().chain(redo_cells.iter()) {
        let get = |lm: &Lightmap, i: u32, j: u32| lm.texels.get(((c.y + j) * lm.width + c.x + i) as usize).copied().unwrap_or([0.0; 3]);
        let mut out = Vec::with_capacity((c.n * c.n) as usize);
        for j in 0..c.n {
            for i in 0..c.n {
                let mut s = [0.0f32; 3];
                let mut w = 0.0f32;
                for dj in -1i64..=1 {
                    for di in -1i64..=1 {
                        let (ii, jj) = (i64::from(i) + di, i64::from(j) + dj);
                        if ii < 0 || jj < 0 || ii >= i64::from(c.n) || jj >= i64::from(c.n) {
                            continue;
                        }
                        let k = if di == 0 && dj == 0 { 2.0 } else { 1.0 };
                        let t = get(&lm, ii as u32, jj as u32);
                        for q in 0..3 {
                            s[q] += t[q] * k;
                        }
                        w += k;
                    }
                }
                out.push(s.map(|x| x / w.max(1.0)));
            }
        }
        for j in 0..c.n {
            for i in 0..c.n {
                if let (Some(t), Some(v)) = (lm.texels.get_mut(((c.y + j) * lm.width + c.x + i) as usize), out.get((j * c.n + i) as usize)) {
                    *t = *v;
                }
            }
        }
    }
    for c in &cells {
        border(&mut lm, *c);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        report.seconds = started.elapsed().as_secs_f64();
    }
    Ok((lm, report))
}

/// Copy a cell's edge texels into its one-texel border.
fn border(lm: &mut Lightmap, c: Cell) {
    let w = lm.width;
    let at = |x: u32, y: u32| (y * w + x) as usize;
    let n = c.n;
    for k in 0..n {
        let pairs = [
            ((c.x + k, c.y), (c.x + k, c.y - 1)),
            ((c.x + k, c.y + n - 1), (c.x + k, c.y + n)),
            ((c.x, c.y + k), (c.x - 1, c.y + k)),
            ((c.x + n - 1, c.y + k), (c.x + n, c.y + k)),
        ];
        for ((sx, sy), (dx, dy)) in pairs {
            if let Some(v) = lm.texels.get(at(sx, sy)).copied()
                && let Some(t) = lm.texels.get_mut(at(dx, dy))
            {
                *t = v;
            }
        }
    }
    for ((sx, sy), (dx, dy)) in [
        ((c.x, c.y), (c.x - 1, c.y - 1)),
        ((c.x + n - 1, c.y), (c.x + n, c.y - 1)),
        ((c.x, c.y + n - 1), (c.x - 1, c.y + n)),
        ((c.x + n - 1, c.y + n - 1), (c.x + n, c.y + n)),
    ] {
        if let Some(v) = lm.texels.get(at(sx, sy)).copied()
            && let Some(t) = lm.texels.get_mut(at(dx, dy))
        {
            *t = v;
        }
    }
}

/// A scene's baked light: each triangle's front and back cells (where its object matches the
/// lightmap) and the atlas.
#[derive(Clone, Debug)]
pub struct Baked {
    pub map: Arc<Lightmap>,
    /// Per scene triangle: front and back.
    pub cells: Vec<Option<[Cell; 2]>>,
}

impl Baked {
    /// The cells of `scene`'s triangles in `map`: objects whose hash still matches.
    pub fn of(scene: &Scene, map: Arc<Lightmap>, hashes: &HashMap<Handle, u64>) -> Baked {
        let mut cells = vec![None; scene.tris.len()];
        for (h, idx) in object_tris(scene) {
            let Some(oc) = map.objects.get(&h).filter(|oc| Some(&oc.hash) == hashes.get(&h) && oc.cells.len() == idx.len() * 2) else { continue };
            for (k, ti) in idx.iter().enumerate() {
                if let (Some(slot), Some(f), Some(b)) = (cells.get_mut(*ti), oc.cells.get(2 * k), oc.cells.get(2 * k + 1)) {
                    *slot = Some([*f, *b]);
                }
            }
        }
        Baked { map, cells }
    }

    /// The light baked at barycentric `(u, v)` of triangle `ti`, on its back (`back`) or front
    /// (bilinear within its cell).
    pub fn at(&self, ti: usize, u: f64, v: f64, back: bool) -> Option<[f32; 3]> {
        let pair = (*self.cells.get(ti)?)?;
        let c = pair[usize::from(back)];
        let (x, y) = (u * f64::from(c.n) - 0.5, v * f64::from(c.n) - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let m = &self.map;
        let get = |i: f64, j: f64| {
            let (i, j) = (i.clamp(-1.0, f64::from(c.n)) as i64, j.clamp(-1.0, f64::from(c.n)) as i64);
            let (px, py) = (i64::from(c.x) + i, i64::from(c.y) + j);
            if px < 0 || py < 0 {
                return [0.0; 3];
            }
            m.texels.get((py as usize) * (m.width as usize) + px as usize).copied().unwrap_or([0.0; 3])
        };
        let (a, b, cc, d) = (get(x0, y0), get(x0 + 1.0, y0), get(x0, y0 + 1.0), get(x0 + 1.0, y0 + 1.0));
        Some([0, 1, 2].map(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (cc[k] * (1.0 - fx) + d[k] * fx) * fy))
    }

    /// Texture coordinates (0–1 across the atlas) of a triangle's corners in its front and back
    /// cells.
    pub fn corner_uv(&self, ti: usize) -> Option<[[[f32; 2]; 3]; 2]> {
        let pair = (*self.cells.get(ti)?)?;
        let (w, h) = (self.map.width as f32, self.map.height as f32);
        let p = |x: u32, y: u32| [x as f32 / w, y as f32 / h];
        Some(pair.map(|c| [p(c.x, c.y), p(c.x + c.n, c.y), p(c.x, c.y + c.n)]))
    }
}

// ---------- files ----------

/// The atlas as RGBM bytes (RGBA8, colour × alpha × [`RANGE`]).
pub fn rgbm(lm: &Lightmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(lm.texels.len() * 4);
    for t in &lm.texels {
        let m = (t.iter().copied().fold(0.0f32, f32::max) / RANGE).clamp(1.0 / 255.0, 1.0);
        let a = (m * 255.0).ceil() / 255.0;
        for c in t {
            out.push(((c / (a * RANGE)).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out.push((a * 255.0).round() as u8);
    }
    out
}

/// Texels back from RGBM bytes.
pub fn from_rgbm(bytes: &[u8]) -> Vec<[f32; 3]> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = f32::from(p[3]) / 255.0 * RANGE;
            [f32::from(p[0]) / 255.0 * a, f32::from(p[1]) / 255.0 * a, f32::from(p[2]) / 255.0 * a]
        })
        .collect()
}

/// An atlas PNG's size and texels; `None` when it isn't one (or is too large).
pub fn from_png(bytes: &[u8]) -> Option<(u32, u32, Vec<[f32; 3]>)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    ((w as usize) * (h as usize) <= MAX_TEXELS).then(|| (w, h, from_rgbm(img.as_raw())))
}

/// The atlas as a PNG.
pub fn to_png(lm: &Lightmap) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(lm.width, lm.height, rgbm(lm))?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shade::{VisualStyle, fit, rasterize, scene};
    use cadaddy_doc::{Common, EntityKind, Mesh, MeshFace, MeshKind, Space};
    use cadaddy_geom::view3::Projection;

    /// A 4 m × 4 m room, 3 m high, open to the sky, one face per mesh (floor and four walls);
    /// noon sun.
    fn room() -> Drawing {
        let mut d = Drawing::new_metric();
        d.sun.on = true;
        d.sun.minutes = 13 * 60;
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let quads = [
            [v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 4.0, 0.0), v(0.0, 4.0, 0.0)],
            [v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 0.0, 3.0), v(0.0, 0.0, 3.0)],
            [v(4.0, 0.0, 0.0), v(4.0, 4.0, 0.0), v(4.0, 4.0, 3.0), v(4.0, 0.0, 3.0)],
            [v(4.0, 4.0, 0.0), v(0.0, 4.0, 0.0), v(0.0, 4.0, 3.0), v(4.0, 4.0, 3.0)],
            [v(0.0, 4.0, 0.0), v(0.0, 0.0, 0.0), v(0.0, 0.0, 3.0), v(0.0, 4.0, 3.0)],
        ];
        for q in quads {
            let m = Mesh { vertices: q.to_vec(), faces: vec![MeshFace { v: vec![0, 1, 2, 3], hidden: 0 }], kind: MeshKind::Polyface };
            d.add(&Space::Model, Common::default(), EntityKind::Mesh(m)).unwrap();
        }
        d
    }

    fn hashes(d: &Drawing) -> HashMap<Handle, u64> {
        d.model.iter().map(|e| (e.handle, object_hash(d, e))).collect()
    }

    fn opts() -> BakeOptions {
        BakeOptions { samples: 12, bounces: 2, texel: 0.5, seed: 7 }
    }

    #[test]
    fn a_room_bakes_deterministically_and_rebakes_only_what_changed() {
        let d = room();
        let s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let lit = s.lighting.clone().unwrap();
        let (a, ra) = bake(&s, &lit, &hashes(&d), None, &opts()).unwrap();
        let (b, _) = bake(&s, &lit, &hashes(&d), None, &opts()).unwrap();
        assert_eq!(a, b, "the same light every time");
        assert_eq!((ra.objects, ra.baked, ra.kept), (5, 5, 0));
        assert!(ra.texels > 0 && a.texels.iter().all(|t| t.iter().all(|c| c.is_finite() && *c >= 0.0)));
        assert!(a.texels.iter().any(|t| t[0] > 0.01), "light arrives");
        // Nothing changed: everything kept, the same texels.
        let (c, rc) = bake(&s, &lit, &hashes(&d), Some(&a), &opts()).unwrap();
        assert_eq!((rc.baked, rc.kept), (0, 5));
        assert_eq!(c.texels.iter().map(|t| t[0]).sum::<f32>(), a.texels.iter().map(|t| t[0]).sum::<f32>());
        // A new object 10 m away (millimetre drawing) bakes alone; the room keeps its light.
        let mut far = d.clone();
        let q = [Vec3::new(10_000.0, 0.0, 0.0), Vec3::new(10_001.0, 0.0, 0.0), Vec3::new(10_001.0, 1.0, 0.0)];
        far.add(
            &Space::Model,
            Common::default(),
            EntityKind::Mesh(Mesh { vertices: q.to_vec(), faces: vec![MeshFace { v: vec![0, 1, 2], hidden: 0 }], kind: MeshKind::Polyface }),
        )
        .unwrap();
        let fs = scene(&far, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let (_, rf) = bake(&fs, &lit, &hashes(&far), Some(&a), &opts()).unwrap();
        assert_eq!((rf.baked, rf.kept), (1, 5));
        // Other light: everything again.
        let mut night = lit.clone();
        night.sun = None;
        let (_, rn) = bake(&s, &night, &hashes(&d), Some(&a), &opts()).unwrap();
        assert_eq!(rn.baked, 5);
    }

    #[test]
    fn baked_light_changes_the_realistic_view() {
        let d = room();
        let mut s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let lit = s.lighting.clone().unwrap();
        let (map, _) = bake(&s, &lit, &hashes(&d), None, &opts()).unwrap();
        let view = fit(&s, Projection::new(Vec3::new(-1.0, -1.5, 1.2)), 120, 90).unwrap();
        let lum = |r: &crate::images::Raster| r.rgba.chunks(4).map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum::<u64>() as f64;
        let plain = rasterize(&s, &view, VisualStyle::Realistic, cadaddy_doc::color::Rgb(0, 0, 0));
        let baked = Baked::of(&s, Arc::new(map), &hashes(&d));
        assert!(baked.cells.iter().all(Option::is_some));
        s.baked = Some(baked);
        let lit_view = rasterize(&s, &view, VisualStyle::Realistic, cadaddy_doc::color::Rgb(0, 0, 0));
        // Per pixel: how much the baked light changes the picture.
        let diff: f64 = plain.rgba.iter().zip(&lit_view.rgba).map(|(x, y)| f64::from(x.abs_diff(*y))).sum();
        let (a, b) = (lum(&plain), lum(&lit_view));
        // (Most of the picture is sky; the room is what changes.)
        assert!(diff / a > 0.005, "baked {b} vs ambient {a}: differ by {diff}");
        // A changed object loses its cells (it shows the plain ambient until rebaked).
        let mut h = hashes(&d);
        if let Some(v) = h.values_mut().next() {
            *v ^= 1;
        }
        let stale = Baked::of(&s, s.baked.as_ref().unwrap().map.clone(), &h);
        assert_eq!(stale.cells.iter().filter(|c| c.is_none()).count(), 2, "one quad = two triangles");
    }

    /// A closed room, 4 m wide, 5 m deep and 3 m high (millimetres): floor, ceiling, three plain
    /// walls and a south wall (y = 0) with one window 2 m wide and 1.5 m high, sill at 0.9 m; one
    /// mesh each. The sun stands due south 50° up, so it comes through the window onto the floor
    /// 0.76–2.01 m in (x 1–3 m) and nowhere else. `shade`: every surface that colour.
    fn closed_room(shade: Option<cadaddy_doc::color::Color>) -> (Drawing, Lighting) {
        let mut d = Drawing::new_metric();
        d.sun.on = true;
        d.sun.minutes = 13 * 60;
        let v = |x: f64, y: f64, z: f64| Vec3::new(x * 1000.0, y * 1000.0, z * 1000.0);
        let quad = |q: [Vec3; 4]| (q.to_vec(), vec![MeshFace { v: vec![0, 1, 2, 3], hidden: 0 }]);
        let mut window_wall = (Vec::new(), Vec::new());
        for q in [
            [v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 0.0, 0.9), v(0.0, 0.0, 0.9)],
            [v(0.0, 0.0, 2.4), v(4.0, 0.0, 2.4), v(4.0, 0.0, 3.0), v(0.0, 0.0, 3.0)],
            [v(0.0, 0.0, 0.9), v(1.0, 0.0, 0.9), v(1.0, 0.0, 2.4), v(0.0, 0.0, 2.4)],
            [v(3.0, 0.0, 0.9), v(4.0, 0.0, 0.9), v(4.0, 0.0, 2.4), v(3.0, 0.0, 2.4)],
        ] {
            let k = window_wall.0.len() as u32;
            window_wall.0.extend(q);
            window_wall.1.push(MeshFace { v: vec![k, k + 1, k + 2, k + 3], hidden: 0 });
        }
        let surfaces = [
            quad([v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 5.0, 0.0), v(0.0, 5.0, 0.0)]),
            quad([v(0.0, 0.0, 3.0), v(4.0, 0.0, 3.0), v(4.0, 5.0, 3.0), v(0.0, 5.0, 3.0)]),
            quad([v(4.0, 0.0, 0.0), v(4.0, 5.0, 0.0), v(4.0, 5.0, 3.0), v(4.0, 0.0, 3.0)]),
            quad([v(4.0, 5.0, 0.0), v(0.0, 5.0, 0.0), v(0.0, 5.0, 3.0), v(4.0, 5.0, 3.0)]),
            quad([v(0.0, 5.0, 0.0), v(0.0, 0.0, 0.0), v(0.0, 0.0, 3.0), v(0.0, 5.0, 3.0)]),
            window_wall,
        ];
        let common = Common { color: shade.unwrap_or_default(), ..Common::default() };
        for (vertices, faces) in surfaces {
            d.add(&Space::Model, common.clone(), EntityKind::Mesh(Mesh { vertices, faces, kind: MeshKind::Polyface })).unwrap();
        }
        let s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let mut lit = s.lighting.clone().unwrap();
        let (_, rgb) = lit.sun.unwrap();
        let el = 50f64.to_radians();
        lit.sun = Some((Vec3::new(0.0, -el.cos(), el.sin()), rgb));
        (d, lit)
    }

    /// The light baked at point `p` of the scene's surfaces, on the side facing `towards`.
    fn baked_at(s: &Scene, b: &Baked, p: Vec3, towards: Vec3) -> f32 {
        for (ti, t) in s.tris.iter().enumerate() {
            let (e1, e2, w) = (t.p[1] - t.p[0], t.p[2] - t.p[0], p - t.p[0]);
            let n = e1.cross(e2);
            if n.len() < 1e-9 || (w.dot(n) / n.len()).abs() > 1.0 {
                continue;
            }
            let (d11, d12, d22, w1, w2) = (e1.dot(e1), e1.dot(e2), e2.dot(e2), w.dot(e1), w.dot(e2));
            let det = d11 * d22 - d12 * d12;
            let (u, v) = ((w1 * d22 - w2 * d12) / det, (w2 * d11 - w1 * d12) / det);
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                let c = b.at(ti, u, v, n.dot(towards) < 0.0).unwrap();
                return (c[0] + c[1] + c[2]) / 3.0;
            }
        }
        panic!("no surface at {p:?}");
    }

    /// What the closed-room test reads off a bake: the light baked on the floor and wall by the
    /// window (both in shade) and on the floor in the far corner.
    struct RoomLight {
        floor_near: f32,
        wall_near: f32,
        corner: f32,
    }

    impl RoomLight {
        fn of(s: &Scene, b: &Baked) -> RoomLight {
            let at = |x: f64, y: f64, z: f64, towards: Vec3| baked_at(s, b, Vec3::new(x * 1000.0, y * 1000.0, z * 1000.0), towards);
            RoomLight {
                floor_near: at(2.0, 0.35, 0.0, Vec3::Z),
                wall_near: at(0.0, 0.8, 1.2, Vec3::new(1.0, 0.0, 0.0)),
                corner: at(3.7, 4.7, 0.0, Vec3::Z),
            }
        }

        /// The truth a bake of the room must hold: by the window at least twice the far corner's
        /// light, and the far corner — which the sun never reaches and which sees the sky only
        /// at a glance through the window — still lit by what bounces off the room
        /// ([`MIN_BOUNCED`]).
        fn truth(&self) -> Result<(), String> {
            let ratio = self.floor_near.min(self.wall_near) / self.corner.max(1e-9);
            if ratio < 2.0 {
                return Err(format!(
                    "by the window {} / {} is only {ratio:.2} times the far corner's {}",
                    self.floor_near, self.wall_near, self.corner
                ));
            }
            if self.corner < MIN_BOUNCED {
                return Err(format!("the far corner gets {} < {MIN_BOUNCED}: no light bounced there", self.corner));
            }
            Ok(())
        }
    }

    /// Least light (radiance) baked in the closed room's far corner: what bounces there off its
    /// grey surfaces is ~0.02; with nothing bouncing (black surfaces) it is ~0.005, the sky seen at
    /// a glance through the window.
    const MIN_BOUNCED: f32 = 0.01;

    #[test]
    fn a_closed_room_bakes_light_the_way_it_falls() {
        let grey = Some(cadaddy_doc::color::Color::True(cadaddy_doc::color::Rgb(180, 180, 180)));
        let (d, lit) = closed_room(grey);
        let s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let o = BakeOptions { samples: 256, bounces: 3, texel: 250.0, seed: 3 };
        let (map, r) = bake(&s, &lit, &hashes(&d), None, &o).unwrap();
        assert_eq!((r.objects, r.baked), (6, 6));
        let b = Baked::of(&s, Arc::new(map), &hashes(&d));
        let room = RoomLight::of(&s, &b);
        room.truth().unwrap();

        // The thresholds catch a bake that isn't the truth. The sky's ambient everywhere (what
        // the Realistic style guesses without a bake): no darker corner.
        let ambient = crate::light::ambient(&lit, Vec3::Z, &crate::light::Surface { base: [1.0; 3], roughness: 1.0, metallic: 0.0 });
        let mut flat = (*b.map).clone();
        flat.texels.iter_mut().for_each(|t| *t = ambient);
        let flat = Baked { map: Arc::new(flat), cells: b.cells.clone() };
        assert!(RoomLight::of(&s, &flat).truth().is_err(), "the sky's ambient isn't the room's light");
        // No bounces (every surface black: light reaches a point only from the sky through the
        // window): the far corner is left dark.
        let (dark, _) = closed_room(Some(cadaddy_doc::color::Color::True(cadaddy_doc::color::Rgb(0, 0, 0))));
        let ds = scene(&dark, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let (dmap, _) = bake(&ds, &lit, &hashes(&dark), None, &o).unwrap();
        let unbounced = RoomLight::of(&ds, &Baked::of(&ds, Arc::new(dmap.clone()), &hashes(&dark)));
        assert!(unbounced.truth().is_err(), "without bounces the corner gets {}", unbounced.corner);

        // The Realistic CPU render, from above with the ceiling left out (the bake had it), of the
        // floor in shade beside the sun patch.
        let mut open = d.clone();
        let ceiling = open.model.iter().nth(1).map(|e| e.handle).unwrap();
        open.remove_entity(ceiling);
        let mut os = scene(&open, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        os.lighting = Some(lit.clone());
        let view = ShadeView::new(None, Vec2::new(2000.0, 2500.0), 5400.0, 220, 220);
        let mean = |r: &crate::images::Raster, lo: (f64, f64), hi: (f64, f64)| {
            let (a, b) = (view.screen(Vec3::new(lo.0 * 1000.0, hi.1 * 1000.0, 0.0)), view.screen(Vec3::new(hi.0 * 1000.0, lo.1 * 1000.0, 0.0)));
            let (mut sum, mut n) = (0.0, 0.0);
            for y in a.1.ceil() as usize..b.1.floor() as usize {
                for x in a.0.ceil() as usize..b.0.floor() as usize {
                    let i = (y * 220 + x) * 4;
                    sum += f64::from(r.rgba[i]) + f64::from(r.rgba[i + 1]) + f64::from(r.rgba[i + 2]);
                    n += 3.0;
                }
            }
            sum / n
        };
        let shot = |baked: Option<Baked>| {
            let mut sc = os.clone();
            sc.baked = baked;
            mean(&rasterize(&sc, &view, VisualStyle::Realistic, cadaddy_doc::color::Rgb(0, 0, 0)), (0.25, 1.0), (0.75, 1.8))
        };
        let cells = Baked::of(&os, b.map.clone(), &hashes(&open)).cells;
        assert!(cells.iter().all(Option::is_some));
        // The black room's bake lies out the same (same shapes and texel size): its light on this
        // room's cells is the bake without bounces.
        assert_eq!(
            dmap.objects.values().map(|o| o.cells.clone()).collect::<Vec<_>>(),
            b.map.objects.values().map(|o| o.cells.clone()).collect::<Vec<_>>()
        );
        let lit_shot = shot(Some(Baked { map: b.map.clone(), cells: cells.clone() }));
        let unbounced_shot = shot(Some(Baked { map: Arc::new(dmap), cells }));
        let plain = shot(None);
        // The light bounced off the room shows: that floor is at least 1.5 times as bright with
        // it as with the bake without bounces (~2.2 times).
        assert!(lit_shot >= 1.5 * unbounced_shot, "bounced {lit_shot} vs without bounces {unbounced_shot}");
        // And the room is closed: its shade gets a fraction of the open sky's light, which the
        // style without a bake lights every surface with (~0.17 of it here).
        assert!(lit_shot <= 0.5 * plain, "baked {lit_shot} vs the open sky's ambient {plain}");
    }

    /// One mesh of `n` × `n` unit squares (two triangles each) at `x0` along X.
    fn grid(d: &mut Drawing, n: u32, x0: f64) {
        let mut vertices = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                vertices.push(Vec3::new(x0 + f64::from(i), f64::from(j), 0.0));
            }
        }
        let faces = (0..n)
            .flat_map(|j| (0..n).map(move |i| (i, j)))
            .map(|(i, j)| {
                let k = j * (n + 1) + i;
                MeshFace { v: vec![k, k + 1, k + n + 2, k + n + 1], hidden: 0 }
            })
            .collect();
        d.add(&Space::Model, Common::default(), EntityKind::Mesh(Mesh { vertices, faces, kind: MeshKind::Polyface })).unwrap();
    }

    #[test]
    fn cells_that_cannot_fit_bake_nothing_and_say_so() {
        // An atlas of 2048 × 32 texels holds 2,048 triangles at the smallest cells.
        let most = 2048 * 32;
        assert_eq!(most_triangles(most), 2048);
        assert_eq!(most_triangles(MAX_TEXELS), 524_288);
        let o = BakeOptions { samples: 1, bounces: 1, texel: 0.5, seed: 1 };
        // 40 × 40 squares: 3,200 triangles. Nothing baked, no 1 × 1 map, the counts said.
        let mut big = Drawing::new_metric();
        grid(&mut big, 40, 0.0);
        let s = scene(&big, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let lit = s.lighting.clone().unwrap();
        assert_eq!(bake_within(&s, &lit, &hashes(&big), None, &o, most).err(), Some(Overflow { triangles: 3200, most: 2048 }));
        // 30 × 30 (1,800 triangles) fits, every object counted.
        let mut fits = Drawing::new_metric();
        grid(&mut fits, 30, 0.0);
        let s = scene(&fits, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let (m, r) = bake_within(&s, &lit, &hashes(&fits), None, &o, most).unwrap();
        assert_eq!((r.objects, r.baked, r.kept), (1, 1, 0));
        assert_eq!(m.objects.values().map(|c| c.cells.len()).sum::<usize>(), 3600);
        // Kept objects hold their large cells; when only shrinking them makes room, they are
        // baked again too rather than nothing fitting. The room (cells of 10–12 texels at a 0.5
        // texel) and, far off, 30 × 30 squares that fit only beside the room's smallest cells.
        let d = room();
        let s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let (first, _) = bake_within(&s, &lit, &hashes(&d), None, &o, most).unwrap();
        assert!(first.objects.values().flat_map(|c| &c.cells).all(|c| c.n >= 10));
        let mut more = d.clone();
        grid(&mut more, 30, 10_000.0);
        let cramped: Vec<u32> =
            first.objects.values().flat_map(|c| c.cells.iter().map(|c| c.n)).chain(std::iter::repeat_n(MIN_CELL, 30 * 30 * 4)).collect();
        assert!(pack(&cramped, most).is_none(), "beside the room's first cells it doesn't fit");
        let ms = scene(&more, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let (m, r) = bake_within(&ms, &lit, &hashes(&more), Some(&first), &o, most).unwrap();
        assert_eq!((r.objects, r.baked, r.kept), (6, 6, 0), "the room baked again at smaller cells");
        assert_eq!(m.objects.values().map(|c| c.cells.len()).sum::<usize>(), 20 + 30 * 30 * 4);
    }

    #[test]
    fn a_new_environment_map_bakes_everything_again() {
        let d = room();
        let s = scene(&d, &Space::Model, 0.01, cadaddy_doc::color::Rgb(0, 0, 0));
        let lit = s.lighting.clone().unwrap();
        let (a, _) = bake(&s, &lit, &hashes(&d), None, &opts()).unwrap();
        let env = |v: f32| Arc::new(crate::hdr::HdrImage { width: 4, height: 2, data: vec![v; 24] });
        // The environment map alone (the sky left as it was): every ray leaving sees it.
        let mut ibl = lit.clone();
        ibl.env_map = Some(env(2.0));
        let (b, r) = bake(&s, &ibl, &hashes(&d), Some(&a), &opts()).unwrap();
        assert_eq!((r.objects, r.baked, r.kept), (5, 5, 0));
        assert_ne!(a.lighting, b.lighting);
        // The same picture read again: kept.
        let mut same = lit.clone();
        same.env_map = Some(env(2.0));
        assert_eq!(bake(&s, &same, &hashes(&d), Some(&b), &opts()).unwrap().1.kept, 5);
        // Another picture, or set as RENDERENVIRONMENT sets it (its sky too): everything again.
        let mut other = lit.clone();
        other.env_map = Some(env(0.5));
        assert_eq!(bake(&s, &other, &hashes(&d), Some(&b), &opts()).unwrap().1.baked, 5);
        let mut set = lit.clone();
        set.set_env_map(env(2.0));
        assert_eq!(bake(&s, &set, &hashes(&d), Some(&b), &opts()).unwrap().1.baked, 5);
        // The sun's size softens what it casts: also the light.
        let mut soft = lit.clone();
        soft.sun_size += 1.0;
        assert_eq!(bake(&s, &soft, &hashes(&d), Some(&a), &opts()).unwrap().1.baked, 5);
    }

    #[test]
    fn rgbm_keeps_the_light() {
        let lm = Lightmap { width: 2, height: 1, texels: vec![[0.25, 1.5, 7.0], [0.0, 0.01, 0.002]], objects: BTreeMap::new(), lighting: 0 };
        let back = from_rgbm(&rgbm(&lm));
        for (a, b) in lm.texels.iter().zip(&back) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() <= 0.03 * a[k].max(0.05), "{a:?} {b:?}");
            }
        }
        assert!(to_png(&lm).is_some());
        // Hostile: nothing to pack, and a huge cell list.
        assert!(pack(&[], MAX_TEXELS).is_some());
        assert!(pack(&vec![MAX_CELL; 2_000_000], MAX_TEXELS).is_none());
    }
}
