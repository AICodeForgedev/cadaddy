//! Q6843 fix-render-eye-perspective: `model.render` given an eye and a target, and RENDER after
//! `camera.view`, draw the perspective from the eye (its field of view from a lens or `fov`,
//! nothing behind it), so a room is shown at eye height the way a person standing in it sees it,
//! not the whole building in elevation. A made-up building (`sample::bim_building`: four storeys,
//! a guest room each side of the corridor on every storey, a ceiling at 9').

use cadaddy_engine::Session;
use serde_json::{Value, json};

/// Inches a foot (the sample model is in inches).
const FT: f64 = 12.0;

/// The middle of the first storey's south guest room (20'–34' by 0'–28') at 5'-6" up, and a
/// point on its south (outside) wall at the same height.
const EYE: [f64; 3] = [27.0 * FT, 14.0 * FT, 66.0];
const TARGET: [f64; 3] = [27.0 * FT, 0.5 * FT, 66.0];

fn building() -> Session {
    let mut s = Session::new();
    s.open_drawing(cadaddy_engine::sample::bim_building(4, 2), "Sample Building", None);
    s
}

fn decode(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory(bytes).expect("a png").to_rgba8()
}

fn png_of(r: &Value) -> image::RgbaImage {
    decode(&cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64"))
}

/// The share of the image's pixels that are `bg` (what no surface covers).
fn bare(img: &image::RgbaImage, bg: impl Fn(&image::Rgba<u8>) -> bool) -> f64 {
    img.pixels().filter(|p| bg(p)).count() as f64 / f64::from(img.width() * img.height()).max(1.0)
}

fn white(p: &image::Rgba<u8>) -> bool {
    p.0[..3] == [255, 255, 255]
}

#[test]
fn model_render_from_an_eye_in_a_room_shows_the_room_in_perspective() {
    let mut s = building();
    for style in ["bim", "shaded"] {
        let r = s.execute("model.render", &json!({"eye": EYE, "target": TARGET, "style": style, "width": 320, "height": 240})).unwrap();
        let img = png_of(&r);
        let share = bare(&img, white);
        eprintln!("model.render {style} eye in the guest room: projection {} background {:.1} %", r["projection"], share * 100.0);
        // Walls round, the floor below, the ceiling above: the closed room fills the view.
        assert!(share < 0.005, "{style}: {:.1} % of the image is background: {r}", share * 100.0);
        assert_eq!(r["projection"], json!("perspective"), "{r}");
        // The wall ahead (middle), the ceiling (top) and a side wall (left edge) are different
        // surfaces, lit differently (Shaded lights from over the viewer's shoulder, so a floor
        // and the wall ahead can match).
        let (w, h) = (img.width(), img.height());
        let px = |x: u32, y: u32| img.get_pixel(x, y).0;
        assert_ne!(px(w / 2, 1), px(w / 2, h / 2), "{style}: ceiling above the wall");
        assert_ne!(px(1, h / 2), px(w / 2, h / 2), "{style}: a side wall beside the wall ahead");
    }
    // Realistic too (the sky shows only where nothing is; here nothing is open).
    let r = s.execute("model.render", &json!({"eye": EYE, "target": TARGET, "style": "realistic", "width": 160, "height": 120})).unwrap();
    assert_eq!(r["projection"], json!("perspective"), "{r}");
    // A lens or a field of view sets how much it takes in: a wide lens sees more of the room.
    let tele = s.execute("model.render", &json!({"eye": EYE, "target": TARGET, "lens": 85, "width": 160, "height": 120})).unwrap();
    let wide = s.execute("model.render", &json!({"eye": EYE, "target": TARGET, "fov": 100, "width": 160, "height": 120})).unwrap();
    assert!(tele["fov"].as_f64().unwrap() < 30.0 && (wide["fov"].as_f64().unwrap() - 100.0).abs() < 1e-9, "{tele} {wide}");
    assert!(wide["triangles"].as_u64() > tele["triangles"].as_u64(), "{wide} vs {tele}");
    // The parallel projection stays asked for by name (an elevation from inside an area).
    let flat = s
        .execute("model.render", &json!({"eye": EYE, "target": TARGET, "projection": "parallel", "style": "shaded", "width": 320, "height": 240}))
        .unwrap();
    assert_eq!(flat["projection"], json!("parallel"));
    let share = bare(&png_of(&flat), white);
    eprintln!("model.render shaded parallel: background {:.1} %", share * 100.0);
    assert!(share > 0.05, "the parallel view frames everything ahead of the eye: {:.1} %", share * 100.0);
    // Bad parameters are refused.
    for bad in [
        json!({"eye": EYE, "target": TARGET, "fov": 0}),
        json!({"eye": EYE, "target": TARGET, "fov": 180}),
        json!({"eye": EYE, "target": TARGET, "lens": "x"}),
        json!({"eye": EYE, "target": TARGET, "projection": "fisheye"}),
        json!({"dir": [1, 0, 0], "projection": "perspective"}),
    ] {
        assert!(s.execute("model.render", &bad).is_err(), "{bad}");
    }
}

#[test]
fn render_after_camera_view_traces_the_camera_perspective() {
    let dir = std::env::temp_dir().join(format!("cadaddy-eyeperspective-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = building();
    s.execute("camera", &json!({"name": "Inside", "position": EYE, "target": TARGET, "lens": 20})).unwrap();
    s.execute("camera.view", &json!({"name": "Inside"})).unwrap();
    // Nothing hit shows as magenta (after the view: restoring it restores its environment).
    s.execute("renderenvironment", &json!({"background": {"kind": "solid", "color": [1.0, 0.0, 1.0]}})).unwrap();
    let magenta = |p: &image::Rgba<u8>| p.0[0] > 150 && p.0[1] < 90 && p.0[2] > 150;
    let path = dir.join("inside.png");
    let r = s
        .execute(
            "render",
            &json!({"preset": "draft", "samples": 1, "bounces": 0, "denoise": false, "width": 160, "height": 120, "output": path.to_string_lossy(), "force": true}),
        )
        .unwrap();
    let img = decode(&std::fs::read(&path).unwrap());
    let share = bare(&img, magenta);
    eprintln!("render after camera.view from the guest room: {r} background {:.1} %", share * 100.0);
    // Every ray from the eye meets the room it stands in.
    assert!(share < 0.005, "{:.1} % of the rays missed the room", share * 100.0);
    assert_eq!(r["projection"], json!("perspective"), "{r}");
    // Panned off the camera's view, RENDER draws the view on screen (parallel), as before.
    s.execute("pan", &json!({"delta": [600.0, 0.0]})).unwrap();
    let r = s.execute("render", &json!({"preset": "draft", "samples": 1, "bounces": 0, "denoise": false, "width": 160, "height": 120})).unwrap();
    assert_eq!(r["projection"], json!("parallel"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}
