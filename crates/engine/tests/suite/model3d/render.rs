//! RENDER (Q57): the current view path traced, the time per sample reported, the image kept for
//! the Render window and written as PNG or JPEG; RENDERCROP renders a region (of the view the
//! user sees, in the plan view too); bad input and over-budget sizes refused.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Common, EntityKind, Mesh, MeshFace, MeshKind, Space};
use cadaddy_engine::geom::{Vec2, Vec3};
use cadaddy_engine::render::images::Raster;
use serde_json::json;

/// A 4 × 4 × 2 box with its low corner at (`x`, `y`, 0).
fn add_box(s: &mut Session, x: f64, y: f64) {
    let v = |dx: f64, dy: f64, z: f64| Vec3::new(x + dx, y + dy, z);
    let vertices = vec![
        v(0.0, 0.0, 0.0),
        v(4.0, 0.0, 0.0),
        v(4.0, 4.0, 0.0),
        v(0.0, 4.0, 0.0),
        v(0.0, 0.0, 2.0),
        v(4.0, 0.0, 2.0),
        v(4.0, 4.0, 2.0),
        v(0.0, 4.0, 2.0),
    ];
    let f = |a: [u32; 4]| MeshFace { v: a.to_vec(), hidden: 0 };
    let faces = vec![f([0, 3, 2, 1]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])];
    let st = s.state_mut().unwrap();
    std::sync::Arc::make_mut(&mut st.doc)
        .add(&Space::Model, Common::default(), EntityKind::Mesh(Mesh { vertices, faces, kind: MeshKind::Subd }))
        .unwrap();
}

fn session_with_box() -> Session {
    let mut s = Session::new();
    s.viewport_px = (320.0, 200.0);
    add_box(&mut s, 0.0, 0.0);
    s.execute("view.seiso", &json!({})).unwrap();
    s.execute("zoom.extents", &json!({})).unwrap();
    s
}

/// A plain magenta background, so "background" is one colour on every pixel.
fn magenta_background(s: &mut Session) {
    s.execute("renderenvironment", &json!({ "background": { "kind": "solid", "color": [1.0, 0.0, 1.0] } })).unwrap();
}

fn pixel(img: &Raster, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * img.width + x) * 4) as usize;
    [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
}

/// The pixel region RENDERCROP's corners cover in a `w` × `h` image of the view at `center`,
/// `height` (x0, y0, x1, y1; x1 and y1 exclusive).
fn crop_px(center: Vec2, height: f64, w: u32, h: u32, a: [f64; 2], b: [f64; 2]) -> (u32, u32, u32, u32) {
    let px = height / f64::from(h);
    let to = |q: [f64; 2]| ((q[0] - center.x) / px + f64::from(w) / 2.0, f64::from(h) / 2.0 - (q[1] - center.y) / px);
    let ((ax, ay), (bx, by)) = (to(a), to(b));
    let c = |v: f64, m: u32| v.clamp(0.0, f64::from(m)) as u32;
    (c(ax.min(bx), w), c(ay.min(by), h), c(ax.max(bx).ceil(), w), c(ay.max(by).ceil(), h))
}

/// The pixels of the last render inside and outside `crop` that differ from the background (the
/// image's top-left pixel, outside the crop and checked to be the magenta background).
fn differing(s: &Session, crop: (u32, u32, u32, u32)) -> (usize, usize) {
    let img = s.last_render.clone().unwrap().image;
    let bg = pixel(&img, 0, 0);
    assert!(crop.0 > 0 || crop.1 > 0, "the top-left pixel must be outside the crop");
    assert!(bg[0] > 150 && bg[1] < 60 && bg[2] > 150, "background {bg:?}");
    let (mut inside, mut outside) = (0, 0);
    for y in 0..img.height {
        for x in 0..img.width {
            if pixel(&img, x, y) != bg {
                let within = x >= crop.0 && x < crop.2 && y >= crop.1 && y < crop.3;
                *(if within { &mut inside } else { &mut outside }) += 1;
            }
        }
    }
    (inside, outside)
}

