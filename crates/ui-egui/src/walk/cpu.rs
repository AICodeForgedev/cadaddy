//! Walk mode drawn by the CPU, when there is no usable GPU (no wgpu device, a GPU error, or the
//! CPU forced: see `gpucaps`). The same picture as the GPU's shader in a simpler form: triangles
//! clipped at the near plane in clip space, a depth buffer, the shader's lighting (baked light
//! where the drawing has it, per pixel) and fog, the cut height, one-sided ceilings, and the edges
//! and point clouds' points drawn a hair in front.
//!
//! Clipping against the near plane in homogeneous coordinates follows I. E. Sutherland and
//! G. W. Hodgman, "Reentrant Polygon Clipping", CACM 17(1), 1974; filling uses edge functions
//! (J. Pineda, "A Parallel Algorithm for Polygon Rasterization", SIGGRAPH 1988).

use cadaddy_engine::cmd::lightbake::WalkLight;
use cadaddy_walk3d::{Mat4, Scene, V3, Walker};

/// Most pixels the CPU draws a frame at (the view is scaled up to its size).
pub const MAX_PIXELS: u32 = 640 * 400;
/// Most triangles (and edges) a frame draws.
pub const MAX_TRIS: usize = 5_000_000;
/// A frame that took longer than this (milliseconds) draws the next ones smaller.
pub const SLOW_MS: f64 = 100.0;
/// A frame that took less than this draws the next ones larger again (twice the pixels stay
/// under [`SLOW_MS`], so the size doesn't swing).
pub const QUICK_MS: f64 = 30.0;
/// The smallest share of [`frame_size`] each way a slow view steps down to.
pub const MIN_SCALE: f32 = 0.25;

/// A point in clip space with its world position and its place in the baked light's atlas.
#[derive(Clone, Copy)]
struct Cv {
    c: [f64; 4],
    w: [f64; 3],
    uv: [f64; 2],
}

fn clip(m: &Mat4, p: [f32; 3], uv: [f32; 2]) -> Cv {
    let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
    let r = |i: usize| m.0[i][0] * x + m.0[i][1] * y + m.0[i][2] * z + m.0[i][3];
    Cv { c: [r(0), r(1), r(2), r(3)], w: [x, y, z], uv: [f64::from(uv[0]), f64::from(uv[1])] }
}

fn lerp(a: &Cv, b: &Cv, t: f64) -> Cv {
    let l = |x: f64, y: f64| x + (y - x) * t;
    Cv {
        c: [l(a.c[0], b.c[0]), l(a.c[1], b.c[1]), l(a.c[2], b.c[2]), l(a.c[3], b.c[3])],
        w: [l(a.w[0], b.w[0]), l(a.w[1], b.w[1]), l(a.w[2], b.w[2])],
        uv: [l(a.uv[0], b.uv[0]), l(a.uv[1], b.uv[1])],
    }
}

/// The polygon's part in front of the near plane (clip z ≥ 0, w > 0): a triangle (or a segment,
/// read as a closed two-sided polygon) clipped by one plane gains at most one corner.
fn near_clip(poly: &[Cv]) -> ([Cv; 4], usize) {
    let mut out = [Cv { c: [0.0; 4], w: [0.0; 3], uv: [0.0; 2] }; 4];
    let mut n = 0;
    let d = |v: &Cv| v.c[2].min(v.c[3] - 1e-6);
    for (i, p) in poly.iter().enumerate().take(3) {
        let q = &poly[(i + poly.len() - 1) % poly.len()];
        let (dp, dq) = (d(p), d(q));
        if (dp >= 0.0) != (dq >= 0.0)
            && let Some(o) = out.get_mut(n)
        {
            *o = lerp(q, p, dq / (dq - dp));
            n += 1;
        }
        if dp >= 0.0
            && let Some(o) = out.get_mut(n)
        {
            *o = *p;
            n += 1;
        }
    }
    (out, n)
}

/// All of `vs` lie outside one side of the view (left, right, below, above): nothing of the
/// triangle can show. In clip space, so it holds for corners behind the eye too.
fn outside(vs: &[Cv; 3]) -> bool {
    let all = |f: &dyn Fn(&Cv) -> bool| vs.iter().all(f);
    all(&|v| v.c[0] < -v.c[3]) || all(&|v| v.c[0] > v.c[3]) || all(&|v| v.c[1] < -v.c[3]) || all(&|v| v.c[1] > v.c[3])
}

