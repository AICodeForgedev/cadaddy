//! Walk mode drawn by the CPU, when there is no usable GPU (no wgpu device, a GPU error, or the
//! CPU forced: see `gpucaps`): [`cadaddy_walk3d::raster`]'s picture, at most [`MAX_PIXELS`].

use cadaddy_walk3d::{Scene, Walker};

/// Most pixels the CPU draws a frame at (the view is scaled up to its size).
pub const MAX_PIXELS: u32 = 640 * 400;

/// The frame: `size` pixels (call with a size within [`MAX_PIXELS`]), as sRGB RGBA.
pub fn render(scene: &Scene, walker: &Walker, size: (u32, u32), cut_z: f32) -> egui::ColorImage {
    let (w, h) = (size.0.max(1) as usize, size.1.max(1) as usize);
    egui::ColorImage::from_rgba_unmultiplied([w, h], &cadaddy_walk3d::raster::render(scene, walker, size, cut_z))
}

/// A view's size scaled down to [`MAX_PIXELS`], keeping its shape.
pub fn frame_size(size: (u32, u32)) -> (u32, u32) {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let k = (f64::from(MAX_PIXELS) / (w * h)).sqrt().min(1.0);
    (((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1))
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
        let img = render(&s, &w, (64, 40), 1000.0);
        let centre = img.pixels[20 * 64 + 32];
        assert!(centre.r() > centre.b() + 40, "the red wall fills the view: {centre:?}");
        // Behind the walker: sky only.
        w.yaw = std::f64::consts::PI;
        let img = render(&s, &w, (64, 40), 1000.0);
        let c = img.pixels[20 * 64 + 32];
        assert!(c.b() > c.r(), "sky: {c:?}");
        // Cut away below the eye: the wall is gone.
        w.yaw = 0.0;
        let img = render(&s, &w, (64, 40), -20.0);
        assert!(img.pixels[20 * 64 + 32].b() > img.pixels[20 * 64 + 32].r());
        assert_eq!(frame_size((1280, 800)), (640, 400));
        assert_eq!(frame_size((320, 200)), (320, 200));
    }
}