#[test]
fn render_traces_the_view_and_saves_it() {
    let mut s = session_with_box();
    let r = s.execute("render", &json!({ "width": 64, "height": 40, "samples": 3, "preset": "draft" })).unwrap();
    assert_eq!((r["width"].as_u64(), r["height"].as_u64(), r["samples"].as_u64()), (Some(64), Some(40), Some(3)), "{r}");
    assert!(r["secondsPerSample"].as_f64().unwrap() > 0.0);
    let img = s.last_render.clone().unwrap().image;
    assert_eq!((img.width, img.height), (64, 40));
    // Not all one colour: the box stands out against the sky.
    let first = &img.rgba[0..3];
    assert!(img.rgba.chunks(4).any(|p| &p[0..3] != first));
    let dir = std::env::temp_dir().join(format!("cadaddy-render-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("r.png");
    s.execute("render", &json!({ "width": 32, "height": 20, "samples": 1, "output": png.to_string_lossy() })).unwrap();
    assert!(std::fs::read(&png).unwrap().starts_with(&[0x89, b'P', b'N', b'G']));
    let jpg = dir.join("r.jpg");
    s.execute("saveimg", &json!({ "path": jpg.to_string_lossy() })).unwrap();
    assert!(std::fs::read(&jpg).unwrap().starts_with(&[0xFF, 0xD8]));
    std::fs::remove_dir_all(&dir).ok();
    // RENDERCROP: only the region is traced. The box fills the middle of the view: the crop's
    // pixels over it show it, and every pixel outside the crop is the background.
    magenta_background(&mut s);
    let v = s.state().unwrap().view();
    let c = v.center;
    let (a, b) = ([c.x - 0.5, c.y - 0.5], [c.x + 0.5, c.y + 0.5]);
    s.execute("rendercrop", &json!({ "corner1": a, "corner2": b, "width": 64, "height": 40, "samples": 1 })).unwrap();
    assert_eq!(s.last_render.as_ref().unwrap().samples, 1);
    let crop = crop_px(c, v.height, 64, 40, a, b);
    let (inside, outside) = differing(&s, crop);
    assert!(inside > 0, "the box shows in the crop {crop:?}");
    assert_eq!(outside, 0, "nothing is traced outside the crop {crop:?}");
}

/// In the untwisted plan view RENDER and RENDERCROP trace the user's own view (its centre and
/// height), not the whole model: zoomed onto one of two boxes far apart, a crop around it shows
/// it, and a crop around the empty space beside it shows nothing.
#[test]
fn rendercrop_in_the_plan_view_renders_the_users_view() {
    let mut s = Session::new();
    s.viewport_px = (320.0, 200.0);
    add_box(&mut s, 0.0, 0.0);
    add_box(&mut s, 1000.0, 0.0);
    magenta_background(&mut s);
    assert!(s.state().unwrap().projection().is_none(), "a new drawing is in the plan view");
    let (center, height) = (Vec2::new(2.0, 2.0), 12.0);
    s.execute("view.set", &json!({ "center": [center.x, center.y], "height": height })).unwrap();
    let opts = |a: [f64; 2], b: [f64; 2]| json!({ "corner1": a, "corner2": b, "width": 64, "height": 40, "samples": 1, "preset": "draft" });

    // Around box A (0..4 × 0..4).
    let (a, b) = ([-1.0, -1.0], [5.0, 5.0]);
    s.execute("rendercrop", &opts(a, b)).unwrap();
    let crop = crop_px(center, height, 64, 40, a, b);
    let (inside, outside) = differing(&s, crop);
    let img = s.last_render.clone().unwrap().image;
    assert_ne!(pixel(&img, 32, 20), pixel(&img, 0, 0), "box A is at the middle of the view");
    assert!(inside > 50, "box A fills much of the crop {crop:?}: {inside} pixels");
    assert_eq!(outside, 0, "nothing is traced outside the crop {crop:?}");

    // Around the empty space to the right of A.
    let (a, b) = ([6.0, -1.0], [9.0, 5.0]);
    s.execute("rendercrop", &opts(a, b)).unwrap();
    let crop = crop_px(center, height, 64, 40, a, b);
    assert!(crop.2 > crop.0 && crop.3 > crop.1, "{crop:?}");
    assert_eq!(differing(&s, crop), (0, 0), "nothing is there to show in {crop:?}");

    // RENDER traces the same view: A in the middle, B (1000 units away) nowhere.
    s.execute("render", &json!({ "width": 64, "height": 40, "samples": 1, "preset": "draft" })).unwrap();
    let img = s.last_render.clone().unwrap().image;
    assert_ne!(pixel(&img, 32, 20), pixel(&img, 0, 0));
    let a_px = crop_px(center, height, 64, 40, [0.0, 0.0], [4.0, 4.0]);
    let (inside, outside) = differing(&s, (a_px.0.saturating_sub(1), a_px.1.saturating_sub(1), a_px.2 + 1, a_px.3 + 1));
    assert!(inside > 0);
    assert_eq!(outside, 0, "only box A is in the view");

    // A plan view that shows none of the model frames the model instead.
    s.execute("view.set", &json!({ "center": [500.0, 5000.0], "height": 12.0 })).unwrap();
    // (Wide enough that each 4-unit box spans a few pixels of the 1004-unit model.)
    s.execute("render", &json!({ "width": 1024, "height": 128, "samples": 1, "preset": "draft" })).unwrap();
    let img = s.last_render.clone().unwrap().image;
    let bg = pixel(&img, 0, 0);
    let hits: Vec<u32> = (0..1024).filter(|x| (0..128).any(|y| pixel(&img, *x, y) != bg)).collect();
    assert!(hits.first().is_some_and(|x| *x < 32) && hits.last().is_some_and(|x| *x > 992), "both boxes framed: columns {hits:?}");
}

#[test]
fn bad_render_input_is_refused() {
    let mut s = session_with_box();
    for p in [
        json!({ "samples": 0 }),
        json!({ "samples": 10_000_000 }),
        json!({ "samples": 1.5 }),
        json!({ "bounces": 100 }),
        json!({ "preset": "ultra" }),
        json!({ "width": 0 }),
        json!({ "width": 100_000 }),
        json!({ "crop": [[-5, 0], [10, 10]] }),
        json!({ "crop": [[100, 100], [200, 200]], "width": 50, "height": 50, "samples": 1 }),
        json!({ "samples": 1, "width": 8, "output": "/nonexistent-dir/x.png" }),
        json!({ "samples": 1, "width": 8, "output": "x.bmp" }),
        json!({ "samples": 1, "width": 8192, "height": 8192 }),
        json!({ "samples": 1, "width": 8192, "height": 8192, "crop": [[0, 0], [16, 16]] }),
        json!({ "samples": 1, "width": 8192 }),
    ] {
        assert!(s.execute("render", &p).is_err(), "{p}");
    }
    // Over the pixel budget: refused, saying the budget, before any memory is taken.
    for (cmd, p) in [
        ("render", json!({ "samples": 1, "width": 8192, "height": 8192 })),
        ("render", json!({ "samples": 1, "width": 8192, "height": 8192, "crop": [[0, 0], [16, 16]] })),
        ("rendercrop", json!({ "samples": 1, "width": 8192, "height": 8192, "corner1": [0, 0], "corner2": [1, 1] })),
    ] {
        let e = s.execute(cmd, &p).unwrap_err().to_string();
        assert!(e.contains("16777216") && e.contains("4096 × 4096"), "{cmd} {p}: {e}");
    }
    assert!(Session::new().execute("saveimg", &json!({ "path": "x.png" })).is_err());
    // An empty drawing has nothing to render.
    let mut e = Session::new();
    assert!(e.execute("render", &json!({ "samples": 1 })).is_err());
}
