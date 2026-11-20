//! LIGHTBAKE: indirect light baked onto the model's surfaces, kept with the drawing and beside
//! its file, rebaked only where the model changed.

use cadaddy_doc::{Common, Drawing, EntityKind, Mesh, MeshFace, MeshKind, Space};
use cadaddy_engine::Session;
use cadaddy_geom::Vec3;
use serde_json::json;

/// A 4 m room open to the sky (millimetres): a floor and four walls, one mesh each.
fn room() -> Drawing {
    let mut d = Drawing::new_metric();
    d.sun.on = true;
    d.sun.minutes = 13 * 60;
    let v = |x: f64, y: f64, z: f64| Vec3::new(x * 1000.0, y * 1000.0, z * 1000.0);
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

#[test]
fn a_room_bakes_and_rebakes_only_what_changed() {
    let mut s = Session::empty();
    s.open_drawing(room(), "Room", None);
    let r = s.execute("lightbake", &json!({"quality": "draft", "texel": 500})).unwrap();
    assert_eq!((r["objects"].clone(), r["baked"].clone(), r["kept"].clone()), (json!(5), json!(5), json!(0)), "{r}");
    assert!(r["texels"].as_u64().unwrap() > 0);
    assert!(r.get("saved").is_none(), "not saved: kept with the open drawing only");
    let rev = s.state().unwrap().lightmap_rev;
    assert!(s.state().unwrap().lightmap.is_some());
    let again = s.execute("lightbake", &json!({"quality": "draft", "texel": 500})).unwrap();
    assert_eq!((again["baked"].clone(), again["kept"].clone()), (json!(0), json!(5)));
    assert!(s.state().unwrap().lightmap_rev > rev, "views refresh");
    // `full` bakes everything again.
    assert_eq!(s.execute("lightbake", &json!({"quality": "draft", "texel": 500, "full": true})).unwrap()["baked"], json!(5));
    // The view's scene gets the baked light for every triangle.
    let scene = cadaddy_render::shade::scene(s.doc().unwrap(), &Space::Model, 1.0, cadaddy_doc::color::Rgb(0, 0, 0));
    let baked = cadaddy_engine::cmd::lightbake::baked_for(&mut s, &scene).unwrap();
    assert!(baked.cells.iter().all(Option::is_some));
    // Clear.
    assert_eq!(s.execute("lightbake", &json!({"clear": true})).unwrap()["cleared"], json!(true));
    assert!(s.state().unwrap().lightmap.is_none());
}

#[test]
fn the_lightmap_is_saved_beside_the_drawing_and_found_again() {
    let dir = std::env::temp_dir().join(format!("cadaddy-lightbake-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("room.dxf").display().to_string();
    let mut s = Session::empty();
    s.open_drawing(room(), "room.dxf", Some(path.clone()));
    let r = s.execute("lightbake", &json!({"quality": "draft", "texel": 500})).unwrap();
    let png = dir.join("room.lightmap.png");
    assert_eq!(r["saved"], json!(png.display().to_string()));
    assert!(png.is_file() && dir.join("room.lightmap.json").is_file());
    let baked = s.state().unwrap().lightmap.clone().unwrap();
    // Opened again: found beside it, the same cells and (RGBM-rounded) light.
    let mut t = Session::empty();
    t.open_drawing(room(), "room.dxf", Some(path.clone()));
    let found = cadaddy_engine::cmd::lightbake::current(&mut t).unwrap();
    assert_eq!((found.width, found.height, found.objects.len()), (baked.width, baked.height, baked.objects.len()));
    let sum = |m: &cadaddy_render::lightmap::Lightmap| m.texels.iter().map(|t| f64::from(t[0] + t[1] + t[2])).sum::<f64>();
    assert!((sum(&found) - sum(&baked)).abs() <= 0.03 * sum(&baked).max(1e-6), "{} {}", sum(&found), sum(&baked));
    // A rebake there keeps everything (the hashes match).
    assert_eq!(t.execute("lightbake", &json!({"quality": "draft", "texel": 500})).unwrap()["kept"], json!(5));
    // A broken index is ignored, not fatal.
    std::fs::write(dir.join("room.lightmap.json"), "{not json").unwrap();
    let mut u = Session::empty();
    u.open_drawing(room(), "room.dxf", Some(path));
    assert!(cadaddy_engine::cmd::lightbake::current(&mut u).is_none());
    // Clear removes the files.
    t.execute("lightbake", &json!({"clear": true})).unwrap();
    assert!(!png.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_input_is_an_error() {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_metric(), "Empty", None);
    assert!(s.execute("lightbake", &json!({})).is_err(), "nothing to bake");
    s.open_drawing(room(), "Room", None);
    assert!(s.execute("lightbake", &json!({"quality": "ultra"})).is_err());
    assert!(s.execute("lightbake", &json!({"samples": 0})).is_err());
    assert!(s.execute("lightbake", &json!({"texel": -1})).is_err());
    // Typed: Draft.
    s.script("LIGHTBAKE D\n").unwrap();
    assert!(s.state().unwrap().lightmap.is_some());
}

#[test]
fn cells_that_cannot_fit_bake_nothing_and_keep_the_last_lightmap() {
    let dir = std::env::temp_dir().join(format!("cadaddy-lightbake-full-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("room.dxf").display().to_string();
    let mut s = Session::empty();
    s.open_drawing(room(), "room.dxf", Some(path));
    s.execute("lightbake", &json!({"quality": "draft", "texel": 500})).unwrap();
    let (png, idx) = (dir.join("room.lightmap.png"), dir.join("room.lightmap.json"));
    let before = (std::fs::read(&png).unwrap(), std::fs::read(&idx).unwrap());
    let carried = s.doc().unwrap().embedded.get("lightmap.png").cloned().unwrap();
    let held = s.state().unwrap().lightmap.clone().unwrap();
    // 600 × 500 squares a millimetre across: 600,000 triangles, more than one atlas holds even
    // at the smallest cells (524,288).
    let (nx, ny) = (600u32, 500u32);
    let vertices = (0..=ny).flat_map(|j| (0..=nx).map(move |i| Vec3::new(10_000.0 + f64::from(i), f64::from(j), 0.0))).collect();
    let faces = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let k = j * (nx + 1) + i;
            MeshFace { v: vec![k, k + 1, k + nx + 2, k + nx + 1], hidden: 0 }
        })
        .collect();
    s.doc_mut().unwrap().add(&Space::Model, Common::default(), EntityKind::Mesh(Mesh { vertices, faces, kind: MeshKind::Polyface })).unwrap();
    let e = s.execute("lightbake", &json!({"quality": "draft"})).unwrap_err().to_string();
    for says in
        ["600010 triangles", "at most 524288", "nothing was baked", "lightmap the drawing had is kept", "freeze the layers", "one level at a time"]
    {
        assert!(e.contains(says), "{says}: {e}");
    }
    // Nothing written over: beside the file, in the drawing, and held for the views.
    assert_eq!((std::fs::read(&png).unwrap(), std::fs::read(&idx).unwrap()), before);
    assert!(std::sync::Arc::ptr_eq(s.doc().unwrap().embedded.get("lightmap.png").unwrap(), &carried));
    assert!(std::sync::Arc::ptr_eq(s.state().unwrap().lightmap.as_ref().unwrap(), &held));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_lighting_file_bakes_everything_again() {
    let dir = std::env::temp_dir().join(format!("cadaddy-lightbake-ibl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let hdr = dir.join("sky.hdr");
    // A small Radiance file: flat RGBE pixels, exponent 129 (a mantissa of 128 is 1.0).
    let mut f = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
    for _ in 0..8 {
        f.extend([128, 64, 32, 129]);
    }
    std::fs::write(&hdr, f).unwrap();
    let mut s = Session::empty();
    s.open_drawing(room(), "Room", None);
    let draft = json!({"quality": "draft", "texel": 500});
    s.execute("lightbake", &draft).unwrap();
    assert_eq!(s.execute("lightbake", &draft).unwrap()["kept"], json!(5));
    // RENDERENVIRONMENT's lighting file: the sky the bake's paths see. Everything bakes again.
    s.execute("renderenvironment", &json!({ "ibl": hdr.to_string_lossy() })).unwrap();
    let r = s.execute("lightbake", &draft).unwrap();
    assert_eq!((r["baked"].clone(), r["kept"].clone()), (json!(5), json!(0)), "{r}");
    assert_eq!(s.execute("lightbake", &draft).unwrap()["kept"], json!(5));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The room closed (a ceiling, and a south wall with a window 2 m wide) as an IFC model, which
/// Walk draws from its own objects (millimetres).
fn ifc_room() -> Drawing {
    let mut d = Drawing::new_metric();
    d.sun.on = true;
    d.sun.minutes = 13 * 60;
    let v = |x: f64, y: f64, z: f64| Vec3::new(x * 1000.0, y * 1000.0, z * 1000.0);
    let quads = |qs: &[[Vec3; 4]]| {
        let vertices: Vec<Vec3> = qs.iter().flatten().copied().collect();
        let faces = (0..qs.len() as u32).map(|k| MeshFace { v: vec![4 * k, 4 * k + 1, 4 * k + 2, 4 * k + 3], hidden: 0 }).collect();
        Mesh { vertices, faces, kind: MeshKind::Polyface }
    };
    let objects = [
        ("Slab", quads(&[[v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 5.0, 0.0), v(0.0, 5.0, 0.0)]])),
        ("Covering", quads(&[[v(0.0, 0.0, 3.0), v(4.0, 0.0, 3.0), v(4.0, 5.0, 3.0), v(0.0, 5.0, 3.0)]])),
        ("Wall", quads(&[[v(4.0, 0.0, 0.0), v(4.0, 5.0, 0.0), v(4.0, 5.0, 3.0), v(4.0, 0.0, 3.0)]])),
        ("Wall", quads(&[[v(4.0, 5.0, 0.0), v(0.0, 5.0, 0.0), v(0.0, 5.0, 3.0), v(4.0, 5.0, 3.0)]])),
        ("Wall", quads(&[[v(0.0, 5.0, 0.0), v(0.0, 0.0, 0.0), v(0.0, 0.0, 3.0), v(0.0, 5.0, 3.0)]])),
        (
            "Wall",
            quads(&[
                [v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0), v(4.0, 0.0, 0.9), v(0.0, 0.0, 0.9)],
                [v(0.0, 0.0, 2.4), v(4.0, 0.0, 2.4), v(4.0, 0.0, 3.0), v(0.0, 0.0, 3.0)],
                [v(0.0, 0.0, 0.9), v(1.0, 0.0, 0.9), v(1.0, 0.0, 2.4), v(0.0, 0.0, 2.4)],
                [v(3.0, 0.0, 0.9), v(4.0, 0.0, 0.9), v(4.0, 0.0, 2.4), v(3.0, 0.0, 2.4)],
            ]),
        ),
    ];
    for (k, (class, m)) in objects.into_iter().enumerate() {
        let tag = |code: i32, value: &str| cadaddy_doc::RawTag { code, value: value.into() };
        let xdata = vec![
            tag(1001, "CADADDY_IFC"),
            tag(1000, class),
            tag(1000, &format!("0Room{k:017}")),
            tag(1000, &format!("{class} {k}")),
            tag(1000, "level:Level 1"),
            tag(1000, "elevation:0"),
        ];
        let common =
            Common { color: cadaddy_doc::color::Color::True(cadaddy_doc::color::Rgb(180, 180, 180)), xdata: xdata.into(), ..Common::default() };
        d.add(&Space::Model, common, EntityKind::Mesh(m)).unwrap();
    }
    d
}

#[test]
fn walk_finds_the_baked_light_of_every_triangle_of_the_room() {
    use cadaddy_engine::cmd::lightbake::{WalkBake, stored};
    let mut s = Session::empty();
    s.open_drawing(ifc_room(), "Room", None);
    s.execute("lightbake", &json!({"quality": "draft", "texel": 250})).unwrap();
    let d = s.doc().unwrap().clone();
    // What Walk reads: carried in the drawing.
    let map = std::sync::Arc::new(stored(&d, None).expect("the bake is carried in the drawing"));
    let walk = cadaddy_engine::cmd::ifcmodel::walk_scene(&d).unwrap();
    let wb = WalkBake::of(&d, map.clone(), walk.units_per_foot).unwrap();
    let light = wb.light(&walk);
    // Every triangle Walk draws of the room has its object's light: 6 quads and the window
    // wall's 3 more, two triangles each.
    assert_eq!((walk.owners.len(), light.lit, light.corners.len()), (18, 18, 18));
    // In the right place: the light at each triangle's middle is what the bake holds there.
    let unit = 0.005 / 0.001;
    let scene = cadaddy_render::shade::scene(&d, &Space::Model, unit, cadaddy_doc::color::Rgb(0, 0, 0));
    let baked = cadaddy_render::lightmap::Baked::of(&scene, map, &cadaddy_engine::cmd::lightbake::hashes(&d));
    for (i, tri) in walk.tris.as_chunks::<3>().0.iter().enumerate() {
        let corners = light.corners[i].unwrap();
        let mid_uv = [0, 1].map(|k| corners.iter().map(|c| c[k]).sum::<f32>() / 3.0);
        let mid =
            tri.iter().fold(Vec3::ZERO, |a, v| a + Vec3::new(f64::from(v.p[0]), f64::from(v.p[1]), f64::from(v.p[2])) * (walk.units_per_foot / 3.0));
        let n = Vec3::new(f64::from(tri[0].n[0]), f64::from(tri[0].n[1]), f64::from(tri[0].n[2]));
        // The bake's triangle there, on the side Walk's normal faces.
        let (ti, u, v, back) = scene
            .tris
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                let (e1, e2, w) = (t.p[1] - t.p[0], t.p[2] - t.p[0], mid - t.p[0]);
                let ng = e1.cross(e2);
                if (w.dot(ng) / ng.len()).abs() > 1.0 {
                    return None;
                }
                let (d11, d12, d22, w1, w2) = (e1.dot(e1), e1.dot(e2), e2.dot(e2), w.dot(e1), w.dot(e2));
                let det = d11 * d22 - d12 * d12;
                let (u, v) = ((w1 * d22 - w2 * d12) / det, (w2 * d11 - w1 * d12) / det);
                (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then_some((ti, u, v, ng.dot(n) < 0.0))
            })
            .unwrap();
        let want = baked.at(ti, u, v, back).unwrap();
        let got = light.sample(mid_uv);
        for k in 0..3 {
            assert!((want[k] - got[k]).abs() <= 1e-4 + 1e-3 * want[k], "triangle {i}: {got:?} vs the bake's {want:?}");
        }
    }
    // A wall moved since the bake has no light (the room keeps its).
    let wall = d.model.iter().nth(2).map(|e| e.handle).unwrap();
    s.execute("move", &json!({"handles": [wall.hex()], "delta": [10, 0]})).unwrap();
    let d = s.doc().unwrap().clone();
    let wb = WalkBake::of(&d, std::sync::Arc::new(stored(&d, None).unwrap()), walk.units_per_foot).unwrap();
    let walk = cadaddy_engine::cmd::ifcmodel::walk_scene(&d).unwrap();
    assert_eq!(wb.light(&walk).lit, 16);
}