fn srgb_to_lin(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// The sky behind everything, linear.
const SKY: [f64; 3] = [0.63, 0.69, 0.76];

/// The sky's colour in a frame, sRGB.
pub fn sky() -> [u8; 4] {
    [lin_to_srgb(SKY[0]), lin_to_srgb(SKY[1]), lin_to_srgb(SKY[2]), 255]
}

/// The frame: `size` pixels (call with a size within [`MAX_PIXELS`]), as sRGB RGBA. `light`: the
/// drawing's baked light on `scene`'s triangles ([`WalkLight`]); those that have it are lit by it
/// in place of Walk's fixed light. What it costs: [`MAX_TRIS`] triangles at most, and 500,000 in
/// view at [`MAX_PIXELS`] within a second in a test build (about 70 ms on an 8-core server:
/// `a_large_scene_stays_within_its_budget`); triangles wholly off one side of the view are dropped
/// before they are clipped or filled.
pub fn render(scene: &Scene, walker: &Walker, size: (u32, u32), cut_z: f32, light: Option<&WalkLight>) -> egui::ColorImage {
    let (w, h) = (size.0.max(1) as usize, size.1.max(1) as usize);
    let aspect = w as f64 / h as f64;
    let m = walker.view_proj(aspect);
    let eye = walker.eye;
    let sun = V3 { x: 0.35, y: 0.75, z: 0.55 }.norm();
    let fog_col = [srgb_to_lin(209), srgb_to_lin(217), srgb_to_lin(227)];
    let mut color = vec![sky(); w * h];
    let mut depth = vec![f64::INFINITY; w * h];
    let fog = |col: [f64; 3], p: [f64; 3]| {
        let d = ((p[0] - eye.x).powi(2) + (p[1] - eye.y).powi(2) + (p[2] - eye.z).powi(2)).sqrt();
        let f = (d / 400.0).clamp(0.0, 1.0) * 0.65;
        [col[0] + (fog_col[0] - col[0]) * f, col[1] + (fog_col[1] - col[1]) * f, col[2] + (fog_col[2] - col[2]) * f]
    };
    let to_screen = |v: &Cv| {
        let iw = 1.0 / v.c[3];
        ((v.c[0] * iw + 1.0) * 0.5 * w as f64, (1.0 - v.c[1] * iw) * 0.5 * h as f64, v.c[2] * iw)
    };
    let cut = f64::from(cut_z);
    for (ti, t) in scene.tris.as_chunks::<3>().0.iter().enumerate().take(MAX_TRIS) {
        let (a, b, c) = (&t[0], &t[1], &t[2]);
        // The cut and one-sided ceilings, per triangle (the shader decides per fragment).
        let zmin = f64::from(a.p[2].min(b.p[2]).min(c.p[2]));
        if zmin > cut {
            continue;
        }
        let n = V3 { x: f64::from(a.n[0]), y: f64::from(a.n[1]), z: f64::from(a.n[2]) }.norm();
        if n.z < -0.9 && eye.z > zmin {
            continue;
        }
        let albedo = [srgb_to_lin(a.c[0]), srgb_to_lin(a.c[1]), srgb_to_lin(a.c[2])];
        let lit = 0.38 + 0.62 * n.dot(sun).abs();
        let base = albedo.map(|x| x * lit);
        // Baked light: its cell on the side the eye is on.
        let baked = light.and_then(|l| Some((l, l.corners.get(ti).copied().flatten()?)));
        let centre = V3 {
            x: f64::from(a.p[0] + b.p[0] + c.p[0]) / 3.0,
            y: f64::from(a.p[1] + b.p[1] + c.p[1]) / 3.0,
            z: f64::from(a.p[2] + b.p[2] + c.p[2]) / 3.0,
        };
        let back = n.dot(V3 { x: eye.x - centre.x, y: eye.y - centre.y, z: eye.z - centre.z }) < 0.0;
        let uv = |k: usize| baked.map_or([0.0; 2], |(_, cs)| cs.get(k).map_or([0.0; 2], |c| if back { [c[2], c[3]] } else { [c[0], c[1]] }));
        let corners = [clip(&m, a.p, uv(0)), clip(&m, b.p, uv(1)), clip(&m, c.p, uv(2))];
        if outside(&corners) {
            continue;
        }
        let (poly, len) = near_clip(&corners);
        if len < 3 {
            continue;
        }
        let mut pts = [((0.0, 0.0, 0.0), [0.0; 3], [0.0; 2], 0.0); 4];
        for (p, v) in pts.iter_mut().zip(&poly[..len]) {
            *p = (to_screen(v), v.w, v.uv, 1.0 / v.c[3]);
        }
        for k in 1..len - 1 {
            let (p0, p1, p2) = (pts[0], pts[k], pts[k + 1]);
            let area = (p1.0.0 - p0.0.0) * (p2.0.1 - p0.0.1) - (p2.0.0 - p0.0.0) * (p1.0.1 - p0.0.1);
            if area.abs() < 1e-12 {
                continue;
            }
            let (x0, x1) = (p0.0.0.min(p1.0.0).min(p2.0.0).floor().max(0.0) as usize, p0.0.0.max(p1.0.0).max(p2.0.0).ceil().min(w as f64) as usize);
            let (y0, y1) = (p0.0.1.min(p1.0.1).min(p2.0.1).floor().max(0.0) as usize, p0.0.1.max(p1.0.1).max(p2.0.1).ceil().min(h as f64) as usize);
            // Fogged at the triangle's middle (cheaper than per pixel, close enough at walking scale).
            let mid = [(p0.1[0] + p1.1[0] + p2.1[0]) / 3.0, (p0.1[1] + p1.1[1] + p2.1[1]) / 3.0, (p0.1[2] + p1.1[2] + p2.1[2]) / 3.0];
            let col = fog(base, mid);
            let rgba = [lin_to_srgb(col[0]), lin_to_srgb(col[1]), lin_to_srgb(col[2]), 255];
            // Baked: per pixel, the atlas place interpolated for the perspective.
            let shade = |w0: f64, w1: f64, w2: f64| {
                let (l, _) = baked?;
                let iw = w0 * p0.3 + w1 * p1.3 + w2 * p2.3;
                let at = |k: usize| ((w0 * p0.2[k] * p0.3 + w1 * p1.2[k] * p1.3 + w2 * p2.2[k] * p2.3) / iw) as f32;
                let f = WalkLight::factor(l.gain, l.sample([at(0), at(1)]));
                let col = fog([albedo[0] * f64::from(f[0]), albedo[1] * f64::from(f[1]), albedo[2] * f64::from(f[2])], mid);
                Some([lin_to_srgb(col[0]), lin_to_srgb(col[1]), lin_to_srgb(col[2]), 255])
            };
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let e = |a: (f64, f64, f64), b: (f64, f64, f64)| (b.0 - a.0) * (py - a.1) - (px - a.0) * (b.1 - a.1);
                    let (w0, w1, w2) = (e(p1.0, p2.0) / area, e(p2.0, p0.0) / area, e(p0.0, p1.0) / area);
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = w0 * p0.0.2 + w1 * p1.0.2 + w2 * p2.0.2;
                    let i = y * w + x;
                    if let (Some(dz), Some(px)) = (depth.get_mut(i), color.get_mut(i))
                        && z < *dz
                    {
                        *dz = z;
                        *px = shade(w0, w1, w2).unwrap_or(rgba);
                    }
                }
            }
        }
    }
    // Edges, a hair in front.
    for e in scene.edges.as_chunks::<2>().0.iter().take(MAX_TRIS) {
        let (a, b) = (&e[0], &e[1]);
        if f64::from(a.p[2].min(b.p[2])) > cut {
            continue;
        }
        let (seg, len) = near_clip(&[clip(&m, a.p, [0.0; 2]), clip(&m, b.p, [0.0; 2])]);
        let [p, q] = match &seg[..len] {
            [p, q] | [p, q, _] => [*p, *q],
            _ => continue,
        };
        let (sp, sq) = (to_screen(&p), to_screen(&q));
        let col = fog([srgb_to_lin(a.c[0]), srgb_to_lin(a.c[1]), srgb_to_lin(a.c[2])], p.w);
        let rgba = [lin_to_srgb(col[0]), lin_to_srgb(col[1]), lin_to_srgb(col[2]), 255];
        let steps = ((sq.0 - sp.0).abs().max((sq.1 - sp.1).abs()).ceil() as usize).clamp(1, 8192);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let (x, y, z) = (sp.0 + (sq.0 - sp.0) * t, sp.1 + (sq.1 - sp.1) * t, sp.2 + (sq.2 - sp.2) * t - 0.00015);
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                continue;
            }
            let i = y as usize * w + x as usize;
            if let (Some(dz), Some(px)) = (depth.get_mut(i), color.get_mut(i))
                && z <= *dz
            {
                *dz = z;
                *px = rgba;
            }
        }
    }
    // Point clouds' points, a pixel each, a hair in front (as the edges).
    for v in scene.points.iter().take(MAX_TRIS) {
        let c = clip(&m, v.p, [0.0; 2]);
        if f64::from(v.p[2]) > cut || c.c[2] < 0.0 || c.c[3] <= 1e-6 {
            continue;
        }
        let (x, y, z) = to_screen(&c);
        if !(x >= 0.0 && y >= 0.0 && x < w as f64 && y < h as f64) {
            continue;
        }
        let col = fog([srgb_to_lin(v.c[0]), srgb_to_lin(v.c[1]), srgb_to_lin(v.c[2])], c.w);
        let i = y as usize * w + x as usize;
        if let (Some(dz), Some(px)) = (depth.get_mut(i), color.get_mut(i))
            && z - 0.00015 <= *dz
        {
            *dz = z - 0.00015;
            *px = [lin_to_srgb(col[0]), lin_to_srgb(col[1]), lin_to_srgb(col[2]), 255];
        }
    }
    let flat: Vec<u8> = color.into_iter().flatten().collect();
    egui::ColorImage::from_rgba_unmultiplied([w, h], &flat)
}

