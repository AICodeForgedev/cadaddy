//! The walls' pieces: each built wall laid out from its wall type's layers (the partition legend)
//! — studs at their spacing with king, jack and cripple studs at the openings (each door's and
//! window's rough opening as the unit stands, not the gap the wall was built with), plates or tracks
//! cut to stock, headers and sills, fire blocking, backing behind what hangs on the wall,
//! masonry courses, a batt in each stud bay, sheathing and board sheets per face and layer with
//! the openings taken out, furring rows, corner bead, tape, joint compound, screws, paint per
//! coat on the faces that face a room, and the exterior finish layers ([`cladding`]).
//!
//! A built wall's mesh is the boxes `wallgen` made of it (its pieces between the openings, the
//! headers over them, the sills under windows), so its centreline, thickness, height and
//! openings are read back from them; side 1 is left of its centreline's direction.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_walk3d::{Assembly, AssemblyLayer, LayerSide};

mod cladding;
pub(super) mod heads;
pub(super) mod recut;

/// Most walls laid out (hostile models).
const MAX_WALLS: usize = 200_000;
/// Most studs, sheets or courses one wall gets.
const MAX_PER_WALL: usize = 5_000;

/// One box of a wall's mesh: centreline ends, thickness, bottom, top (sheet units).
#[derive(Clone, Copy, Debug)]
pub(super) struct WBox {
    pub a: Vec2,
    pub b: Vec2,
    pub t: f64,
    pub z0: f64,
    pub z1: f64,
}

/// The boxes `wallgen::add_box` made a mesh of (8 corners each); `None` when the mesh is not
/// made of such boxes (then its extents stand for one box along its longer side).
pub(super) fn boxes(m: &Mesh) -> Option<Vec<WBox>> {
    let v = &m.vertices;
    if v.is_empty() || !v.len().is_multiple_of(8) || m.faces.len() != v.len() / 8 * 6 {
        return None;
    }
    let mut out = Vec::with_capacity(v.len() / 8);
    for c in v.chunks(8) {
        let [p0, p1, p2, p3, q0, q1, q2, q3] = c else { return None };
        let flat = |a: &Vec3, b: &Vec3| (a.z - b.z).abs() < 1e-6;
        let above = |a: &Vec3, b: &Vec3| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6;
        if !(flat(p0, p1) && flat(p0, p2) && flat(p0, p3) && flat(q0, q1) && flat(q0, q2) && flat(q0, q3)) {
            return None;
        }
        if !(above(p0, q0) && above(p1, q1) && above(p2, q2) && above(p3, q3)) {
            return None;
        }
        let xy = |p: &Vec3| Vec2::new(p.x, p.y);
        let a = (xy(p0) + xy(p3)) * 0.5;
        let b = (xy(p1) + xy(p2)) * 0.5;
        let t = xy(p0).dist(xy(p3));
        if !(a.is_finite() && b.is_finite() && t.is_finite() && t > 0.0) {
            return None;
        }
        out.push(WBox { a, b, t, z0: p0.z.min(q0.z), z1: p0.z.max(q0.z) });
    }
    Some(out)
}

/// One box standing for a mesh that is not made of boxes: its extents along the longer side.
pub(super) fn extents_box(m: &Mesh) -> Option<WBox> {
    let pts: Vec<Vec3> = m.vertices.iter().copied().filter(|p| p.is_finite()).take(100_000).collect();
    let (mut lo, mut hi) =
        (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
    for p in &pts {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    if !(lo.is_finite() && hi.is_finite() && hi.z > lo.z) {
        return None;
    }
    let (dx, dy) = (hi.x - lo.x, hi.y - lo.y);
    let (a, b, t) = if dx >= dy {
        (Vec2::new(lo.x, (lo.y + hi.y) / 2.0), Vec2::new(hi.x, (lo.y + hi.y) / 2.0), dy)
    } else {
        (Vec2::new((lo.x + hi.x) / 2.0, lo.y), Vec2::new((lo.x + hi.x) / 2.0, hi.y), dx)
    };
    (t > 0.0 && a.dist(b) > 0.0).then_some(WBox { a, b, t, z0: lo.z, z1: hi.z })
}

/// An opening through a wall: along it from `s0` to `s1`, from `z0` up to `z1` (sheet units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hole {
    pub s0: f64,
    pub s1: f64,
    pub z0: f64,
    pub z1: f64,
}

impl Hole {
    fn overlap(&self, s0: f64, s1: f64, z0: f64, z1: f64) -> f64 {
        (self.s1.min(s1) - self.s0.max(s0)).max(0.0) * (self.z1.min(z1) - self.z0.max(z0)).max(0.0)
    }
}

/// A built wall read back: its axis (origin, direction, side 1's normal), length range,
/// thickness, floor and top, and openings.
#[derive(Clone, Debug)]
pub(super) struct Wall {
    pub handle: Handle,
    pub level: String,
    pub wall_type: String,
    pub o: Vec2,
    pub u: Vec2,
    pub n: Vec2,
    pub s0: f64,
    pub s1: f64,
    pub t: f64,
    pub zf: f64,
    pub zt: f64,
    pub holes: Vec<Hole>,
}

impl Wall {
    /// A point on the wall: `s` along it, `off` towards side 1 from its centreline.
    pub fn at(&self, s: f64, off: f64) -> Vec2 {
        self.o + self.u * s + self.n * off
    }
    /// A block along the wall from `s0` to `s1`, centred `off` towards side 1, `depth` across it.
    pub(super) fn block(&self, s0: f64, s1: f64, off: f64, depth: f64, z0: f64, z1: f64) -> Block {
        Block::new(self.at(s0, off), self.at(s1, off), depth, z0, z1)
    }
    fn len(&self) -> f64 {
        self.s1 - self.s0
    }
    /// Its end points on the centreline.
    pub fn ends(&self) -> [Vec2; 2] {
        [self.at(self.s0, 0.0), self.at(self.s1, 0.0)]
    }
}

/// Read a built wall back from its mesh.
pub(super) fn read_wall(e: &cadaddy_doc::Entity) -> Option<Wall> {
    let EntityKind::Mesh(own) = &e.kind else { return None };
    // The cuts of things set through it are no openings its layouts frame, and never change which
    // line it is read on (Q6989): its body as it stood before them.
    let filled = recut::layout_mesh(e);
    let m = filled.as_ref().unwrap_or(own);
    let bx = boxes(m).filter(|b| !b.is_empty()).or_else(|| extents_box(m).map(|b| vec![b]))?;
    let main = bx.iter().copied().max_by(|x, y| x.a.dist(x.b).total_cmp(&y.a.dist(y.b)))?;
    let len = main.a.dist(main.b);
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    let u = (main.b - main.a) * (1.0 / len);
    let n = u.perp();
    let o = main.a;
    // The boxes on its line (a header over the gap after a wall may stand on another line).
    let on: Vec<(f64, f64, f64, f64)> = bx
        .iter()
        .filter(|b| {
            let d = b.b - b.a;
            let l = d.len();
            let along = l < 1e-9 || (d.x * u.y - d.y * u.x).abs() / l < 0.02;
            along && ((b.a - o).dot(n)).abs() < main.t.max(b.t)
        })
        .map(|b| {
            let (sa, sb) = ((b.a - o).dot(u), (b.b - o).dot(u));
            (sa.min(sb), sa.max(sb), b.z0, b.z1)
        })
        .collect();
    let s0 = on.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
    let s1 = on.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
    let zf = on.iter().map(|r| r.2).fold(f64::INFINITY, f64::min);
    let zt = on.iter().map(|r| r.3).fold(f64::NEG_INFINITY, f64::max);
    if !(s0.is_finite() && s1 > s0 && zf.is_finite() && zt > zf) {
        return None;
    }
    let holes = holes_of(&on, s0, s1, zf, zt, main.t.max(1e-6));
    Some(Wall {
        handle: e.handle,
        level: super::super::bspec::made_level(e).unwrap_or_default(),
        // Its type now: a retype set on it outranks the one it was built as (Q6782).
        wall_type: super::wall_type_of(e),
        o,
        u,
        n,
        s0,
        s1,
        t: main.t,
        zf,
        zt,
        holes,
    })
}

/// Most points of a door's or window's body looked at.
const MAX_UNIT_PTS: usize = 512;
/// How far past a wall's face a door's or window's frame may stand and still be beside that wall
/// (its opening that wall's too), inches.
const UNIT_BAND_IN: f64 = 1.0;
/// A door or window is along a wall when its direction is within this sine of the wall's.
const UNIT_ALONG_SIN: f64 = 0.1;

/// A built door or window as the stud layout frames it (Q6727): its body's points, its box and
/// its frame's line ([`UnitLine`]): its deepest box (a jamb or head of its frame, wider across
/// the wall than its leaf or glass) as it stands now, else the door's opening as built, else its
/// extents.
pub(super) fn unit_of(e: &cadaddy_doc::Entity, part: &str) -> Option<InWall> {
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let deepest = boxes(m).and_then(|b| b.into_iter().max_by(|x, y| x.t.total_cmp(&y.t)));
    let (p, dir, half) = match deepest {
        Some(x) => ((x.a + x.b) * 0.5, x.b - x.a, x.t / 2.0),
        None => match super::super::wallgen::door_opening(e).filter(|_| part == "door") {
            Some([a, b]) => ((a + b) * 0.5, b - a, 0.0),
            None => extents_box(m).map(|x| ((x.a + x.b) * 0.5, x.b - x.a, x.t / 2.0))?,
        },
    };
    let len = dir.len();
    if !(len.is_finite() && len > 1e-9 && p.is_finite() && half.is_finite()) {
        return None;
    }
    let pts: Vec<Vec3> = m.vertices.iter().filter(|v| v.is_finite()).take(MAX_UNIT_PTS).copied().collect();
    let first = *pts.first()?;
    let (lo, hi) = pts.iter().fold((first, first), |(lo, hi), p| {
        (Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)), Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)))
    });
    Some(InWall { what: part.to_string(), pts, lo, hi, line: Some(UnitLine { p, u: dir * (1.0 / len), half }), frame: None })
}

/// A door or window at a wall ([`units_on`]): its frame's extent along the wall and up it, what it
/// is, and whether it stands in the wall (its frame's centreline inside the wall's body) or only
/// beside it (its frame against the wall's face: a second reading of the wall, a layer built
/// apart), where only an opening the wall is built with is its.
#[derive(Clone, Debug, PartialEq)]
struct AtWall {
    h: Hole,
    what: String,
    hosted: bool,
    /// How deep its frame stands in the wall's body, across it (sheet units).
    into: f64,
    /// A door's frame as its properties name it.
    frame: Option<String>,
    /// Its body's extents in plan (low, high corners).
    plan: (Vec2, Vec2),
}

/// The doors and windows at `w` (Q6727), sorted along it: those running along its line with
/// their frame in its body or against its face (as they stand now, moved or not). A door of the
/// wall it meets at a corner is that wall's. `k` drawing units an inch.
fn units_on(w: &Wall, units: &InWallIndex, k: f64) -> Vec<AtWall> {
    let reach = w.t / 2.0 + UNIT_BAND_IN * k;
    let [p, q] = w.ends();
    let pad = reach + 48.0 * k;
    let lo = Vec2::new(p.x.min(q.x) - pad, p.y.min(q.y) - pad);
    let hi = Vec2::new(p.x.max(q.x) + pad, p.y.max(q.y) + pad);
    let mut out: Vec<AtWall> = Vec::new();
    for it in units.near(&w.level, lo, hi).into_iter().take(MAX_THINGS) {
        let Some(l) = it.line else { continue };
        if (l.u.x * w.u.y - l.u.y * w.u.x).abs() > UNIT_ALONG_SIN || it.hi.z <= w.zf || it.lo.z >= w.zt {
            continue;
        }
        let d = (l.p - w.o).dot(w.n);
        if d.abs() > reach + l.half {
            continue;
        }
        // Its frame (and a leaf shut in it): the points within its depth of its line.
        let (mut a, mut b, mut n) = (f64::INFINITY, f64::NEG_INFINITY, 0usize);
        for v in &it.pts {
            let x = Vec2::new(v.x, v.y) - w.o;
            if (x.dot(w.n) - d).abs() <= l.half + 1e-6 * k.max(1.0) {
                let s = x.dot(w.u);
                a = a.min(s);
                b = b.max(s);
                n += 1;
            }
        }
        if n < 2 || b - a <= 2.0 * k || b <= w.s0 || a >= w.s1 {
            continue;
        }
        out.push(AtWall {
            h: Hole { s0: a, s1: b, z0: it.lo.z.max(w.zf), z1: it.hi.z.min(w.zt) },
            what: it.what.clone(),
            hosted: d.abs() <= w.t / 2.0,
            into: ((d + l.half).min(w.t / 2.0) - (d - l.half).max(-w.t / 2.0)).max(0.0),
            frame: it.frame.clone(),
            plan: (Vec2::new(it.lo.x, it.lo.y), Vec2::new(it.hi.x, it.hi.y)),
        });
    }
    out.sort_by(|x, y| x.h.s0.total_cmp(&y.h.s0));
    out
}

/// An opening the stud layout frames (Q6727): its rough opening along the wall and up it, and
/// what stands in it (a door or window; none: an opening the wall is built with that holds
/// neither, framed as built, a cased opening).
#[derive(Clone, Debug, PartialEq)]
struct Rough {
    h: Hole,
    unit: Option<String>,
    /// Why its rough opening is that much bigger than its unit (a door frame's rule).
    basis: Option<String>,
    /// How much narrower than its frame's rough opening it is framed: its jamb studs stand
    /// against the face of the wall its wall runs on to (Q6753), drawing units.
    clipped: f64,
}

/// The rough openings of `w` (Q6727): each door's and window's frame size plus its allowance
/// (`allow`: across its width, half each side; over its head; why), centred on it as it stands, a
/// door's from the floor; the wall's own openings that hold no door or window as they are built.
/// A wall opening that holds a unit is the unit's: the rest of it is framed as wall. Openings
/// nearer than `join` (no room for their jamb studs between them) are one.
fn rough_openings(w: &Wall, units: &[AtWall], allow: &dyn Fn(&AtWall) -> (f64, f64, Option<String>), join: f64, bounds: (f64, f64)) -> Vec<Rough> {
    let tol = (w.t * 0.05).max(1e-4);
    // A unit beside the wall frames only an opening the wall is built with.
    let units: Vec<&AtWall> = units.iter().filter(|x| x.hosted || w.holes.iter().any(|h| x.h.overlap(h.s0, h.s1, h.z0, h.z1) > 0.0)).collect();
    let mut out: Vec<Rough> = units
        .iter()
        .take(MAX_PER_WALL)
        .map(|x| {
            let (u, (aw, ah, basis)) = (&x.h, allow(x));
            Rough {
                h: Hole {
                    s0: (u.s0 - aw / 2.0).max(bounds.0),
                    s1: (u.s1 + aw / 2.0).min(bounds.1),
                    z0: if u.z0 <= w.zf + 2.0 * tol { w.zf } else { u.z0 },
                    z1: (u.z1 + ah).min(w.zt),
                },
                unit: Some(x.what.clone()),
                basis,
                clipped: 0.0,
            }
        })
        .collect();
    for h in w.holes.iter().take(MAX_PER_WALL) {
        if !units.iter().any(|x| x.h.overlap(h.s0, h.s1, h.z0, h.z1) > 0.0) {
            out.push(Rough { h: *h, unit: None, basis: None, clipped: 0.0 });
        }
    }
    out.retain(|o| o.h.s1 - o.h.s0 > tol && o.h.z1 - o.h.z0 > tol);
    out.sort_by(|x, y| x.h.s0.total_cmp(&y.h.s0));
    let mut merged: Vec<Rough> = Vec::new();
    for o in out {
        match merged.last_mut() {
            Some(l) if o.h.s0 < l.h.s1 + join => {
                l.h = Hole { s0: l.h.s0, s1: l.h.s1.max(o.h.s1), z0: l.h.z0.min(o.h.z0), z1: l.h.z1.max(o.h.z1) };
                if l.basis.is_none() {
                    l.basis = o.basis.clone();
                }
                if l.unit != o.unit {
                    l.unit = match (&l.unit, &o.unit) {
                        (Some(a), Some(b)) => Some(format!("{a} and {b}")),
                        (Some(a), None) | (None, Some(a)) => Some(a.clone()),
                        (None, None) => None,
                    };
                }
            }
            _ => merged.push(o),
        }
    }
    merged
}

/// The openings the boxes leave in the wall's face (`[s0, s1]` by `[zf, zt]`).
fn holes_of(rects: &[(f64, f64, f64, f64)], s0: f64, s1: f64, zf: f64, zt: f64, t: f64) -> Vec<Hole> {
    let tol = (t * 0.05).max(1e-4);
    let mut xs: Vec<f64> = rects.iter().flat_map(|r| [r.0, r.1]).chain([s0, s1]).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < tol);
    let mut cells: Vec<Hole> = Vec::new();
    for w in xs.windows(2).take(MAX_PER_WALL) {
        let [x0, x1] = w else { continue };
        if x1 - x0 < tol {
            continue;
        }
        let xm = (x0 + x1) / 2.0;
        let cover = geo::merge(rects.iter().filter(|r| r.0 <= xm && r.1 >= xm).map(|r| (r.2, r.3)).collect());
        let mut z = zf;
        for (lo, hi) in cover.iter().copied().chain(std::iter::once((zt, zt))) {
            if lo - z > tol {
                cells.push(Hole { s0: *x0, s1: *x1, z0: z, z1: lo.min(zt) });
            }
            z = z.max(hi);
        }
    }
    // Neighbouring cells of the same height are one opening.
    let mut out: Vec<Hole> = Vec::new();
    for c in cells {
        match out.last_mut() {
            Some(l) if (l.s1 - c.s0).abs() < tol && (l.z0 - c.z0).abs() < tol && (l.z1 - c.z1).abs() < tol => l.s1 = c.s1,
            _ => out.push(c),
        }
    }
    out.retain(|h| h.s1 - h.s0 > tol * 4.0 && h.z1 - h.z0 > tol * 4.0);
    out
}

/// A layer of the wall: its assembly layer and where it sits across the wall (its centre's
/// offset towards side 1 and its depth, sheet units).
pub(super) struct Placed<'a> {
    pub layer: &'a AssemblyLayer,
    pub off: f64,
    pub depth: f64,
}

/// The assembly's layers placed across a wall (side 1's face first), each its own thickness and
/// the build-up centred on the wall's centreline; cavity insulation shares its studs' place. A
/// layer is never scaled to fit the wall's body (Q6764: a 2x6 is 5½" and ⅝" board ⅝" in a body
/// drawn thinner; the wall build sets a typed wall's body to its legend's thickness).
pub(super) fn place_layers<'a>(asm: &'a Assembly, k: f64) -> Vec<Placed<'a>> {
    let total: f64 = asm.layers.iter().filter(|l| !l.in_cavity).map(|l| l.thickness_in.max(0.0)).sum::<f64>() * k;
    let mut c = total / 2.0;
    let mut out = Vec::new();
    let mut last_core: Option<(f64, f64)> = None;
    for l in asm.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS) {
        let depth = l.thickness_in.max(0.0) * k;
        if l.in_cavity {
            let (off, d) = last_core.unwrap_or((0.0, depth));
            out.push(Placed { layer: l, off, depth: d.min(depth.max(d)) });
            continue;
        }
        let off = c - depth / 2.0;
        c -= depth;
        if l.side == LayerSide::Core {
            last_core = Some((off, depth));
        }
        out.push(Placed { layer: l, off, depth });
    }
    out
}

/// The board layers of a side, its face first.
fn face_layers<'a, 'b>(placed: &'b [Placed<'a>], side: LayerSide, cats: &[&str]) -> Vec<&'b Placed<'a>> {
    let mut v: Vec<&Placed> = placed.iter().filter(|p| p.layer.side == side && cats.contains(&p.layer.category.as_str())).collect();
    if side == LayerSide::Side2 {
        v.reverse();
    }
    v
}

/// Inches a material's text begins with or names (`3 1/2" metal studs` → 3.5, `5/8"` → 0.625).
pub(super) fn text_inches(text: &str) -> Option<f64> {
    let t = text.replace(['”', '″'], "\"");
    let q = t.find('"')?;
    let head = t.get(..q)?.trim_end();
    let tail: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '/' || *c == ' ' || *c == '-' || *c == '.').collect();
    let s: String = tail.chars().rev().collect();
    let s = s.trim().replace('-', " ");
    super::docs::whole_and_fraction(&s).filter(|v| *v > 0.0 && *v < 100.0)
}

/// The spacing a text names (`@ 16" o.c.`, `24" OC`), inches.
pub(super) fn text_spacing(text: &str) -> Option<f64> {
    let up = text.to_ascii_uppercase().replace(['”', '″'], "\"");
    let i = up.find("O.C").or_else(|| up.find(" OC"))?;
    let before = up.get(..i)?.trim_end().trim_end_matches('"').trim_end();
    // The number just before it (`@ 16`, `channels 24`).
    let last: String =
        before.chars().rev().take_while(|c| c.is_ascii_digit() || matches!(c, '/' | ' ' | '.' | '-')).collect::<String>().chars().rev().collect();
    text_inches(&format!("{}\"", last.trim()))
}

/// A framing layer's depth: its thickness, else the size its text begins with.
pub(super) fn layer_depth(l: &AssemblyLayer) -> f64 {
    if l.thickness_in > 0.0 && l.thickness_in.is_finite() { l.thickness_in } else { text_inches(&l.material).unwrap_or(0.0) }
}

/// The gauge a text names (`20 ga`, `18 GA.`, `20 gauge`).
fn text_gauge(text: &str) -> Option<String> {
    let up = text.to_ascii_uppercase();
    let i = up.find(" GA").or_else(|| up.find("GA "))?;
    let head = up.get(..i)?.trim_end();
    let num: String = head.chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect();
    (!num.is_empty() && num.len() <= 2).then(|| format!("{num} ga"))
}

/// Whether a framing material is wood (else steel), by the rules' words.
pub(super) fn is_wood(r: &Rules, material: &str) -> bool {
    let up = format!(" {} ", material.to_ascii_uppercase());
    let wood = r.words("framing.wood_words").iter().any(|w| up.contains(w.as_str()));
    let steel = r.words("framing.steel_words").iter().any(|w| up.contains(w.as_str()));
    wood && !steel
}

/// A wood stud's name by its depth: 3 1/2" → 2x4.
fn lumber(depth_in: f64) -> String {
    let nominal = match depth_in {
        d if d <= 2.75 => 3,
        d if d <= 4.0 => 4,
        d if d <= 6.0 => 6,
        d if d <= 8.0 => 8,
        d if d <= 10.0 => 10,
        _ => 12,
    };
    format!("2x{nominal}")
}

/// A board's type by the rules' words in its material (`Type X`, `Moisture resistant`).
pub(super) fn board_type(r: &Rules, material: &str) -> String {
    let up = format!(" {} ", material.to_ascii_uppercase());
    for t in r.list("drywall.types") {
        let words: Vec<String> = t
            .get("words")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).collect())
            .unwrap_or_default();
        if words.iter().any(|w| up.contains(w.as_str())) {
            return t.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
        }
    }
    r.text("drywall.regular_type")
}

/// The R-value a material names (`R-13`, `R13`), if it names one.
pub(super) fn named_r_value(material: &str) -> Option<String> {
    let up = material.to_ascii_uppercase();
    let i = up
        .find("R-")
        .or_else(|| up.find("R "))
        .or_else(|| up.find('R').filter(|i| up.get(i + 1..i + 2).is_some_and(|c| c.chars().all(|c| c.is_ascii_digit()))))?;
    let num: String =
        up.get(i + 1..).unwrap_or_default().trim_start_matches(['-', ' ']).chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    (!num.is_empty() && num.parse::<f64>().is_ok_and(|v| v > 0.0 && v < 100.0)).then(|| format!("R-{num}"))
}

/// The R-value a material names (`R-13`, `R13`), else the rules' for the cavity depth.
pub(super) fn r_value(r: &Rules, material: &str, depth_in: f64) -> (String, Source) {
    if let Some(v) = named_r_value(material) {
        return (v, Source::computed());
    }
    for row in r.list("insulation.r_by_cavity_in") {
        let Some(a) = row.as_array() else { continue };
        let (Some(d), Some(v)) = (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_str)) else { continue };
        if depth_in <= d + 0.01 {
            return (v.to_string(), r.source("insulation.r_by_cavity_in"));
        }
    }
    (String::new(), r.source("insulation.r_by_cavity_in"))
}

/// A wall end's neighbours: how many walls meet it, and whether one runs on through it.
#[derive(Clone, Copy, Default)]
struct EndJoin {
    /// Another wall's end meets this end (an L corner).
    corner: bool,
    /// This end stops against another wall's face (a T).
    tee: bool,
    /// The wall meeting this end turns there (an outside or inside corner, not a straight
    /// continuation of this wall's line).
    bent: bool,
}

/// Each wall's two ends: what meets them (walls of one level).
fn joins(walls: &[Wall]) -> Vec<[EndJoin; 2]> {
    let mut out = vec![[EndJoin::default(); 2]; walls.len()];
    // A grid of end points and segments by cell.
    let cell = walls.iter().map(|w| w.t).fold(0.0f64, f64::max).max(1.0) * 4.0;
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, w) in walls.iter().enumerate() {
        let [a, b] = w.ends();
        let (k0, k1) = (key(Vec2::new(a.x.min(b.x), a.y.min(b.y))), key(Vec2::new(a.x.max(b.x), a.y.max(b.y))));
        if (k1.0 - k0.0 + 1).saturating_mul(k1.1 - k0.1 + 1) > 4_000 {
            continue;
        }
        for x in k0.0 - 1..=k1.0 + 1 {
            for y in k0.1 - 1..=k1.1 + 1 {
                grid.entry((x, y)).or_default().push(i);
            }
        }
    }
    for (i, w) in walls.iter().enumerate() {
        for (k, p) in w.ends().into_iter().enumerate() {
            let mut j = EndJoin::default();
            for &o in grid.get(&key(p)).into_iter().flatten() {
                let Some(ow) = walls.get(o).filter(|_| o != i) else { continue };
                let reach = (w.t + ow.t) / 2.0 + w.t.max(ow.t) * 0.5;
                let [oa, ob] = ow.ends();
                if oa.dist(p) < reach || ob.dist(p) < reach {
                    j.corner = true;
                    // More than 15 degrees off this wall's line.
                    j.bent |= (w.u.x * ow.u.y - w.u.y * ow.u.x).abs() > 0.26;
                } else {
                    let s = (p - ow.o).dot(ow.u);
                    let off = (p - ow.o).dot(ow.n).abs();
                    if s > ow.s0 && s < ow.s1 && off < reach {
                        j.tee = true;
                    }
                }
            }
            if let Some(slot) = out.get_mut(i).and_then(|x| x.get_mut(k)) {
                *slot = j;
            }
        }
    }
    out
}

/// Most walls of one type on one level looked at for pieces of one wall (Q6753).
const MAX_JOIN_BUCKET: usize = 4_000;
/// Most pieces framed as one wall.
const MAX_JOINED: usize = 64;
/// The widest gap between two pieces of a wall a door or window joins, feet.
const MAX_JOIN_GAP_FT: f64 = 40.0;

/// Pieces of one wall framed as one (Q6753): the plan stops a partition at a door's or window's
/// jambs, so the wall is built as pieces with the unit standing in the gap between them; the
/// field frames through it as one wall with an opening. `members` the pieces (indices into the
/// walls, the first the lead), `wall` the one wall along the lead's axis: from the first piece's
/// start to the last one's end, each piece's openings and each gap a full-height opening, the
/// door or window standing in it framed as in any wall. `spans` each member's extent along it,
/// `gaps` the gaps; `stops` its ends (at `s0`, at `s1`) run on to another wall's face across a
/// door or window ([`run_on`]): the opening's jack stands against that face.
#[derive(Clone, Debug)]
pub(super) struct Joined {
    pub members: Vec<usize>,
    pub wall: Wall,
    pub spans: Vec<(f64, f64)>,
    pub gaps: Vec<(f64, f64)>,
    pub stops: [bool; 2],
}

/// Whether `w`'s wall type has a framing layer (a stud layout of its own).
fn has_framing(sp: &BuildingSpec, w: &Wall) -> bool {
    sp.wall_types
        .iter()
        .find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type))
        .and_then(|t| t.assembly.as_ref())
        .is_some_and(|a| a.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS).any(|l| l.category.trim().eq_ignore_ascii_case("framing")))
}

/// Where `b`'s centreline runs along `a`'s axis (from, to), when the two are pieces of one wall
/// in line: the same level and type, parallel, on one line, of one thickness and height.
fn in_line(a: &Wall, b: &Wall, k: f64) -> Option<(f64, f64)> {
    if a.wall_type.is_empty() || !a.wall_type.eq_ignore_ascii_case(&b.wall_type) || !a.level.eq_ignore_ascii_case(&b.level) {
        return None;
    }
    let t = a.t.min(b.t);
    if (a.u.x * b.u.y - a.u.y * b.u.x).abs() > 0.02
        || ((b.o - a.o).dot(a.n)).abs() > t / 2.0
        || (a.t - b.t).abs() > 0.25 * a.t.max(b.t)
        || (a.zf - b.zf).abs() > 2.0 * k
        || (a.zt - b.zt).abs() > 2.0 * k
    {
        return None;
    }
    let [p, q] = b.ends();
    let (x, y) = ((p - a.o).dot(a.u), (q - a.o).dot(a.u));
    let (lo, hi) = (x.min(y), x.max(y));
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// Whether a door or window stands in the gap between `a` and `b` (pieces of one wall in line,
/// `b` from `lo` to `hi` along `a`): its frame in the wall's body, its middle in the gap, its frame
/// filling the gap to within `slack` a side.
fn unit_in_gap(a: &Wall, lo: f64, hi: f64, units: &InWallIndex, k: f64, slack: f64, owned: &dyn Fn(Vec2) -> bool) -> bool {
    let (g0, g1) = if lo >= a.s1 {
        (a.s1, lo)
    } else if hi <= a.s0 {
        (hi, a.s0)
    } else {
        return false;
    };
    if !(g1 > g0 && g1 - g0 <= MAX_JOIN_GAP_FT * 12.0 * k) {
        return false;
    }
    let span = Wall { s0: a.s0.min(lo), s1: a.s1.max(hi), holes: vec![Hole { s0: g0, s1: g1, z0: a.zf, z1: a.zt }], ..a.clone() };
    units_on(&span, units, k).iter().any(|x| {
        let mid = (x.h.s0 + x.h.s1) / 2.0;
        x.hosted && mid > g0 && mid < g1 && x.h.s0 <= g0 + slack && x.h.s1 >= g1 - slack && !owned(a.at(mid, 0.0))
    })
}

/// Whether the door or window at `p` (on `w`'s line) stands in the body of another wall of
/// `level` (indices into `walls`, those of `skip` aside) along that wall's line: it is that
/// wall's opening (a second reading of the wall, built apart from it), framed there.
fn owned_elsewhere(p: Vec2, w: &Wall, walls: &[Wall], level: &[usize], skip: &[usize], k: f64) -> bool {
    level.iter().filter(|i| !skip.contains(i)).filter_map(|i| walls.get(*i)).any(|o| {
        let d = p - o.o;
        let s = d.dot(o.u);
        (w.u.x * o.u.y - w.u.y * o.u.x).abs() <= 0.02 && d.dot(o.n).abs() <= o.t / 2.0 + k && s > o.s0 && s < o.s1
    })
}

/// The pieces of `walls` framed as one wall (Q6753): pieces in line with a door or window
/// standing in the gap between them (filling it to the rules' `framing.unit_gap_in` a side),
/// joined in chains; and a wall run on past its end across a door or window to the wall that
/// stops it there. Only walls `framed` (a type with framing) join or run on, each door or window
/// once.
pub(super) fn joined_walls(walls: &[Wall], units: &InWallIndex, r: &Rules, k: f64, framed: &dyn Fn(&Wall) -> bool) -> Vec<Joined> {
    let slack = r.num("framing.unit_gap_in", 3.0);
    if !(slack.is_finite() && slack >= 0.0) {
        return Vec::new();
    }
    let slack = slack.min(24.0) * k;
    let ret = r.num("framing.unit_return_in", 6.0);
    let ret = if ret.is_finite() { ret.clamp(0.0, 24.0) * k } else { slack };
    // The walls of each level (for what stops a wall, and what a door or window is another's).
    let mut by_level: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, w) in walls.iter().enumerate() {
        by_level.entry(w.level.to_ascii_uppercase()).or_default().push(i);
    }
    let mut buckets: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, w) in walls.iter().enumerate() {
        if !w.wall_type.is_empty() && framed(w) {
            buckets.entry((w.level.to_ascii_uppercase(), w.wall_type.to_ascii_uppercase())).or_default().push(i);
        }
    }
    // Union-find over the pairs joined.
    let mut parent: Vec<usize> = (0..walls.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        for _ in 0..=parent.len() {
            let p = parent.get(i).copied().unwrap_or(i);
            if p == i {
                break;
            }
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(i) {
                *slot = gp;
            }
            i = gp;
        }
        i
    }
    for idx in buckets.values() {
        let idx: Vec<usize> = idx.iter().copied().take(MAX_JOIN_BUCKET).collect();
        for (n, &i) in idx.iter().enumerate() {
            let Some(a) = walls.get(i) else { continue };
            for &j in idx.iter().skip(n + 1) {
                let Some(b) = walls.get(j) else { continue };
                let Some((lo, hi)) = in_line(a, b, k) else { continue };
                // Quick reject: further apart than any gap joined.
                if lo - a.s1 > MAX_JOIN_GAP_FT * 12.0 * k || a.s0 - hi > MAX_JOIN_GAP_FT * 12.0 * k {
                    continue;
                }
                let level = by_level.get(&a.level.to_ascii_uppercase()).map_or(&[][..], |v| v.as_slice());
                let owned = |p: Vec2| owned_elsewhere(p, a, walls, level, &[i, j], k);
                if unit_in_gap(a, lo, hi, units, k, slack, &owned) {
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if ri != rj
                        && let Some(slot) = parent.get_mut(ri.max(rj))
                    {
                        *slot = ri.min(rj);
                    }
                }
            }
        }
    }
    // Every wall is a group (most of one piece).
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..walls.len() {
        let ri = root(&mut parent, i);
        groups.entry(ri).or_default().push(i);
    }
    let mut out = Vec::new();
    // The doors and windows a run-on frames already (where they stand).
    let mut claimed: Vec<Vec2> = Vec::new();
    for (lead, rest) in groups {
        let mut members = vec![lead];
        members.extend(rest.into_iter().filter(|m| *m != lead));
        if members.len() > MAX_JOINED || !walls.get(lead).is_some_and(framed) {
            continue;
        }
        let Some(l) = walls.get(lead) else { continue };
        let along = |p: Vec2| (p - l.o).dot(l.u);
        let mut spans = Vec::new();
        let mut holes = Vec::new();
        for m in &members {
            let Some(w) = walls.get(*m) else { continue };
            let [p, q] = w.ends();
            let (x, y) = (along(p), along(q));
            spans.push((x.min(y), x.max(y)));
            for h in &w.holes {
                let (x, y) = (along(w.at(h.s0, 0.0)), along(w.at(h.s1, 0.0)));
                holes.push(Hole { s0: x.min(y), s1: x.max(y), z0: h.z0, z1: h.z1 });
            }
        }
        let mut sorted = spans.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut gaps = Vec::new();
        let mut reach = f64::NEG_INFINITY;
        for (a, b) in &sorted {
            if reach.is_finite() && *a > reach {
                gaps.push((reach, *a));
                holes.push(Hole { s0: reach, s1: *a, z0: l.zf, z1: l.zt });
            }
            reach = reach.max(*b);
        }
        let (Some(s0), true) = (sorted.first().map(|x| x.0), reach.is_finite()) else { continue };
        let mut wall = Wall { s0, s1: reach, holes, ..l.clone() };
        // A door or window past either end, up to another wall at its far jamb: the wall runs
        // on across it to that wall (a door beside a corner).
        let level = by_level.get(&l.level.to_ascii_uppercase()).map_or(&[][..], |v| v.as_slice());
        let others: Vec<&Wall> = level.iter().filter(|i| !members.contains(i)).filter_map(|i| walls.get(*i)).collect();
        let owned = |p: Vec2| owned_elsewhere(p, l, walls, level, &members, k);
        let mut stops = [false; 2];
        for high in [false, true] {
            if let Some(((a, b), at)) = run_on(&wall, high, &others, units, k, slack, ret.max(slack), &owned) {
                if claimed.iter().any(|c| c.dist(at) < slack.max(k)) {
                    continue;
                }
                claimed.push(at);
                wall.s0 = wall.s0.min(a);
                wall.s1 = wall.s1.max(b);
                wall.holes.push(Hole { s0: a, s1: b, z0: wall.zf, z1: wall.zt });
                gaps.push((a, b));
                if let Some(slot) = stops.get_mut(usize::from(high)) {
                    *slot = true;
                }
            }
        }
        if gaps.is_empty() {
            continue;
        }
        wall.holes.sort_by(|a, b| a.s0.total_cmp(&b.s0));
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.push(Joined { members, wall, spans, gaps, stops });
    }
    out
}

/// Where a ray from `o` along `dir` (a unit vector) first enters `w`'s body (its centreline's
/// length by its thickness), as a distance along the ray; none when it misses it.
fn ray_entry(o: Vec2, dir: Vec2, w: &Wall) -> Option<f64> {
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (axis, lo, hi) in [(w.u, w.s0, w.s1), (w.n, -w.t / 2.0, w.t / 2.0)] {
        let x0 = (o - w.o).dot(axis);
        let dx = dir.dot(axis);
        if dx.abs() < 1e-12 {
            if x0 < lo || x0 > hi {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo - x0) / dx, (hi - x0) / dx);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    (t0.is_finite() && t0 <= t1).then_some(t0)
}

/// The gap `w` runs on across past its end (`high`: past `s1`, else past `s0`) to stand a door or
/// window in (Q6753): one standing in line past the end (its near jamb within `slack` of it), its
/// far jamb from `slack` short of to `ret` (the return a door is set off a wall it meets) short of
/// another wall's body (one it meets at a corner or a tee, or one of another type in line),
/// nothing in between. A wall entered inside the unit's own body (a leaf drawn open, read as a
/// stub of wall) stops nothing; a unit standing in another wall's body (`owned`) is that wall's. Along `w`, from, to; and where the unit stands.
#[allow(clippy::too_many_arguments)]
fn run_on(
    w: &Wall,
    high: bool,
    others: &[&Wall],
    units: &InWallIndex,
    k: f64,
    slack: f64,
    ret: f64,
    owned: &dyn Fn(Vec2) -> bool,
) -> Option<((f64, f64), Vec2)> {
    let reach = MAX_JOIN_GAP_FT * 12.0 * k;
    let end = if high { w.s1 } else { w.s0 };
    let probe =
        if high { Wall { s1: w.s1 + reach, holes: Vec::new(), ..w.clone() } } else { Wall { s0: w.s0 - reach, holes: Vec::new(), ..w.clone() } };
    // The door or window past the end: its near and far jambs, as distances from the end.
    let unit = units_on(&probe, units, k)
        .into_iter()
        .filter(|x| x.hosted && !owned(w.at((x.h.s0 + x.h.s1) / 2.0, 0.0)))
        .map(|x| (if high { (x.h.s0 - end, x.h.s1 - end) } else { (end - x.h.s1, end - x.h.s0) }, x.plan))
        .filter(|((near, far), _)| near.abs() <= slack && *far > slack)
        .min_by(|a, b| a.0.0.abs().total_cmp(&b.0.0.abs()));
    let (unit, (plo, phi)) = unit?;
    // A wall the band enters inside the unit's own body is part of it (its leaf drawn open).
    let m = 0.5 * k;
    let in_body = |p: Vec2| p.x > plo.x + m && p.x < phi.x - m && p.y > plo.y + m && p.y < phi.y - m;
    // What stops the wall past the door: the nearest wall body its band runs into beyond the near
    // jamb (rays along its centreline and just outside its faces, for a wall ending at the corner).
    let dir = if high { w.u } else { w.u * -1.0 };
    let side = w.t / 2.0 + slack;
    let stop = others
        .iter()
        .flat_map(|o| {
            // A wall alongside is no stop beside this one's faces, only in its line.
            let crossing = (w.u.x * o.u.y - w.u.y * o.u.x).abs() > 0.26;
            [-side, 0.0, side].map(|off| {
                let from = w.at(end, off);
                if off == 0.0 || crossing { ray_entry(from, dir, o).filter(|t| !in_body(from + dir * *t)) } else { None }
            })
        })
        .flatten()
        .filter(|t| *t > unit.0.max(0.0) + 1e-6 * k)
        .fold(f64::INFINITY, f64::min);
    if !(stop.is_finite() && stop >= unit.1 - slack && stop <= unit.1 + ret) {
        return None;
    }
    let at = w.at(if high { end + (unit.0 + unit.1) / 2.0 } else { end - (unit.0 + unit.1) / 2.0 }, 0.0);
    Some((if high { (end, end + stop) } else { (end - stop, end) }, at))
}
/// Where another wall meets a wall's face (a tee, or a crossing the wall reader parted into
/// pieces), as the met wall's stud layout sees it: along it (`s`), the meeting wall's thickness.
#[derive(Clone, Copy, Debug)]
struct Meet {
    s: f64,
    width: f64,
}

/// How a wall's studs are laid (Q6792): the line it stands on (the walls on one line share one
/// stud module from the line's start), whether another piece of its line runs on past each end,
/// the walls meeting its face, what meets its ends, and the kind of wall it is for the packs.
pub(super) struct StudPlan<'a> {
    /// Where the wall's start stands along its line, the line's length, whether the wall runs
    /// against the line's direction; its line (0: the wall alone).
    line_start: f64,
    line_len: f64,
    reversed: bool,
    group: usize,
    runs_on: [bool; 2],
    meets: Vec<Meet>,
    /// What meets its ends (its faces' bead and tape go by it), and as its studs go by it (an end
    /// against another wall's face is a tee there, never a corner).
    jn: [EndJoin; 2],
    stud_jn: [EndJoin; 2],
    corner_mine: [bool; 2],
    kind: wallpacks::WallKind<'a>,
    /// Its ends (at `s0`, at `s1`) run on across a door or window to another wall's face (Q6753):
    /// an opening there has its jacks against that face.
    stops: [bool; 2],
    /// The walls near it on its level: where their bodies stand against its faces, its paint
    /// stops (Q6841).
    near: Vec<&'a Wall>,
}

impl<'a> StudPlan<'a> {
    /// A wall on its own: its own line, nothing meeting its face.
    fn alone(w: &'a Wall, jn: [EndJoin; 2], corner_mine: [bool; 2]) -> StudPlan<'a> {
        StudPlan {
            line_start: 0.0,
            line_len: w.len(),
            reversed: false,
            group: 0,
            runs_on: [false; 2],
            meets: Vec::new(),
            jn,
            stud_jn: jn,
            corner_mine,
            kind: wallpacks::WallKind { level: &w.level, storey: 1, storeys: &[], words: String::new() },
            stops: [false; 2],
            near: Vec::new(),
        }
    }
    /// A point `s` along the wall as a place along its line.
    fn line_p(&self, w: &Wall, s: f64) -> f64 {
        if self.reversed { self.line_start - (s - w.s0) } else { self.line_start + (s - w.s0) }
    }
    /// A place along its line as a point along the wall.
    fn line_s(&self, w: &Wall, p: f64) -> f64 {
        if self.reversed { w.s0 + (self.line_start - p) } else { w.s0 + (p - self.line_start) }
    }
}

/// Most cells one wall is put in when the walls meeting it are looked for (hostile models).
const MAX_MEET_CELLS: i64 = 4_000;

/// The walls meeting each wall's face (walls of one level): another wall's end at its face or in
/// it, away from its line's ends (an end there is a corner), on the piece of its line holding it
/// most inside. `lines`: the walls' lines ([`cladding::runs`]); `edge` the least way from a
/// line's end a meeting is a tee (sheet units, past the two walls' half thicknesses).
/// Each meeting comes with the meeting wall's end (its wall index and which end): a tee, not a
/// corner, for that wall.
fn meets(walls: &[Wall], idx: &[usize], lines: &[cladding::Run], edge: f64) -> Vec<(usize, Meet, (usize, usize))> {
    let get = |i: usize| idx.get(i).and_then(|x| walls.get(*x));
    let cell = idx.iter().filter_map(|i| walls.get(*i)).map(|w| w.t).fold(0.0f64, f64::max).max(1.0) * 4.0;
    let key = |p: Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for i in 0..idx.len() {
        let Some(w) = get(i) else { continue };
        let [a, b] = w.ends();
        let (k0, k1) = (key(Vec2::new(a.x.min(b.x), a.y.min(b.y))), key(Vec2::new(a.x.max(b.x), a.y.max(b.y))));
        if (k1.0 - k0.0 + 1).saturating_mul(k1.1 - k0.1 + 1) > MAX_MEET_CELLS {
            continue;
        }
        for x in k0.0 - 1..=k1.0 + 1 {
            for y in k0.1 - 1..=k1.1 + 1 {
                grid.entry((x, y)).or_default().push(i);
            }
        }
    }
    let line_len = |gi: usize, w: &Wall| lines.get(gi).filter(|l| l.group != 0).map_or(w.len(), |l| l.len);
    let line_p = |gi: usize, w: &Wall, s: f64| match lines.get(gi).filter(|l| l.group != 0) {
        Some(l) if l.reversed => l.start - (s - w.s0),
        Some(l) => l.start + (s - w.s0),
        None => s - w.s0,
    };
    let mut out = Vec::new();
    for bi in 0..idx.len() {
        let Some(b) = get(bi) else { continue };
        for (end, p) in b.ends().into_iter().enumerate() {
            // The piece holding the meeting most inside: (wall index, along it, margin).
            let mut best: Option<(usize, f64, f64)> = None;
            for &ai in grid.get(&key(p)).into_iter().flatten() {
                let Some(a) = get(ai).filter(|_| ai != bi) else { continue };
                if (a.u.x * b.u.y - a.u.y * b.u.x).abs() <= 0.26 {
                    continue;
                }
                if (p - a.o).dot(a.n).abs() > (a.t + b.t) / 2.0 {
                    continue;
                }
                let s = (p - a.o).dot(a.u);
                if s < a.s0 || s > a.s1 {
                    continue;
                }
                let Some(&gi) = idx.get(ai) else { continue };
                let lp = line_p(gi, a, s);
                let reach = edge + (a.t + b.t) / 2.0;
                if lp < reach || lp > line_len(gi, a) - reach {
                    continue;
                }
                let margin = (s - a.s0).min(a.s1 - s);
                if best.is_none_or(|x| margin > x.2 + 1e-9) {
                    best = Some((gi, s, margin));
                }
            }
            if let Some((gi, s, _)) = best {
                out.push((gi, Meet { s, width: b.t }, (idx.get(bi).copied().unwrap_or(usize::MAX), end)));
            }
        }
    }
    out
}

/// What each wall's stud plan is made of (Q6792), for [`Plans::of`]: the walls, what meets each
/// one's ends and which of them stop against another wall's face, the walls' lines and where each
/// stands along its line, the walls meeting each one's face, the storeys.
struct Plans<'a> {
    walls: &'a [Wall],
    end_joins: &'a [[EndJoin; 2]],
    tee_ends: &'a [[bool; 2]],
    lines: &'a [cladding::Run],
    on_line: &'a HashMap<usize, Vec<(usize, f64, f64)>>,
    meets: &'a [Vec<Meet>],
    near: &'a [Vec<usize>],
    /// The walls' bodies the walls near each one stand as ([`lay_walls`]).
    bodies: &'a [Wall],
    storeys: &'a [String],
    k: f64,
}

impl<'a> Plans<'a> {
    /// The stud plan of wall `i` (of type `wt`).
    fn of(&self, i: usize, wt: &cadaddy_walk3d::WallType) -> Option<StudPlan<'a>> {
        let w = self.walls.get(i)?;
        let jn = self.end_joins.get(i).copied().unwrap_or_default();
        // A corner's bead and tape go with the first of its two walls.
        let corner_mine = |end: usize| -> bool {
            let p = w.ends().get(end).copied().unwrap_or(w.o);
            !self.walls.iter().take(i).any(|o| o.level.eq_ignore_ascii_case(&w.level) && o.ends().iter().any(|q| q.dist(p) < (w.t + o.t)))
        };
        let line = self.lines.get(i).copied().unwrap_or_default();
        // An end standing against another wall's face is a tee there, not a corner (the met
        // wall's pieces may end there too).
        let mut stud_jn = jn;
        for (end, j) in stud_jn.iter_mut().enumerate() {
            if self.tee_ends.get(i).and_then(|t| t.get(end)).copied().unwrap_or(false) {
                j.corner = false;
                j.bent = false;
                j.tee = true;
            }
        }
        let mut plan = StudPlan::alone(w, jn, [corner_mine(0), corner_mine(1)]);
        plan.stud_jn = stud_jn;
        if line.group != 0 {
            plan.line_start = line.start;
            plan.line_len = line.len;
            plan.reversed = line.reversed;
            plan.group = line.group;
            let f = 1.5 * self.k;
            for (end, s) in [w.s0, w.s1].into_iter().enumerate() {
                // Another piece of the line reaches this end (overlapping or butting it) and runs
                // on past it, the way off the wall.
                let p = plan.line_p(w, s);
                let out_dir = (plan.line_p(w, s + if end == 0 { -1.0 } else { 1.0 }) - p).signum();
                let on = self.on_line.get(&line.group).is_some_and(|v| {
                    v.iter().any(|(j, a, b)| *j != i && if out_dir < 0.0 { *a < p - f && *b >= p - f } else { *b > p + f && *a <= p + f })
                });
                if let Some(slot) = plan.runs_on.get_mut(end) {
                    *slot = on;
                }
            }
        }
        plan.meets = self.meets.get(i).cloned().unwrap_or_default();
        plan.near = self.near.get(i).map(|v| v.iter().filter_map(|j| self.bodies.get(*j)).collect()).unwrap_or_default();
        plan.kind = wallpacks::WallKind {
            level: &w.level,
            storey: self.storeys.iter().position(|l| l.eq_ignore_ascii_case(&w.level)).map_or(1, |p| p + 1),
            storeys: self.storeys,
            words: type_words(wt),
        };
        Some(plan)
    }

    /// The stud plan of the wall `j` framed as one through its pieces (Q6753), from its pieces'
    /// plans: a layout of its own from its start; the walls meeting any piece's face; each end as
    /// the piece ending there has it, an end run on to another wall's face a tee against it.
    fn of_joined(&self, j: &'a Joined, wt: &cadaddy_walk3d::WallType) -> Option<StudPlan<'a>> {
        let jw = &j.wall;
        let lead = self.of(*j.members.first()?, wt)?;
        let mut plan = StudPlan::alone(jw, lead.jn, lead.corner_mine);
        plan.kind = lead.kind;
        let mut meets: Vec<Meet> = Vec::new();
        let tol = 0.5 * self.k;
        for m in &j.members {
            let (Some(mw), Some(mp)) = (self.walls.get(*m), self.of(*m, wt)) else { continue };
            for x in mp.meets.iter().take(MAX_PER_WALL) {
                let s = (mw.at(x.s, 0.0) - jw.o).dot(jw.u);
                if meets.len() < MAX_PER_WALL && s > jw.s0 && s < jw.s1 {
                    meets.push(Meet { s, width: x.width });
                }
            }
            // The piece's ends at the joined wall's ends: their joins, corners and run-on.
            for (pe, p) in mw.ends().into_iter().enumerate() {
                let s = (p - jw.o).dot(jw.u);
                for (je, at) in [jw.s0, jw.s1].into_iter().enumerate() {
                    if (s - at).abs() > tol || j.stops.get(je).copied().unwrap_or(false) {
                        continue;
                    }
                    let pick = |v: [EndJoin; 2]| v.get(pe).copied().unwrap_or_default();
                    if let (Some(a), Some(b)) = (plan.jn.get_mut(je), plan.stud_jn.get_mut(je)) {
                        *a = pick(mp.jn);
                        *b = pick(mp.stud_jn);
                    }
                    if let (Some(a), Some(b)) = (plan.corner_mine.get_mut(je), plan.runs_on.get_mut(je)) {
                        *a = mp.corner_mine.get(pe).copied().unwrap_or(true);
                        *b = mp.runs_on.get(pe).copied().unwrap_or(false);
                    }
                }
            }
        }
        for (je, stop) in j.stops.iter().enumerate() {
            if !*stop {
                continue;
            }
            let tee = EndJoin { corner: false, tee: true, bent: false };
            if let (Some(a), Some(b), Some(c)) = (plan.jn.get_mut(je), plan.stud_jn.get_mut(je), plan.runs_on.get_mut(je)) {
                *a = tee;
                *b = tee;
                *c = false;
            }
        }
        meets.sort_by(|a, b| a.s.total_cmp(&b.s));
        plan.meets = meets;
        plan.stops = j.stops;
        Some(plan)
    }
}

/// A wall framed as one through its pieces (Q6753) and what its framing is laid with: the
/// pieces' plans, the girder packs on each piece, the framing over its level, the head rule.
struct Joint<'a, 'b> {
    j: &'a Joined,
    plans: &'b Plans<'a>,
    packs: &'b [Vec<super::bearings::Pack>],
    over: &'b heads::Over,
    head_rule: &'b heads::HeadRule,
}

/// A wall's framing as laid: its studs (along the wall, their pieces), the stud's width along the
/// wall and the plates' heights (bottom, top).
pub(super) type Framed = (Vec<(f64, usize)>, f64, (f64, f64));

/// The framing of pieces of one wall framed as one (Q6753), laid once along the joined wall: each
/// framing piece belongs to the wall piece it stands in (one in a gap to the nearer piece) and one
/// in a gap says why it is there. It keeps one stud a place with the other pieces of its pieces'
/// lines (`laid`, Q6792). Each member's framing, along that member.
#[allow(clippy::too_many_arguments)]
fn frame_joined(
    jp: &Joint,
    wt: &cadaddy_walk3d::WallType,
    asm: &Assembly,
    r: &Rules,
    ctx: &Ctx,
    k: f64,
    batch: &mut Batch,
    want: &dyn Fn(&str) -> bool,
    laid: &mut HashMap<(usize, i64), Vec<(f64, f64, f64)>>,
) -> HashMap<usize, Framed> {
    let (j, walls) = (jp.j, jp.plans.walls);
    let mut out = HashMap::new();
    let Some(plan) = jp.plans.of_joined(j, wt) else { return out };
    let facing = facing_of(&j.wall, asm, ctx);
    let flipped = Wall { n: -j.wall.n, ..j.wall.clone() };
    let w = if facing == Facing::Turned { &flipped } else { &j.wall };
    // Its framing stops under the floor or roof framing over it (Q6768).
    let top = heads::framing_top(w, heads::to_structure(asm), jp.over, jp.head_rule, k);
    let framed_wall = top.as_ref().map(|t| heads::with_top(w, t.z));
    let wf = framed_wall.as_ref().unwrap_or(w);
    let src = type_source(wt, asm);
    let placed = place_layers(asm, k);
    let base = piece_base(w, wt, asm, &src);
    let first = batch.pieces.len();
    // The girder stud packs of every piece, laid along the one wall (Q6754).
    let pk: Vec<super::bearings::Pack> = j.members.iter().filter_map(|m| jp.packs.get(*m)).flatten().cloned().collect();
    // The pieces' lines (Q6792): the studs their other pieces stood, along the joined wall.
    let member_plans: Vec<(&Wall, StudPlan)> =
        j.members.iter().filter_map(|m| Some((walls.get(*m)?, jp.plans.of(*m, wt)?))).filter(|(_, p)| p.group != 0).collect();
    let mut studs: Vec<(f64, usize)> = Vec::new();
    let (mut f, mut ph) = (0.0, (0.0, 0.0));
    for pl in placed.iter().filter(|p| p.layer.category == "framing") {
        if !want("framing") && !want("insulation") {
            break;
        }
        let key = (pl.off / k * 8.0).round() as i64;
        let mut seen: Vec<usize> = Vec::new();
        let mut here: Vec<(f64, f64, f64)> = Vec::new();
        for (mw, mp) in &member_plans {
            if seen.contains(&mp.group) {
                continue;
            }
            seen.push(mp.group);
            for (p, a, b) in laid.get(&(mp.group, key)).into_iter().flatten().take(MAX_PER_WALL) {
                let s = (mw.at(mp.line_s(mw, *p), 0.0) - wf.o).dot(wf.u);
                here.push((plan.line_p(wf, s), *a, *b));
            }
        }
        let (s, fw, h) = frame(wf, wt, asm, pl, r, ctx, k, ctx.upf, batch, &base, &src, want("framing"), &pk, &plan, &mut here);
        // What it stood, kept on each piece's line for the line's other pieces.
        let (z0, z1) = (wf.zf + h.0, wf.zt - h.1);
        let mut kept: Vec<usize> = Vec::new();
        for (mw, mp) in &member_plans {
            if kept.contains(&mp.group) {
                continue;
            }
            kept.push(mp.group);
            let v = laid.entry((mp.group, key)).or_default();
            for (x, _) in s.iter().take(MAX_PER_WALL) {
                if v.len() >= 50 * MAX_PER_WALL {
                    break;
                }
                let sm = (wf.at(*x, 0.0) - mw.o).dot(mw.u);
                v.push((mp.line_p(mw, sm), z0, z1));
            }
        }
        if studs.is_empty() {
            studs = s;
            f = fw;
            ph = h;
        }
    }
    mark_top_plates(batch, first, top.as_ref(), wf, w.zt, r, k);
    // Each piece to its wall piece, by where it stands along the joined wall.
    let gap_src = r.source("framing.unit_gap_in");
    let mut handles: Vec<(Handle, (f64, f64))> = Vec::new();
    for (m, span) in j.members.iter().zip(&j.spans) {
        if let Some(mw) = walls.get(*m) {
            handles.push((mw.handle, *span));
        }
    }
    let dist = |s: f64, (a, b): (f64, f64)| {
        if s < a {
            a - s
        } else if s > b {
            s - b
        } else {
            0.0
        }
    };
    for p in batch.pieces.iter_mut().skip(first) {
        let Some(b) = p.blocks.first() else { continue };
        let s = ((b.a + b.b) * 0.5 - w.o).dot(w.u);
        if let Some((h, _)) = handles.iter().min_by(|x, y| dist(s, x.1).total_cmp(&dist(s, y.1))) {
            p.host = Some(*h);
        }
        let in_gap = j.gaps.iter().any(|(g0, g1)| {
            let (x, y) = ((b.a - w.o).dot(w.u), (b.b - w.o).dot(w.u));
            x.max(y) > *g0 + 1e-6 && x.min(y) < *g1 - 1e-6
        });
        if in_gap && p.extra.len() < 64 {
            p.extra.push((
                "framed_through",
                "a door or window between two pieces of this wall, or between its end and the wall stopping it: framed as one wall with an opening"
                    .into(),
                gap_src.clone(),
            ));
        }
    }
    // Each member's studs along it.
    for m in &j.members {
        let Some(mw) = walls.get(*m) else { continue };
        let mut mine: Vec<(f64, usize)> =
            studs.iter().map(|(s, i)| ((w.at(*s, 0.0) - mw.o).dot(mw.u), *i)).filter(|(s, _)| *s >= mw.s0 - f && *s <= mw.s1 + f).collect();
        mine.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.insert(*m, (mine, f, ph));
    }
    out
}

/// Which way `w`'s layers are laid out: an exterior wall's side 1 is its outside, so one drawn the
/// other way round (side 1 towards a room, side 2 towards none) is laid out turned, its exterior
/// layers away from the rooms.
fn facing_of(w: &Wall, asm: &Assembly, ctx: &Ctx) -> Facing {
    facing_by(w, asm, ctx.upf, &|level, p| ctx.room_at(level, p).is_some())
}

/// [`facing_of`] with the rooms looked up by `room_at` (whether a level has a room at a point).
pub(super) fn facing_by(w: &Wall, asm: &Assembly, upf: f64, room_at: &dyn Fn(&str, Vec2) -> bool) -> Facing {
    let faces_room = |sign: f64| [0.25, 0.5, 0.75].iter().any(|f| room_at(&w.level, w.at(w.s0 + (w.s1 - w.s0) * f, sign * (w.t / 2.0 + 1.5 * upf))));
    match (asm.external, faces_room(1.0), faces_room(-1.0)) {
        (true, true, false) => Facing::Turned,
        (true, true, true) => Facing::RoomsBothSides,
        _ => Facing::AsDrawn,
    }
}

/// Whether the outside face's layers over the framing run on over the floor or roof framing the
/// wall stops under (Q6865): an exterior type with its outside face (side 1, turned so) facing
/// no room, unless the rules turn it off (`framing.exterior_over_framing`).
fn outside_over_framing(asm: &Assembly, facing: Facing, r: &Rules) -> bool {
    asm.external && facing != Facing::RoomsBothSides && r.get("framing.exterior_over_framing").and_then(Value::as_bool) != Some(false)
}

/// The pieces from `from` on that run up past `cut_top` (the framing's top, sheet units) over the
/// framing there: each says how far (`over_framing_in`) and why (Q6865).
fn mark_over_framing(batch: &mut Batch, from: usize, cut_top: f64, k: f64, r: &Rules) {
    let tol = 0.05 * k;
    for p in batch.pieces.iter_mut().skip(from) {
        let top = p.blocks.iter().map(|b| b.z1).fold(f64::NEG_INFINITY, f64::max);
        if top.is_finite() && top > cut_top + tol {
            let inches = ((top - cut_top) / k.max(1e-9) * 100.0).round() / 100.0;
            p.extra.push(("over_framing_in", num_text(inches), r.source("framing.exterior_over_framing")));
        }
    }
}

/// What every piece of `w` carries: its wall (the host) and the wall's type and fire rating.
fn piece_base<'a>(w: &'a Wall, wt: &'a cadaddy_walk3d::WallType, asm: &Assembly, src: &'a Source) -> impl Fn(Piece) -> Piece + 'a {
    let rating = asm.fire_rating.clone().unwrap_or_default();
    // The pieces of a derived build-up are derived, with its basis (Q6712).
    let derived = super::super::wallbuildup::is_derived(asm).then(|| asm.source.trim_start_matches(super::super::wallbuildup::DERIVED).to_string());
    move |p: Piece| -> Piece {
        let mut p = p;
        p.host = Some(w.handle);
        if p.derived.is_none()
            && p.inferred.is_none()
            && let Some(b) = &derived
        {
            p.derived = Some(b.clone());
        }
        p.extra.push(("wall_type", wt.name.clone(), src.clone()));
        if !rating.is_empty() {
            p.extra.push(("fire_rating", rating.clone(), src.clone()));
        }
        p
    }
}

/// The top plates laid from `from` on keep the head as drawn (`design_top`) beside the `top` they
/// are framed to, and why (Q6768). `wf` the wall as framed.
fn mark_top_plates(batch: &mut Batch, from: usize, top: Option<&heads::Top>, wf: &Wall, design_top: f64, r: &Rules, k: f64) {
    let Some(t) = top else { return };
    let rule = r.source("framing.plate_under_framing");
    let inches = |z: f64| num_text(((z - wf.zf) / k * 100.0).round() / 100.0);
    for p in batch.pieces.iter_mut().skip(from) {
        if matches!(p.kind, "plate" | "track") && p.extra.iter().any(|x| x.0 == "role" && x.1 == "top") {
            p.extra.push(("design_top_in", inches(design_top), Source::computed()));
            p.extra.push(("top_in", inches(t.z), Source::computed()));
            p.extra.push(("top_by", t.why.clone(), rule.clone()));
        }
    }
}

/// The words of a wall type the packs are matched by: its mark, legend description and notes, and
/// `EXTERIOR` for an exterior type.
fn type_words(wt: &cadaddy_walk3d::WallType) -> String {
    let mut t = vec![wt.name.clone()];
    if let Some(a) = wt.assembly.as_ref() {
        t.push(a.tag.clone());
        t.push(a.description.clone());
        t.extend(a.notes.iter().take(16).cloned());
        if a.external {
            t.push("EXTERIOR".into());
        }
    }
    let up = t.join(" ").chars().take(2_000).collect::<String>().to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    format!(" {} ", words.join(" "))
}

/// Lay out every built wall's pieces.
pub(super) fn lay_out(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, batch: &mut Batch, want: &dyn Fn(&str) -> bool) {
    let k = ctx.upf / 12.0;
    let walls: Vec<Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| read_wall(e))
        .take(MAX_WALLS)
        .collect();
    // The stud packs under the girders bearing on the walls (Q6754).
    let packs = if want("framing") || want("insulation") { super::bearings::packs(d, sp, r, ctx.upf, &walls, batch) } else { Vec::new() };
    // The floors' and roof's framing over the walls (Q6768).
    let members =
        if want("framing") || want("insulation") || want("drywall") || want("finishes") { super::framing_members(d, sp) } else { Vec::new() };
    let levels: BTreeSet<String> = walls.iter().map(|w| w.level.clone()).chain(ctx.ceilings.iter().map(|c| c.level.clone())).collect();
    let overs = heads::Overs::new(d, sp, members, &levels, ctx.upf);
    // The ceilings over the walls' faces: where each face's board and paint stop (Q6777).
    let look = if want("drywall") || want("finishes") { Look::of(d, sp, r, ctx, &overs, k) } else { Look::default() };
    lay_walls(&walls, sp, r, ctx, batch, want, &packs, &overs, &look);
}

/// Lay out the pieces of `walls` (built walls read back): `packs` the stud packs under the
/// girders bearing on each (Q6754), `overs` the floors' and roof's framing over them (Q6768),
/// `look` the ceilings over their faces (Q6777).
#[allow(clippy::too_many_arguments)]
fn lay_walls(
    walls: &[Wall],
    sp: &BuildingSpec,
    r: &Rules,
    ctx: &Ctx,
    batch: &mut Batch,
    want: &dyn Fn(&str) -> bool,
    packs: &[Vec<super::bearings::Pack>],
    overs: &heads::Overs,
    look: &Look,
) {
    let k = ctx.upf / 12.0;
    // The ends of each level's walls.
    let mut by_level: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, w) in walls.iter().enumerate() {
        by_level.entry(w.level.to_ascii_uppercase()).or_default().push(i);
    }
    let mut end_joins: Vec<[EndJoin; 2]> = vec![[EndJoin::default(); 2]; walls.len()];
    for idx in by_level.values() {
        let lw: Vec<Wall> = idx.iter().filter_map(|i| walls.get(*i).cloned()).collect();
        for (j, jn) in joins(&lw).into_iter().enumerate() {
            if let Some(slot) = idx.get(j).and_then(|i| end_joins.get_mut(*i)) {
                *slot = jn;
            }
        }
    }
    // The building's lowest floor: a wall standing on it has its screed at the foundation plate.
    let ground_z = walls.iter().map(|w| w.zf).fold(f64::INFINITY, f64::min);
    // The straight runs of the walls with finish layers (their control joints follow the run).
    let clad: Vec<bool> = walls
        .iter()
        .map(|w| {
            sp.wall_types
                .iter()
                .find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type))
                .and_then(|t| t.assembly.as_ref())
                .is_some_and(|a| {
                    a.layers
                        .iter()
                        .any(|l| l.side != LayerSide::Core && !cladding::LAID_ELSEWHERE.contains(&l.category.trim().to_ascii_lowercase().as_str()))
                })
        })
        .collect();
    let runs = cladding::runs(walls, &clad);
    // The stud layout's lines (Q6792): the walls on one line (the pieces a crossing wall parts a
    // wall into) share one stud module from the line's start; the walls meeting each one's face
    // take an intersection pack in it; the storeys, lowest first, for the packs' storey bands.
    let lines = cladding::runs(walls, &vec![true; walls.len()]);
    let storeys = wallpacks::storeys(&walls.iter().map(|w| (w.level.clone(), w.zf)).collect::<Vec<_>>());
    let mut wall_meets: Vec<Vec<Meet>> = vec![Vec::new(); walls.len()];
    let mut tee_ends: Vec<[bool; 2]> = vec![[false; 2]; walls.len()];
    for idx in by_level.values() {
        for (i, m, (b, end)) in meets(walls, idx, &lines, 1.5 * k) {
            if let Some(v) = wall_meets.get_mut(i).filter(|v| v.len() < MAX_PER_WALL) {
                v.push(m);
            }
            if let Some(slot) = tee_ends.get_mut(b).and_then(|t| t.get_mut(end)) {
                *slot = true;
            }
        }
    }
    // Each line's walls: where each stands along it, for the ends another piece runs on past.
    let mut on_line: HashMap<usize, Vec<(usize, f64, f64)>> = HashMap::new();
    for (i, (w, l)) in walls.iter().zip(&lines).enumerate() {
        if l.group != 0 {
            let (a, b) = (l.start, if l.reversed { l.start - w.len() } else { l.start + w.len() });
            on_line.entry(l.group).or_default().push((i, a.min(b), a.max(b)));
        }
    }
    // The studs each line's walls stood, along the line, by framing layer: one stud a place.
    let mut laid: HashMap<(usize, i64), Vec<(f64, f64, f64)>> = HashMap::new();
    // Each wall's framing stops under the floor or roof framing over it (Q6768; the rule off: as
    // drawn, and still checked against it).
    let head_rule = heads::HeadRule::of(r, k);
    // Pieces of one wall with a door or window standing between them, or a wall run on across one
    // to the wall stopping it: framed as one wall (Q6753).
    let joined =
        if want("framing") || want("insulation") { joined_walls(walls, &ctx.units, r, k, &|w: &Wall| has_framing(sp, w)) } else { Vec::new() };
    let mut joined_of: HashMap<usize, usize> = HashMap::new();
    for (g, j) in joined.iter().enumerate() {
        for m in &j.members {
            joined_of.insert(*m, g);
        }
    }
    let mut joined_framed: HashMap<usize, Framed> = HashMap::new();
    let mut framed_through = 0usize;
    // The walls near each one: their bodies part its faces' paint (Q6841) and stop its faces'
    // layers at an end against one (Q6970). A wall's body there is as thick as its layers built up
    // (centred on its line) where they are thicker than its body as drawn.
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); walls.len()];
    let bodies: Vec<Wall> = walls
        .iter()
        .map(|w| {
            let built = sp
                .wall_types
                .iter()
                .find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type))
                .and_then(|t| t.assembly.as_ref())
                .map_or(0.0, |a| a.layers.iter().filter(|l| !l.in_cavity).map(|l| l.thickness_in.max(0.0)).sum::<f64>() * k);
            Wall { t: if built.is_finite() { w.t.max(built) } else { w.t }, holes: Vec::new(), ..w.clone() }
        })
        .collect();
    if want("finishes") || want("drywall") || want("framing") || want("insulation") {
        for idx in by_level.values() {
            for (i, v) in near_walls(&bodies, idx, 1.0 * k) {
                if let Some(slot) = near.get_mut(i) {
                    *slot = v;
                }
            }
        }
    }
    let plans = Plans {
        walls,
        end_joins: &end_joins,
        tee_ends: &tee_ends,
        lines: &lines,
        on_line: &on_line,
        meets: &wall_meets,
        near: &near,
        bodies: &bodies,
        storeys: &storeys,
        k,
    };
    let mut tops = Tops::default();
    let mut untyped = 0usize;
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    let mut no_layers: BTreeSet<String> = BTreeSet::new();
    let mut framed_twice: BTreeMap<String, usize> = BTreeMap::new();
    let (mut turned, mut both) = (0usize, 0usize);
    for (i, w) in walls.iter().enumerate() {
        // Following an edit: only the walls it touched (Q6816).
        if !ctx.lays_wall(w.handle) {
            continue;
        }
        let Some(wt) = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type)) else {
            if w.wall_type.is_empty() {
                untyped += 1;
            } else if unknown.len() < 64 || unknown.contains_key(&w.wall_type) {
                *unknown.entry(w.wall_type.clone()).or_default() += 1;
            }
            continue;
        };
        let Some(asm) = wt.assembly.as_ref().filter(|a| !a.layers.is_empty()) else {
            no_layers.insert(wt.name.clone());
            continue;
        };
        if asm.duplicate_framing().is_some() {
            *framed_twice.entry(wt.name.clone()).or_default() += 1;
        }
        let ground = w.zf <= ground_z + ctx.upf;
        let run = runs.get(i).copied().unwrap_or_default();
        let pk = packs.get(i).map_or(&[][..], Vec::as_slice);
        let over = overs.of(&w.level);
        let top = heads::framing_top(w, heads::to_structure(asm), over, &head_rule, k);
        tops.count(w, top.as_ref(), over, k);
        let first = batch.pieces.len();
        let Some(plan) = plans.of(i, wt) else { continue };
        // A piece of a wall framed as one (Q6753): the whole wall framed at its first piece.
        let framed = match joined_of.get(&i).and_then(|g| joined.get(*g)) {
            Some(j) => {
                if j.members.first() == Some(&i) {
                    let jp = Joint { j, plans: &plans, packs, over, head_rule: &head_rule };
                    joined_framed.extend(frame_joined(&jp, wt, asm, r, ctx, k, batch, want, &mut laid));
                    framed_through += j.gaps.len();
                }
                Some(joined_framed.remove(&i).unwrap_or_default())
            }
            None => None,
        };
        match lay_wall_planned(w, top.as_ref(), wt, asm, r, ctx, k, batch, want, &plan, ground, run, pk, look, &mut laid, framed) {
            Facing::Turned => turned += 1,
            Facing::RoomsBothSides => both += 1,
            Facing::AsDrawn => {}
        }
        tops.check(batch.pieces.get(first..).unwrap_or(&[]), over, k);
    }
    tops.report(r, batch);
    if want("drywall") && look.on {
        board_tops_report(look, batch);
    }
    // What the stud layout set its studs beside or framed round (Q6623), and what it couldn't.
    let tallied = |pre: &str| -> String {
        batch.tally.iter().filter_map(|(k, n)| k.strip_prefix(pre).map(|w| format!("{n} {w}"))).collect::<Vec<_>>().join(", ")
    };
    let (moved, framed, stuck) = (tallied("moved:"), tallied("framed:"), tallied("stuck:"));
    let no_room = tallied("pack:");
    if !no_room.is_empty() {
        batch.missing.insert(
            "girder packs with no room".into(),
            format!("girder stud packs not laid ({no_room}): the bearing is over an opening (its header carries the point load) or the wall is too short; for the engineer"),
        );
    }
    if framed_through > 0 {
        batch.notes.push(format!(
            "{framed_through} doors and windows standing between two pieces of a wall, or between a wall's end and the wall stopping it, framed as openings in one wall (plates across, kings, jacks, header, cripples): {}",
            r.source_text("framing.unit_gap_in")
        ));
    }
    if !moved.is_empty() {
        batch.notes.push(format!(
            "studs set at the side of what stands in their walls, not through it (by what: {moved}): {}",
            r.source_text("framing.box_beside_stud")
        ));
    }
    if !framed.is_empty() {
        batch.notes.push(format!("things wider than a stud bay framed with a stud each side and cripples over and under them: {framed}"));
    }
    if !stuck.is_empty() {
        batch.missing.insert(
            "things in a stud".into(),
            format!("{stuck}: in an opening's jamb stud, or with no spot for a stud beside them; move them into the bay beside the stud"),
        );
    }
    let cut_outs = tallied("cutout:");
    if !cut_outs.is_empty() {
        batch.notes.push(format!(
            "cut-outs in the exterior covering for what is set in it (by what: {cut_outs}): the covering and its lath cut round them and cased, the water-resistive barrier and the layers behind run through: {}",
            r.source_text("cladding.face_cutout")
        ));
    }
    let over = batch.pieces.iter().filter(|p| p.extra.iter().any(|(k, _, _)| *k == "over_framing_in")).count();
    if over > 0 {
        batch.notes.push(format!(
            "{over} pieces of the outside faces (sheathing, exterior insulation, barrier, covering) run on over the floor or roof framing their walls stop under, up to the head the wall is drawn to: {}",
            r.source_text("framing.exterior_over_framing")
        ));
    }
    if turned > 0 {
        batch
            .notes
            .push(format!("{turned} exterior walls laid out turned: drawn with side 1 (the exterior layers) towards a room and side 2 towards none"));
    }
    if both > 0 {
        batch.missing.insert(
            "exterior walls with rooms on both faces".into(),
            format!("{both} walls of an exterior wall type have a room on each face, so which face is outside is not known: laid out as drawn (side 1 outside)"),
        );
    }
    if untyped > 0 {
        batch.missing.insert("walls with no wall type".into(), format!("{untyped} walls: no type mark or legend type, so no layers to lay out"));
    }
    if !unknown.is_empty() {
        let n: usize = unknown.values().sum();
        batch.missing.insert(
            "walls of a type the legend lacks".into(),
            format!(
                "{n} walls typed {}: no wall type of that name in the partition legend, so no layers to lay out (set a type the legend has)",
                unknown.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
        );
    }
    if !framed_twice.is_empty() {
        let n: usize = framed_twice.values().sum();
        batch.missing.insert(
            "wall types framed twice".into(),
            format!(
                "{n} walls of {}: two framing layers of the same depth on the same side, each laid out (likely a duplicate build-up; check the partition legend)",
                framed_twice.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
        );
    }
    if !no_layers.is_empty() {
        let n = walls.iter().filter(|w| no_layers.iter().any(|t| t.eq_ignore_ascii_case(&w.wall_type))).count();
        batch.missing.insert(
            "wall types with no layers".into(),
            format!("{n} walls of {} : the partition legend gives these types no layers", no_layers.iter().cloned().collect::<Vec<_>>().join(", ")),
        );
    }
}

/// The wall board stopped under the ceilings over its faces (Q6777): sheets by what stopped them
/// and by level, and the ceilings looked at.
fn board_tops_report(look: &Look, batch: &mut Batch) {
    let mut by_level: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let (mut membrane, mut rated, mut lowered_in) = (0usize, 0usize, 0.0f64);
    for p in batch.pieces.iter().filter(|p| p.trade == "drywall" && p.kind == "sheet") {
        let Some(by) = p.extra.iter().find(|x| x.0 == "top_by").map(|x| x.1.as_str()) else { continue };
        let i = usize::from(by == BoardTop::RatedCeiling.text());
        if let Some(n) = by_level.entry(p.level.clone()).or_default().get_mut(i) {
            *n += 1;
        }
        if i == 0 {
            membrane += 1;
        } else {
            rated += 1;
        }
        let num = |key: &str| p.extra.iter().find(|x| x.0 == key).and_then(|x| x.1.parse::<f64>().ok());
        if let (Some(d), Some(t)) = (num("design_top_in"), num("top_in")) {
            lowered_in = lowered_in.max(d - t);
        }
    }
    let fastened = look.ceilings.values().filter(|(_, u)| u.is_some()).count();
    if membrane + rated > 0 {
        batch.notes.push(format!(
            "{} wall board sheets stop at the underside of the ceiling membrane over their face ({membrane} under a ceiling fastened to the framing, {rated} under a rated ceiling hung lower; up to {}\" under the wall's head): {}",
            membrane + rated,
            num_text((lowered_in * 100.0).round() / 100.0),
            look.src.doc.as_deref().unwrap_or("trade practice")
        ));
    }
    batch.checks.insert(
        "wallBoardTops".into(),
        json!({
            "gypsumCeilings": look.ceilings.len(),
            "withFramingOver": fastened,
            "sheetsUnderMembrane": membrane,
            "sheetsUnderRatedCeiling": rated,
            "mostLoweredIn": (lowered_in * 100.0).round() / 100.0,
            "byLevel": by_level.iter().map(|(l, v)| (l.clone(), json!({"membrane": v[0], "rated": v[1]}))).collect::<serde_json::Map<String, Value>>(),
        }),
    );
}

/// What a wall type is: its mark and legend, for every piece's source.
fn type_source(wt: &cadaddy_walk3d::WallType, asm: &Assembly) -> Source {
    let doc = if asm.source.is_empty() { format!("wall type {}", wt.name) } else { asm.source.clone() };
    // A build-up derived from the other documents where no legend lists the type (Q6712).
    let kind = if super::super::wallbuildup::is_derived(asm) { SourceKind::Rule } else { SourceKind::Legend };
    Source::from_doc(kind, &doc)
}

/// What the walls' framing met over them (Q6768): walls cut down under the framing, walls taken
/// up to it, walls drawn into it, and the studs and plates still in it (none, laid out right).
#[derive(Default)]
struct Tops {
    walls: usize,
    lowered: usize,
    raised: usize,
    bearing: usize,
    under_sheathing: usize,
    bodies_into: usize,
    studs_into: usize,
    plates_into: usize,
    sample: Vec<Value>,
    /// By level: walls, cut down, taken up, drawn into the framing, studs and plates into it.
    by_level: BTreeMap<String, [usize; 6]>,
}

impl Tops {
    fn count(&mut self, w: &Wall, top: Option<&heads::Top>, over: &heads::Over, k: f64) {
        if over.is_empty() {
            return;
        }
        self.walls += 1;
        let lv = self.by_level.entry(w.level.clone()).or_default();
        lv[0] += 1;
        // The wall's body as drawn: into the framing over it.
        let body = Block::new(w.at(w.s0, 0.0), w.at(w.s1, 0.0), w.t, w.zf, w.zt);
        if !over.hit(&body, 0.05 * k).is_empty() {
            self.bodies_into += 1;
            lv[3] += 1;
        }
        let Some(t) = top else { return };
        if t.z < w.zt {
            self.lowered += 1;
            lv[1] += 1;
        } else {
            self.raised += 1;
            lv[2] += 1;
        }
        self.bearing += usize::from(t.bearing);
        self.under_sheathing += usize::from(t.why.contains("sheathing"));
        if self.sample.len() < 12 {
            let r2 = |v: f64| (v / k * 100.0).round() / 100.0;
            self.sample.push(json!({key::LEVEL: w.level, "type": w.wall_type, "designTopIn": r2(w.zt), "topIn": r2(t.z), "why": t.why}));
        }
    }
    /// The studs and plates of one wall's pieces that run into a member.
    fn check(&mut self, pieces: &[Piece], over: &heads::Over, k: f64) {
        if over.is_empty() {
            return;
        }
        for p in pieces.iter().filter(|p| p.trade == "framing" && matches!(p.kind, "stud" | "plate" | "track")) {
            if p.blocks.iter().any(|b| !over.hit(b, 0.05 * k).is_empty()) {
                let stud = p.kind == "stud";
                if stud {
                    self.studs_into += 1;
                } else {
                    self.plates_into += 1;
                }
                if let Some(lv) = self.by_level.get_mut(&p.level) {
                    lv[if stud { 4 } else { 5 }] += 1;
                }
            }
        }
    }
    fn report(&self, r: &Rules, batch: &mut Batch) {
        if self.walls == 0 {
            return;
        }
        if self.lowered + self.raised > 0 {
            batch.notes.push(format!(
                "{} walls framed under the floor and roof framing over them: {} cut down out of it ({} under the floor sheathing between joists along them), {} taken up to it ({} carrying it): {}",
                self.lowered + self.raised,
                self.lowered,
                self.under_sheathing,
                self.raised,
                self.bearing,
                r.source_text("framing.plate_under_framing")
            ));
        }
        if self.studs_into + self.plates_into > 0 {
            batch.missing.insert(
                "framing through framing".into(),
                format!("{} studs and {} plates still run into the floor or roof framing over their walls", self.studs_into, self.plates_into),
            );
        }
        batch.checks.insert(
            "wallTops".into(),
            json!({
                "walls": self.walls,
                "loweredUnderFraming": self.lowered,
                "underSheathing": self.under_sheathing,
                "raisedToFraming": self.raised,
                "bearing": self.bearing,
                "wallBodiesIntoFraming": self.bodies_into,
                "studsIntoFraming": self.studs_into,
                "platesIntoFraming": self.plates_into,
                "sample": self.sample,
                "byLevel": self.by_level.iter().map(|(l, v)| (l.clone(), json!({
                    "walls": v[0], "lowered": v[1], "raised": v[2], "bodiesInto": v[3], "studsInto": v[4], "platesInto": v[5],
                }))).collect::<serde_json::Map<String, Value>>(),
                "source": r.source_text("framing.plate_under_framing"),
            }),
        );
    }
}

/// [`lay_wall_planned`] of a wall on its own line, nothing meeting its face.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn lay_wall(
    w: &Wall,
    top: Option<&heads::Top>,
    wt: &cadaddy_walk3d::WallType,
    asm: &Assembly,
    r: &Rules,
    ctx: &Ctx,
    k: f64,
    batch: &mut Batch,
    want: &dyn Fn(&str) -> bool,
    jn: [EndJoin; 2],
    corner_mine: [bool; 2],
    ground: bool,
    run: cladding::Run,
    packs: &[super::bearings::Pack],
    look: &Look,
) -> Facing {
    let plan = StudPlan::alone(w, jn, corner_mine);
    lay_wall_planned(w, top, wt, asm, r, ctx, k, batch, want, &plan, ground, run, packs, look, &mut HashMap::new(), None)
}

#[allow(clippy::too_many_arguments)]
fn lay_wall_planned(
    w: &Wall,
    top: Option<&heads::Top>,
    wt: &cadaddy_walk3d::WallType,
    asm: &Assembly,
    r: &Rules,
    ctx: &Ctx,
    k: f64,
    batch: &mut Batch,
    want: &dyn Fn(&str) -> bool,
    plan: &StudPlan,
    ground: bool,
    run: cladding::Run,
    packs: &[super::bearings::Pack],
    look: &Look,
    laid: &mut HashMap<(usize, i64), Vec<(f64, f64, f64)>>,
    framed: Option<Framed>,
) -> Facing {
    let (jn, corner_mine) = (plan.jn, plan.corner_mine);
    let facing = facing_of(w, asm, ctx);
    let turned = facing == Facing::Turned;
    let flipped = Wall { n: -w.n, ..w.clone() };
    let w = if turned { &flipped } else { w };
    // Its framing stops under the floor or roof framing over it (Q6768), and nothing of it runs
    // into that framing: the framing layers go to that top; the rest stop under it too, but for
    // the outside face's layers over the framing, which run on over it (Q6865).
    let design_top = w.zt;
    let drawn = w;
    let framed_wall = top.map(|t| heads::with_top(w, t.z));
    let cut_wall = top.filter(|t| t.z < w.zt).map(|t| heads::with_top(w, t.z));
    let wf = framed_wall.as_ref().unwrap_or(w);
    let w = cut_wall.as_ref().unwrap_or(w);
    let over_band = cut_wall.is_some() && outside_over_framing(asm, facing, r);
    let src = type_source(wt, asm);
    let placed = place_layers(asm, k);
    let upf = ctx.upf;
    let base = piece_base(w, wt, asm, &src);
    // ── Framing and masonry ── (a piece of a wall framed as one through a door or window has its
    // framing laid with the others', Q6753)
    let mut studs: Vec<(f64, usize)> = Vec::new();
    let mut flange = 0.0;
    let mut plates_h = (0.0, 0.0);
    let framing_from = batch.pieces.len();
    let pre = framed.is_some();
    if let Some((s, f, ph)) = framed {
        (studs, flange, plates_h) = (s, f, ph);
    }
    for pl in placed.iter().filter(|p| p.layer.category == "framing") {
        if pre || (!want("framing") && !want("insulation")) {
            break;
        }
        let mut alone = Vec::new();
        let on_line = if plan.group == 0 { &mut alone } else { laid.entry((plan.group, (pl.off / k * 8.0).round() as i64)).or_default() };
        let (s, f, ph) = frame(wf, wt, asm, pl, r, ctx, k, upf, batch, &base, &src, want("framing"), packs, plan, on_line);
        if studs.is_empty() {
            studs = s;
            flange = f;
            plates_h = ph;
        }
    }
    // The top plates keep the head as drawn beside the one they are framed to, and why.
    mark_top_plates(batch, framing_from, top, wf, design_top, r, k);
    // Every layer laid over the framing (and its masonry) stops at each door's and window's rough
    // opening, whether or not the wall was built with a gap there (Q6826).
    let (layered, layered_f) = (with_unit_openings(w, &ctx.units, r, k, false), with_unit_openings(wf, &ctx.units, r, k, true));
    // The outside face's layers over the framing (sheathing, exterior insulation board, furring,
    // the barrier and the covering) run on past the floor or roof framing the wall stops under,
    // up to the head it is drawn to: the floor line's rim is sheathed and wrapped like the wall
    // (Q6865). Side 1 is the outside face of an exterior type (turned so when drawn the other way).
    let layered_out = over_band.then(|| with_unit_openings(drawn, &ctx.units, r, k, false));
    let (w, wf) = (&layered, &layered_f);
    let face_wall = |side: LayerSide| if side == LayerSide::Side1 { layered_out.as_ref().unwrap_or(w) } else { w };
    // Where each face's layers stop along it (Q6970): at an end stopping against another wall,
    // that wall's face; each face's layers laid over that stretch only (None: none left).
    let touch = SPAN_TOUCH_IN * k;
    let ext: [(f64, f64); 2] = [LayerSide::Side1, LayerSide::Side2].map(|side| {
        let sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
        face_extent(w, sign, face_zone(&placed, side, w.t, touch), &plan.near, plan.runs_on)
    });
    let min_part = MIN_SPAN_IN * k;
    let face_parts: [Option<Wall>; 2] =
        [face_part(face_wall(LayerSide::Side1), ext[0], min_part), face_part(face_wall(LayerSide::Side2), ext[1], min_part)];
    let faced = |side: LayerSide| -> Option<&Wall> {
        match side {
            LayerSide::Side1 => face_parts[0].as_ref(),
            LayerSide::Side2 => face_parts[1].as_ref(),
            _ => Some(face_wall(side)),
        }
    };
    if want("masonry") {
        for pl in placed.iter().filter(|p| p.layer.category == "masonry") {
            masonry(w, pl, r, k, upf, batch, &base, &src);
        }
    }
    // ── Insulation in the stud bays ──
    if want("insulation") {
        for pl in placed.iter().filter(|p| p.layer.category == "insulation") {
            if pl.layer.in_cavity && studs.len() >= 2 {
                batts(wf, pl, r, k, upf, batch, &base, &src, &studs, flange, plates_h);
            } else if !pl.layer.in_cavity {
                let side = pl.layer.side;
                let from = batch.pieces.len();
                if let Some(fw) = faced(side) {
                    sheets(fw, pl, r, k, upf, batch, &base, &src, "insulation", "board", side, 1, ctx, 0);
                }
                mark_over_framing(batch, from, w.zt, k, r);
            }
        }
    }
    // ── Sheathing, furring, boards ──
    let mut face_room = [String::new(), String::new()];
    // A face whose room's scheduled wall finish is no paint (Q6773).
    let mut face_bare = [false, false];
    let mut face_runs: [Vec<FinishRun>; 2] = [Vec::new(), Vec::new()];
    for (si, side) in [LayerSide::Side1, LayerSide::Side2].into_iter().enumerate() {
        let sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
        let probe = w.at((w.s0 + w.s1) / 2.0, sign * (w.t / 2.0 + 1.5 * upf));
        let room = ctx.room_at(&w.level, probe);
        if let Some(rm) = room {
            face_room[si] = Ctx::room_label(rm);
            face_bare[si] = rm.bare_walls;
        }
        if want("framing") {
            let from = batch.pieces.len();
            for pl in face_layers(&placed, side, &["sheathing"]) {
                if let Some(fw) = faced(side) {
                    sheets(fw, pl, r, k, upf, batch, &base, &src, "framing", "sheathing", side, 1, ctx, 0);
                }
            }
            for pl in face_layers(&placed, side, &["furring"]) {
                if let Some(fw) = faced(side) {
                    furring(fw, pl, r, k, upf, batch, &base, &src, side, &face_room[si]);
                }
            }
            mark_over_framing(batch, from, w.zt, k, r);
        }
        if want("drywall") || want("finishes") {
            face_runs[si] = finish_runs(w, ctx, sign, look);
        }
        if want("drywall") {
            // Each stretch of the face is boarded up to its top: the underside of the ceiling
            // membrane over it, else the wall's head (Q6777).
            let boards = face_layers(&placed, side, &["board"]);
            let n_boards = boards.len();
            let (lo, hi) = ext.get(si).copied().unwrap_or((w.s0, w.s1));
            for (s0, s1, top) in board_stretches(w, &face_runs[si]) {
                // Only where the face's layers are (Q6970).
                let (s0, s1) = (s0.max(lo), s1.min(hi));
                if s1 - s0 < min_part {
                    continue;
                }
                let lowered = top < w.zt - 1e-6;
                let part = if lowered || s0 > w.s0 + 1e-6 || s1 < w.s1 - 1e-6 { Some(stretch(w, s0, s1, top)) } else { None };
                let wb = part.as_ref().unwrap_or(w);
                let first = batch.pieces.len();
                for (li, pl) in boards.iter().enumerate() {
                    sheets(wb, pl, r, k, upf, batch, &base, &src, "drywall", "sheet", side, li + 1, ctx, if li == 0 { n_boards } else { 0 });
                }
                if lowered {
                    let by = face_runs[si]
                        .iter()
                        .find(|x| x.s0 < s1 - 1e-6 && x.s1 > s0 + 1e-6 && (x.board - top).abs() < 1e-6)
                        .map_or("", |x| x.by.text());
                    let inches = |z: f64| num_text(((z - w.zf) / k * 100.0).round() / 100.0);
                    for p in batch.pieces.iter_mut().skip(first).filter(|p| p.kind == "sheet") {
                        p.extra.push(("design_top_in", inches(w.zt), Source::computed()));
                        p.extra.push(("top_in", inches(top), Source::computed()));
                        p.extra.push(("top_by", by.to_string(), look.src.clone()));
                    }
                }
            }
        }
    }
    // ── Exterior finish layers ──
    if want("cladding") || want("masonry") {
        let things = face_things(w, ctx);
        for side in [LayerSide::Side1, LayerSide::Side2] {
            let from = batch.pieces.len();
            let face = cladding::Face {
                w: face_wall(side),
                r,
                k,
                upf,
                base: &base,
                src: &src,
                want,
                jn,
                corner_mine,
                ground,
                run,
                rooms: face_room.clone(),
                things: &things,
            };
            face.lay_face(&placed, side, batch);
            mark_over_framing(batch, from, w.zt, k, r);
        }
    }
    // ── Corner bead and inside-corner tape ──
    if want("drywall") {
        let height_ft = (w.zt - w.zf) / upf;
        let faces_with_board: Vec<usize> = [LayerSide::Side1, LayerSide::Side2]
            .iter()
            .enumerate()
            .filter(|(_, s)| face_layers(&placed, **s, &["board"]).iter().any(|p| !panel_substrate(r, &p.layer.material)))
            .map(|(i, _)| i)
            .collect();
        if !faces_with_board.is_empty() {
            for (end, j) in jn.iter().enumerate() {
                let s = if end == 0 { w.s0 } else { w.s1 };
                // Where the faces' layers stop short of the end against another wall (Q6970):
                // the end stops against it (a tee there unless it is a corner), and its inside
                // corners are at that wall's face.
                let stop = if end == 0 { ext[0].0.max(ext[1].0) } else { ext[0].1.min(ext[1].1) };
                let stopped = (stop - s).abs() > 1e-6;
                let j = &EndJoin { tee: j.tee || (stopped && !j.corner), ..*j };
                let (beads, tapes) = match (j.corner, j.tee) {
                    (false, false) => (faces_with_board.len(), 0),
                    (true, _) if corner_mine[end] => (1, 1),
                    (true, _) => (0, 0),
                    (false, true) => (0, faces_with_board.len()),
                };
                for b in 0..beads {
                    let side_sign = if faces_with_board.get(b).copied().unwrap_or(0) == 0 { 1.0 } else { -1.0 };
                    let off = side_sign * w.t / 2.0;
                    let bk = 1.25 * k;
                    let p = base(Piece::new(
                        "drywall",
                        "corner_bead",
                        r.text("drywall.corner_bead_item"),
                        &w.level,
                        r.source("drywall.corner_bead_item"),
                    ));
                    let mut p = p.computed("at", if j.corner { "outside corner" } else { "free end" });
                    p.length_ft = height_ft;
                    p.room = face_room.get(faces_with_board.get(b).copied().unwrap_or(0)).cloned().unwrap_or_default();
                    // On the wall's own side of its end (Q6970): nothing in a wall beyond it.
                    let (a, b) = if end == 0 { (s, s + bk) } else { (s - bk, s) };
                    p.blocks.push(w.block(a, b, off, bk, w.zf, w.zt));
                    batch.push(p);
                }
                if tapes > 0 {
                    let mut p = base(Piece::new("drywall", "tape", r.text("drywall.tape_item"), &w.level, r.source("drywall.tape_item")));
                    p = p.computed("at", if j.tee { "inside corners against the wall it stops at" } else { "inside corner" });
                    p.length_ft = height_ft * tapes as f64;
                    // At its end (or the stop short of it), on the wall's own side: nothing in
                    // the wall it meets.
                    let at = if stopped { stop } else { s };
                    let (a, b) = if end == 0 { (at, at + 2.0 * k) } else { (at - 2.0 * k, at) };
                    p.blocks.push(w.block(a, b, 0.0, w.t, w.zf, w.zt));
                    batch.push(p);
                }
            }
        }
    }
    // ── Paint on the faces that face a room ──
    // Each face is painted where it shows in its room: from the floor up to the ceiling (or
    // soffit) over it, never above it; its area is that, less the openings (Q6775). It is laid
    // per exposed span (Q6841): parted where another wall's body stands against it (the walls it
    // meets at its ends, every partition meeting it), each span a piece of its own with the room
    // it faces; a wall standing against it lower down (a pony wall) is cut out like an opening.
    if want("finishes") {
        for (si, side) in [LayerSide::Side1, LayerSide::Side2].into_iter().enumerate() {
            let Some(substrate) = face_substrate(&placed, side) else { continue };
            let sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
            let face_runs = face_runs.get(si).cloned().unwrap_or_default();
            let covers = buried(w, sign, [SPAN_TOUCH_IN * k, SPAN_PROBE_IN * k], &plan.near);
            let (spans, low) = exposed_spans(w, &face_runs, &covers, MIN_SPAN_IN * k);
            // Only where the face's layers are (Q6970): none past a wall its end stops against.
            let (lo, hi) = ext.get(si).copied().unwrap_or((w.s0, w.s1));
            let spans: Vec<(f64, f64)> = spans.into_iter().map(|(a, b)| (a.max(lo), b.min(hi))).filter(|(a, b)| b - a >= MIN_SPAN_IN * k).collect();
            let parted = spans.len() > 1 || spans.iter().any(|(a, b)| *a > w.s0 + 1e-6 || *b < w.s1 - 1e-6);
            let holes: Vec<Hole> = w.holes.iter().copied().chain(low.iter().copied()).take(MAX_PER_WALL).collect();
            let n_spans = spans.len();
            for (ni, (sa, sb)) in spans.into_iter().enumerate() {
                // The room the span faces (only where a paint finish is scheduled, or none is):
                // found off the span's middle, else the face's.
                let mid = (sa + sb) / 2.0;
                let found = [1.5, 0.5].iter().find_map(|off| ctx.room_at(&w.level, w.at(mid, sign * (w.t / 2.0 + off * upf))));
                let (room, bare) = match found {
                    Some(rm) => (Ctx::room_label(rm), rm.bare_walls),
                    None => (face_room.get(si).cloned().unwrap_or_default(), face_bare.get(si).copied().unwrap_or(false)),
                };
                if bare || room.is_empty() {
                    continue;
                }
                let runs: Vec<FinishRun> =
                    face_runs.iter().filter(|r| r.s1 > sa && r.s0 < sb).map(|r| FinishRun { s0: r.s0.max(sa), s1: r.s1.min(sb), ..*r }).collect();
                let area: f64 = runs
                    .iter()
                    .map(|r| {
                        let open: f64 = holes.iter().map(|h| h.overlap(r.s0, r.s1, w.zf, r.top)).sum();
                        ((r.s1 - r.s0) * (r.top - w.zf) - open).max(0.0)
                    })
                    .sum::<f64>()
                    / (upf * upf);
                if area <= 1e-6 {
                    continue;
                }
                let top = runs.iter().map(|r| r.top).fold(f64::NEG_INFINITY, f64::max);
                let by_ceiling = runs.iter().all(|r| r.ceiling);
                let top_by = match (by_ceiling, runs.iter().any(|r| r.ceiling)) {
                    (true, _) => "the ceiling over the face",
                    (false, true) => "the ceiling over the face where one is; elsewhere the wall's top",
                    (false, false) => "the wall's top: no ceiling over the face below it",
                };
                let (coats, coats_src, system) = paint_system(r, substrate, "walls");
                for coat in 1..=coats {
                    let mut p = base(Piece::new("finishes", "paint", r.text("finishes.paint_item"), &w.level, coats_src.clone()));
                    p.ty = if coat == 1 && coats > 1 { "primer".into() } else { "finish coat".into() };
                    p.area_sf = area;
                    p.room = room.clone();
                    p = p
                        .computed("coat", coat.to_string())
                        .computed("face", if si == 0 { "side 1" } else { "side 2" })
                        .computed("substrate", substrate)
                        .computed("top_in", num_text(((top - w.zf) / k * 100.0).round() / 100.0))
                        .computed("top_by", top_by);
                    if parted {
                        p = p
                            .computed("span", format!("{} of {}", ni + 1, n_spans))
                            .computed("span_in", num_text(((sb - sa) / k * 100.0).round() / 100.0))
                            .computed("span_by", "the faces of the walls it meets or that meet it; behind them it is not exposed");
                    }
                    if !system.is_empty() {
                        p = p.with("paint_system", system.clone(), coats_src.clone());
                    }
                    let th = 0.02 * k;
                    let off = sign * (w.t / 2.0 + th * coat as f64);
                    let mut blocks: Vec<Block> = Vec::new();
                    for run in &runs {
                        for (ra, rb, rc, re) in minus_holes(run.s0, run.s1, w.zf, run.top, &holes) {
                            blocks.push(w.block(ra, rb, off, th, rc, re));
                        }
                    }
                    if blocks.len() > PAINT_BLOCKS {
                        blocks = runs.iter().map(|run| w.block(run.s0, run.s1, off, th, w.zf, run.top)).collect();
                        blocks.truncate(PAINT_BLOCKS);
                    }
                    p.blocks = blocks;
                    batch.push(p);
                }
            }
        }
    }
    // ── Backing behind what hangs on the wall ──
    if want("framing") && flange > 0.0 {
        backing(wf, r, ctx, k, upf, batch, &base, &studs, flange, plates_h);
        // Its stud layout kept for the blocking behind what the other trades hang on it, laid
        // once they are (Q6937).
        if !studs.is_empty() && batch.framed.len() < MAX_FRAMED {
            let like = base(Piece::new("framing", "blocking", String::new(), &wf.level, src.clone()));
            batch.framed.push(FramedWall { wall: wf.clone(), studs: studs.clone(), flange, like });
        }
    }
    facing
}

/// Most framed walls whose stud layouts a build keeps (Q6937).
const MAX_FRAMED: usize = 200_000;

/// A wall as its stud layout left it (Q6937): where along it each stud stands (and its piece in
/// the batch), the studs' width, and a framing piece of it to lay more like (its host, type,
/// size and level).
#[derive(Clone, Debug)]
pub(super) struct FramedWall {
    pub wall: Wall,
    pub studs: Vec<(f64, usize)>,
    pub flange: f64,
    pub like: Piece,
}

/// The most blocks a face's paint piece draws (its runs, the openings cut out).
const PAINT_BLOCKS: usize = 48;
/// How far off a face (inches) another wall's body is looked for (Q6841): just off it (a wall
/// drawn a sliver into the face, or meeting it askew) and a little further out (a wall drawn to
/// the face or a hair short of it still stands against it).
const SPAN_TOUCH_IN: f64 = 1.0 / 32.0;
const SPAN_PROBE_IN: f64 = 0.25;
/// The shortest exposed span of a face painted (inches): a sliver between two walls' bodies is a
/// joint, not a face.
const MIN_SPAN_IN: f64 = 0.5;
/// Most walls near one wall whose bodies its faces are checked against.
const MAX_NEAR: usize = 2_000;

/// The walls of `idx` (one level) near each one: their plan boxes, grown by `pad`, overlap (a
/// sweep along x). Each wall's list by wall index (at most [`MAX_NEAR`]).
fn near_walls(walls: &[Wall], idx: &[usize], pad: f64) -> Vec<(usize, Vec<usize>)> {
    let mut boxes: Vec<(usize, Vec2, Vec2)> = idx
        .iter()
        .filter_map(|i| {
            let w = walls.get(*i)?;
            let (mut lo, mut hi) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
            for p in [w.at(w.s0, w.t / 2.0), w.at(w.s0, -w.t / 2.0), w.at(w.s1, w.t / 2.0), w.at(w.s1, -w.t / 2.0)] {
                lo = Vec2::new(lo.x.min(p.x - pad), lo.y.min(p.y - pad));
                hi = Vec2::new(hi.x.max(p.x + pad), hi.y.max(p.y + pad));
            }
            (lo.x.is_finite() && lo.y.is_finite() && hi.x.is_finite() && hi.y.is_finite()).then_some((*i, lo, hi))
        })
        .collect();
    boxes.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let mut out: Vec<(usize, Vec<usize>)> = boxes.iter().map(|b| (b.0, Vec::new())).collect();
    for a in 0..boxes.len() {
        let Some(&(ia, lo, hi)) = boxes.get(a) else { continue };
        for b in a + 1..boxes.len() {
            let Some(&(ib, lo2, hi2)) = boxes.get(b) else { break };
            if lo2.x > hi.x {
                break;
            }
            if lo2.y > hi.y || hi2.y < lo.y {
                continue;
            }
            if let Some(v) = out.get_mut(a).map(|x| &mut x.1).filter(|v| v.len() < MAX_NEAR) {
                v.push(ib);
            }
            if let Some(v) = out.get_mut(b).map(|x| &mut x.1).filter(|v| v.len() < MAX_NEAR) {
                v.push(ia);
            }
        }
    }
    out
}

/// Where other walls' bodies stand against a face of `w` (`sign` 1: side 1, -1: side 2): for
/// each body of `near`, the stretch along it where a line `eps` off the face (either) runs inside
/// that body, with the body's floor and top (clipped to the wall's).
fn buried(w: &Wall, sign: f64, eps: [f64; 2], near: &[&Wall]) -> Vec<Hole> {
    let mut out = Vec::new();
    for b in near.iter().filter(|b| b.handle != w.handle && b.zt > w.zf && b.zf < w.zt) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for e in eps {
            let p0 = w.at(0.0, sign * (w.t / 2.0 + e));
            // Along and across the other wall, as lines in `s` along this one.
            let along = ((p0 - b.o).dot(b.u), w.u.dot(b.u), b.s0, b.s1);
            let across = ((p0 - b.o).dot(b.n), w.u.dot(b.n), -b.t / 2.0, b.t / 2.0);
            let (mut a, mut z) = (w.s0, w.s1);
            for (v0, v1, min, max) in [along, across] {
                if v1.abs() < 1e-9 {
                    if v0 <= min || v0 >= max {
                        z = a;
                    }
                } else {
                    let (t0, t1) = ((min - v0) / v1, (max - v0) / v1);
                    a = a.max(t0.min(t1));
                    z = z.min(t0.max(t1));
                }
            }
            if z > a && a.is_finite() && z.is_finite() {
                lo = lo.min(a);
                hi = hi.max(z);
            }
        }
        if hi > lo {
            out.push(Hole { s0: lo, s1: hi, z0: b.zf.max(w.zf), z1: b.zt.min(w.zt) });
        }
    }
    out
}

/// The zone a face's layers fill, as offsets from the face (out from the wall positive; sheet
/// units): from the inner side of its innermost layer over the framing to just off its outer
/// layer (`touch` off). A face with no layers is the line `touch` off it.
fn face_zone(placed: &[Placed], side: LayerSide, t: f64, touch: f64) -> [f64; 2] {
    let sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
    let (mut inner, mut outer) = (touch, touch);
    for p in placed.iter().filter(|p| p.layer.side == side && !p.layer.in_cavity) {
        let (a, b) = (sign * p.off - p.depth / 2.0, sign * p.off + p.depth / 2.0);
        if a.is_finite() && b.is_finite() {
            inner = inner.min(a - t / 2.0);
            outer = outer.max(b - t / 2.0 + touch);
        }
    }
    [outer, inner.max(-t / 2.0)]
}

/// How wall `w`'s end `p` meets wall `b` (Q6970).
#[derive(Clone, Copy, Debug, PartialEq)]
enum EndMeets {
    /// It stops against `b`'s face (a tee): both its faces stop there.
    Tee,
    /// It meets `b`'s end (a corner): its inside face (towards side 1: 1, side 2: -1, where
    /// `b` stands) stops at `b`'s inside face; its outside face runs on round the corner.
    Corner(f64),
    /// `b` runs on in line from inside `w`'s end: `w`'s faces stop at `b`'s end.
    InLine,
}

/// How wall `w`'s end `p` meets wall `b`, if it does (Q6970). Walls crossing at 15° or more,
/// the end no further off `b`'s line than [`joins`]' reach: a tee where it stands on that line
/// clear of `b`'s ends by half `w`'s thickness, or at an end of `b` where another wall of `near`
/// in line with `b` carries the line on past it (a wall read as pieces parted at the tee); a
/// corner at an end of `b` with nothing carrying on. Walls in line (`b` within a half thickness
/// of `w`'s line) overlapping past `w`'s end, `w` the thinner (as thick: the later drawn).
fn end_meets(w: &Wall, p: Vec2, b: &Wall, near: &[&Wall]) -> Option<EndMeets> {
    let sb = (p - b.o).dot(b.u);
    let off = (p - b.o).dot(b.n).abs();
    let (half, tol) = (w.t / 2.0, w.t * 0.05);
    let cross = (w.u.x * b.u.y - w.u.y * b.u.x).abs();
    if cross < IN_LINE_SIN {
        let thinner = w.t < b.t - 1e-6 || ((w.t - b.t).abs() <= 1e-6 && w.handle > b.handle);
        return (thinner && off < w.t.max(b.t) / 2.0 && sb > b.s0 + tol && sb < b.s1 - tol).then_some(EndMeets::InLine);
    }
    if cross <= TEE_MIN_SIN {
        return None;
    }
    let reach = (w.t + b.t) / 2.0 + w.t.max(b.t) * 0.5;
    if off >= reach || sb < b.s0 - half - tol || sb > b.s1 + half + tol {
        return None;
    }
    if sb > b.s0 + half + tol && sb < b.s1 - half - tol {
        return Some(EndMeets::Tee);
    }
    // At an end of `b`: a tee only where the line runs on past the end in another wall.
    if line_runs_on(b, sb, half + tol, near, w.handle) {
        return Some(EndMeets::Tee);
    }
    // A corner where `w`'s own line ends too: `b` stands on the side of `w` its far end is.
    let sw = (p - w.o).dot(w.u);
    if line_runs_on(w, sw, b.t / 2.0 + tol, near, b.handle) {
        return None;
    }
    let far = if sb - b.s0 < b.s1 - sb { b.at(b.s1, 0.0) } else { b.at(b.s0, 0.0) };
    let side = (far - p).dot(w.n);
    (side.abs() > 1e-6).then_some(EndMeets::Corner(side.signum()))
}

/// Whether the line of wall `l` runs on past `s` along it (by `clear` either way) in `l` and
/// another wall of `near` in line with it (not `skip`).
fn line_runs_on(l: &Wall, s: f64, clear: f64, near: &[&Wall], skip: Handle) -> bool {
    near.iter().any(|c| {
        c.handle != l.handle
            && c.handle != skip
            && (c.u.x * l.u.y - c.u.y * l.u.x).abs() < IN_LINE_SIN
            && (c.o - l.o).dot(l.n).abs() < l.t.min(c.t) / 4.0
            && {
                let (c0, c1) = ((c.at(c.s0, 0.0) - l.o).dot(l.u), (c.at(c.s1, 0.0) - l.o).dot(l.u));
                let (lo, hi) = (c0.min(c1).min(l.s0), c0.max(c1).max(l.s1));
                // The two meet or overlap.
                c0.min(c1) <= l.s1 + clear && c0.max(c1) >= l.s0 - clear && s > lo + clear && s < hi - clear
            }
    })
}

/// Where a face's layers stop along it (Q6970): from, to. At an end of `w` that meets another
/// wall ([`end_meets`]): at a tee (not where another piece of its own line runs on past it,
/// `runs_on`) both faces, at a corner its inside face, in line both faces, stop where the face's
/// zone (`zone`, [`face_zone`]) first runs into the other wall's body: at its face (its end in
/// line). Nothing of the face is left inside the other wall, nor past it (out through the
/// building's envelope when it is an exterior wall). Where the met wall's end stops on `w` too
/// (a tee both ways: two pieces of a line parted at a wall that stops on them), the thicker wall
/// runs on and the other stops; walls as thick as each other both stop there.
fn face_extent(w: &Wall, sign: f64, zone: [f64; 2], near: &[&Wall], runs_on: [bool; 2]) -> (f64, f64) {
    let (mut lo, mut hi) = (w.s0, w.s1);
    let mid = (w.s0 + w.s1) / 2.0;
    for (end, p) in w.ends().into_iter().enumerate() {
        for b in near.iter().filter(|b| b.handle != w.handle && b.zt > w.zf && b.zf < w.zt) {
            match end_meets(w, p, b, near) {
                None => continue,
                Some(EndMeets::Tee) => {
                    if runs_on.get(end).copied().unwrap_or(false) {
                        continue;
                    }
                    // Both ends on each other: the thicker one runs on.
                    if w.t > b.t + 1e-9 && b.ends().into_iter().any(|q| end_meets(b, q, w, near) == Some(EndMeets::Tee)) {
                        continue;
                    }
                }
                Some(EndMeets::Corner(inside)) if inside != sign => continue,
                Some(_) => {}
            }
            for h in buried(w, sign, zone, std::slice::from_ref(b)) {
                if end == 0 && h.s0 < mid {
                    lo = lo.max(h.s1);
                } else if end == 1 && h.s1 > mid {
                    hi = hi.min(h.s0);
                }
            }
        }
    }
    (lo, hi)
}

/// Wall `w` cut to the stretch `ext` (from, to) along it its face's layers fill (Q6970): itself
/// when that is all of it; None when less than `min` is left.
fn face_part(w: &Wall, ext: (f64, f64), min: f64) -> Option<Wall> {
    let (lo, hi) = (ext.0.max(w.s0), ext.1.min(w.s1));
    if lo <= w.s0 + 1e-6 && hi >= w.s1 - 1e-6 {
        return Some(w.clone());
    }
    (hi - lo >= min).then(|| stretch(w, lo, hi, w.zt))
}

/// Least sine of the angle between two walls one stops on the other at (15°).
const TEE_MIN_SIN: f64 = 0.26;
/// Most sine of the angle between two walls in line (about 1°).
const IN_LINE_SIN: f64 = 0.02;

/// A face's exposed spans (along it, from, to): the face parted where a wall's body stands
/// against it all the way up its paint (`runs` give the paint's top along it), spans shorter than
/// `min` dropped; and the bodies standing against it lower down (a pony wall, a wall stopping
/// under the ceiling, a bulkhead hung from over it), to cut out of its paint like openings.
fn exposed_spans(w: &Wall, runs: &[FinishRun], covers: &[Hole], min: f64) -> (Vec<(f64, f64)>, Vec<Hole>) {
    let tol = 1e-6 + min / 4.0;
    let top_over = |a: f64, b: f64| runs.iter().filter(|r| r.s0 < b && r.s1 > a).map(|r| r.top).fold(w.zf, f64::max);
    let (mut full, mut low): (Vec<(f64, f64)>, Vec<Hole>) = (Vec::new(), Vec::new());
    for c in covers {
        if c.z0 <= w.zf + tol && c.z1 >= top_over(c.s0, c.s1) - tol {
            full.push((c.s0, c.s1));
        } else {
            low.push(*c);
        }
    }
    full.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spans = Vec::new();
    let mut at = w.s0;
    for (a, b) in full {
        if a > at + min {
            spans.push((at, a));
        }
        at = at.max(b);
    }
    if w.s1 > at + min {
        spans.push((at, w.s1));
    }
    (spans, low)
}

/// A stretch of a wall face finished to one height: along the wall from `s0` to `s1`, painted up
/// to `top` and boarded up to `board`; `ceiling` when a ceiling or soffit over the face sets its
/// top, `by` what sets the board's.
#[derive(Clone, Copy, Debug, Default)]
struct FinishRun {
    s0: f64,
    s1: f64,
    top: f64,
    board: f64,
    ceiling: bool,
    by: BoardTop,
}

/// What a face's board stops at (Q6777).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BoardTop {
    /// The wall's head: no ceiling over the face, or one that does not stop the board (a lay-in
    /// ceiling, a soffit, a gypsum ceiling hung lower that is not a rated membrane).
    #[default]
    Head,
    /// The underside of the gypsum ceiling membrane fastened to the framing over the face.
    Membrane,
    /// The underside of a rated gypsum ceiling membrane hung under the framing.
    RatedCeiling,
}

impl BoardTop {
    fn text(self) -> &'static str {
        match self {
            BoardTop::Head => "the wall's head",
            BoardTop::Membrane => "the underside of the ceiling membrane over the face (fastened to the framing over it)",
            BoardTop::RatedCeiling => "the underside of the rated ceiling membrane over the face",
        }
    }
}

/// What the walls' faces meet over them (Q6777): each built gypsum ceiling's membrane and the
/// underside of the framing over it, by the ceiling's handle, and the rule.
#[derive(Default)]
pub(super) struct Look {
    /// The rule on: a face's board stops at the membrane over it.
    on: bool,
    /// How far (sheet units) a gypsum ceiling may be under its membrane's place on the framing and
    /// still be fastened to it.
    within: f64,
    /// Sheet units per inch.
    k: f64,
    src: Source,
    ceilings: HashMap<Handle, (super::rooms::Membrane, Option<f64>)>,
}

impl Look {
    fn of(d: &Drawing, sp: &BuildingSpec, r: &Rules, ctx: &Ctx, overs: &heads::Overs, k: f64) -> Look {
        let on = r.get("drywall.board_to_ceiling_membrane").and_then(Value::as_bool) != Some(false);
        let within = r.num("drywall.ceiling_on_framing_within_in", 3.0).clamp(0.0, 24.0) * k;
        let mut look = Look { on, within, k, src: r.source("drywall.board_to_ceiling_membrane"), ceilings: HashMap::new() };
        if !on || ctx.ceilings.iter().all(|c| c.soffit) {
            return look;
        }
        let built: HashMap<Handle, &cadaddy_doc::Entity> = d
            .model
            .iter()
            .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("ceiling"))
            .take(MAX_CEILINGS_LOOKED)
            .map(|e| (e.handle, &**e))
            .collect();
        for c in ctx.ceilings.iter().filter(|c| !c.soffit).take(MAX_CEILINGS_LOOKED) {
            let Some(m) = built.get(&c.handle).and_then(|e| super::rooms::membrane_of(e, sp, r, ctx)) else { continue };
            // The framing it hangs from: the lowest members over it, above it in its storey.
            // A ceiling drawn up into the framing is still hung from it (its membrane then goes under it).
            let under = overs.of(&c.level).lowest_over(c.lo, c.hi, 1.0 * k, c.z - within, c.z + 12.0 * 12.0 * k);
            look.ceilings.insert(c.handle, (m, under));
        }
        look
    }

    /// Where a face's board stops under ceiling `c` over it, and why; None where `c` does not
    /// stop it. A gypsum ceiling fastened to the framing over it (its height no further under its
    /// membrane's place there than the rule allows, or drawn up into the framing): the lower of
    /// the ceiling as built and the membrane stacked under the framing. A rated membrane hung
    /// lower: the ceiling as built.
    fn board_top(&self, c: &CeilingEl) -> Option<(f64, BoardTop)> {
        if !self.on || c.soffit {
            return None;
        }
        let (m, under) = self.ceilings.get(&c.handle)?;
        let eps = 0.01 * self.k;
        if let Some(u) = *under {
            let stacked = u - m.depth_in * self.k;
            if c.z >= stacked - self.within - eps {
                return Some((c.z.min(stacked), BoardTop::Membrane));
            }
        }
        m.rated.then_some((c.z, BoardTop::RatedCeiling))
    }
}

/// Most ceilings the walls' look keeps.
const MAX_CEILINGS_LOOKED: usize = 200_000;

/// How high a wall face shows in its room along it: the underside of the ceiling or soffit over
/// the face (the lowest, looked for just off the face), else the wall's top; and how high it is
/// boarded ([`Look::board_top`]). Stretches of the same tops are one run.
fn finish_runs(w: &Wall, ctx: &Ctx, sign: f64, look: &Look) -> Vec<FinishRun> {
    let upf = ctx.upf;
    let len = w.s1 - w.s0;
    if !(len > 0.0 && len.is_finite()) {
        return Vec::new();
    }
    // The face's tops at a place along it, and what sets them.
    let top_at = |s: f64| -> FinishRun {
        let ceiling = [0.25, 0.75, 1.5]
            .iter()
            .find_map(|off| ctx.ceiling_el_at(&w.level, w.at(s, sign * (w.t / 2.0 + off * upf))))
            .filter(|c| c.z > w.zf + 1.0 * upf && c.z < w.zt);
        match ceiling {
            Some(c) => match look.board_top(c) {
                Some((z, by)) => FinishRun { top: z, board: z, ceiling: true, by, ..FinishRun::default() },
                None => FinishRun { top: c.z, board: w.zt, ceiling: true, ..FinishRun::default() },
            },
            None => FinishRun { top: w.zt, board: w.zt, ceiling: false, ..FinishRun::default() },
        }
    };
    let same =
        |a: &FinishRun, b: &FinishRun| (a.top - b.top).abs() < 1e-6 && (a.board - b.board).abs() < 1e-6 && a.ceiling == b.ceiling && a.by == b.by;
    // A foot a station: a soffit or a lower ceiling a foot or more along the face is found.
    let n = ((len / upf).ceil() as usize).clamp(1, 512);
    let mut runs: Vec<FinishRun> = Vec::new();
    let mut last_mid = w.s0;
    for i in 0..n {
        let (a, b) = (w.s0 + len * i as f64 / n as f64, w.s0 + len * (i + 1) as f64 / n as f64);
        let mid = (a + b) / 2.0;
        let here = top_at(mid);
        match runs.last_mut() {
            Some(last) if same(last, &here) => last.s1 = b,
            Some(last) => {
                // Where the top changes between the two stations: its ceiling's edge, found by
                // halving (to 1/256 of the stations' spacing).
                let (mut lo, mut hi) = (last_mid, mid);
                for _ in 0..8 {
                    let m = (lo + hi) / 2.0;
                    if same(&top_at(m), last) {
                        lo = m;
                    } else {
                        hi = m;
                    }
                }
                let edge = (lo + hi) / 2.0;
                last.s1 = edge;
                runs.push(FinishRun { s0: edge, s1: b, ..here });
            }
            None => runs.push(FinishRun { s0: a, s1: b, ..here }),
        }
        last_mid = mid;
    }
    // A face's end less than a foot past its ceiling's edge is its joint with the wall it meets
    // (the ceiling stops at that wall's face): it is finished as the run beside it.
    let short = |r: &FinishRun| !r.ceiling && r.s1 - r.s0 < 1.0 * upf;
    if let Some(first) = runs.first().copied().filter(short)
        && let Some(next) = runs.get_mut(1).filter(|r| r.ceiling)
    {
        next.s0 = first.s0;
        runs.remove(0);
    }
    let n = runs.len();
    if let Some(last) = runs.last().copied().filter(|r| n >= 2 && short(r))
        && let Some(prev) = runs.get_mut(n.saturating_sub(2)).filter(|r| r.ceiling)
    {
        prev.s1 = last.s1;
        runs.pop();
    }
    runs
}

/// A face's stretches boarded to one height (`s0`, `s1`, top): its runs with the same board top
/// joined; the whole wall to its top when it has no runs.
fn board_stretches(w: &Wall, runs: &[FinishRun]) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for r in runs {
        let top = r.board.min(w.zt);
        match out.last_mut() {
            Some(last) if (last.2 - top).abs() < 1e-6 => last.1 = r.s1,
            _ => out.push((r.s0, r.s1, top)),
        }
    }
    if out.is_empty() {
        out.push((w.s0, w.s1, w.zt));
    }
    out
}

/// Wall `w` from `s0` to `s1` along it, with its top at `top`: its openings there cut to that
/// stretch.
fn stretch(w: &Wall, s0: f64, s1: f64, top: f64) -> Wall {
    let cut = heads::with_top(w, top);
    let holes = cut.holes.iter().filter(|h| h.s1 > s0 && h.s0 < s1).map(|h| Hole { s0: h.s0.max(s0), s1: h.s1.min(s1), ..*h }).collect();
    Wall { s0, s1, holes, ..cut }
}

/// What a wall face is painted on: its board (gypsum board), else the masonry of a wall with no
/// layer on that face; none when it is finished otherwise.
fn face_substrate(placed: &[Placed], side: LayerSide) -> Option<&'static str> {
    if !face_layers(placed, side, &["board"]).is_empty() {
        return Some("gypsum board");
    }
    let bare = placed.iter().all(|p| p.layer.side != side);
    (bare && placed.iter().any(|p| p.layer.category == "masonry")).then_some("masonry")
}

/// The paint system for a substrate and surface (`walls`, `ceilings`): its coats and where they
/// come from, and the system's words. The paint specification's system for that substrate (and
/// surface, when it names one) when the documents give it; else the paint coats the rules hold.
/// A project's coats win over both.
pub(super) fn paint_system(r: &Rules, substrate: &str, surface: &str) -> (usize, Source, String) {
    let general = || (r.num("finishes.paint_coats", 2.0).clamp(0.0, 6.0).round() as usize, r.source("finishes.paint_coats"), String::new());
    if r.origin("finishes.paint_coats") == Some("project") {
        return general();
    }
    let sub = substrate.to_ascii_lowercase();
    let both = format!("{sub} {surface}");
    let systems: Vec<&super::docs::Fact> = r.facts_of("finishes.paint_system").filter(|f| f.number.is_some()).collect();
    let pick = systems
        .iter()
        .find(|f| f.scope.eq_ignore_ascii_case(&both))
        .or_else(|| systems.iter().find(|f| f.scope.eq_ignore_ascii_case(&sub)))
        .or_else(|| systems.iter().find(|f| f.scope.to_ascii_lowercase().starts_with(&sub)));
    match pick {
        Some(f) => {
            let coats = f.number.unwrap_or(2.0).clamp(0.0, 6.0).round() as usize;
            let why = format!("{} ({})", f.source, f.quote.chars().take(80).collect::<String>());
            (coats, Source::from_doc(super::doc_kind(&why), &why), f.quote.clone())
        }
        None => general(),
    }
}

/// Which way an exterior wall's layers were laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Facing {
    AsDrawn,
    /// Drawn the other way round: side 1 towards a room, side 2 towards none.
    Turned,
    /// A room on each face: which is outside is not known.
    RoomsBothSides,
}

/// A framing layer's stud spacing, inches, and where it comes from: a person's rule for the wall
/// type, else the layer's, its text's or its type's notes' (the legend), else the rules'.
fn stud_spacing(wt: &cadaddy_walk3d::WallType, asm: &Assembly, layer: &AssemblyLayer, r: &Rules, src: &Source) -> (f64, Source) {
    let documented =
        layer.spacing_in.filter(|v| *v > 0.0).or_else(|| text_spacing(&layer.material)).or_else(|| asm.notes.iter().find_map(|n| text_spacing(n)));
    let (spacing_in, sp_src) = match (r.stud_by_type.get(&wt.name.to_ascii_uppercase()), documented) {
        // A person's rule for the wall type wins over what the legend says.
        (Some((v, why)), _) => (*v, Source::from_doc(SourceKind::Rule, why)),
        (None, Some(v)) => (v, src.clone()),
        (None, None) => (r.num("framing.stud_spacing_in", 16.0), r.source("framing.stud_spacing_in")),
    };
    let spacing_in = if spacing_in.is_finite() { spacing_in } else { 16.0 };
    (spacing_in.clamp(4.0, 48.0), sp_src)
}

/// A steel stud's gauge (its text's, else the rules'); none for wood.
fn stud_gauge(material: &str, wood: bool, r: &Rules, src: &Source) -> (String, Source) {
    match text_gauge(material) {
        Some(g) => (g, src.clone()),
        None if wood => (String::new(), src.clone()),
        None => (r.text("framing.steel_gauge"), r.source("framing.steel_gauge")),
    }
}

/// A wood stud as its text names it (`2x6`).
fn wood_name(material: &str) -> Option<String> {
    let up = material.to_ascii_uppercase();
    up.find("2X").and_then(|i| {
        let n: String = up.get(i + 2..).unwrap_or_default().chars().take_while(char::is_ascii_digit).take(3).collect();
        (!n.is_empty()).then(|| format!("2x{n}"))
    })
}

/// A wall type's studs as its framing is laid (Q6594): what they are (`2x6`, `3 5/8" 20 ga`,
/// `5 1/2" metal stud`) and their spacing (inches), each with where it comes from; a steel stud's
/// gauge on its own when the type names none (the rules' gauge is a default, the depth is not).
pub(crate) struct Studs {
    pub size: String,
    pub size_src: Source,
    pub gauge: Option<(String, Source)>,
    pub spacing_in: f64,
    pub spacing_src: Source,
}

/// The studs of a wall type's framing layer; none when its build-up has no framing (masonry,
/// concrete) or none was read.
pub(crate) fn studs_of(wt: &cadaddy_walk3d::WallType, r: &Rules) -> Option<Studs> {
    let asm = wt.assembly.as_ref()?;
    let layer =
        asm.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS).find(|l| l.category.trim().eq_ignore_ascii_case("framing") && !l.in_cavity)?;
    let src = type_source(wt, asm);
    let wood = is_wood(r, &layer.material);
    let depth_in = layer_depth(layer).max(1.5);
    // The legend reader's stand-in depth where the legend gives none is a default, not the legend's.
    let depth_src = if layer.material.contains("(depth not given)") {
        Source::from_doc(SourceKind::Default, &format!("{}: the legend gives no stud depth (a stand-in depth)", wt.name))
    } else {
        src.clone()
    };
    let (spacing_in, spacing_src) = stud_spacing(wt, asm, layer, r, &src);
    let (size, size_src, gauge) = if wood {
        match wood_name(&layer.material) {
            Some(n) => (n, src, None),
            None => (lumber(depth_in), depth_src, None),
        }
    } else {
        let size = inches_text(depth_in);
        match text_gauge(&layer.material) {
            Some(g) => (format!("{size} {g}"), depth_src, None),
            None => {
                let (g, g_src) = stud_gauge(&layer.material, false, r, &src);
                (format!("{size} metal stud"), depth_src, (!g.is_empty()).then_some((g, g_src)))
            }
        }
    };
    Some(Studs { size, size_src, gauge, spacing_in, spacing_src })
}

/// The wood studs of a built wall's type (`2x6`); none when its type is not framed with wood
/// studs or has no layers.
pub(super) fn studs_of_wall(sp: &BuildingSpec, r: &Rules, w: &Wall) -> Option<String> {
    let wt = sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type))?;
    studs_of(wt, r).map(|s| s.size).filter(|s| s.to_ascii_lowercase().starts_with("2x"))
}

/// The studs, plates or tracks, headers, sills and blocking of a framing layer; the studs'
/// positions (along the wall) and indices, the stud's width along the wall, the plates' heights
/// (bottom, top).
#[allow(clippy::too_many_arguments)]
fn frame(
    w: &Wall,
    wt: &cadaddy_walk3d::WallType,
    asm: &Assembly,
    pl: &Placed,
    r: &Rules,
    ctx: &Ctx,
    k: f64,
    upf: f64,
    batch: &mut Batch,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    emit: bool,
    packs: &[super::bearings::Pack],
    plan: &StudPlan,
    laid: &mut Vec<(f64, f64, f64)>,
) -> (Vec<(f64, usize)>, f64, (f64, f64)) {
    let material = pl.layer.material.clone();
    let wood = is_wood(r, &material);
    let depth_in = layer_depth(pl.layer).max(1.5);
    let (spacing_in, sp_src) = stud_spacing(wt, asm, pl.layer, r, src);
    let (gauge, g_src) = stud_gauge(&material, wood, r, src);
    let size = inches_text(depth_in);
    let named = wood_name(&material);
    let (ty, item) = if wood {
        let l = named.clone().unwrap_or_else(|| lumber(depth_in));
        (format!("wood {l}"), format!("{l} wood stud"))
    } else {
        (format!("steel {gauge}"), format!("{size} {gauge} steel stud"))
    };
    let f = if wood { r.num("framing.wood_thickness_in", 1.5) } else { r.num("framing.steel_flange_in", 1.25) } * k;
    let (jambs, jacks) = jamb_counts(r, wood);
    // The openings it frames: each door's and window's rough opening as the unit stands (Q6727),
    // not the gap the wall was built with; each one's header and jamb studs as the documents give
    // them for its wall and rooms (Q6741).
    let stud = named.clone().unwrap_or_else(|| lumber(depth_in));
    // A rough opening at the wall's end runs on into the next piece of its line (Q6792).
    let line_ends = (plan.line_s(w, 0.0), plan.line_s(w, plan.line_len));
    let line_bounds = (line_ends.0.min(line_ends.1).min(w.s0), line_ends.0.max(line_ends.1).max(w.s1));
    let ros = rough_openings_of(w, &ctx.units, r, k, f, wood, &stud, line_bounds, plan.stops);
    let framed = Wall { holes: ros.iter().map(|o| o.h).collect(), ..w.clone() };
    let w = &framed;
    let heads: Vec<Head> = ros.iter().map(|o| head_of(w, o, r, Some(ctx), wood, &stud, depth_in, k, (jambs, jacks), Some(&plan.kind))).collect();
    let plates = r.nums(if wood { "framing.wood_plates" } else { "framing.steel_plates" });
    let (n_bottom, n_top) = (
        plates.first().copied().unwrap_or(1.0).round().clamp(0.0, 4.0) as usize,
        plates.get(1).copied().unwrap_or(1.0).round().clamp(0.0, 4.0) as usize,
    );
    let plate_t = if wood { 1.5 * k } else { 0.0 };
    let (bottom_h, top_h) = (plate_t * n_bottom as f64, plate_t * n_top as f64);
    let short = if wood { 0.0 } else { r.num("framing.steel_stud_short_in", 0.5) * k };
    let (z0, z1) = (w.zf + bottom_h, w.zt - top_h - short);
    let stud_len_ft = ((z1 - z0) / upf).max(0.0);
    let mut out: Vec<(f64, usize)> = Vec::new();
    let mk_stud_with = |batch: &mut Batch, s: f64, za: f64, zb: f64, role: &str, extra: Vec<(&'static str, String, Source)>| -> usize {
        if !emit {
            return usize::MAX;
        }
        let mut p = base(Piece::new("framing", "stud", item.clone(), &w.level, src.clone()));
        p.ty = ty.clone();
        p.size = size.clone();
        p.length_ft = ((zb - za) / upf).max(0.0);
        p = p.computed("role", role).with("spacing_in", num_text(spacing_in), sp_src.clone());
        if !gauge.is_empty() {
            p = p.with("gauge", gauge.clone(), g_src.clone());
        }
        p.extra.extend(extra);
        p.blocks.push(w.block(s - f / 2.0, s + f / 2.0, pl.off, pl.depth, za, zb));
        batch.push(p)
    };
    let mk_stud = |batch: &mut Batch, s: f64, za: f64, zb: f64, role: &str| -> usize { mk_stud_with(batch, s, za, zb, role, Vec::new()) };
    let sp = spacing_in * k;
    let in_hole = |s: f64| w.holes.iter().find(|h| s > h.s0 - f * 0.5 && s < h.s1 + f * 0.5);
    // Kings and jacks either side of each opening.
    let mut fixed: Vec<f64> = Vec::new();
    // Where studs stand already (along the wall, bottom, top): one stud a place (Q6727); the
    // studs the other pieces of its line stood there too (Q6792).
    let mut taken: Vec<(f64, f64, f64)> = laid
        .iter()
        .map(|(p, a, b)| (plan.line_s(w, *p), *a, *b))
        .filter(|(x, _, _)| *x > w.s0 - 2.0 * f && *x < w.s1 + 2.0 * f)
        .take(MAX_PER_WALL)
        .collect();
    let seeded = taken.len();
    for js in jamb_studs(w, f, &heads, line_bounds) {
        let top = js.top.unwrap_or(z1);
        if taken.iter().any(|(x, a, b)| (x - js.s).abs() < f - STUD_EPS * k && *a < top && *b > z0) {
            continue;
        }
        // Jacks the documents' note gives an engineered header's ends (Q6792): why so many.
        let note = heads.get(js.head).and_then(|h| h.jacks_by.as_ref()).filter(|_| js.role == "jack");
        let i = match note {
            Some((n, src, why)) => mk_stud_with(
                batch,
                js.s,
                z0,
                top,
                js.role,
                vec![("pack_studs", n.to_string(), src.clone()), ("pack_basis", why.chars().take(300).collect::<String>(), src.clone())],
            ),
            None => mk_stud(batch, js.s, z0, top, js.role),
        };
        out.push((js.s, i));
        fixed.push(js.s);
        taken.push((js.s, z0, top));
    }
    // A stud pack under each girder bearing on the wall (Q6754), centred under the bearing and
    // standing for the layout studs there; a jamb stud already standing in it is one of its studs.
    for pk in packs {
        let n = pk.studs.clamp(1, 8);
        let half = f * (n as f64 - 1.0) / 2.0;
        let (lo, hi) = (w.s0 + f / 2.0 + half, w.s1 - f / 2.0 - half);
        let c = (pk.at - w.o).dot(w.u);
        if !(c.is_finite() && hi >= lo) {
            *batch.tally.entry("pack:wall too short".into()).or_default() += 1;
            continue;
        }
        let c = c.max(lo).min(hi);
        let xs: Vec<f64> = (0..n).map(|j| c - half + f * j as f64).collect();
        if xs.iter().any(|x| in_hole(*x).is_some()) {
            *batch.tally.entry("pack:over an opening".into()).or_default() += 1;
            continue;
        }
        for x in xs {
            if taken.iter().any(|(t, a, b)| (t - x).abs() < f - STUD_EPS * k && *a < z1 && *b > z0) {
                fixed.push(x);
                continue;
            }
            let mut extra = vec![
                ("pack_studs", n.to_string(), pk.source.clone()),
                ("carries", pk.carries.clone(), Source::computed()),
                ("pack_basis", pk.why.chars().take(300).collect::<String>(), pk.source.clone()),
            ];
            if let Some(dn) = pk.detail_studs {
                extra.push(("pack_detail_studs", dn.to_string(), Source::computed()));
            }
            if let Some(l) = &pk.from_above {
                extra.push(("carries_from", format!("the stud pack over it on {l}"), Source::computed()));
            }
            let i = mk_stud_with(batch, x, z0, z1, "pack", extra);
            if let Some(p) = batch.pieces.get_mut(i) {
                p.inferred = pk.inferred.clone();
            }
            out.push((x, i));
            fixed.push(x);
            taken.push((x, z0, z1));
        }
    }
    // The packs at the walls meeting its face and at its corners, and its end studs (Q6792):
    // studs added to the layout, standing for its layout studs where they fall; none at an end
    // another piece of its line runs on past (the layout runs on there).
    let (line_a, line_b) = (plan.line_s(w, f / 2.0), plan.line_s(w, plan.line_len - f / 2.0));
    let (line_lo, line_hi) = (line_a.min(line_b), line_a.max(line_b));
    let mut conds: Vec<(f64, &'static str, Option<(usize, Source, String)>)> = Vec::new();
    for m in plan.meets.iter().take(MAX_PER_WALL) {
        let (n, psrc, why) = wallpacks::studs_for(r, wallpacks::INTERSECTION, &plan.kind);
        let nf = n as f64;
        // A pack as wide as the meeting wall stands centred on it; a narrower one each side of it.
        let xs: Vec<f64> = if nf * f >= m.width - f * 0.5 {
            (0..n).map(|j| m.s - f * (nf - 1.0) / 2.0 + f * j as f64).collect()
        } else {
            let left = n / 2;
            (0..left)
                .map(|j| m.s - m.width / 2.0 - f / 2.0 - f * j as f64)
                .chain((0..n - left).map(|j| m.s + m.width / 2.0 + f / 2.0 + f * j as f64))
                .collect()
        };
        for x in xs {
            conds.push((x, "intersection", Some((n, psrc.clone(), why.clone()))));
        }
    }
    for end in 0..2usize {
        if plan.runs_on.get(end).copied().unwrap_or(false) {
            continue;
        }
        let (at, inward) = if end == 0 { (w.s0 + f / 2.0, 1.0) } else { (w.s1 - f / 2.0, -1.0) };
        let j = plan.stud_jn.get(end).copied().unwrap_or_default();
        if j.corner && j.bent {
            let (n, psrc, why) = wallpacks::studs_for(r, wallpacks::CORNER, &plan.kind);
            // The corner's pack: the wall laying its corner first stands all but the other wall's
            // end stud.
            let here = if plan.corner_mine.get(end).copied().unwrap_or(true) { n.saturating_sub(1).max(1) } else { 1 };
            for i in 0..here {
                conds.push((at + inward * f * i as f64, "corner", Some((n, psrc.clone(), why.clone()))));
            }
        } else {
            conds.push((at, "common", None));
        }
    }
    for (x, role, pack) in conds {
        if x < line_lo - f * 0.05 || x > line_hi + f * 0.05 || in_hole(x).is_some() {
            if pack.is_some() {
                *batch.tally.entry(format!("condition:{role} pack stud over an opening or past the wall")).or_default() += 1;
            }
            continue;
        }
        if taken.iter().any(|(t, a, b)| (t - x).abs() < f - STUD_EPS * k && *a < z1 && *b > z0) {
            continue;
        }
        let extra = match &pack {
            Some((n, psrc, why)) => {
                vec![("pack_studs", n.to_string(), psrc.clone()), ("pack_basis", why.chars().take(300).collect::<String>(), psrc.clone())]
            }
            None => Vec::new(),
        };
        let i = mk_stud_with(batch, x, z0, z1, role, extra);
        out.push((x, i));
        fixed.push(x);
        taken.push((x, z0, z1));
    }
    // The layout on its line's module: every mark from the line's start (Q6792), so the pieces of
    // one line keep one layout through the walls crossing it.
    let (pa, pb) = (plan.line_p(w, w.s0 + f / 2.0), plan.line_p(w, w.s1 - f / 2.0));
    let (p_lo, p_hi) = (pa.min(pb), pa.max(pb));
    let first = ((p_lo - f / 2.0) / sp - 1e-9).ceil().max(0.0);
    let mut layout: Vec<f64> = Vec::new();
    let mut n = 0usize;
    let mut p = f / 2.0 + first * sp;
    while p <= p_hi + 1e-6 && n < MAX_PER_WALL && first.is_finite() && sp > 0.0 {
        layout.push(plan.line_s(w, p));
        p += sp;
        n += 1;
    }
    layout.sort_by(f64::total_cmp);
    let min_cripple = r.num("framing.min_cripple_in", 4.0) * k;
    // What the other trades set in this wall (boxes, devices, equipment): no stud stands in one
    // (Q6623). A stud the layout puts through one stands at its side instead (the box fastened to
    // it, in the bay); a thing wider than a bay gets a stud each side and cripples over and under.
    let things = if r.get("framing.box_beside_stud").and_then(Value::as_bool) == Some(false) {
        Vec::new()
    } else {
        in_wall_things(w, ctx, pl, z0, z1, r.num("framing.in_wall_min_in", 0.25).max(0.0) * k)
    };
    let beside_src = r.source("framing.box_beside_stud");
    // A jamb stud of an opening stays where the opening needs it: a thing in it is for review.
    for x in &fixed {
        if let Some(t) = things.iter().find(|t| t.a < x + f / 2.0 - STUD_EPS * k && t.b > x - f / 2.0 + STUD_EPS * k) {
            *batch.tally.entry(format!("stuck:{}", t.what)).or_default() += 1;
        }
    }
    // Then each one laid: a stud, or a cripple, is laid once where another of its height stands.
    let lo = w.s0 + f / 2.0;
    let hi = w.s1 - f / 2.0;
    let mut cripples: Vec<(f64, f64, f64, Vec<(&'static str, String, Source)>)> = Vec::new();
    let near = f - STUD_EPS * k;
    let on_mark = r.num("framing.layout_tolerance_in", 0.5).clamp(0.0, 4.0) * k;
    for s in layout {
        // An opening's jamb stud on the layout's mark stands for its stud; one standing in it
        // off the mark gets the layout stud tight beside it, on the layout's side, so no bay
        // outside the opening is wider than the spacing (Q6727); none where there is no room.
        let s = match fixed.iter().find(|x| (*x - s).abs() < f) {
            None => s,
            Some(x) if (x - s).abs() <= on_mark + 1e-9 => continue,
            Some(x) => {
                let c = if *x <= s { x + f } else { x - f };
                if c < lo - 1e-6 || c > hi + 1e-6 || in_hole(c).is_some() || fixed.iter().any(|y| (y - c).abs() < near) {
                    continue;
                }
                c
            }
        };
        // The stud's pieces: a common stud, or the cripples under and over an opening.
        let (pieces, hole): (Vec<(f64, f64)>, bool) = match in_hole(s) {
            None => (vec![(z0, z1)], false),
            Some(h) => {
                let mut v = Vec::new();
                if h.z0 - z0 > min_cripple {
                    v.push((z0, h.z0 - plate_t.max(f * 0.0)));
                }
                let depth = w.holes.iter().position(|x| std::ptr::eq(x, h)).and_then(|i| heads.get(i)).map_or(0.0, |hd| hd.depth_in);
                let top = h.z1 + if wood { depth * k } else { 0.0 };
                if z1 - top > min_cripple {
                    v.push((top, z1));
                }
                (v, true)
            }
        };
        let role = if hole { "cripple" } else { "common" };
        // A moved stud keeps out of the openings (their kings stand there), a cripple under its own.
        let ok = |c: f64| c >= lo - 1e-6 && c <= hi + 1e-6 && (hole || in_hole(c).is_none());
        for (za, zb) in pieces {
            let mut put =
                |batch: &mut Batch, taken: &mut Vec<(f64, f64, f64)>, c: f64, role: &str, extra: Vec<(&'static str, String, Source)>| -> bool {
                    if taken.iter().any(|(x, a, b)| (x - c).abs() < near && *a < zb && *b > za) {
                        return false;
                    }
                    let i = mk_stud_with(batch, c, za, zb, role, extra);
                    taken.push((c, za, zb));
                    if !hole {
                        out.push((c, i));
                    }
                    true
                };
            match clear_of(s, za, zb, f, spacing_in * k, &things, &ok) {
                Clear::Here => {
                    put(batch, &mut taken, s, role, Vec::new());
                }
                Clear::Moved { to, what } => {
                    let extra = vec![
                        ("moved_for", what.clone(), beside_src.clone()),
                        ("layout_at_in", num_text(((s - w.s0) / k * 100.0).round() / 100.0), Source::computed()),
                        ("moved_in", num_text(((to - s) / k * 100.0).round() / 100.0), Source::computed()),
                    ];
                    // A stud already at the thing's side holds it: none is added.
                    if put(batch, &mut taken, to, role, extra) {
                        *batch.tally.entry(format!("moved:{what}")).or_default() += 1;
                    }
                }
                Clear::Around { left, right, za: ta, zb: tb, what } => {
                    let frames = || vec![("frames", what.clone(), beside_src.clone())];
                    let mut added = false;
                    for c in [left, right].into_iter().flatten() {
                        added |= put(batch, &mut taken, c, if hole { "cripple" } else { "jamb" }, frames());
                    }
                    if added {
                        *batch.tally.entry(format!("framed:{what}")).or_default() += 1;
                    }
                    // The layout's stud over and under it, as cripples.
                    if ta - za > min_cripple {
                        cripples.push((s, za, ta, frames()));
                    }
                    if zb - tb > min_cripple {
                        cripples.push((s, tb, zb, frames()));
                    }
                }
                Clear::Stuck { what } => {
                    *batch.tally.entry(format!("stuck:{what}")).or_default() += 1;
                    put(batch, &mut taken, s, role, Vec::new());
                }
            }
        }
    }
    // The cripples over and under a wide thing clear the things above and below it too.
    let in_wall = |c: f64| c >= lo - 1e-6 && c <= hi + 1e-6;
    let free = |taken: &[(f64, f64, f64)], c: f64, za: f64, zb: f64| !taken.iter().any(|(x, a, b)| (x - c).abs() < near && *a < zb && *b > za);
    for (s, za, zb, extra) in cripples {
        match clear_of(s, za, zb, f, spacing_in * k, &things, &in_wall) {
            Clear::Here => {
                if free(&taken, s, za, zb) {
                    mk_stud_with(batch, s, za, zb, "cripple", extra);
                    taken.push((s, za, zb));
                }
            }
            Clear::Moved { to, what } => {
                if !free(&taken, to, za, zb) {
                    continue;
                }
                let mut extra = extra;
                extra.push(("moved_for", what.clone(), beside_src.clone()));
                extra.push(("moved_in", num_text(((to - s) / k * 100.0).round() / 100.0), Source::computed()));
                mk_stud_with(batch, to, za, zb, "cripple", extra);
                taken.push((to, za, zb));
                *batch.tally.entry(format!("moved:{what}")).or_default() += 1;
            }
            // Another wide thing over or under it: the jambs round that one hold it.
            Clear::Around { .. } | Clear::Stuck { .. } => {}
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    if !emit {
        remember(laid, &taken, seeded, plan, w);
        return (out, f, (bottom_h, top_h));
    }
    let stud_idx: Vec<usize> = out.iter().map(|x| x.1).collect();
    // Plates (wood) or tracks (steel): the bottom stops at door openings.
    let (kind, stock, pitem) = if wood {
        ("plate", r.num("framing.plate_stock_ft", 16.0), format!("{} wood plate", named.clone().unwrap_or_else(|| lumber(depth_in))))
    } else {
        ("track", r.num("framing.track_stock_ft", 10.0), format!("{size} {gauge} steel track"))
    };
    let doors: Vec<(f64, f64)> = w.holes.iter().filter(|h| h.z0 <= w.zf + 1e-6).map(|h| (h.s0, h.s1)).collect();
    let mut bottom_runs: Vec<(f64, f64)> = Vec::new();
    let mut at = w.s0;
    for (a, b) in geo::merge(doors) {
        if a > at {
            bottom_runs.push((at, a));
        }
        at = at.max(b);
    }
    if w.s1 > at {
        bottom_runs.push((at, w.s1));
    }
    let pt = if wood { 1.5 * k } else { 0.5 * k };
    let add_run = |batch: &mut Batch, a: f64, b: f64, z: f64, role: &str| {
        let mut sa = a;
        for (len, cut) in geo::stock_cuts((b - a) / upf, stock) {
            let sb = (sa + len * upf).min(b);
            let mut p = base(Piece::new("framing", kind, pitem.clone(), &w.level, src.clone()));
            p.ty = ty.clone();
            p.size = size.clone();
            p.length_ft = len;
            p = p.computed("role", role).computed("cut", if cut { "true" } else { "false" }).with(
                "stock_ft",
                num_text(stock),
                r.source(if wood { "framing.plate_stock_ft" } else { "framing.track_stock_ft" }),
            );
            p.blocks.push(w.block(sa, sb, pl.off, pl.depth, z, z + pt));
            // A plate's studs stand on it.
            let mine: Vec<usize> = out.iter().filter(|(s, i)| *s >= sa - f && *s <= sb + f && *i != usize::MAX).map(|(_, i)| *i).take(48).collect();
            let pi = batch.push(p);
            for si in mine {
                batch.link(pi, si);
            }
            sa = sb;
        }
    };
    for n in 0..n_bottom.max(usize::from(!wood)) {
        for (a, b) in &bottom_runs {
            add_run(batch, *a, *b, w.zf + pt * n as f64, "bottom");
        }
    }
    for n in 0..n_top.max(usize::from(!wood)) {
        add_run(batch, w.s0, w.s1, w.zt - pt * (n as f64 + 1.0), "top");
    }
    // Headers over the openings and sills under windows. A wood header bears on its jacks (the
    // rough opening and a jack's width each side), a steel one laps past its kings; neither runs
    // past the wall's ends (Q6727).
    for ((h, o), hd) in w.holes.iter().zip(&ros).zip(&heads) {
        let width_ft = (h.s1 - h.s0) / upf;
        let unit = o.unit.clone().unwrap_or_else(|| "cased opening".into());
        if h.z1 < w.zt - 1e-6 {
            let (item, depth, bearing, hsrc) = if wood {
                let bearing = if hd.jacks > 0 { f * hd.jacks as f64 } else { r.num("framing.header_bearing_in", 3.0) * k };
                (hd.item.clone(), hd.depth_in * k, bearing, hd.source.clone())
            } else {
                (
                    format!("{size} {gauge} track header"),
                    1.25 * k,
                    r.num("framing.steel_header_bearing_in", 6.0) * k,
                    r.source("framing.header_bearing_in"),
                )
            };
            let (a, b) = ((h.s0 - bearing).max(line_bounds.0), (h.s1 + bearing).min(line_bounds.1));
            let mut p = base(Piece::new("framing", "header", item, &w.level, hsrc.clone()));
            p.ty = ty.clone();
            p.size = size.clone();
            p.length_ft = (b - a) / upf;
            let ro_src = o.basis.as_deref().map_or_else(|| r.source("framing.ro_width_in"), |b| Source::from_doc(SourceKind::Rule, b));
            p = p
                .computed("opening_ft", num_text(width_ft))
                .computed("rough_opening_in", num_text(((h.s1 - h.s0) / k * 100.0).round() / 100.0))
                .with("rough_opening_head_in", num_text(((h.z1 - w.zf) / k * 100.0).round() / 100.0), ro_src.clone())
                .with("frames", unit.clone(), ro_src);
            if o.clipped > 1e-9 {
                // The frame's rough opening beside the one framed, and why (Q6753).
                p = p.computed("rough_opening_frame_in", num_text(((h.s1 - h.s0 + o.clipped) / k * 100.0).round() / 100.0)).with(
                    "rough_opening_clipped",
                    format!(
                        "{}\" narrower: its jamb stud stands against the wall it runs on to, that wall's studs its king",
                        num_text((o.clipped / k * 1000.0).round() / 1000.0)
                    ),
                    r.source("framing.unit_return_in"),
                );
            }
            if wood {
                p = p.with("plies", num_text(hd.plies), hsrc.clone()).computed("header_from", hd.by);
            }
            p.blocks.push(w.block(a, b, pl.off, pl.depth, h.z1, (h.z1 + depth).min(w.zt)));
            let hi = batch.push(p);
            for (s, i) in &out {
                if (*s - h.s0).abs() < f * 4.0 || (*s - h.s1).abs() < f * 4.0 {
                    batch.link(hi, *i);
                }
            }
        }
        if h.z0 > w.zf + 1e-6 {
            let mut p = base(Piece::new("framing", if wood { "plate" } else { "track" }, pitem.clone(), &w.level, src.clone()));
            p.ty = ty.clone();
            p.size = size.clone();
            p.length_ft = width_ft;
            p = p.computed("role", "sill").with("frames", unit, r.source("framing.ro_width_in"));
            p.blocks.push(w.block(h.s0, h.s1, pl.off, pl.depth, h.z0 - pt, h.z0));
            batch.push(p);
        }
    }
    // Fire blocking in tall wood walls.
    let every = r.num("framing.fire_block_over_ft", 10.0) * upf;
    if wood && every > 0.0 && w.zt - w.zf > every {
        let mut z = w.zf + every;
        while z < w.zt - 1e-6 {
            for pair in out.windows(2).take(MAX_PER_WALL) {
                let [(a, ia), (b, ib)] = pair else { continue };
                if b - a <= f * 1.01 || in_hole((a + b) / 2.0).is_some() {
                    continue;
                }
                let mut p = base(Piece::new(
                    "framing",
                    "blocking",
                    format!("{} fire blocking", named.clone().unwrap_or_else(|| lumber(depth_in))),
                    &w.level,
                    r.source("framing.fire_block_over_ft"),
                ));
                p.ty = ty.clone();
                p.size = size.clone();
                p.length_ft = (b - a - f) / upf;
                p.blocks.push(w.block(a + f / 2.0, b - f / 2.0, pl.off, pl.depth, z - 0.75 * k, z + 0.75 * k));
                let bi = batch.push(p);
                batch.link(bi, *ia);
                batch.link(bi, *ib);
            }
            z += every;
        }
    }
    let _ = stud_idx;
    let _ = stud_len_ft;
    remember(laid, &taken, seeded, plan, w);
    (out, f, (bottom_h, top_h))
}

/// Keep the studs a wall stood (`taken` past the `seeded` its line's other pieces stood) along its
/// line, for the next piece of the line.
fn remember(laid: &mut Vec<(f64, f64, f64)>, taken: &[(f64, f64, f64)], seeded: usize, plan: &StudPlan, w: &Wall) {
    if plan.group == 0 {
        return;
    }
    for (x, a, b) in taken.iter().skip(seeded).take(MAX_PER_WALL) {
        if laid.len() >= 50 * MAX_PER_WALL {
            break;
        }
        laid.push((plan.line_p(w, *x), *a, *b));
    }
}

/// A jamb stud of an opening: where along the wall, its top (a jack: the opening's head; a king:
/// none, full height), its role and the way off its opening (-1: towards smaller s).
#[derive(Clone, Copy, Debug, PartialEq)]
struct JambStud {
    s: f64,
    top: Option<f64>,
    role: &'static str,
    away: f64,
    /// Its opening's (the index of its head).
    head: usize,
}

/// The jamb studs of `w`'s openings (their rough openings), `f` wide: each opening's `jacks`
/// under its header at its sides, its `kings` beyond them (`heads`, one per opening); one off
/// the wall's end is none.
fn jamb_studs(w: &Wall, f: f64, heads: &[Head], bounds: (f64, f64)) -> Vec<JambStud> {
    let mut out = Vec::new();
    // Within its line (Q6792): an opening at a piece's end has its far jambs in the next piece.
    let in_wall = |s: f64| s - f / 2.0 >= bounds.0 - f * 0.05 && s + f / 2.0 <= bounds.1 + f * 0.05;
    for (hi, (h, hd)) in w.holes.iter().zip(heads).take(MAX_PER_WALL).enumerate() {
        let (jambs, jacks) = (hd.kings, hd.jacks);
        let headed = h.z1 < w.zt - 1e-6;
        for side in [-1.0f64, 1.0] {
            let edge = if side < 0.0 { h.s0 } else { h.s1 };
            for j in 0..jacks.min(usize::from(headed) * jacks) {
                let s = edge + side * (f * (j as f64 + 0.5));
                if !in_wall(s) {
                    continue;
                }
                out.push(JambStud { s, top: Some(h.z1), role: "jack", away: side, head: hi });
            }
            for j in 0..jambs {
                let s = edge + side * (f * ((j + if headed { jacks } else { 0 }) as f64 + 0.5));
                if !in_wall(s) {
                    continue;
                }
                out.push(JambStud { s, top: None, role: "king", away: side, head: hi });
            }
        }
    }
    out
}

/// A framing layer's king studs each side of an opening and jacks under its header (wood only).
fn jamb_counts(r: &Rules, wood: bool) -> (usize, usize) {
    let jambs = r.num("framing.jamb_studs", 1.0).round().clamp(0.0, 4.0) as usize;
    let jacks = if wood { r.num("framing.jack_studs", 1.0).round().clamp(0.0, 4.0) as usize } else { 0 };
    (jambs, jacks)
}

/// [`rough_openings`] of `w` with the rules' allowances (a door's by its frame: [`door_frame`]),
/// for studs `f` wide (as many jamb studs a side as the documents or rules give any opening).
#[allow(clippy::too_many_arguments)]
fn rough_openings_of(
    w: &Wall,
    units: &InWallIndex,
    r: &Rules,
    k: f64,
    f: f64,
    wood: bool,
    stud: &str,
    bounds: (f64, f64),
    stops: [bool; 2],
) -> Vec<Rough> {
    let allow = ro_allowance(r, k);
    let (jambs, jacks) = jamb_counts(r, wood);
    let (most_kings, most_jacks) = if wood { r.headers.most_studs(stud) } else { (0, 0) };
    // The jacks a note gives engineered headers (Q6792).
    let noted = if wood {
        r.facts_of(wallpacks::ENGINEERED_JACKS).filter_map(|f| f.number).fold(0.0f64, f64::max).round().clamp(0.0, 4.0) as usize
    } else {
        0
    };
    let most_jacks = most_jacks.max(noted);
    let at = units_on(w, units, k);
    let mut ros = rough_openings(w, &at, &allow, 2.0 * f * (jambs.max(most_kings) + jacks.max(most_jacks)) as f64, bounds);
    // A wall run on across a door or window to another wall's face (Q6753, `stops`): the
    // opening's jacks (a steel wall's kings) stand against that face, so a rough opening whose
    // frame allowance runs into their room stops their width short of it (never inside the unit's
    // own frame); the stopping wall's studs stand for its king.
    let n = if wood && jacks > 0 { jacks } else { jambs.max(1) } as f64;
    for o in ros.iter_mut().filter(|o| o.unit.is_some()) {
        let (ulo, uhi) = at
            .iter()
            .filter(|x| x.h.s1 > o.h.s0 && x.h.s0 < o.h.s1)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x.h.s0), b.max(x.h.s1)));
        if !(ulo.is_finite() && uhi.is_finite()) {
            continue;
        }
        if stops[1] {
            let edge = (w.s1 - n * f).max(uhi);
            if edge < o.h.s1 - 1e-9 {
                o.clipped += o.h.s1 - edge;
                o.h.s1 = edge;
            }
        }
        if stops[0] {
            let edge = (w.s0 + n * f).min(ulo);
            if edge > o.h.s0 + 1e-9 {
                o.clipped += edge - o.h.s0;
                o.h.s0 = edge;
            }
        }
    }
    ros
}

/// How deep (inches) a door's or window's frame stands in a wall's body for the wall's layers to be
/// cut round it (Q6826).
const LAYER_CUT_INTO_IN: f64 = 0.5;
/// How far past a wall's end, bottom or top (inches) a door's or window's frame may stand and its
/// rough opening still take in the wall's edge: the most a rough opening allowance is.
const LAYER_CUT_REACH_IN: f64 = 12.0;

/// A door's or window's rough opening allowance (Q6727, Q6741): across its width (half each side)
/// and over its head, drawing units, and why (a door frame's rule).
fn ro_allowance(r: &Rules, k: f64) -> impl Fn(&AtWall) -> (f64, f64, Option<String>) + '_ {
    let aw = r.num("framing.ro_width_in", 0.5).clamp(0.0, 12.0) * k;
    let ah = r.num("framing.ro_height_in", 0.5).clamp(0.0, 12.0) * k;
    move |x: &AtWall| {
        if x.what != "door" {
            return (aw, ah, None);
        }
        match door_frame(r, x.frame.as_deref()) {
            Some((jamb, head, why)) => (2.0 * jamb * k, head * k, Some(why)),
            None => (aw, ah, None),
        }
    }
}

/// `w` with every opening its layers are cut at (Q6826): the openings it is built with and the
/// rough opening of each door and window it hosts, as its stud layout frames it, so a window set
/// in a wall built solid there (or standing off the gap the wall was built with) has its board,
/// sheathing, batts, furring and finish stopped round it too. Openings that overlap are one.
/// `past_ends`: a rough opening keeps its part past the wall's ends (the stud bays its batts fill
/// follow the studs, which stand on the wall's line past its end at an opening, Q6792).
pub(super) fn with_unit_openings(w: &Wall, units: &InWallIndex, r: &Rules, k: f64, past_ends: bool) -> Wall {
    // A door or window just past its end (in the gap between two pieces of a wall, or under a wall
    // built over its head) takes the wall's end in its rough opening as much as the other piece's
    // (their allowance); a frame set towards one face
    // (in the sheathing plane) with its centreline outside the wall's middle still stands in its
    // body: the layers are cut round both.
    let pad = LAYER_CUT_REACH_IN * k;
    let reach = Wall { s0: w.s0 - pad, s1: w.s1 + pad, zf: w.zf - pad, zt: w.zt + pad, ..w.clone() };
    let at: Vec<AtWall> = units_on(&reach, units, k)
        .into_iter()
        .map(|mut x| {
            x.hosted |= x.into >= LAYER_CUT_INTO_IN * k;
            x
        })
        .collect();
    if at.is_empty() {
        return w.clone();
    }
    let allow = ro_allowance(r, k);
    let mut holes = w.holes.clone();
    let bounds = if past_ends { (f64::NEG_INFINITY, f64::INFINITY) } else { (w.s0, w.s1) };
    holes.extend(rough_openings(w, &at, &allow, 0.0, bounds).into_iter().map(|o| o.h));
    Wall { holes: one_per_place(holes), ..w.clone() }
}

/// Openings that overlap made one (the rectangle round both), so no area is taken out twice.
fn one_per_place(mut holes: Vec<Hole>) -> Vec<Hole> {
    holes.truncate(MAX_PER_WALL);
    let mut out: Vec<Hole> = Vec::with_capacity(holes.len());
    while let Some(mut h) = holes.pop() {
        // Grow it by each one it overlaps until it overlaps none left.
        loop {
            let before = holes.len();
            holes.retain(|o| {
                if o.overlap(h.s0, h.s1, h.z0, h.z1) > 0.0 {
                    h = Hole { s0: h.s0.min(o.s0), s1: h.s1.max(o.s1), z0: h.z0.min(o.z0), z1: h.z1.max(o.z1) };
                    false
                } else {
                    true
                }
            });
            let grown = out.iter().position(|o| o.overlap(h.s0, h.s1, h.z0, h.z1) > 0.0);
            if let Some(i) = grown {
                let o = out.swap_remove(i);
                h = Hole { s0: h.s0.min(o.s0), s1: h.s1.max(o.s1), z0: h.z0.min(o.z0), z1: h.z1.max(o.z1) };
                continue;
            }
            if holes.len() == before {
                break;
            }
        }
        out.push(h);
    }
    out.sort_by(|a, b| a.s0.total_cmp(&b.s0).then(a.z0.total_cmp(&b.z0)));
    out
}

/// A door frame's allowance (Q6741): how far the stud face stands past each leaf edge and the
/// header over the leaf (inches), and why: the rules' row for the frame its properties name, else
/// the assumed frame's (`framing.door_frame_assumed`). None: the rules give no door frames.
fn door_frame(r: &Rules, frame: Option<&str>) -> Option<(f64, f64, String)> {
    let rows = r.list("framing.door_frames");
    let matches = |row: &Value, text: &str| {
        let up = text.to_ascii_uppercase();
        let tokens: Vec<&str> = up.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).filter(|t| !t.is_empty()).collect();
        row.get("words").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).any(|w| {
            let w = w.to_ascii_uppercase();
            if w.contains(' ') { up.contains(&w) } else { tokens.iter().any(|t| *t == w || t.trim_end_matches('.') == w.trim_end_matches('.')) }
        })
    };
    let of = |row: &Value, why: String| -> Option<(f64, f64, String)> {
        let jamb = row.get("jamb_in").and_then(Value::as_f64).filter(|v| v.is_finite() && (0.0..=6.0).contains(v))?;
        let head = row.get("head_in").and_then(Value::as_f64).filter(|v| v.is_finite() && (0.0..=12.0).contains(v))?;
        Some((jamb, head, why))
    };
    if let Some(f) = frame
        && let Some(row) = rows.iter().take(64).find(|row| matches(row, f))
    {
        let src = row.get("source").and_then(Value::as_str).unwrap_or("trade practice");
        return of(row, format!("door frame {f}: {src}"));
    }
    let assumed = r.text("framing.door_frame_assumed");
    let row = rows.iter().take(64).find(|row| !assumed.is_empty() && matches(row, &assumed))?;
    let src = row.get("source").and_then(Value::as_str).unwrap_or("trade practice");
    of(row, format!("{} ({assumed}); {src}", r.source_text("framing.door_frame_assumed")))
}

/// An opening's header and jamb studs (Q6741): what it is bought as, its plies and depth
/// (inches), the jacks under it and kings beside it a side, where they come from.
#[derive(Clone, Debug, PartialEq)]
struct Head {
    item: String,
    plies: f64,
    depth_in: f64,
    jacks: usize,
    kings: usize,
    source: Source,
    /// `schedule`, `detail` or `rules`.
    by: &'static str,
    /// The jacks a note gives an engineered header's ends (Q6792): its pack, source and words.
    jacks_by: Option<(usize, Source, String)>,
}

/// [`Head`] of the rough opening `o` of `w` (its studs `stud`, `stud_in` deep): the documents'
/// header for its wall and its rooms (`ctx`: the rooms either side), else the rules' table;
/// `counts` the rules' (kings, jacks). A steel wall's openings get kings only.
#[allow(clippy::too_many_arguments)]
fn head_of(
    w: &Wall,
    o: &Rough,
    r: &Rules,
    ctx: Option<&Ctx>,
    wood: bool,
    stud: &str,
    stud_in: f64,
    k: f64,
    counts: (usize, usize),
    kind: Option<&wallpacks::WallKind>,
) -> Head {
    let mut h = documented_head(w, o, r, ctx, wood, stud, stud_in, k, counts);
    // An engineered header (`LVL`) whose jacks the schedule or detail doesn't give: the jacks a
    // note gives its ends (`(3) 2X JACK STUDS EACH END OF LVL HEADERS`).
    let up = h.head.item.to_ascii_uppercase();
    let engineered = r.words("framing.header_docs_engineered").iter().any(|e| up.contains(e.as_str()));
    if wood && engineered && !h.jacks_given {
        let alone = wallpacks::WallKind { level: &w.level, storey: 1, storeys: &[], words: String::new() };
        if let Some((n, src, why)) = wallpacks::pick(r, wallpacks::ENGINEERED_JACKS, kind.unwrap_or(&alone), Some(&h.head.item)) {
            h.head.jacks = n.min(4);
            h.head.jacks_by = Some((n.min(4), src, why));
        }
    }
    h.head
}

/// A head as the documents or the rules give it, and whether the documents gave its jacks.
struct Documented {
    head: Head,
    jacks_given: bool,
}

#[allow(clippy::too_many_arguments)]
fn documented_head(
    w: &Wall,
    o: &Rough,
    r: &Rules,
    ctx: Option<&Ctx>,
    wood: bool,
    stud: &str,
    stud_in: f64,
    k: f64,
    counts: (usize, usize),
) -> Documented {
    let (jambs, jacks) = counts;
    let width_ft = (o.h.s1 - o.h.s0) / (12.0 * k);
    let rules = || Head {
        item: format!("{} header, {} plies", header_name(r, width_ft), num_text(r.num("framing.header_plies", 2.0).round().clamp(1.0, 4.0))),
        plies: r.num("framing.header_plies", 2.0).round().clamp(1.0, 4.0),
        depth_in: header_depth(r, width_ft),
        jacks,
        kings: jambs,
        source: r.source("framing.wood_header_by_span"),
        by: "rules",
        jacks_by: None,
    };
    if !wood {
        return Documented { head: Head { jacks: 0, ..rules() }, jacks_given: false };
    }
    let mid = (o.h.s0 + o.h.s1) / 2.0;
    let sides = headers::Sides {
        rooms: ctx
            .map(|c| {
                [-1.0, 1.0]
                    .iter()
                    .filter_map(|side| c.room_at(&w.level, w.at(mid, side * (w.t / 2.0 + 12.0 * k))))
                    .map(|rm| (rm.name.trim().to_ascii_uppercase(), rm.guest))
                    .collect()
            })
            .unwrap_or_default(),
    };
    match headers::pick(&r.headers, stud, stud_in, (o.h.s1 - o.h.s0) / k, o.unit.as_deref(), &sides) {
        Some(p) => Documented {
            jacks_given: p.jacks.is_some(),
            head: Head {
                item: p.beam.item(),
                plies: f64::from(p.beam.plies),
                depth_in: p.beam.depth_in,
                jacks: p.jacks.map_or(jacks, |n| n.min(4) as usize),
                kings: p.kings.map_or(jambs, |n| n.min(4) as usize),
                source: p.source,
                by: p.by,
                jacks_by: None,
            },
        },
        None => Documented { head: rules(), jacks_given: false },
    }
}

/// Where an opening's jamb studs (its king studs, and the jacks under a wood header) stand in a
/// wall as the stud layout puts them (Q6623): along the wall's axis (`o` + `u`·s) from `s0` to
/// `s1`, from `z0` to `z1`; `away` the way off the opening (-1: towards smaller s).
#[derive(Clone, Debug)]
pub(crate) struct Jamb {
    pub o: Vec2,
    pub u: Vec2,
    pub s0: f64,
    pub s1: f64,
    pub z0: f64,
    pub z1: f64,
    pub away: f64,
}

/// The jambs of the openings in `walls` (built wall elements), by wall: none for a wall with no
/// framing layer, or when the project turns the rule off. The source: the rules' (why no box stands
/// in a stud, and the jamb studs).
pub(crate) fn jambs_of(d: &Drawing, sp: &BuildingSpec, walls: &BTreeSet<Handle>) -> (HashMap<Handle, Vec<Jamb>>, String) {
    let r = Rules::of(d, sp);
    let src = format!("{}; {}", r.source_text("framing.box_beside_stud"), r.source_text("framing.jamb_studs"));
    let mut out: HashMap<Handle, Vec<Jamb>> = HashMap::new();
    if walls.is_empty() || r.get("framing.box_beside_stud").and_then(Value::as_bool) == Some(false) {
        return (out, src);
    }
    let upf = upf_of(sp);
    let k = upf / 12.0;
    // The doors and windows: the openings are their rough openings, as the stud layout frames them.
    let units: Vec<(String, InWall)> = d
        .model
        .iter()
        .filter_map(|e| {
            let part = super::super::wallgen::made_as(e).filter(|p| matches!(p.as_str(), "door" | "window"))?;
            let mut u = unit_of(e, &part)?;
            u.frame = props::read(&e.common.xdata).get("frame").map(Prop::text).map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
            Some((super::super::bspec::made_level(e).unwrap_or_default(), u))
        })
        .take(MAX_WALLS)
        .collect();
    let units = InWallIndex::new(units, upf);
    // The rooms either side of an opening pick a detail's header (and its jamb studs).
    let ctx = (!r.headers.details.is_empty()).then(|| Ctx::new(d, sp, false));
    // A piece of a wall framed as one through a door or window between its pieces, or run on
    // across one to the wall stopping it (Q6753), has the whole wall's jambs.
    let all: Vec<Wall> = d
        .model
        .iter()
        .filter(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"))
        .filter_map(|e| read_wall(e))
        .take(MAX_WALLS)
        .collect();
    let mut joined_of: HashMap<Handle, (Wall, [bool; 2])> = HashMap::new();
    for j in joined_walls(&all, &units, &r, k, &|w: &Wall| has_framing(sp, w)) {
        for m in &j.members {
            if let Some(mw) = all.get(*m).filter(|mw| walls.contains(&mw.handle)) {
                joined_of.insert(mw.handle, (j.wall.clone(), j.stops));
            }
        }
    }
    for h in walls.iter().take(MAX_WALLS) {
        let Some((w, stops)) = joined_of.remove(h).or_else(|| d.entity(*h).and_then(|e| read_wall(e)).map(|w| (w, [false; 2]))) else { continue };
        let Some(asm) =
            sp.wall_types.iter().find(|t| !w.wall_type.is_empty() && t.name.eq_ignore_ascii_case(&w.wall_type)).and_then(|t| t.assembly.as_ref())
        else {
            continue;
        };
        let Some(layer) = asm.layers.iter().take(cadaddy_walk3d::MAX_ASSEMBLY_LAYERS).find(|l| l.category == "framing") else { continue };
        let wood = is_wood(&r, &layer.material);
        let f = if wood { r.num("framing.wood_thickness_in", 1.5) } else { r.num("framing.steel_flange_in", 1.25) } * k;
        let counts = jamb_counts(&r, wood);
        let stud = wood_name(&layer.material).unwrap_or_else(|| lumber(layer_depth(layer).max(1.5)));
        let ros = rough_openings_of(&w, &units, &r, k, f, wood, &stud, (w.s0, w.s1), stops);
        let w = Wall { holes: ros.iter().map(|o| o.h).collect(), ..w };
        let heads: Vec<Head> =
            ros.iter().map(|o| head_of(&w, o, &r, ctx.as_ref(), wood, &stud, layer_depth(layer).max(1.5), k, counts, None)).collect();
        let list: Vec<Jamb> = jamb_studs(&w, f, &heads, (w.s0, w.s1))
            .into_iter()
            .map(|js| Jamb { o: w.o, u: w.u, s0: js.s - f / 2.0, s1: js.s + f / 2.0, z0: w.zf, z1: js.top.unwrap_or(w.zt), away: js.away })
            .filter(|j| j.s1 - j.s0 > 1e-9 && j.s0.is_finite() && j.s1.is_finite())
            .collect();
        if !list.is_empty() {
            out.insert(*h, list);
        }
    }
    (out, src)
}

/// How far a box centred at `c` (its half width along the wall `hw`, half height `hh`) moves along
/// its wall's axis so that it stands in none of `jambs`: off each jamb it stands in, away from the
/// opening (a few steps: a move may land in the next jamb). None when it stands in none.
pub(crate) fn off_jambs(c: Vec3, hw: f64, hh: f64, jambs: &[Jamb]) -> Option<Vec2> {
    let eps = 1e-6 + hw.abs() * 1e-9;
    let mut at = c;
    let mut total: Option<Vec2> = None;
    for _ in 0..8 {
        let hit = jambs.iter().find_map(|j| {
            let s = (Vec2::new(at.x, at.y) - j.o).dot(j.u);
            if at.z - hh >= j.z1 || at.z + hh <= j.z0 || s + hw <= j.s0 + eps || s - hw >= j.s1 - eps {
                return None;
            }
            let d = if j.away < 0.0 { j.s0 - (s + hw) } else { j.s1 - (s - hw) };
            d.is_finite().then(|| j.u * d)
        });
        let Some(d) = hit else { return total };
        at = at + Vec3::new(d.x, d.y, 0.0);
        total = Some(total.map_or(d, |t| t + d));
    }
    total
}

/// Overlap ignored between a stud and a thing in the wall, inches (a box set against a stud's face
/// touches it).
const STUD_EPS: f64 = 0.05;
/// Most things one wall's layout looks at, and most a stud's spot is cleared past.
const MAX_THINGS: usize = 2_000;
const MAX_CLEAR_STEPS: usize = 64;

/// A thing another trade set in a wall's stud cavity: its extent along the wall (`a`..`b`), its
/// heights and what it is.
#[derive(Clone, Debug)]
pub(super) struct Thing {
    pub a: f64,
    pub b: f64,
    pub za: f64,
    pub zb: f64,
    pub what: String,
}

/// The things in the stud cavity of `w`'s framing layer `pl` between `z0` and `z1`: those whose
/// body reaches at least `min_into` into the layer.
fn in_wall_things(w: &Wall, ctx: &Ctx, pl: &Placed, z0: f64, z1: f64, min_into: f64) -> Vec<Thing> {
    let (n0, n1) = (pl.off - pl.depth / 2.0, pl.off + pl.depth / 2.0);
    let [p, q] = w.ends();
    let pad = w.t.abs() + 1.0;
    let lo = Vec2::new(p.x.min(q.x) - pad, p.y.min(q.y) - pad);
    let hi = Vec2::new(p.x.max(q.x) + pad, p.y.max(q.y) + pad);
    let mut out = Vec::new();
    for it in ctx.in_wall.near(&w.level, lo, hi) {
        if out.len() >= MAX_THINGS {
            break;
        }
        if it.hi.z <= z0 || it.lo.z >= z1 {
            continue;
        }
        let (mut a, mut b, mut na, mut nb) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for v in &it.pts {
            let d = Vec2::new(v.x, v.y) - w.o;
            let (s, n) = (d.dot(w.u), d.dot(w.n));
            a = a.min(s);
            b = b.max(s);
            na = na.min(n);
            nb = nb.max(n);
        }
        if !(a.is_finite() && b.is_finite()) || nb.min(n1) - na.max(n0) < min_into.max(1e-9) || b <= w.s0 || a >= w.s1 {
            continue;
        }
        out.push(Thing { a: a.max(w.s0), b: b.min(w.s1), za: it.lo.z, zb: it.hi.z, what: it.what.clone() });
    }
    out
}

/// The things other trades set at `w` (Q6865: those in a face's covering are cut out of it), in
/// its frame: within its length and height, and no further off its centreline than its faces and
/// a foot.
fn face_things(w: &Wall, ctx: &Ctx) -> Vec<cladding::FaceThing> {
    let [p, q] = w.ends();
    let pad = w.t.abs() + ctx.upf;
    let lo = Vec2::new(p.x.min(q.x) - pad, p.y.min(q.y) - pad);
    let hi = Vec2::new(p.x.max(q.x) + pad, p.y.max(q.y) + pad);
    let mut out = Vec::new();
    for it in ctx.in_wall.near(&w.level, lo, hi) {
        if out.len() >= MAX_THINGS {
            break;
        }
        if it.hi.z <= w.zf || it.lo.z >= w.zt {
            continue;
        }
        let (mut a, mut b, mut na, mut nb) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for v in &it.pts {
            let d = Vec2::new(v.x, v.y) - w.o;
            let (s, n) = (d.dot(w.u), d.dot(w.n));
            a = a.min(s);
            b = b.max(s);
            na = na.min(n);
            nb = nb.max(n);
        }
        if !(a.is_finite() && b.is_finite() && na.is_finite() && nb.is_finite()) || b <= w.s0 || a >= w.s1 || nb < -pad || na > pad {
            continue;
        }
        out.push(cladding::FaceThing { s0: a, s1: b, z0: it.lo.z, z1: it.hi.z, n0: na, n1: nb, what: it.what.clone() });
    }
    out
}

/// Where a stud the layout puts at `s` (from `za` to `zb`) stands clear of the things in the wall.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Clear {
    /// Nothing in its way.
    Here,
    /// At the side of the thing it would stand in (the nearer side `ok` allows).
    Moved { to: f64, what: String },
    /// A thing wider than a stud bay: a stud each side (those `ok` allows), the layout's stud over
    /// and under it (`za`..`zb`: the thing's heights).
    Around { left: Option<f64>, right: Option<f64>, za: f64, zb: f64, what: String },
    /// Neither side is a place for a stud: left where it is, for review.
    Stuck { what: String },
}

/// [`Clear`] for a stud `f` wide the layout puts at `s` from `za` to `zb`, with studs `spacing`
/// apart; `ok` says where a stud may stand. Things closer together than a stud's width are one.
pub(super) fn clear_of(s: f64, za: f64, zb: f64, f: f64, spacing: f64, things: &[Thing], ok: &dyn Fn(f64) -> bool) -> Clear {
    let eps = (f * STUD_EPS / 1.25).max(1e-9);
    let in_height = |t: &Thing| t.za < zb && t.zb > za;
    let Some(first) = things.iter().find(|t| in_height(t) && t.a < s + f / 2.0 - eps && t.b > s - f / 2.0 + eps) else {
        return Clear::Here;
    };
    let (mut a, mut b, mut ta, mut tb) = (first.a, first.b, first.za, first.zb);
    let mut what = first.what.clone();
    for _ in 0..MAX_CLEAR_STEPS {
        let mut grew = false;
        for t in things.iter().filter(|t| in_height(t)) {
            if t.a < b + f - eps && t.b > a - f + eps && (t.a < a || t.b > b) {
                a = a.min(t.a);
                b = b.max(t.b);
                ta = ta.min(t.za);
                tb = tb.max(t.zb);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    // Named as the widest of them; a device and its box are one thing, named as the box the stud
    // holds.
    let members = || things.iter().filter(|t| in_height(t) && t.a < b && t.b > a);
    if let Some(t) = members().max_by(|x, y| (x.b - x.a).total_cmp(&(y.b - y.a))) {
        what = t.what.clone();
    }
    if what == "device" && members().any(|t| t.what == "box") {
        what = "box".into();
    }
    let (left, right) = (a - f / 2.0, b + f / 2.0);
    if b - a + f > spacing {
        let side = |c: f64| ok(c).then_some(c);
        return Clear::Around { left: side(left), right: side(right), za: ta, zb: tb, what };
    }
    let mut sides = [left, right];
    sides.sort_by(|x, y| (x - s).abs().total_cmp(&(y - s).abs()));
    match sides.into_iter().find(|c| ok(*c)) {
        Some(to) => Clear::Moved { to, what },
        None => Clear::Stuck { what },
    }
}

/// A wood header's name by the opening's width (feet), from the rules' table.
fn header_name(r: &Rules, width_ft: f64) -> String {
    for row in r.list("framing.wood_header_by_span") {
        let Some(a) = row.as_array() else { continue };
        if let (Some(span), Some(name)) = (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_str))
            && width_ft <= span + 1e-6
        {
            return name.to_string();
        }
    }
    "header".into()
}

/// A wood header's depth (inches) by the opening's width: its lumber's actual depth.
fn header_depth(r: &Rules, width_ft: f64) -> f64 {
    let name = header_name(r, width_ft);
    match name.split('x').nth(1).and_then(|n| n.split_whitespace().next()).and_then(|n| n.parse::<u32>().ok()) {
        Some(n) if n >= 8 => f64::from(n) - 0.75,
        Some(n) => f64::from(n) - 0.5,
        None => 11.875,
    }
}

/// A masonry layer's courses: each course a piece of its blocks.
#[allow(clippy::too_many_arguments)]
fn masonry(w: &Wall, pl: &Placed, r: &Rules, k: f64, upf: f64, batch: &mut Batch, base: &dyn Fn(Piece) -> Piece, src: &Source) {
    let unit = r.nums("masonry.unit_in");
    let (ul, uh) = (unit.first().copied().unwrap_or(16.0) * k, unit.get(1).copied().unwrap_or(8.0) * k);
    let nominal = (layer_depth(pl.layer) + 0.375).round().max(4.0);
    let item = format!("{}\" {}", nominal, r.text("masonry.item"));
    let mut z = w.zf;
    let mut n = 0usize;
    while z < w.zt - 1e-6 && n < MAX_PER_WALL {
        let zb = (z + uh).min(w.zt);
        let open: f64 =
            w.holes.iter().filter(|h| h.z0 < zb - 1e-6 && h.z1 > z + 1e-6).map(|h| h.s1.min(w.s1) - h.s0.max(w.s0)).filter(|v| *v > 0.0).sum();
        let len = (w.len() - open).max(0.0);
        if len > 1e-6 {
            let mut p = base(Piece::new("masonry", "cmu", item.clone(), &w.level, src.clone()));
            p.size = format!("{nominal}\"");
            p.ty = pl.layer.material.clone();
            p.length_ft = len / upf;
            p.qty = (len / ul).ceil().max(1.0);
            p.area_sf = len * (zb - z) / (upf * upf);
            p = p.computed("course", (n + 1).to_string()).with(
                "unit",
                format!("{}x{}", num_text(ul / k), num_text(uh / k)),
                r.source("masonry.unit_in"),
            );
            p.blocks.push(w.block(w.s0, w.s1, pl.off, pl.depth, z, zb));
            batch.push(p);
        }
        z = zb;
        n += 1;
    }
}

/// A batt in each bay between the studs.
#[allow(clippy::too_many_arguments)]
fn batts(
    w: &Wall,
    pl: &Placed,
    r: &Rules,
    k: f64,
    upf: f64,
    batch: &mut Batch,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    studs: &[(f64, usize)],
    f: f64,
    plates: (f64, f64),
) {
    let depth_in = pl.layer.thickness_in.max(0.0);
    let (rv, r_src) = r_value(r, &pl.layer.material, depth_in);
    let item = if rv.is_empty() { pl.layer.material.clone() } else { format!("{}, {rv}", pl.layer.material) };
    let (z0, z1) = (w.zf + plates.0, w.zt - plates.1);
    for pair in studs.windows(2).take(MAX_PER_WALL) {
        let [(a, ia), (b, ib)] = pair else { continue };
        let (sa, sb) = (a + f / 2.0, b - f / 2.0);
        if sb - sa < 1.0 * k {
            continue;
        }
        // The bay less the openings in it: the batt is cut to what is left (Q6826).
        let left = minus_holes(sa, sb, z0, z1, &w.holes);
        let net = left.iter().map(|(a, b, c, e)| (b - a) * (e - c)).sum::<f64>() / (upf * upf);
        if net < 0.5 {
            continue;
        }
        let mut p = base(Piece::new("insulation", "batt", item.clone(), &w.level, src.clone()));
        p.ty = rv.clone();
        p.size = inches_text(depth_in);
        p.area_sf = net;
        p = p.with("r_value", rv.clone(), r_src.clone()).computed("bay_in", num_text((sb - sa) / k));
        for (ra, rb, rc, re) in left {
            p.blocks.push(w.block(ra, rb, pl.off, pl.depth * 0.98, rc, re));
        }
        let bi = batch.push(p);
        batch.link(bi, *ia);
        batch.link(bi, *ib);
    }
}

/// Rectangles of `[s0, s1] x [z0, z1]` left when the holes are taken out (at most 16).
pub(super) fn minus_holes(s0: f64, s1: f64, z0: f64, z1: f64, holes: &[Hole]) -> Vec<(f64, f64, f64, f64)> {
    let mut rects = vec![(s0, s1, z0, z1)];
    for h in holes {
        let mut next = Vec::new();
        for (a, b, c, e) in rects {
            if h.s1 <= a || h.s0 >= b || h.z1 <= c || h.z0 >= e {
                next.push((a, b, c, e));
                continue;
            }
            let (hs0, hs1, hz0, hz1) = (h.s0.max(a), h.s1.min(b), h.z0.max(c), h.z1.min(e));
            if hs0 > a {
                next.push((a, hs0, c, e));
            }
            if hs1 < b {
                next.push((hs1, b, c, e));
            }
            if hz0 > c {
                next.push((hs0, hs1, c, hz0));
            }
            if hz1 < e {
                next.push((hs0, hs1, hz1, e));
            }
        }
        next.truncate(16);
        rects = next;
    }
    rects
}

/// Sheets (board, sheathing, rigid insulation) over a face for one layer: the net area of the
/// face it covers and the joints (feet of tape) its layout makes. `finish`: for the face's outer
/// layer, the face's number of board layers: it takes the face's tape and compound, and the
/// screws of all its layers.
#[allow(clippy::too_many_arguments)]
fn sheets(
    w: &Wall,
    pl: &Placed,
    r: &Rules,
    k: f64,
    upf: f64,
    batch: &mut Batch,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    trade: &'static str,
    kind: &'static str,
    side: LayerSide,
    layer_no: usize,
    ctx: &Ctx,
    finish: usize,
) -> (f64, f64) {
    let material = pl.layer.material.clone();
    let th_in = layer_depth(pl.layer);
    let (width_ft, lengths, size_src) = if trade == "drywall" {
        (r.num("drywall.sheet_width_ft", 4.0), r.nums("drywall.sheet_lengths_ft"), r.source("drywall.sheet_lengths_ft"))
    } else {
        let p = r.nums(if trade == "insulation" { "insulation.board_sheet_ft" } else { "framing.panel_ft" });
        (
            p.first().copied().unwrap_or(4.0),
            vec![p.get(1).copied().unwrap_or(8.0)],
            r.source(if trade == "insulation" { "insulation.board_sheet_ft" } else { "framing.panel_ft" }),
        )
    };
    let vertical = r.text("drywall.orientation") != "horizontal" || trade != "drywall";
    let ty = if trade == "drywall" { board_type(r, &material) } else { String::new() };
    let face = if side == LayerSide::Side1 { "side 1" } else { "side 2" };
    let probe_sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
    let room = ctx.room_at(&w.level, w.at((w.s0 + w.s1) / 2.0, probe_sign * (w.t / 2.0 + 1.5 * upf))).map(Ctx::room_label).unwrap_or_default();
    let (wid, height) = (width_ft * upf, w.zt - w.zf);
    let max_len = lengths.iter().copied().fold(0.0f64, f64::max).max(1.0) * upf;
    // The sheet rectangles: columns of sheets along the wall (vertical), or rows of sheets up it.
    let mut rects: Vec<(f64, f64, f64, f64, f64, f64)> = Vec::new(); // s0, s1, z0, z1, stock w, stock l
    if vertical {
        let rows: Vec<(f64, f64)> = {
            let mut v = Vec::new();
            let mut z = w.zf;
            while z < w.zt - 1e-6 && v.len() < 16 {
                let need = (w.zt - z) / upf;
                let l = geo::stock_for(need, &lengths).unwrap_or(need) * upf;
                let l = l.min(max_len).max(0.5 * upf);
                v.push((z, l));
                z += l;
            }
            v
        };
        let mut s = w.s0;
        let mut n = 0;
        while s < w.s1 - 1e-6 && n < MAX_PER_WALL {
            let sb = (s + wid).min(w.s1);
            for (z, l) in &rows {
                rects.push((s, sb, *z, (*z + l).min(w.zt), wid, *l));
            }
            s = sb;
            n += 1;
        }
    } else {
        let mut z = w.zf;
        let mut n = 0;
        while z < w.zt - 1e-6 && n < MAX_PER_WALL {
            let zb = (z + wid).min(w.zt);
            let mut s = w.s0;
            while s < w.s1 - 1e-6 && n < MAX_PER_WALL {
                let need = (w.s1 - s) / upf;
                let l = geo::stock_for(need, &lengths).unwrap_or(need).min(max_len / upf) * upf;
                let sb = (s + l).min(w.s1);
                rects.push((s, sb, z, zb, l, wid));
                s = sb;
                n += 1;
            }
            z = zb;
        }
    }
    let mut net_total = 0.0;
    let mut joints = 0.0;
    let mut sheet_idx: Vec<usize> = Vec::new();
    let item_of = |sw: f64, sl: f64| format!("{material}, {}x{}", num_text((sw / upf).min(sl / upf)), num_text((sw / upf).max(sl / upf)));
    for (a, b, c, e, sw, sl) in &rects {
        let gross = (b - a) * (e - c);
        let open: f64 = w.holes.iter().map(|h| h.overlap(*a, *b, *c, *e)).sum();
        if gross <= 1e-9 || open >= gross * 0.98 {
            continue;
        }
        let net = (gross - open) / (upf * upf);
        net_total += net;
        let cut = (b - a) < *sw - 1e-6 || (e - c) < *sl - 1e-6 || open > 0.0;
        let mut p = base(Piece::new(trade, kind, item_of(*sw, *sl), &w.level, src.clone()));
        p.ty = ty.clone();
        p.size = inches_text(th_in);
        p.area_sf = net;
        p.room = room.clone();
        p = p
            .with("sheet_ft", format!("{}x{}", num_text(sw / upf), num_text(sl / upf)), size_src.clone())
            .computed("cut", if cut { "true" } else { "false" })
            .computed("face", face)
            .computed("layer", layer_no.to_string());
        if open > 0.0 {
            p = p.computed("opening_cut_sf", num_text(open / (upf * upf)));
        }
        for (ra, rb, rc, re) in minus_holes(*a, *b, *c, *e, &w.holes) {
            p.blocks.push(w.block(ra, rb, pl.off, pl.depth, rc, re));
        }
        sheet_idx.push(batch.push(p));
    }
    if finish == 0 || trade != "drywall" || net_total <= 0.0 {
        return (net_total, 0.0);
    }
    // The joints its layout makes on the face: between columns (vertical) or rows, less what
    // falls in the openings.
    if vertical {
        let mut s = w.s0 + wid;
        while s < w.s1 - 1e-6 {
            let open: f64 = w.holes.iter().filter(|h| s > h.s0 && s < h.s1).map(|h| h.z1 - h.z0).sum();
            joints += (height - open).max(0.0);
            s += wid;
        }
        let mut z = w.zf;
        let mut seams = Vec::new();
        while z < w.zt - 1e-6 && seams.len() < 16 {
            let need = (w.zt - z) / upf;
            let l = geo::stock_for(need, &lengths).unwrap_or(need) * upf;
            z += l.min(max_len).max(0.5 * upf);
            if z < w.zt - 1e-6 {
                seams.push(z);
            }
        }
        for z in seams {
            let open: f64 = w.holes.iter().filter(|h| z > h.z0 && z < h.z1).map(|h| h.s1 - h.s0).sum();
            joints += (w.len() - open).max(0.0);
        }
    } else {
        let mut z = w.zf + wid;
        while z < w.zt - 1e-6 {
            let open: f64 = w.holes.iter().filter(|h| z > h.z0 && z < h.z1).map(|h| h.s1 - h.s0).sum();
            joints += (w.len() - open).max(0.0);
            z += wid;
        }
    }
    // Around each opening the board's cut edges are taped too.
    for h in &w.holes {
        joints += 2.0 * (h.z1 - h.z0) + if h.z1 < w.zt - 1e-6 { h.s1 - h.s0 } else { 0.0 } + if h.z0 > w.zf + 1e-6 { h.s1 - h.s0 } else { 0.0 };
    }
    let sign = if side == LayerSide::Side1 { 1.0 } else { -1.0 };
    // Within the stretch laid (Q6970: a short one stops 3" either side of its middle).
    let marker = |s: f64| {
        let (a, b) = ((s - 1.0 * k).max(w.s0), (s + 1.0 * k).min(w.s1));
        let (a, b) = if b - a > 1e-6 { (a, b) } else { (w.s0, w.s1) };
        w.block(a, b, sign * (w.t / 2.0 + 0.5 * k), 1.0 * k, w.zf + 4.0 * k, w.zf + 6.0 * k)
    };
    let mid = (w.s0 + w.s1) / 2.0;
    // A panel substrate (plywood under FRP, Q6712) is fastened, never taped and finished.
    let taped = !panel_substrate(r, &material);
    let mut linked: Vec<usize> = Vec::new();
    if taped {
        let mut tape = base(Piece::new("drywall", "tape", r.text("drywall.tape_item"), &w.level, r.source("drywall.tape_item")));
        tape.length_ft = joints / upf;
        tape.room = room.clone();
        tape = tape.computed("face", face).computed("at", "the sheets' joints and cut edges");
        tape.blocks.push(marker(mid - 3.0 * k));
        linked.push(batch.push(tape));
        let mut mud = base(Piece::new("drywall", "compound", r.text("drywall.compound_item"), &w.level, r.source("drywall.compound_lb_per_sf")));
        mud.weight_lb = net_total * r.num("drywall.compound_lb_per_sf", 0.14);
        mud.extra.push(("finished_sf", num_text(net_total), Source::computed()));
        mud.room = room.clone();
        mud = mud.computed("face", face).with("finish_level", r.text("drywall.finish_level"), r.source("drywall.finish_level"));
        mud.blocks.push(marker(mid));
        linked.push(batch.push(mud));
    }
    let mut screws = base(Piece::new("drywall", "screws", r.text("drywall.screw_item"), &w.level, r.source("drywall.screws_per_sf")));
    // Every layer is screwed off: the face's layers' area at the rule's rate.
    let layers_here = finish as f64;
    screws.qty = (net_total * layers_here * r.num("drywall.screws_per_sf", 1.0)).round().max(1.0);
    screws.room = room.clone();
    screws = screws.computed("face", face);
    screws.blocks.push(marker(mid + 3.0 * k));
    linked.push(batch.push(screws));
    for x in linked {
        for &sh in sheet_idx.iter().take(8) {
            batch.link(x, sh);
        }
    }
    (net_total, if taped { joints / upf } else { 0.0 })
}

/// Whether a board layer is a panel substrate the finish schedule names (plywood, OSB: rule data
/// `finishes.wall_substrate_words`), fastened and covered, not taped and finished as board is.
fn panel_substrate(r: &Rules, material: &str) -> bool {
    let u = material.to_ascii_uppercase();
    r.words("finishes.wall_substrate_words").iter().any(|w| u.contains(w.as_str()))
}

/// Furring rows (resilient channel, hat channel) across a face at their spacing.
#[allow(clippy::too_many_arguments)]
fn furring(
    w: &Wall,
    pl: &Placed,
    r: &Rules,
    k: f64,
    upf: f64,
    batch: &mut Batch,
    base: &dyn Fn(Piece) -> Piece,
    src: &Source,
    side: LayerSide,
    room: &str,
) {
    let (spacing, sp_src) = match pl.layer.spacing_in.or_else(|| text_spacing(&pl.layer.material)) {
        Some(v) => (v, src.clone()),
        None => (24.0, Source::from_doc(SourceKind::Default, "company default: furring rows 24\" o.c. (GA-600 resilient channel)")),
    };
    let step = spacing.clamp(8.0, 48.0) * k;
    let stock = r.num("framing.track_stock_ft", 10.0).max(12.0);
    let mut z = w.zf + 6.0 * k;
    let mut n = 0;
    while z < w.zt - 1e-6 && n < 200 {
        let open: Vec<(f64, f64)> = w.holes.iter().filter(|h| z > h.z0 && z < h.z1).map(|h| (h.s0, h.s1)).collect();
        let mut at = w.s0;
        let mut runs = Vec::new();
        for (a, b) in geo::merge(open) {
            if a > at {
                runs.push((at, a));
            }
            at = at.max(b);
        }
        if w.s1 > at {
            runs.push((at, w.s1));
        }
        for (a, b) in runs {
            let mut sa = a;
            for (len, cut) in geo::stock_cuts((b - a) / upf, stock) {
                let sb = (sa + len * upf).min(b);
                let mut p = base(Piece::new("framing", "furring", pl.layer.material.clone(), &w.level, src.clone()));
                p.size = inches_text(pl.layer.thickness_in);
                p.length_ft = len;
                p.room = room.to_string();
                p = p
                    .with("spacing_in", num_text(spacing), sp_src.clone())
                    .computed("cut", if cut { "true" } else { "false" })
                    .computed("face", if side == LayerSide::Side1 { "side 1" } else { "side 2" });
                p.blocks.push(w.block(sa, sb, pl.off, pl.depth, z - 0.75 * k, z + 0.75 * k));
                batch.push(p);
                sa = sb;
            }
        }
        z += step;
        n += 1;
    }
}

/// Backing between the studs behind each device, fixture or casework that needs it.
///
/// Only behind a wall face (Q6979): a piece that bears on a door's or window's rough sill (a
/// window stool or sill, its apron) or hangs in the opening, or whose name its rule's `not_words`
/// list (`SILL`, `STOOL`), gets none; a strip is cut back to the studs beside an opening and
/// never stands inside its clear width and height, nor under the top of the bottom plates
/// (`plates_h`: the bottom and top plates' heights) or over the top ones.
#[allow(clippy::too_many_arguments)]
fn backing(
    w: &Wall,
    r: &Rules,
    ctx: &Ctx,
    k: f64,
    upf: f64,
    batch: &mut Batch,
    base: &dyn Fn(Piece) -> Piece,
    studs: &[(f64, usize)],
    f: f64,
    plates_h: (f64, f64),
) {
    let rules = r.list("framing.backing");
    let sill_reach = r.num("framing.backing_sill_reach_in", 3.0).clamp(0.0, 12.0) * k;
    let (floor, head) = (w.zf + plates_h.0.max(0.0), w.zt - plates_h.1.max(0.0));
    for dv in &ctx.devices {
        let (kind, c) = (&dv.kind, dv.c);
        if !dv.level.eq_ignore_ascii_case(&w.level) {
            continue;
        }
        let p2 = Vec2::new(c.x, c.y);
        let s = (p2 - w.o).dot(w.u);
        let off = (p2 - w.o).dot(w.n);
        if s < w.s0 || s > w.s1 || off.abs() > w.t / 2.0 + 8.0 * k {
            continue;
        }
        let Some(rule) = rules.iter().find(|x| {
            x.get("kinds").and_then(Value::as_array).is_some_and(|a| a.iter().filter_map(Value::as_str).any(|kk| kk.eq_ignore_ascii_case(kind)))
        }) else {
            continue;
        };
        // A piece its rule leaves out by name (a window sill, stool or apron).
        let name = words_upper(&dv.name);
        let named_out =
            rule.get("not_words").and_then(Value::as_array).is_some_and(|a| a.iter().filter_map(Value::as_str).any(|nw| has_words(&name, nw)));
        if named_out {
            continue;
        }
        // A piece over an opening: bearing on its rough sill (a stool, a sill piece), under it (its
        // apron) or hanging in it. Nothing behind it is a wall face.
        let (dz0, dz1) = (dv.z0.min(dv.z1), dv.z0.max(dv.z1));
        if w.holes.iter().any(|hl| {
            s > hl.s0 && s < hl.s1 && ((dz0 - hl.z0).abs() <= sill_reach || (dz1 - hl.z0).abs() <= sill_reach || (dz0 < hl.z1 && dz1 > hl.z0))
        }) {
            continue;
        }
        let item = rule.get("item").and_then(Value::as_str).unwrap_or("backing").to_string();
        let src = Source::from_doc(SourceKind::Default, rule.get("source").and_then(Value::as_str).unwrap_or("company default"));
        let width = rule.get("width_in").and_then(Value::as_f64).filter(|v| *v > 0.0).unwrap_or(24.0) * k;
        let height = rule.get("height_in").and_then(Value::as_f64).filter(|v| *v > 0.0).unwrap_or(6.0) * k;
        let zc = rule.get("at_aff_in").and_then(Value::as_f64).map_or(c.z, |a| w.zf + a * k);
        // Between the plates: over the bottom ones, under the top ones.
        let (mut z0, mut z1) = (zc - height / 2.0, zc + height / 2.0);
        if z0 < floor {
            (z0, z1) = (floor, (floor + height).min(head));
        }
        if z1 > head {
            (z0, z1) = ((head - height).max(floor), head);
        }
        if z1 - z0 < 1.0 * k {
            continue;
        }
        // Between the studs round it.
        let left = studs.iter().rev().find(|(x, _)| *x <= s - width / 2.0 + f).or_else(|| studs.iter().rev().find(|(x, _)| *x <= s));
        let right = studs.iter().find(|(x, _)| *x >= s + width / 2.0 - f).or_else(|| studs.iter().find(|(x, _)| *x >= s));
        let (mut a, mut b) = (left.map_or(s - width / 2.0, |x| x.0 + f / 2.0), right.map_or(s + width / 2.0, |x| x.0 - f / 2.0));
        // Never in an opening: cut back to the side of it the piece is on.
        let (mut left, mut right) = (left, right);
        for hl in &w.holes {
            if !(hl.z0 < z1 && hl.z1 > z0 && hl.s0 < b && hl.s1 > a) {
                continue;
            }
            if s <= hl.s0 {
                b = b.min(hl.s0);
                right = studs.iter().rev().find(|(x, _)| *x <= hl.s0 + f && *x >= s);
            } else if s >= hl.s1 {
                a = a.max(hl.s1);
                left = studs.iter().find(|(x, _)| *x >= hl.s1 - f && *x <= s);
            } else {
                b = a;
            }
        }
        if let Some((x, _)) = left {
            a = a.max(x + f / 2.0);
        }
        if let Some((x, _)) = right {
            b = b.min(x - f / 2.0);
        }
        if b - a < 1.0 * k {
            continue;
        }
        let side = if off >= 0.0 { 1.0 } else { -1.0 };
        let mut p = base(Piece::new("framing", "backing", item, &w.level, src));
        p.length_ft = (b - a) / upf;
        p.room = ctx.room_at(&w.level, w.at(s, side * (w.t / 2.0 + 1.5 * upf))).map(Ctx::room_label).unwrap_or_default();
        p.size = format!("{}x{}", num_text((b - a) / k), num_text((z1 - z0) / k));
        p = p.computed("behind", kind.clone());
        p.touches.push(dv.h);
        p.blocks.push(w.block(a, b, side * w.t / 4.0, w.t / 2.0 - 0.75 * k, z0, z1));
        let bi = batch.push(p);
        for (_, si) in [left, right].into_iter().flatten() {
            batch.link(bi, *si);
        }
    }
}

/// A name's words, upper case (letters and digits).
fn words_upper(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|x| !x.is_empty()).map(str::to_ascii_uppercase).collect()
}

/// Whether `words` hold `phrase`'s words in a row (a word and its plural: `SILLS` is `SILL`).
fn has_words(words: &[String], phrase: &str) -> bool {
    let p = words_upper(phrase);
    let same = |a: &String, b: &String| a == b || a.strip_suffix('S') == Some(b.as_str());
    !p.is_empty() && words.windows(p.len()).any(|win| win.iter().zip(&p).all(|(a, b)| same(a, b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walls_boxes_give_its_openings() {
        // A 20' wall 10' high with a 3' door at 5' and a 4' window (sill 3', head 7') at 12'.
        let mut m = super::super::super::wallgen::empty_mesh();
        let k = 12.0;
        let at = |s: f64| Vec2::new(s * k, 0.0);
        let add = |m: &mut Mesh, s0: f64, s1: f64, z0: f64, z1: f64| super::super::super::wallgen::add_box(m, at(s0), at(s1), 6.0, z0 * k, z1 * k);
        add(&mut m, 0.0, 5.0, 0.0, 10.0);
        add(&mut m, 5.0, 8.0, 7.0, 10.0);
        add(&mut m, 8.0, 12.0, 0.0, 10.0);
        add(&mut m, 12.0, 16.0, 0.0, 3.0);
        add(&mut m, 12.0, 16.0, 7.0, 10.0);
        add(&mut m, 16.0, 20.0, 0.0, 10.0);
        let bx = boxes(&m).unwrap();
        assert_eq!(bx.len(), 6);
        let rects: Vec<(f64, f64, f64, f64)> = bx.iter().map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x), b.z0, b.z1)).collect();
        let holes = holes_of(&rects, 0.0, 240.0, 0.0, 120.0, 6.0);
        assert_eq!(holes.len(), 2, "{holes:?}");
        assert_eq!(holes[0], Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 });
        assert_eq!(holes[1], Hole { s0: 144.0, s1: 192.0, z0: 36.0, z1: 84.0 });
    }

    #[test]
    fn material_texts_read() {
        assert_eq!(text_inches("3 1/2\" metal studs"), Some(3.5));
        assert_eq!(text_inches("5/8\" Type X gypsum board"), Some(0.625));
        assert_eq!(text_inches("3-5/8\" studs"), Some(3.625));
        assert_eq!(text_inches("no size"), None);
        assert_eq!(text_spacing("3 5/8\" 20 ga metal studs @ 16\" o.c."), Some(16.0));
        assert_eq!(text_spacing("7/8\" furring channels 24\" OC"), Some(24.0));
        assert_eq!(text_gauge("3 5/8\" 20 ga metal studs"), Some("20 ga".into()));
        assert_eq!(text_gauge("metal studs"), None);
        let r = Rules::default();
        assert!(is_wood(&r, "5 1/2\" wood studs"));
        assert!(!is_wood(&r, "3 5/8\" 20 ga metal studs"));
        assert_eq!(board_type(&r, "5/8\" Type X gypsum board"), "Type X");
        assert_eq!(board_type(&r, "5/8\" WATER RESISTANT TYPE-X GYP. BD."), "Moisture resistant");
        assert_eq!(board_type(&r, "1/2\" gypsum board"), "Regular");
        assert_eq!(r_value(&r, "sound batt insulation", 3.5).0, "R-13");
        assert_eq!(r_value(&r, "R-19 batt", 3.5).0, "R-19");
        assert_eq!(lumber(5.5), "2x6");
        assert_eq!(header_name(&r, 3.0), "2x8");
        assert_eq!(header_depth(&r, 5.0), 9.25);
    }

    /// A wall 20' long and 10' high along x (inch drawing units), a 3'x7' door from 5' to 8'.
    fn wall(len_ft: f64, holes: Vec<Hole>) -> Wall {
        Wall {
            handle: Handle(0x42),
            level: "L1".into(),
            wall_type: "P9".into(),
            o: Vec2::new(0.0, 0.0),
            u: Vec2::new(1.0, 0.0),
            n: Vec2::new(0.0, 1.0),
            s0: 0.0,
            s1: len_ft * 12.0,
            t: 4.875,
            zf: 0.0,
            zt: 120.0,
            holes,
        }
    }

    fn layer(material: &str, th: f64, side: LayerSide, category: &str, cavity: bool, spacing: Option<f64>) -> AssemblyLayer {
        AssemblyLayer { material: material.into(), thickness_in: th, side, category: category.into(), in_cavity: cavity, spacing_in: spacing }
    }

    fn lay(w: &Wall, asm: Assembly, r: &Rules) -> Vec<Piece> {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let all = |_: &str| true;
        lay_wall(
            w,
            None,
            &wt,
            &asm,
            r,
            &ctx,
            1.0,
            &mut batch,
            &all,
            [EndJoin::default(); 2],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        batch.pieces
    }

    fn count(p: &[Piece], kind: &str) -> usize {
        p.iter().filter(|x| x.kind == kind).count()
    }

    fn role(p: &[Piece], kind: &str, role: &str) -> usize {
        p.iter().filter(|x| x.kind == kind && x.extra.iter().any(|(k, v, _)| *k == "role" && v == role)).count()
    }

    #[test]
    fn a_steel_partition_with_a_door_is_laid_out_piece_by_piece() {
        let asm = Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            fire_rating: Some("1 HR".into()),
            layers: vec![
                layer("5/8\" Type X gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("sound batt insulation", 3.5, LayerSide::Core, "insulation", true, None),
                layer("5/8\" Type X gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        let door = Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 };
        let p = lay(&wall(20.0, vec![door]), asm, &Rules::default());
        // Studs: 16 layout positions at 16" from the start and one at the end; two fall in the
        // door (cripples over it), one is the right king; two kings.
        assert_eq!(role(&p, "stud", "common"), 13);
        assert_eq!(role(&p, "stud", "king"), 2);
        assert_eq!(role(&p, "stud", "cripple"), 2);
        assert_eq!(count(&p, "stud"), 17);
        let common = p.iter().find(|x| x.kind == "stud").unwrap();
        assert_eq!(common.item, "3 5/8\" 20 ga steel stud");
        assert_eq!(common.source.doc.as_deref(), Some("sample legend, mark P9"));
        assert!((common.length_ft - 119.5 / 12.0).abs() < 1e-9 || common.extra.iter().any(|(k, v, _)| *k == "role" && v != "common"));
        // Tracks: the bottom stops at the door (5' + 12' = 1 + 2 pieces of 10' stock), the top
        // runs through (2 pieces).
        let tracks: Vec<&Piece> = p.iter().filter(|x| x.kind == "track").collect();
        assert_eq!(tracks.len(), 5);
        let bottom: f64 = tracks.iter().filter(|x| x.extra.iter().any(|(k, v, _)| *k == "role" && v == "bottom")).map(|x| x.length_ft).sum();
        let top: f64 = tracks.iter().filter(|x| x.extra.iter().any(|(k, v, _)| *k == "role" && v == "top")).map(|x| x.length_ft).sum();
        assert!((bottom - 17.0).abs() < 1e-9 && (top - 20.0).abs() < 1e-9, "{bottom} {top}");
        assert!(tracks.iter().all(|t| t.length_ft <= 10.0 + 1e-9));
        // One header over the door, lapping 6" each side.
        assert_eq!(count(&p, "header"), 1);
        assert!((p.iter().find(|x| x.kind == "header").unwrap().length_ft - 4.0).abs() < 1e-9);
        // Sheets: five 4x10 columns a face; the one over the door is cut round it.
        let sheets: Vec<&Piece> = p.iter().filter(|x| x.kind == "sheet").collect();
        assert_eq!(sheets.len(), 10);
        assert!(sheets.iter().all(|s| s.ty == "Type X" && s.size == "5/8\""));
        let area: f64 = sheets.iter().map(|s| s.area_sf).sum();
        assert!((area - 2.0 * (200.0 - 21.0)).abs() < 1e-6, "{area}");
        assert_eq!(sheets.iter().filter(|s| s.extra.iter().any(|(k, v, _)| *k == "cut" && v == "true")).count(), 2);
        // A batt in each of the 14 bays (the one over the door is the 3' x 3' above it).
        assert_eq!(count(&p, "batt"), 14);
        assert!(p.iter().filter(|x| x.kind == "batt").all(|b| b.ty == "R-13"));
        // Each face's tape: four 10' joints and the door's cut edges (7' + 7' + 3').
        let tape: Vec<f64> = p.iter().filter(|x| x.kind == "tape").map(|x| x.length_ft).collect();
        assert_eq!(tape.len(), 2);
        assert!(tape.iter().all(|t| (t - 57.0).abs() < 1e-6), "{tape:?}");
        // Free ends: a bead on each face at each end.
        assert_eq!(count(&p, "corner_bead"), 4);
        assert_eq!(p.iter().filter(|x| x.kind == "screws").map(|x| x.qty).sum::<f64>(), 2.0 * 179.0);
        assert!((p.iter().filter(|x| x.kind == "compound").map(|x| x.weight_lb).sum::<f64>() - 2.0 * 179.0 * 0.14).abs() < 1e-6);
        // No room beside it: no paint.
        assert_eq!(count(&p, "paint"), 0);
        // Every piece is the wall's and cites its type.
        assert!(p.iter().all(|x| x.host == Some(Handle(0x42))));
        assert!(p.iter().filter(|x| x.trade != "firestopping").all(|x| x.extra.iter().any(|(k, v, _)| *k == "wall_type" && v == "P9")));
    }

    /// A box-shaped thing in the wall of [`wall`]: along it from `s0` to `s1`, across it from
    /// `n0` to `n1` (side 1 positive), from `z0` to `z1` (inches).
    fn thing(what: &str, s: (f64, f64), n: (f64, f64), z: (f64, f64)) -> (String, InWall) {
        let mut pts = Vec::new();
        for x in [s.0, s.1] {
            for y in [n.0, n.1] {
                for h in [z.0, z.1] {
                    pts.push(Vec3::new(x, y, h));
                }
            }
        }
        ("L1".into(), InWall { what: what.into(), pts, lo: Vec3::new(s.0, n.0, z.0), hi: Vec3::new(s.1, n.1, z.1), line: None, frame: None })
    }

    fn lay_with(w: &Wall, asm: Assembly, r: &Rules, things: Vec<(String, InWall)>) -> (Vec<Piece>, Batch) {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::new(things, 12.0),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let only = |t: &str| t == "framing";
        lay_wall(
            w,
            None,
            &wt,
            &asm,
            r,
            &ctx,
            1.0,
            &mut batch,
            &only,
            [EndJoin::default(); 2],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        (batch.pieces.clone(), batch)
    }

    fn steel_partition() -> Assembly {
        Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        }
    }

    /// The studs' extents along the wall and up it, with the piece.
    fn studs(p: &[Piece]) -> Vec<(f64, f64, f64, f64, &Piece)> {
        p.iter().filter(|x| x.kind == "stud").filter_map(|x| x.blocks.first().map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x), b.z0, b.z1, x))).collect()
    }

    fn prop<'a>(p: &'a Piece, key: &str) -> Option<&'a str> {
        p.extra.iter().find(|(k, _, _)| *k == key).map(|(_, v, _)| v.as_str())
    }

    #[test]
    fn no_stud_stands_in_a_box_or_in_what_is_set_in_the_wall() {
        // Q6623: a 10' steel stud partition at 16" o.c.; a receptacle box (2" x 3", 2 1/2" deep
        // from side 2's face) centred 16" from the wall's start at 18" AFF: the layout's second
        // stud (16 5/8") stands in it. A 20" recessed panel from 40" to 60", 4' to 6'-6" AFF.
        let w = wall(10.0, Vec::new());
        let face = -w.t / 2.0;
        let bx = thing("box", (15.0, 17.0), (face, face + 2.5), (16.5, 19.5));
        let panel = thing("panel", (40.0, 60.0), (face, face + 3.75), (48.0, 78.0));
        // A box under the panel, in the layout's 4'-0 5/8" stud (the cripple under the panel).
        let under = thing("box", (47.5, 49.5), (face, face + 2.5), (16.5, 19.5));
        let (bare, _) = lay_with(&w, steel_partition(), &Rules::default(), Vec::new());
        let hits = |p: &[Piece], s: (f64, f64), z: (f64, f64)| {
            studs(p).into_iter().filter(|(a, b, z0, z1, _)| *a < s.1 - 0.01 && *b > s.0 + 0.01 && *z0 < z.1 && *z1 > z.0).count()
        };
        // Before: the layout alone stands a stud in the box and one in the panel.
        assert_eq!(hits(&bare, (15.0, 17.0), (16.5, 19.5)), 1);
        assert_eq!(hits(&bare, (40.0, 60.0), (48.0, 78.0)), 1);
        let (p, batch) = lay_with(&w, steel_partition(), &Rules::default(), vec![bx, panel, under]);
        assert_eq!(hits(&p, (47.5, 49.5), (16.5, 19.5)), 0);
        assert_eq!(hits(&p, (15.0, 17.0), (16.5, 19.5)), 0, "{:?}", studs(&p).iter().map(|s| (s.0, s.1, s.2, s.3)).collect::<Vec<_>>());
        assert_eq!(hits(&p, (40.0, 60.0), (48.0, 78.0)), 0);
        // The box's stud moved to its nearer side, 1" over: against the box's face, carrying
        // where the layout had it and why.
        let moved: Vec<_> = studs(&p).into_iter().filter(|s| prop(s.4, "moved_for").is_some() && prop(s.4, "role") != Some("cripple")).collect();
        assert_eq!(moved.len(), 1, "{moved:?}");
        let (a, _, _, _, m) = moved[0];
        assert!((a - 17.0).abs() < 1e-9, "{a}");
        assert_eq!(prop(m, "moved_for"), Some("box"));
        assert_eq!(prop(m, "layout_at_in"), Some("16.63"));
        assert_eq!(prop(m, "moved_in"), Some("1"));
        assert_eq!(prop(m, "role"), Some("common"));
        let why = m.extra.iter().find(|(k, _, _)| *k == "moved_for").map(|(_, _, s)| s.doc.clone().unwrap_or_default()).unwrap_or_default();
        assert!(why.contains("side of a stud"), "{why}");
        // The panel: a jamb stud each side, the layout's stud over and under it as cripples.
        let jambs: Vec<f64> = studs(&p).into_iter().filter(|s| prop(s.4, "role") == Some("jamb")).map(|s| s.0).collect();
        assert_eq!(jambs, vec![40.0 - 1.25, 60.0], "{jambs:?}");
        // The cripple under the panel stands at the side of the box under it.
        let under_cripple: Vec<f64> = studs(&p).into_iter().filter(|s| prop(s.4, "role") == Some("cripple") && s.3 <= 48.0).map(|s| s.0).collect();
        assert_eq!(under_cripple, vec![49.5], "{under_cripple:?}");
        let cripples: Vec<(f64, f64)> = studs(&p)
            .into_iter()
            .filter(|s| prop(s.4, "frames") == Some("panel") && prop(s.4, "role") == Some("cripple"))
            .map(|s| (s.2, s.3))
            .collect();
        assert_eq!(cripples.len(), 2, "{cripples:?}");
        // Nothing else changed: every other stud where the layout put it, none twice.
        assert_eq!(count(&p, "stud"), count(&bare, "stud") + 3, "two jambs and a cripple more");
        let mut at: Vec<f64> = studs(&p).into_iter().filter(|s| prop(s.4, "role") != Some("cripple")).map(|s| s.0).collect();
        at.sort_by(f64::total_cmp);
        assert!(at.windows(2).all(|x| x[1] - x[0] >= 1.25 - 1e-9), "{at:?}");
        assert!(batch.tally.get("moved:box") == Some(&2) && batch.tally.get("framed:panel") == Some(&1), "{:?}", batch.tally);
    }

    #[test]
    fn a_box_under_a_window_moves_its_cripple_and_a_plate_on_the_face_moves_nothing() {
        // A 4' window from 6' to 10' (sill 3', head 7'); a box at 18" AFF under it, in the
        // layout's 6'-8 5/8" cripple; a cover plate only 1/8" into the wall at 2' (in the 2'-0 5/8"
        // stud's way, but clear of the cavity's studs).
        let win = Hole { s0: 72.0, s1: 120.0, z0: 36.0, z1: 84.0 };
        let w = wall(12.0, vec![win]);
        let face = -w.t / 2.0;
        let under = thing("box", (79.5, 81.5), (face, face + 2.5), (16.5, 19.5));
        let plate = thing("receptacle", (31.0, 34.0), (face - 0.25, face + 0.75), (40.0, 44.0));
        let (bare, _) = lay_with(&w, steel_partition(), &Rules::default(), Vec::new());
        let (p, _) = lay_with(&w, steel_partition(), &Rules::default(), vec![under, plate]);
        let cripples = |p: &[Piece]| -> Vec<f64> {
            let mut v: Vec<f64> = studs(p).into_iter().filter(|s| prop(s.4, "role") == Some("cripple") && s.3 <= 36.0).map(|s| s.0).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        assert_eq!(cripples(&bare), vec![80.0, 96.0, 112.0]);
        assert_eq!(cripples(&p), vec![81.5, 96.0, 112.0], "moved to the box's nearer side");
        // The face plate reaches 1/8" into the framing: nothing moved for it.
        assert!(studs(&p).iter().filter(|s| prop(s.4, "moved_for").is_some()).all(|s| prop(s.4, "moved_for") == Some("box")));
        assert_eq!(count(&p, "stud"), count(&bare, "stud"));
        // The project turns the rule off: the layout as before.
        let mut off = Rules::default();
        if let Some(fr) = off.v.get_mut("framing") {
            fr["box_beside_stud"] = json!(false);
        }
        let under = thing("box", (79.5, 81.5), (face, face + 2.5), (16.5, 19.5));
        let (p_off, _) = lay_with(&w, steel_partition(), &off, vec![under]);
        assert_eq!(cripples(&p_off), cripples(&bare));
    }

    #[test]
    fn a_box_in_a_jamb_moves_off_it_away_from_the_opening() {
        // A wall along x; a door from 60" to 96": jambs 3" wide each side (king + jack).
        let j = |s0: f64, s1: f64, away: f64| Jamb { o: Vec2::new(0.0, 0.0), u: Vec2::new(1.0, 0.0), s0, s1, z0: 0.0, z1: 120.0, away };
        let jambs = [j(57.0, 60.0, -1.0), j(96.0, 99.0, 1.0)];
        // A 2" box centred 1" left of the left jamb's middle: its right edge to the jamb's start.
        let d = off_jambs(Vec3::new(57.5, 3.0, 48.0), 1.0, 1.5, &jambs).unwrap();
        assert!((d.x + 1.5).abs() < 1e-9 && d.y.abs() < 1e-9, "{d:?}");
        // One in the right jamb moves right, off it.
        let d = off_jambs(Vec3::new(97.0, 3.0, 48.0), 1.0, 1.5, &jambs).unwrap();
        assert!((d.x - 3.0).abs() < 1e-9, "{d:?}");
        // Clear of it (touching its face, or above it), nothing.
        assert!(off_jambs(Vec3::new(56.0, 3.0, 48.0), 1.0, 1.5, &jambs).is_none());
        assert!(off_jambs(Vec3::new(57.5, 3.0, 130.0), 1.0, 1.5, &jambs).is_none());
        // A pier between two openings all jamb: no spot off them, so the move found still
        // stands in one (the caller leaves the box for review).
        let pier = [j(40.0, 43.0, 1.0), j(43.0, 46.0, -1.0)];
        let d = off_jambs(Vec3::new(44.0, 0.0, 48.0), 1.0, 1.5, &pier).unwrap();
        assert!(off_jambs(Vec3::new(44.0 + d.x, 0.0, 48.0), 1.0, 1.5, &pier).is_some(), "{d:?}");
        // Hostile numbers never panic.
        let _ = off_jambs(Vec3::new(f64::NAN, 0.0, f64::INFINITY), f64::NAN, -1.0, &jambs);
    }

    #[test]
    fn a_stud_clears_things_by_the_nearer_side_and_is_stuck_only_with_no_room() {
        let t = |a: f64, b: f64| Thing { a, b, za: 10.0, zb: 20.0, what: "box".into() };
        let any = |_: f64| true;
        // Clear of it in height or along the wall.
        assert_eq!(clear_of(16.0, 0.0, 9.0, 1.25, 16.0, &[t(15.0, 17.0)], &any), Clear::Here);
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(17.0, 19.0)], &any), Clear::Here, "touching its face is clear");
        // The nearer side; two boxes closer than a stud's width are one.
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(15.5, 17.5)], &any), Clear::Moved { to: 14.875, what: "box".into() });
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(15.5, 17.5), t(18.0, 20.0)], &any), Clear::Moved { to: 14.875, what: "box".into() });
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(15.5, 17.5), t(12.0, 15.0)], &any), Clear::Moved { to: 18.125, what: "box".into() });
        // A device round its box: one thing, named as the box.
        let dev = Thing { a: 15.0, b: 18.0, za: 10.0, zb: 20.0, what: "device".into() };
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[dev, t(15.5, 17.5)], &any), Clear::Moved { to: 14.375, what: "box".into() });
        // The other side when the nearer one is no place for a stud; stuck when neither is.
        let not_left = |c: f64| c > 15.0;
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(15.5, 17.5)], &not_left), Clear::Moved { to: 18.125, what: "box".into() });
        let none = |_: f64| false;
        assert_eq!(clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[t(15.5, 17.5)], &none), Clear::Stuck { what: "box".into() });
        // Wider than a bay: a stud each side.
        let wide = Thing { a: 10.0, b: 40.0, za: 30.0, zb: 60.0, what: "equipment".into() };
        assert_eq!(
            clear_of(16.0, 0.0, 100.0, 1.25, 16.0, &[wide], &any),
            Clear::Around { left: Some(9.375), right: Some(40.625), za: 30.0, zb: 60.0, what: "equipment".into() }
        );
        // Hostile numbers never panic.
        let nan = Thing { a: f64::NAN, b: f64::INFINITY, za: f64::NEG_INFINITY, zb: f64::NAN, what: String::new() };
        let _ = clear_of(f64::NAN, 0.0, 1e300, 0.0, 0.0, &[nan.clone(), nan], &any);
    }

    #[test]
    fn a_wood_wall_takes_its_texts_spacing_double_top_plate_and_sheathing() {
        let asm = Assembly {
            source: "sample legend, mark W2".into(),
            layers: vec![
                layer("1/2\" wood structural panel sheathing", 0.5, LayerSide::Side1, "sheathing", false, None),
                layer("2x6 wood studs @ 24\" o.c.", 5.5, LayerSide::Core, "framing", false, None),
                layer("R-21 batt", 5.5, LayerSide::Core, "insulation", true, None),
                layer("1/2\" moisture resistant gypsum board", 0.5, LayerSide::Side2, "board", false, None),
                layer("1/2\" moisture resistant gypsum board", 0.5, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        let p = lay(&wall(12.0, Vec::new()), asm, &Rules::default());
        // 24" o.c. over 12': positions 0.75 + 24k below 143.25, and the end stud: 7.
        assert_eq!(role(&p, "stud", "common"), 7);
        let stud = p.iter().find(|x| x.kind == "stud").unwrap();
        assert_eq!(stud.item, "2x6 wood stud");
        assert!((stud.length_ft - (120.0 - 4.5) / 12.0).abs() < 1e-9, "{}", stud.length_ft);
        assert!(stud.extra.iter().any(|(k, v, _)| *k == "spacing_in" && v == "24"));
        // One bottom plate and a double top plate, 12' each (16' stock).
        let plates: Vec<&Piece> = p.iter().filter(|x| x.kind == "plate").collect();
        assert_eq!(plates.len(), 3);
        assert!(plates.iter().all(|x| (x.length_ft - 12.0).abs() < 1e-9));
        // Sheathing panels on side 1 (4x8: three columns, 8' + a 2' piece each), two board
        // layers on side 2 (three 4x10 sheets each).
        assert_eq!(p.iter().filter(|x| x.kind == "sheathing").count(), 6);
        let sheets: Vec<&Piece> = p.iter().filter(|x| x.kind == "sheet").collect();
        assert_eq!(sheets.len(), 6);
        assert!(sheets.iter().all(|s| s.ty == "Moisture resistant"));
        // Only the face's outer layer is taped; every layer is screwed. The ends are free: a
        // bead at each on the boarded face.
        assert_eq!(count(&p, "tape"), 1);
        assert_eq!(count(&p, "corner_bead"), 2);
        assert_eq!(p.iter().filter(|x| x.kind == "screws").map(|x| x.qty).sum::<f64>(), 2.0 * 120.0);
        assert!(p.iter().filter(|x| x.kind == "batt").all(|b| b.ty == "R-21"));
    }

    #[test]
    fn a_projects_stud_rule_for_the_wall_type_wins() {
        let asm =
            Assembly { layers: vec![layer("3 5/8\" metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0))], ..Assembly::default() };
        let mut r = Rules::default();
        r.stud_by_type.insert("P9".into(), (24.0, "project rule stud_layout/P9: 24".into()));
        let p = lay(&wall(20.0, Vec::new()), asm, &r);
        // 0.625 + 24k below 239.375 (10 studs) and the end.
        assert_eq!(count(&p, "stud"), 11);
        let s = p.iter().find(|x| x.kind == "stud").unwrap();
        assert!(s.extra.iter().any(|(k, v, src)| *k == "spacing_in" && v == "24" && src.kind == SourceKind::Rule));
        assert!(s.extra.iter().any(|(k, v, src)| *k == "gauge" && v == "20 ga" && src.kind == SourceKind::Default));
    }

    /// The exterior wall of the finding: stucco, rigid insulation and wood sheathing outside 2x6
    /// studs, gypsum board inside; the assembly lists no lath and no barrier.
    fn stucco_wall() -> Assembly {
        Assembly {
            tag: "X7".into(),
            source: "sample legend, mark X7".into(),
            layers: vec![
                layer("7/8\" portland cement stucco", 0.875, LayerSide::Side1, "finish", false, None),
                layer("3/4\" rigid insulation", 0.75, LayerSide::Side1, "insulation", false, None),
                layer("1/2\" wood structural panel sheathing", 0.5, LayerSide::Side1, "sheathing", false, None),
                layer("2x6 wood studs @ 16\" o.c.", 5.5, LayerSide::Core, "framing", false, None),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        }
    }

    fn sum(p: &[Piece], kind: &str, f: fn(&Piece) -> f64) -> f64 {
        p.iter().filter(|x| x.kind == kind).map(f).sum()
    }

    fn has(p: &Piece, key: &str, value: &str) -> bool {
        p.extra.iter().any(|(k, v, _)| *k == key && v == value)
    }

    #[test]
    fn a_stucco_walls_finish_is_laid_out_with_its_lath_barrier_and_accessories() {
        // 20' x 10' with a 4' window (sill 3', head 7') from 8' to 12'.
        let window = Hole { s0: 96.0, s1: 144.0, z0: 36.0, z1: 84.0 };
        let p = lay(&wall(20.0, vec![window]), stucco_wall(), &Rules::default());
        let net = 200.0 - 16.0;
        // The plaster in panels no bigger than 144 sf: two 10' x 10' panels, one control joint.
        let plaster: Vec<&Piece> = p.iter().filter(|x| x.kind == "plaster").collect();
        assert_eq!(plaster.len(), 2);
        assert!(plaster.iter().all(|x| x.trade == "cladding" && x.size == "7/8\"" && x.ty == "3 coats" && x.inferred.is_none()));
        assert!(plaster.iter().all(|x| x.source.doc.as_deref() == Some("sample legend, mark X7")));
        assert!((sum(&p, "plaster", |x| x.area_sf) - net).abs() < 1e-6);
        assert!((sum(&p, "plaster", |x| x.volume_cf) - net * 0.875 / 12.0).abs() < 1e-6);
        // (The joint at 10' crosses the window: 6' of it.)
        assert_eq!(count(&p, "control_joint"), 1);
        assert!((sum(&p, "control_joint", |x| x.length_ft) - 6.0).abs() < 1e-6);
        // The lath under it: 27" x 96" sheets lapped 1/2" and 1", the window cut out.
        let lath: Vec<&Piece> = p.iter().filter(|x| x.kind == "lath").collect();
        // Rows of 26.5" up a 120" wall: 5; pieces of 95" along 240": 3 a row.
        assert_eq!(lath.len(), 15);
        assert!((sum(&p, "lath", |x| x.area_sf) - net).abs() < 1e-6);
        assert!(lath.iter().all(|x| x.inferred.as_deref().is_some_and(|b| b.contains("C1063"))));
        // Two layers of barrier over wood-based sheathing (IBC 2510.6): an 8' 10" course (a 9'
        // roll less its 2" lap) and the 1' 2" rest, per layer.
        let wrb: Vec<&Piece> = p.iter().filter(|x| x.kind == "weather_barrier").collect();
        assert_eq!(wrb.len(), 4);
        assert!(wrb.iter().all(|x| x.ty == "2 layers" && x.inferred.as_deref().is_some_and(|b| b.contains("2510.6"))));
        assert!((sum(&p, "weather_barrier", |x| x.area_sf) - 2.0 * net).abs() < 1e-6);
        assert_eq!(wrb.iter().filter(|x| has(x, "ply", "2")).count(), 2);
        // The weep screed along its base (on the lowest floor), casing bead round the window and
        // at the wall's two free ends.
        let screed: Vec<&Piece> = p.iter().filter(|x| x.kind == "screed").collect();
        assert_eq!(screed.len(), 1);
        assert!((screed[0].length_ft - 20.0).abs() < 1e-6 && has(screed[0], "at", "the foundation plate line"));
        assert!(screed[0].inferred.as_deref().is_some_and(|b| b.contains("2512.1.2")));
        assert_eq!(count(&p, "casing_bead"), 3);
        let round_window = p.iter().find(|x| x.kind == "casing_bead" && has(x, "at", "opening")).unwrap();
        assert!((round_window.length_ft - 16.0).abs() < 1e-6, "{}", round_window.length_ft);
        // Every piece is the wall's and has a body; the board and framing are still laid out.
        assert!(p.iter().filter(|x| x.trade == "cladding").all(|x| x.host == Some(Handle(0x42)) && !x.blocks.is_empty()));
        assert!(count(&p, "sheathing") > 0 && count(&p, "board") > 0 && count(&p, "sheet") > 0 && count(&p, "stud") > 0);
    }

    /// [`lay`] with the wall's framing stopped under floor framing whose underside is `top_z`.
    fn lay_under(w: &Wall, asm: Assembly, r: &Rules, top_z: f64) -> Vec<Piece> {
        lay_at(w, asm, r, Some(top_z), Vec::new()).pieces
    }

    /// [`lay`] with things set in or at the wall (`things`) and, `top_z`, the framing stopped under
    /// floor framing whose underside is there; every trade.
    fn lay_at(w: &Wall, asm: Assembly, r: &Rules, top_z: Option<f64>, things: Vec<(String, InWall)>) -> Batch {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::new(things, 12.0),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let top = top_z.map(|z| heads::Top { z, why: "under the joists over it".into(), bearing: true });
        let mut batch = Batch::default();
        let all = |_: &str| true;
        lay_wall(
            w,
            top.as_ref(),
            &wt,
            &asm,
            r,
            &ctx,
            1.0,
            &mut batch,
            &all,
            [EndJoin::default(); 2],
            [true, true],
            false,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        batch
    }

    #[test]
    fn a_thing_set_in_the_covering_cuts_the_covering_not_the_barrier_behind_it() {
        // Q6865: an exterior stucco wall (20' x 10', a 4' window) with an outside grille 42" x 16"
        // under the window, set 1" into the covering's face: the stucco (7/8") and its lath are cut
        // round it and cased; the barrier, the insulation board and the sheathing run through.
        let window = Hole { s0: 96.0, s1: 144.0, z0: 36.0, z1: 84.0 };
        let asm = Assembly { external: true, ..stucco_wall() };
        // The build-up is 8.25" centred on the wall's centreline: its outside face at 4.125".
        let face = 4.125;
        let grille = thing("outside grille", (99.0, 141.0), (face - 1.0, face), (18.0, 34.0));
        let b = lay_at(&wall(20.0, vec![window]), asm.clone(), &Rules::default(), None, vec![grille]);
        let p = &b.pieces;
        let net = 200.0 - 16.0;
        let cut = 42.0 * 16.0 / 144.0;
        assert!((sum(p, "plaster", |x| x.area_sf) - (net - cut)).abs() < 1e-6, "{}", sum(p, "plaster", |x| x.area_sf));
        assert!((sum(p, "lath", |x| x.area_sf) - (net - cut)).abs() < 1e-6, "{}", sum(p, "lath", |x| x.area_sf));
        // The check of the finding: barrier per ply = sheathing area = the wall less its opening.
        assert!((sum(p, "weather_barrier", |x| x.area_sf) - 2.0 * net).abs() < 1e-6, "{}", sum(p, "weather_barrier", |x| x.area_sf));
        assert!((sum(p, "sheathing", |x| x.area_sf) - net).abs() < 1e-6);
        let ins: f64 = p.iter().filter(|x| x.trade == "insulation" && x.kind == "board").map(|x| x.area_sf).sum();
        assert!((ins - net).abs() < 1e-6, "{ins}");
        // The stucco's pieces round it and the barrier courses behind it say so, with the rule.
        assert!(p.iter().any(|x| x.kind == "plaster" && has(x, "cut_out_for", "outside grille")));
        assert!(p.iter().any(|x| x.kind == "weather_barrier" && has(x, "runs_behind", "outside grille")));
        // Casing bead round the window, round the cut-out (2 x 16" + 2 x 42": 9.67') and at the
        // two free ends.
        let casing: Vec<&Piece> = p.iter().filter(|x| x.kind == "casing_bead").collect();
        assert_eq!(casing.len(), 4);
        let round = casing.iter().find(|x| has(x, "at", "cut-out")).expect("cased round the cut-out");
        assert!(has(round, "cut_out_for", "outside grille") && (round.length_ft - (2.0 * 16.0 + 2.0 * 42.0) / 12.0).abs() < 1e-6, "{round:?}");
        // Counted for the build's note.
        assert_eq!(b.tally.get("cutout:outside grille"), Some(&1), "{:?}", b.tally);
        // A sleeve through the wall, a box set 2.5" in and a light on the face (proud of it) are
        // no cut-outs of the covering: it is laid as with nothing there.
        let sleeve = thing("wall sleeve", (99.0, 141.0), (-face, face), (18.0, 34.0));
        let bx = thing("box", (30.0, 34.0), (face - 2.5, face), (40.0, 44.0));
        let light = thing("light", (180.0, 190.0), (face, face + 4.0), (90.0, 100.0));
        // A conduit stick standing in the covering is a run laid wrong, not a thing set in it.
        let stick = thing("conduit", (60.0, 61.0), (face - 0.75, face), (0.0, 120.0));
        let none = lay_at(&wall(20.0, vec![window]), asm.clone(), &Rules::default(), None, Vec::new()).pieces;
        let other = lay_at(&wall(20.0, vec![window]), asm.clone(), &Rules::default(), None, vec![sleeve, bx, light, stick]).pieces;
        for kind in ["plaster", "lath", "weather_barrier", "sheathing"] {
            assert!((sum(&other, kind, |x| x.area_sf) - sum(&none, kind, |x| x.area_sf)).abs() < 1e-6, "{kind}");
        }
        assert!(other.iter().all(|x| x.extra.iter().all(|(k, _, _)| *k != "cut_out_for" && *k != "runs_behind")));
        assert!((sum(&none, "plaster", |x| x.area_sf) - net).abs() < 1e-6);
        // The grille on the room face of the wall (side 2, gypsum board, no covering) cuts nothing.
        let inside = thing("outside grille", (99.0, 141.0), (-face, 1.0 - face), (18.0, 34.0));
        let ins_p = lay_at(&wall(20.0, vec![window]), asm, &Rules::default(), None, vec![inside]).pieces;
        assert!((sum(&ins_p, "plaster", |x| x.area_sf) - net).abs() < 1e-6);
        assert!((sum(&ins_p, "sheet", |x| x.area_sf) - sum(&none, "sheet", |x| x.area_sf)).abs() < 1e-6);
    }

    #[test]
    fn the_outside_faces_layers_run_over_the_floor_framing_at_the_floor_line() {
        // Q6865: a 20' exterior stucco wall drawn 10' to the floor line above, a 4' window; the
        // floor framing over it is 12" deep, so its framing (and its inside board) stops at 9'.
        let window = Hole { s0: 96.0, s1: 144.0, z0: 36.0, z1: 84.0 };
        let asm = Assembly { external: true, ..stucco_wall() };
        let p = lay_under(&wall(20.0, vec![window]), asm.clone(), &Rules::default(), 108.0);
        let net_full = 200.0 - 16.0;
        let net_cut = 180.0 - 16.0;
        // The outside face is sheathed, insulated, wrapped and finished up to the floor line: the
        // 12" band over the rim too (the field sheathes and wraps it with the wall).
        assert!((sum(&p, "sheathing", |x| x.area_sf) - net_full).abs() < 1e-6, "{}", sum(&p, "sheathing", |x| x.area_sf));
        let ins: f64 = p.iter().filter(|x| x.trade == "insulation" && x.kind == "board").map(|x| x.area_sf).sum();
        assert!((ins - net_full).abs() < 1e-6, "{ins}");
        assert!((sum(&p, "weather_barrier", |x| x.area_sf) - 2.0 * net_full).abs() < 1e-6, "{}", sum(&p, "weather_barrier", |x| x.area_sf));
        assert!((sum(&p, "plaster", |x| x.area_sf) - net_full).abs() < 1e-6);
        assert!((sum(&p, "lath", |x| x.area_sf) - net_full).abs() < 1e-6);
        // The check of the finding: barrier per ply = sheathing area (both less the window).
        assert!((sum(&p, "weather_barrier", |x| x.area_sf) / 2.0 - sum(&p, "sheathing", |x| x.area_sf)).abs() < 1e-6);
        // The pieces that reach over the framing say how far and why.
        let over: Vec<&Piece> = p.iter().filter(|x| x.extra.iter().any(|(k, _, _)| *k == "over_framing_in")).collect();
        assert!(over.iter().any(|x| x.kind == "sheathing") && over.iter().any(|x| x.kind == "weather_barrier"));
        assert!(over.iter().all(|x| has(x, "over_framing_in", "12")));
        assert!(
            over.iter().all(|x| x.extra.iter().any(|(k, _, src)| *k == "over_framing_in" && src.doc.as_deref().is_some_and(|d| d.contains("R703"))))
        );
        // The framing and the inside face stop under the floor framing.
        assert!(p.iter().filter(|x| matches!(x.kind, "stud" | "plate" | "sheet")).all(|x| x.blocks.iter().all(|b| b.z1 <= 108.0 + 1e-6)));
        assert!((sum(&p, "sheet", |x| x.area_sf) - net_cut).abs() < 1e-6, "{}", sum(&p, "sheet", |x| x.area_sf));
        assert!(over.iter().all(|x| x.kind != "sheet" && x.kind != "stud"));
        // A wall type that is not exterior, or the rule turned off: every layer stops under it.
        let inner = lay_under(&wall(20.0, vec![window]), stucco_wall(), &Rules::default(), 108.0);
        assert!((sum(&inner, "sheathing", |x| x.area_sf) - net_cut).abs() < 1e-6);
        let mut off = Rules::default();
        if let Some(fr) = off.v.get_mut("framing") {
            fr["exterior_over_framing"] = json!(false);
        }
        let off_p = lay_under(&wall(20.0, vec![window]), asm.clone(), &off, 108.0);
        assert!((sum(&off_p, "sheathing", |x| x.area_sf) - net_cut).abs() < 1e-6);
        assert!((sum(&off_p, "weather_barrier", |x| x.area_sf) - 2.0 * net_cut).abs() < 1e-6);
        assert!(off_p.iter().all(|x| x.extra.iter().all(|(k, _, _)| *k != "over_framing_in")));
        // Framing that stops at the drawn head: no band, nothing marked.
        let at_head = lay_under(&wall(20.0, vec![window]), asm, &Rules::default(), 120.0);
        assert!((sum(&at_head, "sheathing", |x| x.area_sf) - net_full).abs() < 1e-6);
        assert!(at_head.iter().all(|x| x.extra.iter().all(|(k, _, _)| *k != "over_framing_in")));
    }

    #[test]
    fn listed_lath_and_barrier_are_laid_out_as_themselves_not_twice() {
        let mut asm = stucco_wall();
        asm.layers.insert(1, layer("self-furred metal lath", 0.0, LayerSide::Side1, "finish", false, None));
        asm.layers.insert(2, layer("two layers grade D building paper", 0.0, LayerSide::Side1, "barrier", false, None));
        let p = lay(&wall(20.0, Vec::new()), asm, &Rules::default());
        let lath: Vec<&Piece> = p.iter().filter(|x| x.kind == "lath").collect();
        assert_eq!(lath.len(), 15);
        assert!(lath.iter().all(|x| x.inferred.is_none() && x.item.starts_with("self-furred metal lath")));
        let wrb: Vec<&Piece> = p.iter().filter(|x| x.kind == "weather_barrier").collect();
        assert_eq!(wrb.len(), 4);
        assert!(wrb.iter().all(|x| x.inferred.is_none() && x.ty == "2 layers"));
        assert!((sum(&p, "weather_barrier", |x| x.area_sf) - 400.0).abs() < 1e-6);
    }

    #[test]
    fn siding_veneer_panels_and_unnamed_finishes_are_laid_out() {
        let door = Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 };
        let one = |material: &str, category: &str| Assembly {
            source: "sample legend".into(),
            layers: vec![
                layer(material, 0.625, LayerSide::Side1, category, false, None),
                layer("3 5/8\" metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
            ],
            ..Assembly::default()
        };
        let r = Rules::default();
        // Lap siding: 7" courses (18 up a 10' wall, the last 1"), 12' boards, the door cut out,
        // over one layer of barrier (not over wood sheathing here).
        let p = lay(&wall(20.0, vec![door]), one("fiber cement lap siding", "cladding"), &r);
        assert_eq!(count(&p, "siding"), 18);
        assert!((sum(&p, "siding", |x| x.area_sf) - (200.0 - 21.0)).abs() < 1e-6);
        // The 12 courses beside the door: a 5' and a 12' run (2 boards); the rest one 20' run.
        assert_eq!(sum(&p, "siding", |x| x.qty), 12.0 * 2.0 + 6.0 * 2.0);
        assert!(p.iter().filter(|x| x.kind == "weather_barrier").all(|x| x.ty == "1 layer"));
        assert_eq!(count(&p, "lath"), 0);
        // Brick veneer: the masonry trade's, 6.75 a square foot in 8" bands, ties per 2.67 sf.
        let p = lay(&wall(20.0, Vec::new()), one("3 5/8\" brick veneer", "cladding"), &r);
        assert_eq!(count(&p, "brick"), 15);
        assert!(p.iter().filter(|x| x.kind == "brick").all(|x| x.trade == "masonry"));
        assert_eq!(sum(&p, "brick", |x| x.qty), 15.0 * (240.0 * 8.0 / 144.0 * 6.75f64).ceil());
        assert_eq!(sum(&p, "tie", |x| x.qty), (200.0f64 / 2.67).ceil());
        // Metal panels: 4' x 10' sheets.
        let p = lay(&wall(20.0, Vec::new()), one("insulated metal panel", "finish"), &r);
        assert_eq!(count(&p, "panel"), 5);
        // A finish layer no system names: by area, in 4' x 8' pieces, and said so.
        let p = lay(&wall(20.0, Vec::new()), one("textured coating", "finish"), &r);
        assert_eq!(count(&p, "cladding"), 10);
        assert!((sum(&p, "cladding", |x| x.area_sf) - 200.0).abs() < 1e-6);
        // Upstairs the screed is at the floor line.
        let mut w = wall(20.0, Vec::new());
        w.zf = 120.0;
        w.zt = 240.0;
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(stucco_wall()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let only = |t: &str| t == "cladding";
        lay_wall(
            &w,
            None,
            &wt,
            &stucco_wall(),
            &r,
            &ctx,
            1.0,
            &mut batch,
            &only,
            [EndJoin::default(); 2],
            [true, true],
            false,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        assert!(batch.pieces.iter().all(|x| x.trade == "cladding"));
        assert!(batch.pieces.iter().any(|x| x.kind == "screed" && has(x, "at", "the floor line")));
    }

    /// Q6775: paint covers a face only up to the ceiling (or soffit) over it in its room, its area
    /// that exposed face less the openings, its coats and source the gypsum board walls' paint
    /// system; with no ceiling over a face it runs to the wall's top.
    #[test]
    fn paint_stops_at_the_rooms_ceiling() {
        let asm = Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        // A 20' wall to the deck at 9'-4", a 3' x 7' door in it.
        let w = Wall { zt: 112.0, ..wall(20.0, vec![Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 }]) };
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let room = |n: &str, y0: f64, y1: f64| RoomEl {
            level: "L1".into(),
            name: "ROOM".into(),
            number: n.into(),
            finish: String::new(),
            outline: rect(0.0, y0, 240.0, y1),
            z: 0.0,
            handle: Handle(0x50),
            guest: false,
            bare_walls: false,
        };
        let ceiling = |o: Vec<Vec2>, z: f64| CeilingEl::new("L1".into(), vec![o], z);
        let mut r = Rules::default();
        let system = |scope: &str, n: f64, quote: &str| {
            let mut f = super::super::docs::Fact::new("finishes.paint_system", format!("{n} coats"), Some(n), "Sample Painting, p. 2", quote);
            f.scope = scope.into();
            f
        };
        r.facts.push(system("metal", 3.0, "Steel Doors and Rails (Sample Enamel)"));
        r.facts.push(system("gypsum board walls", 3.0, "Gypsum Board Walls (Sample Satin)"));
        let paint = |ceilings: Vec<CeilingEl>, r: &Rules| -> Vec<Piece> {
            let ctx = Ctx {
                upf: 12.0,
                rooms: vec![room("R1", 2.4375, 120.0), room("R2", -120.0, -2.4375)],
                devices: Vec::new(),
                in_wall: InWallIndex::default(),
                units: InWallIndex::default(),
                ceilings,
                over: Default::default(),
                focus: None,
            };
            let mut batch = Batch::default();
            let only = |t: &str| t == "finishes" || t == "drywall";
            lay_wall(
                &w,
                None,
                &wt,
                &asm,
                r,
                &ctx,
                1.0,
                &mut batch,
                &only,
                [EndJoin::default(); 2],
                [true, true],
                true,
                cladding::Run::default(),
                &[],
                &Look::default(),
            );
            batch.pieces.into_iter().filter(|p| p.kind == "paint").collect()
        };
        let face = |p: &Piece| p.extra.iter().find(|x| x.0 == "face").map(|x| x.1.clone()).unwrap_or_default();
        let prop = |p: &Piece, k: &str| p.extra.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
        // Both rooms' ceilings at 8'-0"; side 2's room has a soffit at 7'-0" along the first 3'-6"
        // (its edge between two of the face's stations a foot apart).
        let ceilings = vec![
            ceiling(rect(0.0, 2.4375, 240.0, 120.0), 96.0),
            ceiling(rect(0.0, -120.0, 240.0, -2.4375), 96.0),
            ceiling(rect(0.0, -24.0, 42.0, -2.4375), 84.0),
        ];
        let p = paint(ceilings, &r);
        // A primer and two finish coats a face, from the gypsum board walls' system.
        assert_eq!(p.len(), 6, "{p:#?}");
        assert!(p.iter().all(|x| x.source.doc.as_deref().is_some_and(|d| d.contains("Gypsum Board Walls") && !d.contains("Steel"))), "{p:#?}");
        assert!(p.iter().all(|x| prop(x, "substrate") == "gypsum board"));
        for x in &p {
            let top = x.blocks.iter().map(|b| b.z1).fold(f64::NEG_INFINITY, f64::max);
            assert!(top <= 96.0 + 1e-6, "paint above the ceiling: {top} {x:#?}");
        }
        let side = |s: &str| p.iter().filter(|x| face(x) == s).collect::<Vec<_>>();
        // Side 1: 20' x 8' less the door (21 sf) = 139 sf.
        assert!(side("side 1").iter().all(|x| (x.area_sf - 139.0).abs() < 1e-6 && prop(x, "top_in") == "96"), "{:#?}", side("side 1"));
        // Side 2: 3'-6" x 7' under the soffit, 16'-6" x 8', less the door = 135.5 sf; its
        // blocks stop at the soffit along it, the soffit's edge found within 1/10".
        assert!(side("side 2").iter().all(|x| (x.area_sf - 135.5).abs() < 0.01), "{:#?}", side("side 2"));
        for x in side("side 2") {
            let low = x.blocks.iter().find(|b| (b.z1 - 84.0).abs() < 1e-6).unwrap();
            assert!((low.a.x.max(low.b.x) - 42.0).abs() < 0.1, "{low:?}");
        }
        // Side 1's ceiling built as two triangles, stopping 6" short of the wall's end (at the
        // wall it meets) and side 2's 30" short: the 6" is the joint, finished to the ceiling;
        // the 30" has no ceiling over it, finished to the wall's top.
        let tris = |y0: f64, y1: f64, x1: f64| {
            CeilingEl::new(
                "L1".into(),
                vec![vec![Vec2::new(0.0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1)], vec![Vec2::new(0.0, y0), Vec2::new(x1, y1), Vec2::new(0.0, y1)]],
                96.0,
            )
        };
        let p = paint(vec![tris(2.4375, 120.0, 234.0), tris(-120.0, -2.4375, 210.0)], &r);
        let top = |x: &Piece| x.blocks.iter().map(|b| b.z1).fold(f64::NEG_INFINITY, f64::max);
        for x in p.iter().filter(|x| face(x) == "side 1") {
            assert!((top(x) - 96.0).abs() < 1e-6 && (x.area_sf - 139.0).abs() < 0.01, "{x:#?}");
        }
        for x in p.iter().filter(|x| face(x) == "side 2") {
            assert!((top(x) - 112.0).abs() < 1e-6, "{x:#?}");
            assert!((x.area_sf - (210.0 * 96.0 + 30.0 * 112.0 - 36.0 * 84.0) / 144.0).abs() < 0.05, "{x:#?}");
        }
        // No ceiling over the faces: paint to the wall's top, the general coats.
        let p = paint(Vec::new(), &Rules::default());
        assert_eq!(p.len(), 4);
        assert!(p.iter().all(|x| (x.area_sf - (240.0 * 112.0 - 36.0 * 84.0) / 144.0).abs() < 1e-6), "{p:#?}");
        assert!(p.iter().all(|x| prop(x, "top_by").contains("no ceiling")));
    }

    /// Q6841: paint is laid per exposed face span. A 30' wall between two crossing walls, two 4'
    /// partitions T-ing into side 1 at 10' and 20' (drawn to its centreline): side 1 is three
    /// spans, each between the faces of the walls it meets and each with its own room; side 2 one
    /// span between the crossing walls' faces. No paint runs into another wall's body; each face's
    /// spans add up to its length less the walls touching it. A 42" pony wall T-ing into side 2
    /// doesn't part it: the paint is cut out behind it, painted over it.
    #[test]
    fn paint_is_laid_per_exposed_face_span() {
        let asm = Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        let t = 4.875;
        let h = t / 2.0;
        let a = Wall { t, ..wall(30.0, Vec::new()) };
        let across = |hx: u64, x: f64, y0: f64, len: f64, zt: f64| Wall {
            handle: Handle(hx),
            o: Vec2::new(x, y0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(-1.0, 0.0),
            s0: 0.0,
            s1: len,
            zt,
            ..a.clone()
        };
        let mut walls = vec![
            a.clone(),
            across(0x50, 0.0, -120.0, 240.0, 120.0),
            across(0x51, 360.0, -120.0, 240.0, 120.0),
            across(0x52, 120.0, 0.0, 48.0, 120.0),
            across(0x53, 240.0, 0.0, 48.0, 120.0),
        ];
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let room = |n: &str, o: Vec<Vec2>| RoomEl {
            level: "L1".into(),
            name: "ROOM".into(),
            number: n.into(),
            finish: String::new(),
            outline: o,
            z: 0.0,
            handle: Handle(0x60),
            guest: false,
            bare_walls: false,
        };
        let rooms = vec![
            room("R1", rect(h, h, 120.0 - h, 48.0)),
            room("R2", rect(120.0 + h, h, 240.0 - h, 48.0)),
            room("R3", rect(240.0 + h, h, 360.0 - h, 48.0)),
            room("R4", rect(h, -120.0, 360.0 - h, -h)),
        ];
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: t,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm),
        };
        let sp = BuildingSpec { wall_types: vec![wt], ..Default::default() };
        let paint = |walls: &[Wall]| -> Vec<Piece> {
            let ctx = Ctx {
                upf: 12.0,
                rooms: rooms.clone(),
                devices: Vec::new(),
                in_wall: InWallIndex::default(),
                units: InWallIndex::default(),
                ceilings: Vec::new(),
                over: Default::default(),
                focus: None,
            };
            let mut batch = Batch::default();
            let only = |t: &str| t == "finishes";
            let overs = heads::Overs::new(&Drawing::default(), &sp, Vec::new(), &BTreeSet::new(), ctx.upf);
            lay_walls(walls, &sp, &Rules::default(), &ctx, &mut batch, &only, &[], &overs, &Look::default());
            batch.pieces.into_iter().filter(|p| p.kind == "paint").collect()
        };
        let face = |p: &Piece| p.extra.iter().find(|x| x.0 == "face").map(|x| x.1.clone()).unwrap_or_default();
        let coat1 = |p: &Piece| p.extra.iter().any(|x| x.0 == "coat" && x.1 == "1");
        // The spans of the wall's face `f` (first coat), as (from, to, room) along x.
        let spans = |p: &[Piece], f: &str| -> Vec<(f64, f64, String)> {
            let mut v: Vec<(f64, f64, String)> = p
                .iter()
                .filter(|x| x.host == Some(a.handle) && face(x) == f && coat1(x))
                .map(|x| {
                    let lo = x.blocks.iter().map(|b| b.a.x.min(b.b.x)).fold(f64::INFINITY, f64::min);
                    let hi = x.blocks.iter().map(|b| b.a.x.max(b.b.x)).fold(f64::NEG_INFINITY, f64::max);
                    (lo, hi, x.room.clone())
                })
                .collect();
            v.sort_by(|x, y| x.0.total_cmp(&y.0));
            v
        };
        let p = paint(&walls);
        let s1 = spans(&p, "side 1");
        assert_eq!(s1.len(), 3, "{s1:?}");
        for ((lo, hi, rm), (x0, x1, n)) in s1.iter().zip([(h, 120.0 - h, "R1"), (120.0 + h, 240.0 - h, "R2"), (240.0 + h, 360.0 - h, "R3")]) {
            assert!((lo - x0).abs() < 0.01 && (hi - x1).abs() < 0.01 && rm.contains(n), "{s1:?}");
        }
        let s2 = spans(&p, "side 2");
        assert_eq!(s2.len(), 1, "{s2:?}");
        assert!((s2[0].0 - h).abs() < 0.01 && (s2[0].1 - (360.0 - h)).abs() < 0.01 && s2[0].2.contains("R4"), "{s2:?}");
        // Each face's spans add up to its length less the walls touching it; its area so.
        let area = |p: &[Piece], f: &str| p.iter().filter(|x| x.host == Some(a.handle) && face(x) == f && coat1(x)).map(|x| x.area_sf).sum::<f64>();
        assert!((area(&p, "side 1") - (360.0 - 2.0 * h - 2.0 * t) * 120.0 / 144.0).abs() < 0.01, "{}", area(&p, "side 1"));
        assert!((area(&p, "side 2") - (360.0 - 2.0 * h) * 120.0 / 144.0).abs() < 0.01, "{}", area(&p, "side 2"));
        // No paint piece of any wall runs into another wall's body.
        let inside = |w: &Wall, q: Vec2| {
            let (s, o) = ((q - w.o).dot(w.u), (q - w.o).dot(w.n));
            s > w.s0 + 0.01 && s < w.s1 - 0.01 && o.abs() < w.t / 2.0 - 0.01
        };
        for x in &p {
            for b in &x.blocks {
                for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let q = b.a + (b.b - b.a) * f;
                    assert!(!walls.iter().any(|w| Some(w.handle) != x.host && inside(w, q)), "{x:#?}");
                }
            }
        }
        // A 42" pony wall T-ing into side 2 at 15': one span still, cut out behind it to 42".
        walls.push(across(0x54, 180.0, -36.0, 36.0, 42.0));
        let p = paint(&walls);
        let s2 = spans(&p, "side 2");
        assert_eq!(s2.len(), 1, "{s2:?}");
        assert!((area(&p, "side 2") - ((360.0 - 2.0 * h) * 120.0 - t * 42.0) / 144.0).abs() < 0.01, "{}", area(&p, "side 2"));
        // Two coats a span.
        assert_eq!(p.iter().filter(|x| x.host == Some(a.handle) && face(x) == "side 1").count(), 3 * 2);
        // A partition drawn 1/8" short of the face, and one a sliver askew into it: they still
        // part it.
        walls[3] = across(0x52, 120.0, h + 0.125, 48.0 - h - 0.125, 120.0);
        walls[4] =
            Wall { o: Vec2::new(240.0, h - 0.02), u: Vec2::new(0.02, 1.0).normalized(), n: Vec2::new(-1.0, 0.02).normalized(), ..walls[4].clone() };
        let s1 = spans(&paint(&walls), "side 1");
        assert_eq!(s1.len(), 3, "{s1:?}");
    }

    /// Q6970: a partition teeing into an exterior wall's inside face stops its finish there. The
    /// exterior wall: stucco, rigid insulation and sheathing outside 2x6 studs, board inside
    /// (8 1/4" built up, centred on its line), drawn as thick as that and drawn thinner (its
    /// layers still stand where they are built); the partition (board both faces) drawn to the
    /// exterior wall's centreline, to its outer face, and 1 1/2" past it. Every drywall piece
    /// and paint coat of the partition stays inside the room, clear of every layer of the
    /// exterior wall: its sheets fill its faces from the exterior wall's inside face on, its
    /// inside-corner tape is at that face, no corner bead is laid at that end; the exterior
    /// wall's own board and paint run on behind the partition, as before.
    #[test]
    fn a_partitions_finish_stops_at_the_exterior_wall_it_tees_into() {
        let part_asm = Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        let built = 0.875 + 0.75 + 0.5 + 5.5 + 0.625;
        let inner = built / 2.0;
        let types = vec![
            cadaddy_walk3d::WallType {
                name: "P9".into(),
                height_ft: None,
                thickness_in: 4.875,
                from: cadaddy_walk3d::WallFrom::Pairs,
                assembly: Some(part_asm),
            },
            cadaddy_walk3d::WallType {
                name: "X7".into(),
                height_ft: None,
                thickness_in: built,
                from: cadaddy_walk3d::WallFrom::Pairs,
                assembly: Some(stucco_wall()),
            },
        ];
        let sp = BuildingSpec { wall_types: types, ..Default::default() };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let room = |n: &str, o: Vec<Vec2>| RoomEl {
            level: "L1".into(),
            name: "ROOM".into(),
            number: n.into(),
            finish: String::new(),
            outline: o,
            z: 0.0,
            handle: Handle(0x60),
            guest: false,
            bare_walls: false,
        };
        let rooms = vec![room("R1", rect(0.0, inner, 177.5, 240.0)), room("R2", rect(182.5, inner, 360.0, 240.0))];
        let ctx = Ctx {
            upf: 12.0,
            rooms,
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let want = |t: &str| matches!(t, "drywall" | "finishes" | "framing" | "insulation");
        for drawn_t in [built, 6.0] {
            // The exterior wall along x; its outside (side 1) towards -y, the room towards +y.
            let ext = Wall { handle: Handle(0x70), wall_type: "X7".into(), n: Vec2::new(0.0, -1.0), t: drawn_t, ..wall(30.0, Vec::new()) };
            for start in [0.0, -drawn_t / 2.0, -drawn_t / 2.0 - 1.5] {
                let part = Wall {
                    handle: Handle(0x71),
                    o: Vec2::new(180.0, 0.0),
                    u: Vec2::new(0.0, 1.0),
                    n: Vec2::new(-1.0, 0.0),
                    s0: start,
                    s1: 120.0,
                    ..wall(10.0, Vec::new())
                };
                let mut batch = Batch::default();
                let overs = heads::Overs::new(&Drawing::default(), &sp, Vec::new(), &BTreeSet::new(), ctx.upf);
                lay_walls(&[ext.clone(), part.clone()], &sp, &Rules::default(), &ctx, &mut batch, &want, &[], &overs, &Look::default());
                let p = batch.pieces;
                let case = format!("exterior drawn {drawn_t}\", partition from y {start}");
                let of_part: Vec<&Piece> = p.iter().filter(|x| x.host == Some(part.handle) && (x.trade == "drywall" || x.kind == "paint")).collect();
                assert!(!of_part.is_empty(), "{case}");
                // Every corner of every body of them on the room's side of the exterior wall's
                // inside face.
                for x in &of_part {
                    for b in &x.blocks {
                        let d = (b.b - b.a).normalized();
                        let across = Vec2::new(-d.y, d.x) * (b.t / 2.0);
                        for q in [b.a + across, b.a - across, b.b + across, b.b - across] {
                            assert!(
                                q.y >= inner - 1e-6,
                                "{case}: {} {} reaches y {:.3} past the exterior wall's inside face {inner}",
                                x.kind,
                                x.item,
                                q.y
                            );
                        }
                    }
                }
                // Its sheets fill both faces from that face to its far end, full height.
                let sheets: f64 = of_part.iter().filter(|x| x.kind == "sheet").map(|x| x.area_sf).sum();
                assert!((sheets - 2.0 * (120.0 - inner) * 120.0 / 144.0).abs() < 0.01, "{case}: sheets {sheets}");
                // The inside corners at that face are taped; no bead at that end.
                let tee: Vec<&&Piece> =
                    of_part.iter().filter(|x| x.kind == "tape" && has(x, "at", "inside corners against the wall it stops at")).collect();
                assert_eq!(tee.len(), 1, "{case}");
                let ys: Vec<f64> = tee.iter().flat_map(|x| x.blocks.iter().flat_map(|b| [b.a.y, b.b.y])).collect();
                assert!(ys.iter().any(|y| (y - inner).abs() < 1e-6), "{case}: {ys:?}");
                let beads: Vec<&&Piece> = of_part.iter().filter(|x| x.kind == "corner_bead").collect();
                assert!(beads.iter().all(|x| x.blocks.iter().all(|b| b.a.y > 60.0)), "{case}: {beads:#?}");
                // Paint on each face from that face on.
                let paint: f64 = of_part.iter().filter(|x| x.kind == "paint" && has(x, "coat", "1")).map(|x| x.area_sf).sum();
                assert!((paint - 2.0 * (120.0 - inner) * 120.0 / 144.0).abs() < 0.01, "{case}: paint {paint}");
                // The exterior wall's own board runs on behind the partition: its whole length.
                let ext_board: f64 = p.iter().filter(|x| x.host == Some(ext.handle) && x.kind == "sheet").map(|x| x.area_sf).sum();
                assert!((ext_board - 360.0 * 120.0 / 144.0).abs() < 0.01, "{case}: exterior board {ext_board}");
            }
        }
        let area_of =
            |p: &[Piece], h: Handle, kind: &str| -> f64 { p.iter().filter(|x| x.host == Some(h) && x.kind == kind).map(|x| x.area_sf).sum() };
        let lay = |walls: &[Wall]| -> Vec<Piece> {
            let mut batch = Batch::default();
            let overs = heads::Overs::new(&Drawing::default(), &sp, Vec::new(), &BTreeSet::new(), ctx.upf);
            lay_walls(walls, &sp, &Rules::default(), &ctx, &mut batch, &want, &[], &overs, &Look::default());
            batch.pieces
        };
        // The exterior wall read as two pieces parted at the partition: the partition still stops
        // at their inside face; their sheathing, insulation board and board run on unbroken.
        let ext = Wall { handle: Handle(0x72), wall_type: "X7".into(), n: Vec2::new(0.0, -1.0), t: built, s1: 180.0, ..wall(30.0, Vec::new()) };
        let ext2 = Wall { handle: Handle(0x73), s0: 180.0, s1: 360.0, ..ext.clone() };
        let part = Wall {
            handle: Handle(0x71),
            o: Vec2::new(180.0, 0.0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(-1.0, 0.0),
            s0: -inner,
            s1: 120.0,
            ..wall(10.0, Vec::new())
        };
        let p = lay(&[ext.clone(), ext2.clone(), part.clone()]);
        let sheets = area_of(&p, part.handle, "sheet");
        assert!((sheets - 2.0 * (120.0 - inner) * 120.0 / 144.0).abs() < 0.01, "pieces: partition sheets {sheets}");
        for kind in ["sheathing", "board", "sheet"] {
            let a = area_of(&p, ext.handle, kind) + area_of(&p, ext2.handle, kind);
            assert!((a - 360.0 * 120.0 / 144.0).abs() < 0.01, "pieces: exterior {kind} {a}");
        }
        // A corner of two exterior walls drawn to the corner's outside: each one's outside
        // layers run their whole length (they close the corner), as before; each one's inside
        // board stops at the other's inside face, not out through the other's outside layers.
        let a = Wall { handle: Handle(0x74), wall_type: "X7".into(), n: Vec2::new(0.0, -1.0), t: built, s1: 360.0 + inner, ..wall(30.0, Vec::new()) };
        let b = Wall {
            handle: Handle(0x75),
            o: Vec2::new(360.0, 0.0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(1.0, 0.0),
            s0: -inner,
            s1: 240.0,
            ..a.clone()
        };
        let p = lay(&[a.clone(), b.clone()]);
        for (w, len, inside) in [(&a, 360.0 + inner, 360.0 - inner), (&b, 240.0 + inner, 240.0 - inner)] {
            for kind in ["sheathing", "board"] {
                let got = area_of(&p, w.handle, kind);
                assert!((got - len * 120.0 / 144.0).abs() < 0.01, "corner: {:?} {kind} {got}", w.handle);
            }
            let got = area_of(&p, w.handle, "sheet");
            assert!((got - inside * 120.0 / 144.0).abs() < 0.01, "corner: {:?} board inside {got}", w.handle);
        }
        // Two pieces of one line overlapping, the thinner running 6" into the thicker: the
        // thinner one's board stops at the thicker one's end; the thicker one's runs on.
        let thick = Wall { handle: Handle(0x76), wall_type: "X7".into(), t: built, s0: 120.0, s1: 360.0, ..wall(30.0, Vec::new()) };
        let thin = Wall { handle: Handle(0x77), t: 4.875, s0: 0.0, s1: 126.0, ..wall(30.0, Vec::new()) };
        let p = lay(&[thick.clone(), thin.clone()]);
        let got = area_of(&p, thin.handle, "sheet");
        assert!((got - 2.0 * 120.0 * 120.0 / 144.0).abs() < 0.01, "in line: thinner board {got}");
        let got = area_of(&p, thick.handle, "sheet");
        assert!((got - 240.0 * 120.0 / 144.0).abs() < 0.01, "in line: thicker board {got}");
    }

    /// Q6777: each face's board stops at what is over that face. Side 1's room: a rated
    /// membrane fastened under joists at 9'-0 1/2" along its first 12' (drawn at 8'-11", stacked
    /// 1 3/4" under the joists at 8'-10 3/4"), then a plain gypsum ceiling hung at 8'-4" (not
    /// fastened to the framing, not rated: the board runs past it to the head). Side 2's room: a
    /// rated membrane hung at 8'-0" (its board stops there). A soffit, or the rule off: the head.
    #[test]
    fn board_stops_at_the_membrane_over_each_face() {
        let asm = Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" Type X gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("3 5/8\" 20 ga metal studs", 3.625, LayerSide::Core, "framing", false, Some(16.0)),
                layer("5/8\" Type X gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        // A 20' wall to the framing at 10'-4", a 3' x 7' door in it.
        let w = Wall { zt: 124.0, ..wall(20.0, vec![Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 }]) };
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let room = |n: &str, y0: f64, y1: f64| RoomEl {
            level: "L1".into(),
            name: "ROOM".into(),
            number: n.into(),
            finish: String::new(),
            outline: rect(0.0, y0, 240.0, y1),
            z: 0.0,
            handle: Handle(0x50),
            guest: false,
            bare_walls: false,
        };
        let ceiling = |h: u64, o: Vec<Vec2>, z: f64, soffit: bool| {
            let mut c = CeilingEl::new("L1".into(), vec![o], z);
            c.handle = Handle(h);
            c.soffit = soffit;
            c
        };
        let membrane = |depth_in: f64, rated: bool| super::super::rooms::Membrane { depth_in, rated, what: "sample".into() };
        let look = |on: bool| Look {
            on,
            within: 3.0,
            k: 1.0,
            src: Source::from_doc(SourceKind::Rule, "sample head detail"),
            ceilings: [
                (Handle(1), (membrane(1.75, true), Some(108.5))),
                (Handle(2), (membrane(0.625, false), Some(108.5))),
                (Handle(3), (membrane(1.25, true), None)),
            ]
            .into_iter()
            .collect(),
        };
        let lay = |soffit: bool, look: &Look| -> Vec<Piece> {
            let ctx = Ctx {
                upf: 12.0,
                rooms: vec![room("R1", 2.4375, 120.0), room("R2", -120.0, -2.4375)],
                devices: Vec::new(),
                in_wall: InWallIndex::default(),
                units: InWallIndex::default(),
                ceilings: vec![
                    ceiling(1, rect(0.0, 2.4375, 144.0, 120.0), 107.0, false),
                    ceiling(2, rect(144.0, 2.4375, 240.0, 120.0), 100.0, false),
                    ceiling(3, rect(0.0, -120.0, 240.0, -2.4375), 96.0, soffit),
                ],
                over: Default::default(),
                focus: None,
            };
            let mut batch = Batch::default();
            let only = |t: &str| t == "drywall";
            lay_wall(
                &w,
                None,
                &wt,
                &asm,
                &Rules::default(),
                &ctx,
                1.0,
                &mut batch,
                &only,
                [EndJoin::default(); 2],
                [true, true],
                true,
                cladding::Run::default(),
                &[],
                look,
            );
            batch.pieces.into_iter().filter(|p| p.kind == "sheet").collect()
        };
        let prop = |p: &Piece, k: &str| p.extra.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
        let top = |p: &Piece| p.blocks.iter().map(|b| b.z1).fold(f64::NEG_INFINITY, f64::max);
        let along = |p: &Piece| p.blocks.iter().map(|b| (b.a.x + b.b.x) / 2.0).sum::<f64>() / p.blocks.len().max(1) as f64;
        let tops = |p: &[Piece], face: &str, s0: f64, s1: f64| {
            let mut v: Vec<f64> = p.iter().filter(|x| prop(x, "face") == face && (s0..s1).contains(&along(x))).map(&top).collect();
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            v
        };
        let p = lay(false, &look(true));
        // Side 1: the stacked membrane (108.5 - 1.75) over its first 12', past the plain ceiling
        // to the head after; side 2: the rated membrane hung at 8'-0".
        assert_eq!(tops(&p, "side 1", 0.0, 144.0), vec![106.75], "{p:#?}");
        assert_eq!(tops(&p, "side 1", 144.0, 240.0), vec![124.0]);
        assert_eq!(tops(&p, "side 2", 0.0, 240.0), vec![96.0]);
        // The lowered sheets keep the head they were designed to beside the top built, and why.
        let low = p.iter().find(|x| prop(x, "face") == "side 1" && along(x) < 144.0).unwrap();
        assert_eq!((prop(low, "design_top_in").as_str(), prop(low, "top_in").as_str()), ("124", "106.75"));
        assert!(prop(low, "top_by").contains("fastened to the framing"), "{low:#?}");
        let rated = p.iter().find(|x| prop(x, "face") == "side 2").unwrap();
        assert!(prop(rated, "top_by").contains("rated ceiling"), "{rated:#?}");
        assert!(p.iter().filter(|x| top(x) > 123.0).all(|x| prop(x, "top_by").is_empty()));
        // The board's area follows: side 2 is 20' x 8' less the door.
        let area = |face: &str| p.iter().filter(|x| prop(x, "face") == face).map(|x| x.area_sf).sum::<f64>();
        assert!((area("side 2") - (240.0 * 96.0 - 36.0 * 84.0) / 144.0).abs() < 0.01, "{}", area("side 2"));
        // A soffit over side 2 does not stop its board; nor does anything with the rule off.
        assert_eq!(tops(&lay(true, &look(true)), "side 2", 0.0, 240.0), vec![124.0]);
        let off = lay(false, &look(false));
        assert_eq!(tops(&off, "side 1", 0.0, 240.0), vec![124.0]);
        assert_eq!(tops(&off, "side 2", 0.0, 240.0), vec![124.0]);
    }

    #[test]
    fn an_exterior_wall_drawn_the_other_way_round_is_laid_out_turned() {
        let room = |y0: f64, y1: f64| RoomEl {
            level: "L1".into(),
            name: "OFFICE".into(),
            number: "R1".into(),
            finish: String::new(),
            outline: vec![Vec2::new(0.0, y0), Vec2::new(240.0, y0), Vec2::new(240.0, y1), Vec2::new(0.0, y1)],
            z: 0.0,
            handle: Handle(0x50),
            guest: false,
            bare_walls: false,
        };
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: None,
        };
        let plaster_y = |rooms: Vec<RoomEl>, external: bool| -> (f64, bool) {
            let asm = Assembly { external, ..stucco_wall() };
            let ctx = Ctx {
                upf: 12.0,
                rooms,
                devices: Vec::new(),
                in_wall: InWallIndex::default(),
                units: InWallIndex::default(),
                ceilings: Vec::new(),
                over: Default::default(),
                focus: None,
            };
            let mut batch = Batch::default();
            let all = |_: &str| true;
            let turned = Facing::Turned
                == lay_wall(
                    &wall(20.0, Vec::new()),
                    None,
                    &wt,
                    &asm,
                    &Rules::default(),
                    &ctx,
                    1.0,
                    &mut batch,
                    &all,
                    [EndJoin::default(); 2],
                    [true, true],
                    true,
                    cladding::Run::default(),
                    &[],
                    &Look::default(),
                );
            let p = batch.pieces.iter().find(|x| x.kind == "plaster").map(|x| x.blocks[0].a.y).unwrap_or(f64::NAN);
            (p, turned)
        };
        // The room on side 2 (below the line): the stucco on side 1, outside.
        let (y, turned) = plaster_y(vec![room(-120.0, -6.0)], true);
        assert!(y > 0.0 && !turned, "{y}");
        // The room on side 1: the wall was drawn the other way round; the stucco goes outside.
        let (y, turned) = plaster_y(vec![room(6.0, 120.0)], true);
        assert!(y < 0.0 && turned, "{y}");
        // Rooms on both faces: laid as drawn.
        let (y, turned) = plaster_y(vec![room(6.0, 120.0), room(-120.0, -6.0)], true);
        assert!(y > 0.0 && !turned, "{y}");
        // Not an exterior wall type: laid as the legend gives it.
        let (y, turned) = plaster_y(vec![room(6.0, 120.0)], false);
        assert!(y > 0.0 && !turned, "{y}");
    }

    #[test]
    fn a_join_tells_a_corner_from_a_straight_run() {
        let w = |a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
            let u = (b - a) * (1.0 / a.dist(b));
            Wall { o: a, u, n: u.perp(), s0: 0.0, s1: a.dist(b), ..wall(1.0, Vec::new()) }
        };
        let walls = [w([0.0, 0.0], [240.0, 0.0]), w([240.0, 0.0], [480.0, 0.0]), w([480.0, 0.0], [480.0, 240.0])];
        let j = joins(&walls);
        assert!(j[0][1].corner && !j[0][1].bent, "a straight run on: no corner aid");
        assert!(j[1][1].corner && j[1][1].bent && j[2][0].bent, "a turn: a corner");
        // A stucco wall gets a corner aid at its bent end only.
        let mut batch = Batch::default();
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: None,
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let all = |_: &str| true;
        lay_wall(
            &walls[1],
            None,
            &wt,
            &stucco_wall(),
            &Rules::default(),
            &ctx,
            1.0,
            &mut batch,
            &all,
            j[1],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        assert_eq!(count(&batch.pieces, "corner_aid"), 1);
        assert_eq!(count(&batch.pieces, "casing_bead"), 0, "no free end");
    }

    #[test]
    fn a_facade_of_several_walls_takes_its_control_joints_along_the_run() {
        let w = |a: [f64; 2], b: [f64; 2]| {
            let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
            let u = (b - a) * (1.0 / a.dist(b));
            Wall { o: a, u, n: u.perp(), s0: 0.0, s1: a.dist(b), ..wall(1.0, Vec::new()) }
        };
        // Three 8' walls on one line (the middle one drawn the other way) and a return.
        let walls = [w([0.0, 0.0], [96.0, 0.0]), w([192.0, 0.0], [96.0, 0.0]), w([192.0, 0.0], [288.0, 0.0]), w([288.0, 0.0], [288.0, 240.0])];
        let runs = cladding::runs(&walls, &[true, true, true, true]);
        assert!(runs[..3].iter().all(|r| (r.len - 288.0).abs() < 1e-6), "{runs:?}");
        assert!(runs[1].reversed && !runs[0].reversed && runs[3] == cladding::Run::default(), "{runs:?}");
        // The 24' run in panels no wider than 14.4' (144 sf at 10'): two 12' panels, one joint
        // in the middle wall, 4' from its end.
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.875,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: None,
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::default(),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let all = |_: &str| true;
        let mut joints = Vec::new();
        let mut panels = Vec::new();
        for (i, wl) in walls.iter().take(3).enumerate() {
            let mut batch = Batch::default();
            lay_wall(
                wl,
                None,
                &wt,
                &stucco_wall(),
                &Rules::default(),
                &ctx,
                1.0,
                &mut batch,
                &all,
                [EndJoin::default(); 2],
                [true, true],
                true,
                runs[i],
                &[],
                &Look::default(),
            );
            joints.push(batch.pieces.iter().filter(|x| x.kind == "control_joint").map(|x| x.blocks[0].a.x).collect::<Vec<f64>>());
            panels.push(count(&batch.pieces, "plaster"));
        }
        assert_eq!(panels, vec![1, 2, 1]);
        assert!(joints[0].is_empty() && joints[2].is_empty() && joints[1].len() == 1, "{joints:?}");
        assert!((joints[1][0] - 144.0).abs() < 1.0, "{joints:?}");
        // Laid alone, each 8' wall is one panel with no joint.
        let mut batch = Batch::default();
        lay_wall(
            &walls[1],
            None,
            &wt,
            &stucco_wall(),
            &Rules::default(),
            &ctx,
            1.0,
            &mut batch,
            &all,
            [EndJoin::default(); 2],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        assert_eq!(count(&batch.pieces, "control_joint"), 0);
    }

    #[test]
    fn layer_counts_are_read() {
        assert_eq!(cladding::layers_named("two layers grade D paper"), Some(2.0));
        assert_eq!(cladding::layers_named("(2) layers of building paper"), Some(2.0));
        assert_eq!(cladding::layers_named("2-ply WRB"), Some(2.0));
        assert_eq!(cladding::layers_named("housewrap"), None);
    }

    #[test]
    fn holes_cut_rectangles() {
        let h = Hole { s0: 2.0, s1: 4.0, z0: 0.0, z1: 7.0 };
        let r = minus_holes(0.0, 8.0, 0.0, 10.0, &[h]);
        let area: f64 = r.iter().map(|(a, b, c, e)| (b - a) * (e - c)).sum();
        assert!((area - (80.0 - 14.0)).abs() < 1e-9);
    }

    /// A door or window standing in the wall of [`wall`] (along x): its frame along it from `s0`
    /// to `s1`, across it from `n0` to `n1`, from `z0` to `z1` (inches).
    fn unit(what: &str, s: (f64, f64), n: (f64, f64), z: (f64, f64)) -> (String, InWall) {
        let (level, mut it) = thing(what, s, n, z);
        it.line = Some(UnitLine { p: Vec2::new((s.0 + s.1) / 2.0, (n.0 + n.1) / 2.0), u: Vec2::new(1.0, 0.0), half: (n.1 - n.0) / 2.0 });
        (level, it)
    }

    /// Only the framing of `w`, with things set in it and the doors and windows standing in it.
    fn frame_with(w: &Wall, asm: Assembly, things: Vec<(String, InWall)>, units: Vec<(String, InWall)>) -> Vec<Piece> {
        frame_in(w, asm, things, units, &Rules::default(), Vec::new())
    }

    /// [`frame_with`] by the rules `r`, with rooms about the wall.
    fn frame_in(w: &Wall, asm: Assembly, things: Vec<(String, InWall)>, units: Vec<(String, InWall)>, r: &Rules, rooms: Vec<RoomEl>) -> Vec<Piece> {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: w.t,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms,
            devices: Vec::new(),
            in_wall: InWallIndex::new(things, 12.0),
            units: InWallIndex::new(units, 12.0),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let only = |t: &str| t == "framing";
        lay_wall(
            w,
            None,
            &wt,
            &asm,
            r,
            &ctx,
            1.0,
            &mut batch,
            &only,
            [EndJoin::default(); 2],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        batch.pieces
    }

    fn wood_2x6() -> Assembly {
        Assembly {
            tag: "W6".into(),
            source: "sample legend, mark W6".into(),
            layers: vec![
                layer("1/2\" gypsum board", 0.5, LayerSide::Side1, "board", false, None),
                layer("2x6 wood studs @ 16\" o.c.", 5.5, LayerSide::Core, "framing", false, None),
                layer("1/2\" gypsum board", 0.5, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        }
    }

    /// Two studs at one place: the same spot along the wall (within a stud's width) and heights
    /// that overlap.
    fn doubled(p: &[Piece]) -> Vec<(f64, f64, f64)> {
        let st = studs(p);
        let mut out = Vec::new();
        for (i, a) in st.iter().enumerate() {
            for b in st.iter().skip(i + 1) {
                let (ca, cb) = ((a.0 + a.1) / 2.0, (b.0 + b.1) / 2.0);
                if (ca - cb).abs() < 1.0 && a.2 < b.3 - 1e-6 && b.2 < a.3 - 1e-6 {
                    out.push((ca, a.2.max(b.2), a.3.min(b.3)));
                }
            }
        }
        out
    }

    /// The bays wider than `max` between the studs standing at `z` (along the wall), but for
    /// those across a rough opening (`ros`: along the wall).
    fn wide_bays(p: &[Piece], w: &Wall, z: f64, ros: &[(f64, f64)], max: f64) -> Vec<(f64, f64)> {
        let mut xs: Vec<f64> = studs(p).into_iter().filter(|s| s.2 <= z && s.3 >= z).map(|s| (s.0 + s.1) / 2.0).collect();
        xs.push(w.s0);
        xs.push(w.s1);
        xs.sort_by(f64::total_cmp);
        xs.windows(2)
            .filter_map(|x| match x {
                [a, b] if b - a > max && !ros.iter().any(|(r0, r1)| *a < r1 - 1e-6 && *b > r0 + 1e-6) => Some((*a, *b)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn rough_openings_are_the_doors_standing_in_the_wall_not_the_gap() {
        // Q6727: an 18' 2x6 @ 16" wall; the plan's gap was drawn from 10' to the wall's end, wider
        // than its two 36" doors (frames 128"-164" and 179"-215", 15" apart, the second 1" from
        // the end).
        let gap = Hole { s0: 120.0, s1: 216.0, z0: 0.0, z1: 84.0 };
        let w = Wall { t: 6.5, ..wall(18.0, vec![gap]) };
        let doors = vec![unit("door", (128.0, 164.0), (-4.0, 4.0), (0.0, 84.0)), unit("door", (179.0, 215.0), (-4.0, 4.0), (0.0, 84.0))];
        let p = frame_with(&w, wood_2x6(), Vec::new(), doors);
        let headers: Vec<(f64, f64, &Piece)> =
            p.iter().filter(|x| x.kind == "header").filter_map(|x| x.blocks.first().map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x), x))).collect();
        assert_eq!(headers.len(), 2, "{:?}", headers.iter().map(|h| (h.0, h.1)).collect::<Vec<_>>());
        // Each over its door: the door, 1 1/8" each side (its hollow metal frame, Q6741), and a
        // jack each side (1 1/2"); the one at the wall's end stops there.
        let (a, b, h) = headers[0];
        assert!((a - 125.375).abs() < 1e-6 && (b - 166.625).abs() < 1e-6, "{a} {b}");
        assert!((h.length_ft * 12.0 - 41.25).abs() < 1e-6);
        assert_eq!(prop(h, "frames"), Some("door"));
        assert_eq!(prop(h, "rough_opening_in"), Some("38.25"));
        let (a, b, _) = headers[1];
        assert!((a - 176.375).abs() < 1e-6 && (b - 216.0).abs() < 1e-6, "{a} {b}");
        // Jacks at the rough openings' sides, kings beyond them; none off the wall's end.
        let at = |r: &str| -> Vec<f64> {
            let mut v: Vec<f64> = studs(&p).into_iter().filter(|s| prop(s.4, "role") == Some(r)).map(|s| (s.0 + s.1) / 2.0).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        assert_eq!(at("jack"), vec![126.125, 165.875, 177.125]);
        assert_eq!(at("king"), vec![124.625, 167.375, 175.625]);
        // The gap beside the doors is framed as wall: the 16" layout runs on outside the rough
        // openings, one stud a place.
        assert!(doubled(&p).is_empty(), "{:?}", doubled(&p));
        let bays = wide_bays(&p, &w, 40.0, &[(126.875, 165.125), (177.875, 216.0)], 16.6);
        assert!(bays.is_empty(), "{bays:?}");
        // The bottom plate stops only at the rough openings.
        let bottom: f64 = p.iter().filter(|x| x.kind == "plate" && prop(x, "role") == Some("bottom")).map(|x| x.length_ft * 12.0).sum();
        assert!((bottom - (216.0 - 38.25 - 38.125)).abs() < 1e-6, "{bottom}");
    }

    #[test]
    fn a_door_moved_along_its_wall_is_framed_where_it_stands() {
        // A 3' door built at 60"-96" then moved 30" along the wall: its rough opening follows it
        // and the old opening is framed shut (it holds no door).
        let w = Wall { t: 6.5, ..wall(16.0, vec![Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 }]) };
        let p = frame_with(&w, wood_2x6(), Vec::new(), vec![unit("door", (90.0, 126.0), (-4.0, 4.0), (0.0, 84.0))]);
        let headers: Vec<(f64, f64)> =
            p.iter().filter(|x| x.kind == "header").filter_map(|x| x.blocks.first()).map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x))).collect();
        assert_eq!(headers, vec![(87.375, 128.625)]);
        assert!(wide_bays(&p, &w, 40.0, &[(88.875, 127.125)], 16.6).is_empty());
        // A wall opening with no door or window in it (a cased opening) is framed as built.
        let w = Wall { t: 6.5, ..wall(16.0, vec![Hole { s0: 60.0, s1: 96.0, z0: 0.0, z1: 84.0 }]) };
        let p = frame_with(&w, wood_2x6(), Vec::new(), Vec::new());
        let h: Vec<&Piece> = p.iter().filter(|x| x.kind == "header").collect();
        assert_eq!(h.len(), 1);
        assert_eq!(prop(h[0], "frames"), Some("cased opening"));
        assert!((h[0].length_ft * 12.0 - 39.0).abs() < 1e-6);
    }

    #[test]
    fn a_door_of_the_wall_behind_or_across_is_not_this_walls() {
        // A 2x6 wall along x; a door in the wall behind it, back to back (its frame's casing
        // reaches into this wall's face), and a door of a crossing wall at its end.
        let w = Wall { t: 6.5, ..wall(12.0, Vec::new()) };
        let behind = unit("door", (40.0, 76.0), (-11.0, -3.0), (0.0, 84.0));
        let mut across = unit("door", (140.0, 147.0), (-30.0, 6.0), (0.0, 84.0));
        across.1.line = Some(UnitLine { p: Vec2::new(143.5, -12.0), u: Vec2::new(0.0, 1.0), half: 3.5 });
        let p = frame_with(&w, wood_2x6(), Vec::new(), vec![behind.clone(), across]);
        assert_eq!(count(&p, "header"), 0);
        assert_eq!(role(&p, "stud", "king"), 0);
        // Built with an opening where that door stands (a second reading of its wall, built
        // against it): the opening is the door's, framed to its size.
        let w = Wall { t: 6.5, ..wall(12.0, vec![Hole { s0: 30.0, s1: 90.0, z0: 0.0, z1: 84.0 }]) };
        let p = frame_with(&w, wood_2x6(), Vec::new(), vec![behind]);
        let headers: Vec<(f64, f64)> =
            p.iter().filter(|x| x.kind == "header").filter_map(|x| x.blocks.first()).map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x))).collect();
        assert_eq!(headers, vec![(37.375, 78.625)]);
    }

    #[test]
    fn a_window_over_a_through_wall_unit_gets_each_cripple_once() {
        // Q6727: a 12' 2x6 wall with a 72" window (sill 3', head 7') and a 42" through-wall unit's
        // sleeve under it (14" to 30" AFF): the cripples under the window and round the sleeve
        // are laid once each.
        let w = Wall { t: 6.5, ..wall(12.0, vec![Hole { s0: 36.0, s1: 108.0, z0: 36.0, z1: 84.0 }]) };
        let sleeve = thing("ptac", (51.0, 93.0), (-3.25, 3.25), (14.0, 30.0));
        let p = frame_with(&w, wood_2x6(), vec![sleeve.clone()], vec![unit("window", (36.0, 108.0), (-4.0, 4.0), (36.0, 84.0))]);
        assert!(doubled(&p).is_empty(), "{:?}", doubled(&p));
        let h: Vec<&Piece> = p.iter().filter(|x| x.kind == "header").collect();
        assert_eq!(h.len(), 1);
        assert!((h[0].length_ft * 12.0 - 75.5).abs() < 1e-6, "{}", h[0].length_ft * 12.0);
        assert_eq!(prop(h[0], "frames"), Some("window"));
        // The sleeve framed: a stud each side of it, the window's sill over it.
        let sides: Vec<f64> =
            studs(&p).into_iter().filter(|s| prop(s.4, "frames") == Some("ptac") && s.2 < 14.0).map(|s| (s.0 + s.1) / 2.0).collect();
        assert!(sides.contains(&50.25) && sides.contains(&93.75), "{sides:?}");
        assert_eq!(p.iter().filter(|x| x.kind == "plate" && prop(x, "role") == Some("sill")).count(), 1);
        // The same with the window as the wall's opening only (no window element): still once.
        let p = frame_with(&w, wood_2x6(), vec![sleeve], Vec::new());
        assert!(doubled(&p).is_empty(), "{:?}", doubled(&p));
    }

    #[test]
    fn headers_and_jacks_follow_the_schedule_column_and_the_room_detail_and_a_door_frame_fits() {
        // Q6741: a 20' 2x6 wall with a 3'-0" x 7'-0" door (frame 60"-96", no frame named: the
        // usual hollow metal frame) and a 5' window (sill 3', head 7'); the structural sheet's
        // header schedule (2x4 and 2x6 stud wall columns) and its guest room opening detail
        // (a (3) 2x6 header, (2) jacks and (2) king studs a side, 5'-11" max).
        let w = Wall { t: 6.5, ..wall(20.0, Vec::new()) };
        let units = || vec![unit("door", (60.0, 96.0), (-4.0, 4.0), (0.0, 84.0)), unit("window", (150.0, 210.0), (-4.0, 4.0), (36.0, 84.0))];
        let room = |name: &str, y0: f64, y1: f64, guest: bool| RoomEl {
            level: "L1".into(),
            name: name.into(),
            number: String::new(),
            finish: String::new(),
            outline: vec![Vec2::new(-10.0, y0), Vec2::new(250.0, y0), Vec2::new(250.0, y1), Vec2::new(-10.0, y1)],
            z: 0.0,
            handle: Handle(0x51),
            guest,
            bare_walls: false,
        };
        let headers = |p: &[Piece]| -> Vec<(String, f64, f64, f64, f64, Option<String>)> {
            let mut v: Vec<_> = p
                .iter()
                .filter(|x| x.kind == "header")
                .filter_map(|x| {
                    x.blocks
                        .first()
                        .map(|b| (x.item.clone(), b.a.x.min(b.b.x), b.a.x.max(b.b.x), b.z0, b.z1, prop(x, "header_from").map(str::to_string)))
                })
                .collect();
            v.sort_by(|a, b| a.1.total_cmp(&b.1));
            v
        };
        let at = |p: &[Piece], role: &str| -> Vec<(f64, f64)> {
            let mut v: Vec<(f64, f64)> = studs(p).into_iter().filter(|s| prop(s.4, "role") == Some(role)).map(|s| ((s.0 + s.1) / 2.0, s.3)).collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        // The documents given, an office each side: the schedule's 2x6 column, three plies.
        let r = Rules { headers: headers::tests::sample_docs(), ..Rules::default() };
        let offices = vec![room("OFFICE", 3.25, 120.0, false), room("CORRIDOR", -120.0, -3.25, false)];
        let p = frame_in(&w, wood_2x6(), Vec::new(), units(), &r, offices);
        let h = headers(&p);
        assert_eq!(h.len(), 2, "{h:?}");
        // The door: rough opening 36" + 2 1/4" centred on it (57.875-98.125), its head the leaf's
        // 84" + the frame's 2" head; the 4'-0" row: 3-2x8 on two jacks a side.
        let (item, a, b, z0, z1, from) = &h[0];
        assert_eq!((item.as_str(), from.as_deref()), ("2x8 header, 3 plies", Some("schedule")));
        assert!((a - (58.875 - 3.0)).abs() < 1e-6 && (b - (97.125 + 3.0)).abs() < 1e-6, "{a} {b}");
        assert!((z0 - 86.0).abs() < 1e-6 && (z1 - 93.25).abs() < 1e-6, "{z0} {z1}");
        let door = p.iter().find(|x| x.kind == "header" && prop(x, "frames") == Some("door")).unwrap();
        assert_eq!(prop(door, "rough_opening_in"), Some("38.25"));
        assert_eq!(prop(door, "rough_opening_head_in"), Some("86"));
        assert_eq!(prop(door, "plies"), Some("3"));
        assert!(door.source.doc.as_deref().unwrap().contains("2x6 stud wall, span 4'-0\""), "{:?}", door.source);
        // The window (rough opening 60.5"): the 6'-0" row, 3-2x10.
        let (item, _, _, z0, _, _) = &h[1];
        assert_eq!(item, "2x10 header, 3 plies");
        assert!((z0 - 84.5).abs() < 1e-6);
        // Two jacks a side of each, cut to the header's bottom; a king beyond them.
        let jacks = at(&p, "jack");
        assert_eq!(jacks.iter().filter(|j| j.0 < 120.0).map(|j| j.0).collect::<Vec<_>>(), vec![56.625, 58.125, 97.875, 99.375]);
        assert!(jacks.iter().filter(|j| j.0 < 120.0).all(|j| (j.1 - 86.0).abs() < 1e-6), "{jacks:?}");
        assert_eq!(jacks.len(), 8);
        assert_eq!(at(&p, "king").len(), 4);
        // The cripples over the door stand on the header (86 + 7 1/4).
        assert!(studs(&p).iter().filter(|s| prop(s.4, "role") == Some("cripple") && s.0 > 60.0 && s.1 < 96.0).all(|s| (s.2 - 93.25).abs() < 1e-6));
        // A guest room on one side: the detail's (3) 2x6 over the window (up to 5'-11", its
        // callouts name a through-wall unit's opening), two jacks and two kings a side; the door
        // keeps the schedule's.
        let guest = vec![room("", 3.25, 120.0, true), room("CORRIDOR", -120.0, -3.25, false)];
        let p = frame_in(&w, wood_2x6(), Vec::new(), units(), &r, guest);
        let h = headers(&p);
        assert_eq!((h[0].0.as_str(), h[0].5.as_deref()), ("2x8 header, 3 plies", Some("schedule")), "{h:?}");
        assert_eq!((h[1].0.as_str(), h[1].5.as_deref()), ("2x6 header, 3 plies", Some("detail")), "{h:?}");
        assert!((h[1].4 - h[1].3 - 5.5).abs() < 1e-6);
        assert_eq!(at(&p, "king").len(), 6);
        let det = p.iter().find(|x| x.kind == "header" && prop(x, "frames") == Some("window")).unwrap();
        assert!(det.source.doc.as_deref().unwrap().contains("OPENING FRAMING @ GUEST ROOM DETAIL"));
        // No documents: the rules' table (two plies), the door still framed for its frame.
        let p = frame_in(&w, wood_2x6(), Vec::new(), units(), &Rules::default(), Vec::new());
        let h = headers(&p);
        assert_eq!((h[0].0.as_str(), h[0].5.as_deref()), ("2x8 header, 2 plies", Some("rules")));
        assert!((h[0].3 - 86.0).abs() < 1e-6, "every door frame fits under its header: {h:?}");
        assert_eq!(at(&p, "jack").len(), 4);
        // A door whose frame is named wood: the wood frame's allowance.
        let mut wd = units();
        if let Some(d) = wd.first_mut() {
            d.1.frame = Some("WD".into());
        }
        let p = frame_in(&w, wood_2x6(), Vec::new(), wd, &Rules::default(), Vec::new());
        let door = p.iter().find(|x| x.kind == "header" && prop(x, "frames") == Some("door")).unwrap();
        assert_eq!((prop(door, "rough_opening_in"), prop(door, "rough_opening_head_in")), (Some("38"), Some("85.5")));
    }

    #[test]
    fn a_types_layers_keep_their_own_sizes_whatever_the_walls_body() {
        // Q6764: ⅝" board, ½" resilient channel, a 2x6 (batts in its cavity), ⅝" board: 7¼".
        // A 2x6 is 5½" and ⅝" board is ⅝" in a body drawn thinner or thicker (they were scaled
        // to fill it: a 2x6 laid 4.65" deep in a 6⅛" body), the build-up centred on the wall.
        let asm = Assembly {
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("1/2\" resilient channel", 0.5, LayerSide::Side1, "furring", false, Some(24.0)),
                layer("2x6 wood studs", 5.5, LayerSide::Core, "framing", false, Some(16.0)),
                layer("sound batts", 5.5, LayerSide::Core, "insulation", true, None),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        };
        let placed = place_layers(&asm, 1.0);
        let depths: Vec<f64> = placed.iter().map(|p| p.depth).collect();
        assert_eq!(depths, vec![0.625, 0.5, 5.5, 5.5, 0.625]);
        let (first, last) = (&placed[0], &placed[4]);
        assert!((first.off + first.depth / 2.0 - 3.625).abs() < 1e-9 && (last.off - last.depth / 2.0 + 3.625).abs() < 1e-9);
        assert!((placed[2].off - placed[3].off).abs() < 1e-9, "the batts in the studs' place");
    }

    fn wood_2x4() -> Assembly {
        Assembly {
            tag: "P9".into(),
            source: "sample legend, mark P9".into(),
            layers: vec![
                layer("5/8\" gypsum board", 0.625, LayerSide::Side1, "board", false, None),
                layer("2x4 wood studs @ 16\" o.c.", 3.5, LayerSide::Core, "framing", false, None),
                layer("sound batt insulation", 3.5, LayerSide::Core, "insulation", true, None),
                layer("5/8\" gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            notes: vec!["door head detail: 2x wood header".into()],
            ..Assembly::default()
        }
    }

    /// Every wall of `walls` laid out as the build lays them (one wall type, P9), with the doors
    /// and windows standing in them.
    fn lay_all(walls: &[Wall], asm: Assembly, units: Vec<(String, InWall)>) -> Batch {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: 4.75,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm),
        };
        let sp = BuildingSpec { wall_types: vec![wt], ..Default::default() };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::new(units, 12.0),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let only = |t: &str| t == "framing" || t == "insulation";
        let overs = heads::Overs::new(&Drawing::default(), &sp, Vec::new(), &BTreeSet::new(), ctx.upf);
        lay_walls(walls, &sp, &Rules::default(), &ctx, &mut batch, &only, &[], &overs, &Look::default());
        batch
    }

    /// The framing pieces of `kind` (and role) as their extents along x: (from, to, bottom, top).
    fn along(p: &[Piece], kind: &str, role: Option<&str>) -> Vec<(f64, f64, f64, f64)> {
        let mut v: Vec<(f64, f64, f64, f64)> = p
            .iter()
            .filter(|x| x.kind == kind && role.is_none_or(|r| prop(x, "role") == Some(r)))
            .filter_map(|x| x.blocks.first().map(|b| (b.a.x.min(b.b.x), b.a.x.max(b.b.x), b.z0, b.z1)))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.total_cmp(&b.2)));
        v
    }

    /// The middles of `v` along x.
    fn mids(v: Vec<(f64, f64, f64, f64)>) -> Vec<f64> {
        v.iter().map(|x| (x.0 + x.1) / 2.0).collect()
    }

    #[test]
    fn a_door_between_two_pieces_of_a_wall_is_framed_through() {
        // Q6753: a 2x4 partition drawn stopping at a 34" door's jambs: two pieces in line, 0-120"
        // and 157"-300" (the second drawn the other way), the door's leaf from 121.5" to 155.5"
        // in the 37" gap between them. Its frame isn't named: the assumed hollow metal frame
        // (Q6741) sizes the rough opening: the stud face 1 1/8" past each leaf edge (120.375" to
        // 156.625", 36 1/4"), the header 2" over the leaf (86").
        let a = Wall { t: 4.75, ..wall(10.0, Vec::new()) };
        let b = Wall {
            handle: Handle(0x43),
            o: Vec2::new(300.0, 0.0),
            u: Vec2::new(-1.0, 0.0),
            n: Vec2::new(0.0, -1.0),
            s0: 0.0,
            s1: 143.0,
            ..a.clone()
        };
        let door = unit("door", (121.5, 155.5), (-2.875, 2.875), (0.0, 84.0));
        // Each piece framed alone: nothing over the door (the finding).
        let alone: Vec<Piece> = [&a, &b].iter().flat_map(|w| frame_with(w, wood_2x4(), Vec::new(), vec![door.clone()])).collect();
        assert_eq!(count(&alone, "header"), 0);
        let batch = lay_all(&[a.clone(), b.clone()], wood_2x4(), vec![door.clone()]);
        let p = &batch.pieces;
        let (ro0, ro1) = (121.5 - 1.125, 155.5 + 1.125);
        // One header over the door's rough opening, bearing on a jack each side (1 1/2"), a 2x8
        // (7 1/4") for a 3' opening.
        let headers = along(p, "header", None);
        assert_eq!(headers.len(), 1, "{headers:?}");
        let (h0, h1, hz, ht) = headers[0];
        assert!((h0 - (ro0 - 1.5)).abs() < 1e-6 && (h1 - (ro1 + 1.5)).abs() < 1e-6, "{headers:?}");
        assert!((hz - 86.0).abs() < 1e-6 && (ht - (86.0 + 7.25)).abs() < 1e-6, "{headers:?}");
        let hp = p.iter().find(|x| x.kind == "header").unwrap();
        assert_eq!(prop(hp, "frames"), Some("door"));
        assert_eq!(prop(hp, "rough_opening_in"), Some("36.25"));
        assert!(prop(hp, "framed_through").is_some(), "the header says why it is in the gap");
        assert!(prop(hp, "rough_opening_clipped").is_none(), "nothing stops it: the frame's opening");
        // A jack and a king each side, at the rough opening's edges.
        assert_eq!(mids(along(p, "stud", Some("jack"))), vec![ro0 - 0.75, ro1 + 0.75]);
        assert_eq!(mids(along(p, "stud", Some("king"))), vec![ro0 - 2.25, ro1 + 2.25]);
        // Cripples over the header on the 16" layout run on from the first piece's start (marks
        // at 3/4" + 16" n: 128.75", 144.75" in the opening), up to the double top plate.
        let cripples: Vec<(f64, f64, f64, f64)> = along(p, "stud", Some("cripple")).into_iter().filter(|c| c.0 > ro0 && c.1 < ro1).collect();
        assert_eq!(mids(cripples.clone()), vec![128.75, 144.75], "{cripples:?}");
        assert!(cripples.iter().all(|c| (c.2 - (86.0 + 7.25)).abs() < 1e-6 && (c.3 - 117.0).abs() < 1e-6), "{cripples:?}");
        // The double top plate runs continuous across the gap; the bottom plate stops at the
        // rough opening.
        let top = along(p, "plate", Some("top"));
        for z in [117.0, 118.5] {
            let mut at = 0.0;
            for (x0, x1, _, _) in top.iter().filter(|t| (t.2 - z).abs() < 1e-6) {
                assert!(*x0 <= at + 1e-6, "a hole in the top plate at {at}: {top:?}");
                at = at.max(*x1);
            }
            assert!((at - 300.0).abs() < 1e-6, "{top:?}");
        }
        let bottom: f64 = along(p, "plate", Some("bottom")).iter().map(|x| x.1 - x.0).sum();
        assert!((bottom - (300.0 - (ro1 - ro0))).abs() < 1e-6, "{bottom}");
        // One stud a place, no bay over 16" outside the rough opening.
        assert!(doubled(p).is_empty(), "{:?}", doubled(p));
        let whole = Wall { s1: 300.0, ..a.clone() };
        assert!(wide_bays(p, &whole, 40.0, &[(ro0, ro1)], 16.6).is_empty(), "{:?}", wide_bays(p, &whole, 40.0, &[(ro0, ro1)], 16.6));
        // Each piece belongs to the wall piece it stands in; the header and the jacks in the gap
        // to the nearer one.
        for x in p.iter().filter(|x| x.trade == "framing") {
            let Some(bl) = x.blocks.first() else { continue };
            let c = (bl.a.x + bl.b.x) / 2.0;
            let want = if c <= 138.5 { Handle(0x42) } else { Handle(0x43) };
            assert_eq!(x.host, Some(want), "{} {} at {c}", x.kind, prop(x, "role").unwrap_or(""));
        }
        // Each piece's batts fill its own bays (from its own studs), none in the gap.
        let batts = along(p, "batt", None);
        assert!(!batts.is_empty() && batts.iter().all(|x| x.1 <= 120.0 + 1e-6 || x.0 >= 157.0 - 1e-6), "{batts:?}");
        assert!(batch.notes.iter().any(|n| n.starts_with("1 doors and windows standing between two pieces of a wall")), "{:?}", batch.notes);
    }

    #[test]
    fn a_window_between_two_pieces_is_framed_and_a_wider_gap_or_other_type_is_not_joined() {
        // A 48" window (sill 36", head 84") filling the gap between two pieces: header, sill and
        // cripples under it.
        let a = Wall { t: 4.75, ..wall(10.0, Vec::new()) };
        let b = Wall { handle: Handle(0x43), s0: 168.0, s1: 288.0, ..a.clone() };
        let window = unit("window", (120.0, 168.0), (-2.875, 2.875), (36.0, 84.0));
        let p = lay_all(&[a.clone(), b.clone()], wood_2x4(), vec![window.clone()]).pieces;
        assert_eq!(along(&p, "header", None).len(), 1);
        assert_eq!(along(&p, "plate", Some("sill")).len(), 1);
        let under: Vec<(f64, f64, f64, f64)> =
            along(&p, "stud", Some("cripple")).into_iter().filter(|c| c.3 < 36.0 && c.0 > 120.0 && c.1 < 168.0).collect();
        assert!(!under.is_empty(), "cripples under the window: {p:?}");
        // The bottom plate runs under a window.
        let bottom: f64 = along(&p, "plate", Some("bottom")).iter().map(|x| x.1 - x.0).sum();
        assert!((bottom - 288.0).abs() < 1e-6, "{bottom}");
        // A gap much wider than the door in it (a passage beside it): not one wall.
        let door = unit("door", (121.5, 155.5), (-2.875, 2.875), (0.0, 84.0));
        let far = Wall { s0: 190.0, s1: 300.0, ..b.clone() };
        assert_eq!(count(&lay_all(&[a.clone(), far], wood_2x4(), vec![door.clone()]).pieces, "header"), 0);
        // Pieces of two types are not one wall: the first runs on across the door to the other's
        // end (each frames its own); with no door or window in the gap neither does.
        let other = Wall { wall_type: "P8".into(), s0: 157.0, s1: 300.0, ..b.clone() };
        let r = Rules::default();
        let idx = InWallIndex::new(vec![door.clone()], 12.0);
        let j = joined_walls(&[a.clone(), other.clone()], &idx, &r, 1.0, &|_: &Wall| true);
        assert_eq!(j.len(), 1, "the door is framed once: {j:?}");
        assert_eq!((j[0].members.clone(), j[0].gaps.clone(), j[0].stops), (vec![0], vec![(120.0, 157.0)], [false, true]));
        // Where the first has no framing of its own (a type with no layers), the other runs on.
        let j = joined_walls(&[a.clone(), other.clone()], &idx, &r, 1.0, &|w: &Wall| w.wall_type == "P8");
        assert_eq!((j.len(), j[0].members.clone(), j[0].stops), (1, vec![1], [true, false]), "{j:?}");
        let near = Wall { s0: 157.0, s1: 300.0, ..b.clone() };
        assert!(joined_walls(&[a.clone(), near.clone()], &InWallIndex::default(), &r, 1.0, &|_: &Wall| true).is_empty());
        // A door standing in another wall's body along the line (a second reading of the wall,
        // built apart, the door its opening): that wall frames it, the pieces are not joined.
        let reading = Wall {
            handle: Handle(0x47),
            wall_type: "P5".into(),
            s0: 60.0,
            s1: 220.0,
            holes: vec![Hole { s0: 121.5, s1: 155.5, z0: 0.0, z1: 84.0 }],
            ..a.clone()
        };
        assert!(joined_walls(&[a.clone(), near.clone(), reading.clone()], &idx, &r, 1.0, &|_: &Wall| true).is_empty());
        let corner = Wall {
            handle: Handle(0x45),
            o: Vec2::new(160.375, 0.0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(-1.0, 0.0),
            s0: -60.0,
            s1: 60.0,
            ..a.clone()
        };
        assert!(joined_walls(&[a.clone(), corner, reading], &idx, &r, 1.0, &|_: &Wall| true).is_empty());
        // A chain: three pieces with a door in each gap are one wall.
        let c = Wall { handle: Handle(0x44), s0: 337.0, s1: 400.0, ..b.clone() };
        let door2 = unit("door", (301.5, 335.5), (-2.875, 2.875), (0.0, 84.0));
        let j = joined_walls(&[a, near, c], &InWallIndex::new(vec![door, door2], 12.0), &r, 1.0, &|_: &Wall| true);
        assert_eq!(j.len(), 1);
        assert_eq!(j[0].members, vec![0, 1, 2]);
        assert_eq!(j[0].gaps, vec![(120.0, 157.0), (300.0, 337.0)]);
        assert_eq!(j[0].stops, [false, false]);
        assert!((j[0].wall.s0 - 0.0).abs() < 1e-9 && (j[0].wall.s1 - 400.0).abs() < 1e-9);
    }

    #[test]
    fn a_door_between_a_wall_end_and_a_corner_is_framed_across() {
        // Q6753: a 2x4 partition 0-120" along x stops at a 34" door's jamb (leaf 121.5"-155.5");
        // past the door a crossing wall (along y, its face at 158") stops the partition's line.
        // The door's hollow metal frame (Q6741) wants a rough opening to 156.625", leaving 1 3/8"
        // to the face: less than the jack. The rule: the partition runs on to the face, and the
        // opening stops a jack's width short of it (156.5"), the jack against the face, the
        // crossing wall's studs standing for the king there (1/8" off the frame's opening, kept
        // beside it on the header with why).
        let a = Wall { t: 4.75, ..wall(10.0, Vec::new()) };
        let cross = |x: f64, y0: f64, y1: f64| Wall {
            handle: Handle(0x45),
            wall_type: "P7".into(),
            o: Vec2::new(x, 0.0),
            u: Vec2::new(0.0, 1.0),
            n: Vec2::new(-1.0, 0.0),
            s0: y0,
            s1: y1,
            ..a.clone()
        };
        let c = cross(158.0 + 2.375, -60.0, 60.0);
        let door = unit("door", (121.5, 155.5), (-2.875, 2.875), (0.0, 84.0));
        let batch = lay_all(&[a.clone(), c.clone()], wood_2x4(), vec![door.clone()]);
        let p: Vec<Piece> = batch.pieces.into_iter().filter(|x| x.host == Some(Handle(0x42))).collect();
        let headers = along(&p, "header", None);
        assert_eq!(headers.len(), 1, "{headers:?}");
        // From a jack's width before the frame's opening (120.375") to the crossing wall's face.
        assert!((headers[0].0 - (120.375 - 1.5)).abs() < 1e-6 && (headers[0].1 - 158.0).abs() < 1e-6, "{headers:?}");
        assert!((headers[0].2 - 86.0).abs() < 1e-6, "{headers:?}");
        let hp = p.iter().find(|x| x.kind == "header").unwrap();
        assert_eq!((prop(hp, "rough_opening_in"), prop(hp, "rough_opening_frame_in")), (Some("36.13"), Some("36.25")));
        assert!(prop(hp, "rough_opening_clipped").is_some_and(|t| t.starts_with("0.125\" narrower")), "{:?}", prop(hp, "rough_opening_clipped"));
        assert!(prop(hp, "framed_through").is_some());
        // The double top plate runs on to the crossing wall's face; the jacks stand each side (the
        // far one against the face), the corner's own studs stand for the king there.
        let top: f64 = along(&p, "plate", Some("top")).iter().map(|x| x.1 - x.0).sum();
        assert!((top - 2.0 * 158.0).abs() < 1e-6, "{top}");
        assert_eq!(mids(along(&p, "stud", Some("jack"))), vec![120.375 - 0.75, 158.0 - 0.75]);
        assert_eq!(mids(along(&p, "stud", Some("king"))), vec![120.375 - 2.25]);
        assert!(along(&p, "stud", None).iter().all(|s| s.1 <= 158.0 + 1e-6), "nothing framed into the crossing wall");
        // The corner wall ends just short of the partition's line (its end 3/4" off the face): it
        // still stops it.
        let short = cross(158.0 + 2.375, -80.0, -3.125);
        let p = lay_all(&[a.clone(), short], wood_2x4(), vec![door.clone()]).pieces;
        assert_eq!(count(&p, "header"), 1);
        // The door set 4" off the corner (its usual return), its leaf drawn open and read as a
        // stub of wall at its far jamb: the partition runs on to the corner, not to the leaf; the
        // frame's opening fits before the face (no clip).
        let mut open = door.clone();
        for (x, y) in [(153.75, -2.875), (155.5, -2.875), (153.75, -36.0), (155.5, -36.0)] {
            for z in [0.0, 84.0] {
                open.1.pts.push(Vec3::new(x, y, z));
            }
        }
        open.1.lo.y = -36.0;
        // (the stub read from the leaf runs on past it, so its middle is outside the door)
        let leaf = Wall { handle: Handle(0x46), wall_type: String::new(), t: 1.75, ..cross(154.625, -90.0, -2.875) };
        let corner = cross(159.5 + 2.375, -60.0, 60.0);
        let p: Vec<Piece> =
            lay_all(&[a.clone(), leaf, corner], wood_2x4(), vec![open]).pieces.into_iter().filter(|x| x.host == Some(Handle(0x42))).collect();
        let top: f64 = along(&p, "plate", Some("top")).iter().map(|x| x.1 - x.0).sum();
        assert!((top - 2.0 * 159.5).abs() < 1e-6, "{top}");
        assert_eq!(count(&p, "header"), 1);
        let hp = p.iter().find(|x| x.kind == "header").unwrap();
        assert_eq!((prop(hp, "rough_opening_in"), prop(hp, "rough_opening_clipped")), (Some("36.25"), None));
        assert_eq!(mids(along(&p, "stud", Some("jack"))), vec![120.375 - 0.75, 156.625 + 0.75]);
        // A crossing wall well past the door (an open passage beside it), or none: no run-on.
        let far = cross(175.0, -60.0, 60.0);
        assert_eq!(count(&lay_all(&[a.clone(), far], wood_2x4(), vec![door.clone()]).pieces, "header"), 0);
        assert_eq!(count(&lay_all(std::slice::from_ref(&a), wood_2x4(), vec![door.clone()]).pieces, "header"), 0);
        // A wall in the way inside the door's span: no run-on.
        let inside = cross(140.0, -60.0, 60.0);
        assert_eq!(count(&lay_all(&[a, inside], wood_2x4(), vec![door]).pieces, "header"), 0);
    }

    /// An exterior wall type: sheathing and exterior gypsum on side 1, 2x6 studs with batts in the
    /// cavity, resilient channel and gypsum board on side 2.
    fn exterior_2x6() -> Assembly {
        Assembly {
            tag: "X6".into(),
            source: "sample legend, mark X6".into(),
            layers: vec![
                layer("5/8\" exterior gypsum sheathing board", 0.625, LayerSide::Side1, "board", false, None),
                layer("1/2\" plywood sheathing", 0.5, LayerSide::Side1, "sheathing", false, None),
                layer("2x6 wood studs @ 16\" o.c.", 5.5, LayerSide::Core, "framing", false, None),
                layer("R-19 batt insulation", 5.5, LayerSide::Core, "insulation", true, None),
                layer("1/2\" resilient channel @ 24\" o.c.", 0.5, LayerSide::Side2, "furring", false, None),
                layer("5/8\" Type X gypsum board", 0.625, LayerSide::Side2, "board", false, None),
            ],
            ..Assembly::default()
        }
    }

    /// Every trade's pieces of `w` with the doors and windows standing in it.
    fn lay_layers(w: &Wall, asm: Assembly, units: Vec<(String, InWall)>) -> Vec<Piece> {
        let wt = cadaddy_walk3d::WallType {
            name: "P9".into(),
            height_ft: None,
            thickness_in: w.t,
            from: cadaddy_walk3d::WallFrom::Pairs,
            assembly: Some(asm.clone()),
        };
        let ctx = Ctx {
            upf: 12.0,
            rooms: Vec::new(),
            devices: Vec::new(),
            in_wall: InWallIndex::default(),
            units: InWallIndex::new(units, 12.0),
            ceilings: Vec::new(),
            over: Default::default(),
            focus: None,
        };
        let mut batch = Batch::default();
        let all = |_: &str| true;
        let r = Rules::default();
        lay_wall(
            w,
            None,
            &wt,
            &asm,
            &r,
            &ctx,
            1.0,
            &mut batch,
            &all,
            [EndJoin::default(); 2],
            [true, true],
            true,
            cladding::Run::default(),
            &[],
            &Look::default(),
        );
        batch.pieces
    }

    /// The layer pieces (board, sheathing, batts, insulation board, furring) with a block inside
    /// the opening `[s0, s1] x [z0, z1]` of a wall along x by more than `by` along it and up it.
    fn across(p: &[Piece], (s0, s1, z0, z1): (f64, f64, f64, f64), by: f64) -> Vec<String> {
        p.iter()
            .filter(|x| matches!(x.kind, "sheet" | "sheathing" | "batt" | "board" | "furring"))
            .filter(|x| {
                x.blocks.iter().any(|b| {
                    let (a, e) = (b.a.x.min(b.b.x), b.a.x.max(b.b.x));
                    e.min(s1) - a.max(s0) > by && b.z1.min(z1) - b.z0.max(z0) > by
                })
            })
            .map(|x| format!("{} {}", x.kind, x.item))
            .collect()
    }

    #[test]
    fn every_layer_stops_at_a_windows_rough_opening() {
        // A 20' exterior wall 10' high, a 6'x5' window at a 2' sill from 7' along: its rough
        // opening is ½" wider and ½" taller (the framing rules' allowance).
        let t = 7.75;
        let window = unit("window", (84.0, 156.0), (-t / 2.0, t / 2.0), (24.0, 84.0));
        let ro = (83.75, 156.25, 24.0, 84.5);
        let ro_sf = (ro.1 - ro.0) * (ro.3 - ro.2) / 144.0;
        // Built solid there (the window set in it later) and built with the window's gap.
        let solid = Wall { t, ..wall(20.0, Vec::new()) };
        let gap = Wall { t, ..wall(20.0, vec![Hole { s0: 84.0, s1: 156.0, z0: 24.0, z1: 84.0 }]) };
        // Its frame set out towards side 1 (in the sheathing plane): its centreline outside the
        // wall's middle, 3½" of it in the wall's body.
        let set_out = unit("window", (84.0, 156.0), (t / 2.0 - 3.5, t / 2.0 + 5.0), (24.0, 84.0));
        for (name, w, u) in [("solid", solid.clone(), &window), ("gap", gap, &window), ("set out", solid, &set_out)] {
            let p = lay_layers(&w, exterior_2x6(), vec![u.clone()]);
            for kind in ["sheet", "sheathing", "batt", "furring"] {
                assert!(count(&p, kind) > 0, "{name}: no {kind}");
            }
            let through = across(&p, ro, 0.25);
            assert!(through.is_empty(), "{name}: layer pieces across the window: {through:?}");
            // Each board and sheathing layer covers the wall less the opening.
            for (kind, face) in [("sheet", "side 1"), ("sheet", "side 2"), ("sheathing", "side 1")] {
                let area: f64 = p.iter().filter(|x| x.kind == kind && has(x, "face", face)).map(|x| x.area_sf).sum();
                assert!((area - (200.0 - ro_sf)).abs() < 0.05, "{name}: {kind} {face} {area} sf, want {}", 200.0 - ro_sf);
            }
            // The batts below the sill and over the head of the bays the window stands in.
            let cut: Vec<&Piece> = p.iter().filter(|x| x.kind == "batt" && x.blocks.len() > 1).collect();
            assert!(!cut.is_empty(), "{name}: no batt cut round the window");
            for b in &cut {
                assert!(
                    b.blocks
                        .iter()
                        .all(|k| k.z1 <= ro.2 + 1e-6 || k.z0 >= ro.3 - 1e-6 || k.a.x.max(k.b.x) <= ro.0 + 1e-6 || k.a.x.min(k.b.x) >= ro.1 - 1e-6),
                    "{name}: {:?}",
                    b.blocks
                );
            }
        }
        // A wall built over a door's head as its own piece: the frame's head allowance (an
        // assumed hollow metal frame: 2" over the leaf) is cut out of its board too.
        let door = unit("door", (60.0, 96.0), (-t / 2.0, t / 2.0), (0.0, 84.0));
        let over = Wall { t, zf: 84.0, s0: 48.0, s1: 108.0, ..wall(20.0, Vec::new()) };
        let p = lay_layers(&over, exterior_2x6(), vec![door]);
        assert!(count(&p, "sheet") > 0);
        let through = across(&p, (58.875, 97.125, 84.0, 86.0), 0.25);
        assert!(through.is_empty(), "board over the door's head: {through:?}");
        // A window standing beside the wall (a layer built apart) is not this wall's opening.
        let beside = unit("window", (84.0, 156.0), (t / 2.0 + 0.5, t / 2.0 + 3.0), (24.0, 84.0));
        let p = lay_layers(&Wall { t, ..wall(20.0, Vec::new()) }, exterior_2x6(), vec![beside]);
        let area: f64 = p.iter().filter(|x| x.kind == "sheet" && has(x, "face", "side 2")).map(|x| x.area_sf).sum();
        assert!((area - 200.0).abs() < 0.05, "{area}");
    }

    /// The layer pieces whose boxes stand in a door's or window's rough opening (its frame plus
    /// the framing allowance) by more than ¼" along it and up it, within 6" of its line: by
    /// opening kind, (openings with one, pieces, by piece kind).
    fn crossing(d: &Drawing, k: f64) -> BTreeMap<String, (usize, usize, BTreeMap<String, usize>)> {
        let ro: Vec<(String, UnitLine, f64, f64, f64, f64)> = d
            .model
            .iter()
            .filter_map(|e| {
                let part = crate::cmd::wallgen::made_as(e).filter(|p| matches!(p.as_str(), "door" | "window"))?;
                let u = unit_of(e, &part)?;
                let l = u.line?;
                let n = l.u.perp();
                let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
                for v in &u.pts {
                    let x = Vec2::new(v.x, v.y) - l.p;
                    if x.dot(n).abs() <= l.half + 1e-6 {
                        a = a.min(x.dot(l.u));
                        b = b.max(x.dot(l.u));
                    }
                }
                Some((part, l, a - 0.25 * k, b + 0.25 * k, u.lo.z, u.hi.z + 0.5 * k))
            })
            .collect();
        let mut out: BTreeMap<String, (usize, usize, BTreeMap<String, usize>)> = BTreeMap::new();
        let mut hit: Vec<BTreeSet<Handle>> = vec![BTreeSet::new(); ro.len()];
        let mut kinds: HashMap<Handle, String> = HashMap::new();
        for e in d.model.iter().filter(|e| crate::cmd::tradeatoms::is_trade_piece(e)) {
            let Some(kind) = crate::cmd::bimlook::made_tag(e, "part").and_then(|p| p.strip_prefix("atom:")) else { continue };
            if !matches!(kind, "sheet" | "sheathing" | "batt" | "board" | "furring") {
                continue;
            }
            let EntityKind::Mesh(m) = &e.kind else { continue };
            let Some(bx) = boxes(m) else { continue };
            for b in &bx {
                let mid = (b.a + b.b) * 0.5;
                for (i, (_, l, s0, s1, z0, z1)) in ro.iter().enumerate() {
                    let d = b.b - b.a;
                    let len = d.len();
                    if len < 1e-9 || (d.x * l.u.y - d.y * l.u.x).abs() / len > 0.1 || ((mid - l.p).dot(l.u.perp())).abs() > 6.0 * k {
                        continue;
                    }
                    let (sa, sb) = ((b.a - l.p).dot(l.u), (b.b - l.p).dot(l.u));
                    if sa.max(sb).min(*s1) - sa.min(sb).max(*s0) > 0.26 * k && b.z1.min(*z1) - b.z0.max(*z0) > 0.26 * k {
                        hit[i].insert(e.handle);
                        kinds.insert(e.handle, format!("{}/{kind}", crate::cmd::tradeatoms::trade_of(e).unwrap_or_default()));
                    }
                }
            }
        }
        for ((part, ..), h) in ro.iter().zip(&hit) {
            let o = out.entry(part.clone()).or_default();
            if !h.is_empty() {
                o.0 += 1;
            }
        }
        // The first hits of each opening kind, with the host wall as the layout reads it.
        if std::env::var("Q6826_DBG").is_ok() {
            let units: Vec<(String, InWall)> = d
                .model
                .iter()
                .filter_map(|e| {
                    let part = crate::cmd::wallgen::made_as(e).filter(|p| matches!(p.as_str(), "door" | "window"))?;
                    Some((crate::cmd::bspec::made_level(e).unwrap_or_default(), unit_of(e, &part)?))
                })
                .collect();
            let units = InWallIndex::new(units, 12.0 * k);
            let mut shown = 0;
            for ((part, l, s0, s1, z0, z1), h) in ro.iter().zip(&hit) {
                if h.is_empty() || shown >= 6 {
                    continue;
                }
                shown += 1;
                eprintln!("{part} at {:?} u {:?} half {:.2} ro s {:.2}..{:.2} z {:.2}..{:.2}", l.p, l.u, l.half, s0, s1, z0, z1);
                for x in h.iter().take(4) {
                    let Some(e) = d.entity(*x) else { continue };
                    let pr = props::read(&e.common.xdata);
                    let host = pr.get("host").map(Prop::text).unwrap_or_default();
                    eprintln!(
                        "  piece {x:?} {} face {} host {host}",
                        kinds.get(x).cloned().unwrap_or_default(),
                        pr.get("face").map(Prop::text).unwrap_or_default()
                    );
                    if let EntityKind::Mesh(m) = &e.kind {
                        for b in boxes(m).unwrap_or_default().iter().take(8) {
                            let (sa, sb) = ((b.a - l.p).dot(l.u), (b.b - l.p).dot(l.u));
                            eprintln!(
                                "    box s {:.2}..{:.2} z {:.2}..{:.2} across {:.2}",
                                sa.min(sb),
                                sa.max(sb),
                                b.z0,
                                b.z1,
                                ((b.a + b.b) * 0.5 - l.p).dot(l.u.perp())
                            );
                        }
                    }
                    let Some(w) = d.model.iter().find(|w| format!("{:X}", w.handle.0) == host).and_then(|w| read_wall(w)) else { continue };
                    eprintln!(
                        "    wall t {:.2} s {:.2}..{:.2} z {:.2}..{:.2} o {:?} u {:?} holes {:?}",
                        w.t, w.s0, w.s1, w.zf, w.zt, w.o, w.u, w.holes
                    );
                    for a in units_on(&w, &units, k) {
                        eprintln!("    unit {} hosted {} {:?}", a.what, a.hosted, a.h);
                    }
                }
            }
        }
        let mut seen: BTreeSet<Handle> = BTreeSet::new();
        for ((part, ..), h) in ro.iter().zip(&hit) {
            for x in h {
                if seen.insert(*x) {
                    let o = out.entry(part.clone()).or_default();
                    o.1 += 1;
                    *o.2.entry(kinds.get(x).cloned().unwrap_or_default()).or_default() += 1;
                }
            }
        }
        for (part, ..) in &ro {
            out.entry(format!("{part}s")).or_default().0 += 1;
        }
        out
    }

    /// A built model's layer pieces across its openings, as built and laid again (Q6826).
    #[test]
    #[ignore]
    fn probe_layers_across_openings() {
        let Ok(path) = std::env::var("Q6826_CDY") else { return };
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = crate::Session::new();
        let o = s.execute("open", &serde_json::json!({"path": path}));
        eprintln!("open: {}", o.map(|v| v.to_string().chars().take(200).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let k = 1.0;
        eprintln!("as built: {:?}", crossing(s.doc().unwrap_or(&Drawing::default()), k));
        let t = web_time::Instant::now();
        let r = s.execute("bim.atoms.build", &serde_json::json!({"trades": ["framing", "insulation", "drywall", "cladding", "finishes"]}));
        eprintln!(
            "laid again {:.1} s: {}",
            t.elapsed().as_secs_f64(),
            r.map(|v| format!("pieces {} byTrade {}", v["pieces"], v["byTrade"])).unwrap_or_else(|e| e.to_string())
        );
        eprintln!("laid again: {:?}", crossing(s.doc().unwrap_or(&Drawing::default()), k));
        if let Ok(out) = std::env::var("Q6826_SAVE") {
            eprintln!("save: {:?}", s.execute("saveas", &serde_json::json!({"path": out})).map(|_| ()));
        }
    }
}
