//! LIGHTBAKE: bake the light that bounces round the model (sky through openings, sun and lights
//! off walls and floors) onto its surfaces, so the Realistic style shows it at full frame rate
//! (`cadaddy_render::lightmap`). A rebake redoes only the objects that changed and those near
//! them; new light (the sun's date and time, the lights, RENDERENVIRONMENT's lighting file) bakes
//! everything again. Surfaces too many for one lightmap bake nothing and say what to do. Walk
//! lights the objects it draws with it too ([`WalkBake`]).
//!
//! The lightmap is kept with the open drawing and, for a saved drawing, beside its file:
//! `<drawing>.lightmap.png` (RGBM) and `<drawing>.lightmap.json` (each object's cells and hash).
//! Opening the drawing again finds it there.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cadaddy_doc::{Handle, Space};
use cadaddy_render::lightmap::{self, BakeOptions, Baked, Cell, Lightmap, ObjectCells};
use cadaddy_render::shade::Scene;
use serde_json::{Value, json};

use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("lightbake", "Bake Lighting", run)
            .files()
            .menu(&["View", "Render", "Bake Lighting"])
            .params("{quality?: draft|medium|high (32/128/512 paths a texel side, 2/3/4 bounces; default medium), samples?, bounces?, texel? (drawing units; default 15 cm), full?: bool (bake everything again), clear?: true (drop the lightmap)} → {objects, baked, kept, texels, seconds, width, height, saved?}")
            .noundo()
            .interactive(|_| Ok(Box::new(BakeM))),
    ]
}

/// Each model-space object's [`lightmap::object_hash`].
pub fn hashes(d: &cadaddy_doc::Drawing) -> HashMap<Handle, u64> {
    d.model.iter().map(|e| (e.handle, lightmap::object_hash(d, e))).collect()
}

/// `<drawing>.lightmap.png` and `.json` beside the drawing's file.
fn sidecar(path: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let p = std::path::Path::new(path);
    (p.with_extension("lightmap.png"), p.with_extension("lightmap.json"))
}

/// The index (cells and hashes) as JSON.
pub fn index_json(lm: &Lightmap) -> Value {
    let objects: serde_json::Map<String, Value> = lm
        .objects
        .iter()
        .map(|(h, oc)| {
            (h.hex(), json!({ "hash": format!("{:016x}", oc.hash), "cells": oc.cells.iter().map(|c| [c.x, c.y, c.n]).collect::<Vec<_>>() }))
        })
        .collect();
    json!({ "version": 1, "width": lm.width, "height": lm.height, "range": lightmap::RANGE, "lighting": format!("{:016x}", lm.lighting), "objects": objects })
}

/// A lightmap from its PNG and index; `None` when they don't make one.
pub fn read_lightmap(png: &[u8], index: &str) -> Option<Lightmap> {
    let v: Value = serde_json::from_str(index).ok()?;
    let (width, height, texels) = lightmap::from_png(png)?;
    if v.get("width")?.as_u64()? != u64::from(width) || v.get("height")?.as_u64()? != u64::from(height) {
        return None;
    }
    let hex = |s: &Value| u64::from_str_radix(s.as_str()?, 16).ok();
    let mut objects = BTreeMap::new();
    for (h, o) in v.get("objects")?.as_object()?.iter().take(10_000_000) {
        let cells = o
            .get("cells")?
            .as_array()?
            .iter()
            .map(|c| {
                let a = c.as_array()?;
                let g = |k: usize| a.get(k)?.as_u64().and_then(|x| u32::try_from(x).ok());
                let cell = Cell { x: g(0)?, y: g(1)?, n: g(2)? };
                // Inside the atlas with its border.
                (cell.x >= 1 && cell.y >= 1 && cell.n <= lightmap::MAX_CELL && cell.x + cell.n < width && cell.y + cell.n < height).then_some(cell)
            })
            .collect::<Option<Vec<Cell>>>()?;
        objects.insert(Handle::parse_hex(h)?, ObjectCells { hash: hex(o.get("hash")?)?, cells });
    }
    Some(Lightmap { width, height, texels, objects, lighting: hex(v.get("lighting")?)? })
}