/// A view's size scaled down to [`MAX_PIXELS`], keeping its shape.
pub fn frame_size(size: (u32, u32)) -> (u32, u32) {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let k = (f64::from(MAX_PIXELS) / (w * h)).sqrt().min(1.0);
    (((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1))
}

/// [`frame_size`] at `scale` each way (a slow view's step down).
pub fn frame_size_at(size: (u32, u32), scale: f32) -> (u32, u32) {
    let (w, h) = frame_size(size);
    let k = f64::from(scale.clamp(MIN_SCALE, 1.0));
    (((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1))
}

/// The scale to draw the next frames at after one at `scale` took `ms`: a step down (0.7 each
/// way, about half the pixels) after a slow frame, a step back up after a quick one.
pub fn next_scale(scale: f32, ms: f64) -> f32 {
    if ms > SLOW_MS {
        (scale * 0.7).max(MIN_SCALE)
    } else if ms < QUICK_MS {
        (scale / 0.7).min(1.0)
    } else {
        scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_is_drawn_in_front_of_the_sky() {
        // A wall face 10' ahead, across the view.
        let mut s = Scene::default();
        let v = |x: f32, y: f32, z: f32| cadaddy_walk3d::Vertex { p: [x, y, z], n: [-1.0, 0.0, 0.0], c: [200, 40, 40, 255] };
        s.tris.extend([
            v(10.0, -50.0, -10.0),
            v(10.0, 50.0, -10.0),
            v(10.0, 50.0, 30.0),
            v(10.0, -50.0, -10.0),
            v(10.0, 50.0, 30.0),
            v(10.0, -50.0, 30.0),
        ]);
        let mut w = Walker::spawn(&s, 0);
        w.eye = V3 { x: 0.0, y: 0.0, z: 5.5 };
        w.yaw = 0.0;
        w.pitch = 0.0;
        let img = render(&s, &w, (64, 40), 1000.0, None);
        let centre = img.pixels[20 * 64 + 32];
        assert!(centre.r() > centre.b() + 40, "the red wall fills the view: {centre:?}");
        // Behind the walker: sky only.
        w.yaw = std::f64::consts::PI;
        let img = render(&s, &w, (64, 40), 1000.0, None);
        let c = img.pixels[20 * 64 + 32];
        assert!(c.b() > c.r(), "sky: {c:?}");
        // Cut away below the eye: the wall is gone.
        w.yaw = 0.0;
        let img = render(&s, &w, (64, 40), -20.0, None);
        assert!(img.pixels[20 * 64 + 32].b() > img.pixels[20 * 64 + 32].r());
        assert_eq!(frame_size((1280, 800)), (640, 400));
        assert_eq!(frame_size((320, 200)), (320, 200));
    }

    /// The CPU's cost is bounded: 500,000 triangles, every one of them in view, drawn at
    /// [`MAX_PIXELS`] within the stated time (a test build on a busy machine; a release build
    /// is several times faster), and the size steps down after a slow frame.
    #[test]
    fn a_large_scene_stays_within_its_budget() {
        let mut s = Scene::default();
        let v = |y: f32, z: f32, c: u8| cadaddy_walk3d::Vertex { p: [10.0, y, z], n: [-1.0, 0.0, 0.0], c: [c, 90, 40, 255] };
        // A 500 × 500 grid of little squares across the wall ahead: 500,000 triangles.
        let n = 500;
        for i in 0..n {
            for j in 0..n {
                let (y0, z0) = (-12.0 + 24.0 * i as f32 / n as f32, -4.0 + 20.0 * j as f32 / n as f32);
                let (y1, z1) = (y0 + 24.0 / n as f32, z0 + 20.0 / n as f32);
                let c = if (i + j) % 2 == 0 { 200 } else { 120 };
                s.tris.extend([v(y0, z0, c), v(y1, z0, c), v(y1, z1, c), v(y0, z0, c), v(y1, z1, c), v(y0, z1, c)]);
            }
        }
        assert_eq!(s.tris.len() / 3, 500_000);
        let mut w = Walker::spawn(&s, 0);
        w.eye = V3 { x: 0.0, y: 0.0, z: 5.5 };
        w.yaw = 0.0;
        w.pitch = 0.0;
        let size = frame_size((1920, 1200));
        assert_eq!(size.0 * size.1, MAX_PIXELS);
        let t0 = std::time::Instant::now();
        let img = render(&s, &w, size, 1000.0, None);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("500k triangles at {size:?}: {ms:.0} ms");
        assert!(ms < 1000.0, "{ms} ms");
        let centre = img.pixels[(size.1 / 2 * size.0 + size.0 / 2) as usize];
        assert!(centre.r() > centre.b() + 30, "the wall fills the view: {centre:?}");
        // Off to the side the same scene costs next to nothing (dropped before clipping).
        w.yaw = std::f64::consts::PI;
        let t0 = std::time::Instant::now();
        let img = render(&s, &w, size, 1000.0, None);
        assert!(img.pixels.iter().all(|p| p.to_array() == sky()), "only sky behind");
        let behind = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(behind < ms, "{behind} ms behind, {ms} ms in view");
        // Slow frames step down to half the pixels at a time, to a floor; quick ones step back up.
        assert_eq!(next_scale(1.0, 150.0), 0.7);
        assert_eq!(next_scale(1.0, 60.0), 1.0, "between the two: kept");
        let mut k = 1.0;
        for _ in 0..10 {
            k = next_scale(k, 500.0);
        }
        assert_eq!(k, MIN_SCALE);
        assert_eq!(next_scale(0.7, 10.0), 1.0);
        assert_eq!(frame_size_at((1280, 800), 0.5), (320, 200));
        assert_eq!(frame_size_at((1280, 800), 1.0), (640, 400));
    }

    #[test]
    fn a_cloud_point_is_a_pixel() {
        // One green point 10' ahead at eye height; a wall 20' ahead behind it.
        let mut s = Scene::default();
        s.points.push(cadaddy_walk3d::Vertex { p: [10.0, 0.0, 5.5], n: [0.0; 3], c: [0, 255, 0, 255] });
        let v = |x: f32, y: f32, z: f32| cadaddy_walk3d::Vertex { p: [x, y, z], n: [-1.0, 0.0, 0.0], c: [200, 40, 40, 255] };
        s.tris.extend([v(20.0, -50.0, -10.0), v(20.0, 50.0, -10.0), v(20.0, 50.0, 30.0)]);
        let mut w = Walker::spawn(&s, 0);
        w.eye = V3 { x: 0.0, y: 0.0, z: 5.5 };
        w.yaw = 0.0;
        w.pitch = 0.0;
        let img = render(&s, &w, (64, 40), 1000.0, None);
        let green: Vec<usize> = (0..img.pixels.len()).filter(|i| img.pixels[*i].g() > 150 && img.pixels[*i].r() < 100).collect();
        assert_eq!(green.len(), 1, "one pixel");
        let (x, y) = (green[0] % 64, green[0] / 64);
        assert!((31..=32).contains(&x) && (19..=20).contains(&y), "in the middle: {x}, {y}");
        // Cut away below it: gone.
        let img = render(&s, &w, (64, 40), 5.0, None);
        assert!(img.pixels.iter().all(|p| !(p.g() > 150 && p.r() < 100)));
    }
}
