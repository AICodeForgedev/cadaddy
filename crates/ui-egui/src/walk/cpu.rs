//! Walk mode drawn by the CPU, when there is no usable GPU (no wgpu device, a GPU error, or the
//! CPU forced: see `gpucaps`): [`cadaddy_walk3d::raster`]'s picture (with the drawing's baked
//! light), at most [`MAX_PIXELS`], drawn smaller after a slow frame.

use cadaddy_engine::cmd::lightbake::WalkLight;
pub use cadaddy_walk3d::raster::{MAX_TRIS, sky};
use cadaddy_walk3d::{Scene, Walker};

/// Most pixels the CPU draws a frame at (the view is scaled up to its size).
pub const MAX_PIXELS: u32 = 640 * 400;
/// A frame that took longer than this (milliseconds) draws the next ones smaller.
pub const SLOW_MS: f64 = 100.0;
/// A frame that took less than this draws the next ones larger again (twice the pixels stay
/// under [`SLOW_MS`], so the size doesn't swing).
pub const QUICK_MS: f64 = 30.0;
/// The smallest share of [`frame_size`] each way a slow view steps down to.
pub const MIN_SCALE: f32 = 0.25;

/// The frame: `size` pixels (call with a size within [`MAX_PIXELS`]), as sRGB RGBA. `light`: the
/// drawing's baked light on `scene`'s triangles ([`WalkLight`]); those that have it are lit by it
/// in place of Walk's fixed light. What it costs: [`MAX_TRIS`] triangles at most, and 500,000 in
/// view at [`MAX_PIXELS`] within a second in a test build (about 70 ms on an 8-core server:
/// `a_large_scene_stays_within_its_budget`); triangles wholly off one side of the view are dropped
/// before they are clipped or filled.
pub fn render(scene: &Scene, walker: &Walker, size: (u32, u32), cut_z: f32, light: Option<&WalkLight>) -> egui::ColorImage {
    let (w, h) = (size.0.max(1) as usize, size.1.max(1) as usize);
    let light = light.map(|l| l as &dyn cadaddy_walk3d::raster::Baked);
    egui::ColorImage::from_rgba_unmultiplied([w, h], &cadaddy_walk3d::raster::render(scene, walker, size, cut_z, light))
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
    use cadaddy_walk3d::V3;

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