/// The names the baked lightmap is kept under in the drawing ([`cadaddy_doc::Drawing::embedded`]).
pub const EMBEDDED: (&str, &str) = ("lightmap.png", "lightmap.json");

/// The drawing's lightmap: baked this session, carried in the drawing (a .cdy file), or found
/// beside its file (looked for once).
pub fn current(s: &mut Session) -> Option<Arc<Lightmap>> {
    let st = s.state_mut().ok()?;
    if st.lightmap.is_none() && !st.lightmap_tried {
        st.lightmap_tried = true;
        let d = &st.doc;
        if let (Some(p), Some(i)) = (d.embedded.get(EMBEDDED.0), d.embedded.get(EMBEDDED.1))
            && let Some(lm) = std::str::from_utf8(i).ok().and_then(|i| read_lightmap(p, i))
        {
            st.lightmap = Some(Arc::new(lm));
            st.lightmap_rev += 1;
            return st.lightmap.clone();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = st.path.clone() {
            let (png, idx) = sidecar(&path);
            if let (Ok(p), Ok(i)) = (crate::readfile::read(&png), std::fs::read_to_string(&idx))
                && let Some(lm) = read_lightmap(&p, &i)
            {
                st.lightmap = Some(Arc::new(lm));
                st.lightmap_rev += 1;
            }
        }
    }
    st.lightmap.clone()
}

/// [`baked_for`] from the lightmap already loaded or carried in the drawing, reading no file
/// (exports and plots of a Realistic view; the views load one found beside the file).
pub fn baked_loaded(s: &Session, scene: &Scene) -> Option<Baked> {
    let st = s.state().ok()?;
    let lm = match &st.lightmap {
        Some(lm) => Arc::clone(lm),
        None if !st.lightmap_tried => {
            let d = &st.doc;
            let (p, i) = (d.embedded.get(EMBEDDED.0)?, d.embedded.get(EMBEDDED.1)?);
            Arc::new(read_lightmap(p, std::str::from_utf8(i).ok()?)?)
        }
        None => return None,
    };
    Some(Baked::of(scene, lm, &hashes(&st.doc)))
}

/// The baked light for a scene of the drawing's model space (objects changed since the bake show
/// without it).
pub fn baked_for(s: &mut Session, scene: &Scene) -> Option<Baked> {
    let lm = current(s)?;
    let h = hashes(s.doc().ok()?);
    Some(Baked::of(scene, lm, &h))
}

/// The lightmap a drawing carries (a .cdy file, or baked since it was opened) or, for a drawing
/// saved at `path`, keeps beside its file: what [`current`] finds, without a session (Walk and its
/// headless renderer).
pub fn stored(d: &cadaddy_doc::Drawing, path: Option<&std::path::Path>) -> Option<Lightmap> {
    if let (Some(p), Some(i)) = (d.embedded.get(EMBEDDED.0), d.embedded.get(EMBEDDED.1)) {
        return read_lightmap(p, std::str::from_utf8(i).ok()?);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = path.and_then(|p| p.to_str()) {
        let (png, idx) = sidecar(path);
        return read_lightmap(&crate::readfile::read(&png).ok()?, &std::fs::read_to_string(&idx).ok()?);
    }
    let _ = path;
    None
}

// ---------- Walk ----------

/// Walk's triangles found by place: those a model object's baked triangle holds (in drawing units,
/// [`cadaddy_walk3d::Scene::units_per_foot`] to the foot).
pub struct WalkBake {
    pub map: Arc<Lightmap>,
    /// Baked light to Walk's: the average surface baked shows as bright as the average surface Walk
    /// lights itself.
    pub gain: f32,
    upf: f64,
    /// The scene's triangles that have baked light: corners, front and back cells.
    tris: Vec<([cadaddy_geom::Vec3; 3], [Cell; 2])>,
    by_owner: HashMap<Handle, Vec<usize>>,
    /// The same by owner and middle (on a grid of [`WalkBake::step`]).
    by_middle: HashMap<(Handle, [i64; 3]), Vec<usize>>,
    step: f64,
}

/// Baked light on a Walk scene's triangles (in its order): each corner's place in the atlas (0–1)
/// in its triangle's cell on the side its Walk normal faces, then on the other side; `None` for
/// triangles of objects that have no baked light.
pub struct WalkLight {
    pub map: Arc<Lightmap>,
    pub gain: f32,
    pub corners: Vec<Option<[[f32; 4]; 3]>>,
    /// Triangles with baked light.
    pub lit: usize,
}

/// Walk's CPU picture ([`cadaddy_walk3d::raster`]) reads the baked light through this.
impl cadaddy_walk3d::raster::Baked for WalkLight {
    fn corners(&self, tri: usize) -> Option<[[f32; 4]; 3]> {
        self.corners.get(tri).copied().flatten()
    }

    fn factor(&self, uv: [f32; 2]) -> [f32; 3] {
        WalkLight::factor(self.gain, self.sample(uv))
    }
}

impl WalkLight {
    /// What baked light `rgb` makes of a surface's colour in Walk, channel by channel: scaled by
    /// the gain and eased so the brightest doesn't wash out (an average surface 0.6 of its colour,
    /// as Walk's own light gives it; at most 3). Walk's shader does the same.
    pub fn factor(gain: f32, rgb: [f32; 3]) -> [f32; 3] {
        rgb.map(|x| {
            let k = if x.is_finite() { (x * gain).max(0.0) } else { 0.0 };
            1.5 * k / (1.0 + 0.5 * k)
        })
    }

    /// The baked light at atlas place `uv` (0–1), bilinear as the GPU samples it.
    pub fn sample(&self, uv: [f32; 2]) -> [f32; 3] {
        let m = &self.map;
        let (x, y) = (f64::from(uv[0]) * f64::from(m.width) - 0.5, f64::from(uv[1]) * f64::from(m.height) - 0.5);
        if !(x.is_finite() && y.is_finite()) {
            return [0.0; 3];
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let get = |i: f64, j: f64| {
            let (i, j) = (i.clamp(0.0, f64::from(m.width.saturating_sub(1))) as usize, j.clamp(0.0, f64::from(m.height.saturating_sub(1))) as usize);
            m.texels.get(j * m.width as usize + i).copied().unwrap_or([0.0; 3])
        };
        let (a, b, c, d) = (get(x0, y0), get(x0 + 1.0, y0), get(x0, y0 + 1.0), get(x0 + 1.0, y0 + 1.0));
        [0, 1, 2].map(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
    }
}

/// Owners with more baked triangles than this are only matched by a triangle's middle.
const WALK_SEARCH: usize = 4096;

impl WalkBake {
    /// The baked light of drawing `d`'s model objects (as LIGHTBAKE built its scene), for a Walk
    /// scene at `upf` drawing units a foot; `None` when no object matches the lightmap.
    pub fn of(d: &cadaddy_doc::Drawing, map: Arc<Lightmap>, upf: f64) -> Option<WalkBake> {
        if !(upf.is_finite() && upf > 0.0) {
            return None;
        }
        let unit_m = cadaddy_doc::material::metres_per_unit(d.header.i64("INSUNITS", 0), d.header.i64("MEASUREMENT", 0) == 1);
        let unit_m = if unit_m.is_finite() && unit_m > 0.0 { unit_m } else { 1.0 };
        let scene = cadaddy_render::shade::scene(d, &Space::Model, 0.005 / unit_m, cadaddy_doc::color::Rgb(0, 0, 0));
        let baked = Baked::of(&scene, Arc::clone(&map), &hashes(d));
        let step = upf * 0.01;
        let mut wb = WalkBake { map, gain: 1.0, upf, tris: Vec::new(), by_owner: HashMap::new(), by_middle: HashMap::new(), step };
        for (ti, (t, c)) in scene.tris.iter().zip(&baked.cells).enumerate() {
            let (Some(c), Some(h)) = (c, scene.owners.get(ti)) else { continue };
            let k = wb.tris.len();
            wb.tris.push((t.p, *c));
            wb.by_owner.entry(*h).or_default().push(k);
            wb.by_middle.entry((*h, wb.key(middle(&t.p)))).or_default().push(k);
        }
        if wb.tris.is_empty() {
            return None;
        }
        // The average light over the baked cells.
        let (mut sum, mut n) = (0.0f64, 0.0f64);
        for (_, cells) in &wb.tris {
            for c in cells {
                for j in 0..c.n {
                    for i in 0..c.n {
                        if let Some(t) = wb.map.texels.get(((c.y + j) as usize) * (wb.map.width as usize) + (c.x + i) as usize) {
                            sum += f64::from(t[0] + t[1] + t[2]) / 3.0;
                            n += 1.0;
                        }
                    }
                }
            }
        }
        let mean = sum / n.max(1.0);
        wb.gain = if mean.is_finite() && mean > 1e-6 { (0.5 / mean) as f32 } else { 1.0 };
        Some(wb)
    }

    fn key(&self, p: cadaddy_geom::Vec3) -> [i64; 3] {
        let q = |x: f64| (x / self.step).round().clamp(-1e15, 1e15) as i64;
        [q(p.x), q(p.y), q(p.z)]
    }

    /// The baked light of `walk`'s triangles: those of the open drawing's objects (source 0) that
    /// lie in one of the object's baked triangles.
    pub fn light(&self, walk: &cadaddy_walk3d::Scene) -> WalkLight {
        let mut out = WalkLight { map: Arc::clone(&self.map), gain: self.gain, corners: Vec::with_capacity(walk.owners.len()), lit: 0 };
        for (i, tri) in walk.tris.as_chunks::<3>().0.iter().enumerate() {
            let found = walk.owners.get(i).filter(|o| o.src == 0).and_then(|o| self.find(o.handle, tri));
            out.lit += usize::from(found.is_some());
            out.corners.push(found);
        }
        out
    }

    /// Where `tri` (Walk feet) lies in one of `h`'s baked triangles: its corners' atlas places.
    fn find(&self, h: Handle, tri: &[cadaddy_walk3d::Vertex; 3]) -> Option<[[f32; 4]; 3]> {
        let p = tri.map(|v| cadaddy_geom::Vec3::new(f64::from(v.p[0]), f64::from(v.p[1]), f64::from(v.p[2])) * self.upf);
        let k = self.key(middle(&p));
        let near = (-1..=1)
            .flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| [k[0] + a, k[1] + b, k[2] + c])))
            .filter_map(|k| self.by_middle.get(&(h, k)))
            .flatten();
        let all = self.by_owner.get(&h).filter(|v| v.len() <= WALK_SEARCH).into_iter().flatten();
        let n = cadaddy_geom::Vec3::new(f64::from(tri[0].n[0]), f64::from(tri[0].n[1]), f64::from(tri[0].n[2]));
        near.chain(all).find_map(|k| {
            let (q, cells) = self.tris.get(*k)?;
            let uv = p.map(|x| inside(q, x, self.upf * 0.002));
            let [Some(a), Some(b), Some(c)] = uv else { return None };
            let ng = (q[1] - q[0]).cross(q[2] - q[0]);
            let [front, back] = if ng.dot(n) >= 0.0 { *cells } else { [cells[1], cells[0]] };
            let (w, hh) = (f64::from(self.map.width), f64::from(self.map.height));
            let at = |c: &Cell, (u, v): (f64, f64)| {
                [((f64::from(c.x) + u * f64::from(c.n)) / w) as f32, ((f64::from(c.y) + v * f64::from(c.n)) / hh) as f32]
            };
            Some([a, b, c].map(|uv| {
                let (f, bk) = (at(&front, uv), at(&back, uv));
                [f[0], f[1], bk[0], bk[1]]
            }))
        })
    }
}

fn middle(p: &[cadaddy_geom::Vec3; 3]) -> cadaddy_geom::Vec3 {
    (p[0] + p[1] + p[2]) * (1.0 / 3.0)
}

/// Point `x`'s barycentric place `(u, v)` in triangle `q` (along its first and second edges) when
/// it lies in it (within `tol` of its plane).
fn inside(q: &[cadaddy_geom::Vec3; 3], x: cadaddy_geom::Vec3, tol: f64) -> Option<(f64, f64)> {
    let (e1, e2, w) = (q[1] - q[0], q[2] - q[0], x - q[0]);
    let n = e1.cross(e2);
    let nl = n.len();
    if !(nl.is_finite() && nl > 0.0) || (w.dot(n) / nl).abs() > tol {
        return None;
    }
    let (d11, d12, d22, w1, w2) = (e1.dot(e1), e1.dot(e2), e2.dot(e2), w.dot(e1), w.dot(e2));
    let det = d11 * d22 - d12 * d12;
    let (u, v) = ((w1 * d22 - w2 * d12) / det, (w2 * d11 - w1 * d12) / det);
    // A thousandth of the triangle (and the feet's float rounding) either side of its edges.
    let e = 1e-3 + tol / d11.min(d22).sqrt().max(1e-12);
    (u.is_finite() && v.is_finite() && u >= -e && v >= -e && u + v <= 1.0 + e).then(|| (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "lightbake";
    if p.get("clear").and_then(Value::as_bool) == Some(true) {
        let st = s.state_mut()?;
        let had = st.lightmap.take().is_some();
        st.lightmap_tried = true;
        st.lightmap_rev += 1;
        if s.doc()?.embedded.contains_key(EMBEDDED.0) || s.doc()?.embedded.contains_key(EMBEDDED.1) {
            let d = s.doc_mut()?;
            d.embedded.remove(EMBEDDED.0);
            d.embedded.remove(EMBEDDED.1);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = s.state()?.path.clone() {
            let (png, idx) = sidecar(&path);
            let _ = crate::writefile::remove(png);
            let _ = crate::writefile::remove(idx);
        }
        return Ok(json!({ "cleared": had }));
    }
    let (samples, bounces) = match str_param(p, "quality").map(str::to_ascii_lowercase).as_deref() {
        None | Some("medium" | "m") => (128, 3),
        Some("draft" | "d") => (32, 2),
        Some("high" | "h") => (512, 4),
        Some(_) => return Err(bad(cmd, "`quality` must be draft, medium or high")),
    };
    let int = |k: &str, lo: u64, hi: u64| -> Result<Option<u32>> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|n| (lo..=hi).contains(n))
                .and_then(|n| u32::try_from(n).ok())
                .map(Some)
                .ok_or_else(|| bad(cmd, format!("`{k}` must be from {lo} to {hi}"))),
        }
    };
    let samples = int("samples", 1, 4096)?.unwrap_or(samples);
    let bounces = int("bounces", 1, 16)?.unwrap_or(bounces);
    let mut lit = cadaddy_render::light::Lighting::of(s.doc()?, &Space::Model);
    // The render environment's lighting file (IBL) is the sky the bake's paths see, as RENDER's.
    super::apply_environment(s, &mut lit)?;
    let d = s.doc()?;
    // Curves tessellated to 5 mm.
    let scene = cadaddy_render::shade::scene(d, &Space::Model, 0.005 / lit.unit_m.max(1e-12), cadaddy_doc::color::Rgb(0, 0, 0));
    let texel = match p.get("texel") {
        None | Some(Value::Null) => 0.15 / lit.unit_m.max(1e-12),
        Some(v) => v.as_f64().filter(|t| t.is_finite() && *t > 0.0).ok_or_else(|| bad(cmd, "`texel` must be a positive size in drawing units"))?,
    };
    if scene.tris.is_empty() {
        return Err(bad(cmd, "model space has no surfaces to bake (3D faces, meshes, solids)"));
    }
    let h = hashes(d);
    let full = p.get("full").and_then(Value::as_bool) == Some(true);
    let previous = if full { None } else { current(s) };
    // Cells that can't fit: nothing baked, and the lightmap there was (in the drawing and beside
    // it) stays as it was.
    let (lm, r) = lightmap::bake(&scene, &lit, &h, previous.as_deref(), &BakeOptions { samples, bounces, texel, seed: 1 }).map_err(|o| {
        bad(
            cmd,
            format!(
                "{o}: nothing was baked and the lightmap the drawing had is kept. Turn off or freeze the layers of small parts (pipe, conduit, \
                 fixtures, furniture) and bake again, or bake one level at a time with the other levels' layers off (a larger `texel` can't help: \
                 every cell is already at its smallest)"
            ),
        )
    })?;
    let mut out = json!({
        "objects": r.objects, "baked": r.baked, "kept": r.kept, "texels": r.texels, "seconds": r.seconds,
        "width": lm.width, "height": lm.height,
    });
    let bytes = lightmap::to_png(&lm).ok_or_else(|| bad(cmd, "the lightmap could not be encoded"))?;
    let index = index_json(&lm).to_string();
    // Carried in the drawing (a .cdy file opens lit, anywhere)…
    let d = s.doc_mut()?;
    d.embedded.insert(EMBEDDED.0.into(), Arc::new(bytes.clone()));
    d.embedded.insert(EMBEDDED.1.into(), Arc::new(index.clone().into_bytes()));
    // …and beside its file, for a drawing saved as DXF or DWG.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = s.state()?.path.clone() {
        let (png, idx) = sidecar(&path);
        crate::writefile::write(&png, bytes).map_err(|e| bad(cmd, format!("{}: {e}", png.display())))?;
        crate::writefile::write(&idx, index).map_err(|e| bad(cmd, format!("{}: {e}", idx.display())))?;
        if let Some(o) = out.as_object_mut() {
            o.insert("saved".into(), json!(png.display().to_string()));
        }
    }
    s.echo(format!("Baked {} of {} objects ({} kept), {} texels in {:.1} s.", r.baked, r.objects, r.kept, r.texels, r.seconds));
    let st = s.state_mut()?;
    st.lightmap = Some(Arc::new(lm));
    st.lightmap_tried = true;
    st.lightmap_rev += 1;
    s.touch();
    Ok(out)
}

struct BakeM;

impl Interactive for BakeM {
    fn name(&self) -> &'static str {
        "LIGHTBAKE"
    }
    fn prompt(&self, _: &Session) -> Prompt {
        Prompt::new("Enter bake quality", Accept::TEXT).kw(&["Draft", "Medium", "High", "Clear"]).default("Medium")
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let t = match i {
            Input::Cancel => return Ok(Step::Cancel),
            Input::Text(t) | Input::Keyword(t) => t.trim().to_ascii_lowercase(),
            _ => String::new(),
        };
        let p = match t.chars().next() {
            None | Some('m') => json!({ "quality": "medium" }),
            Some('d') => json!({ "quality": "draft" }),
            Some('h') => json!({ "quality": "high" }),
            Some('c') => json!({ "clear": true }),
            _ => {
                s.echo("Invalid option keyword.");
                return Ok(Step::Continue);
            }
        };
        if let Err(e) = run(s, &p) {
            s.echo(e.to_string());
        }
        Ok(Step::Done)
    }
}
