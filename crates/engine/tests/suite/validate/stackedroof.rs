//! Q6846 fix-parallel-render-lines-through-roof: the whole-building view stacks each level's
//! objects from over its own plan onto the lowest level's. An object a later step added to a
//! stacked build (roofing, parapets, furniture) stands in the stacked building already but has no
//! `stacked:` tag, and the view moved it a second time, off the building: the roof over the
//! raceway left, and a parallel render showed the conduit under it as if lying on top. What
//! already stands in the stacked building stays; what is still over its own plan moves.
//!
//! A made-up building: one storey (`L1`, its plan at the origin) and a roof level (`Roof`) whose
//! plan is drawn 500' to the right on the same sheet. The build stacked the roof level's conduit
//! (tagged `stacked:`); a later step put the roof slab over them in the stacked building
//! (untagged); a roof hatch is still over the roof level's own plan (untagged).

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook::Stacking;
use cadaddy_engine::cmd::wallgen::APP;
use cadaddy_engine::doc::color::Color;
use cadaddy_engine::doc::{Common, Drawing, EntityKind, Handle, Mesh, MeshFace, MeshKind, RawTag, Space};
use cadaddy_engine::geom::{Vec2, Vec3};
use serde_json::{Value, json};

/// Inches a foot (the drawing is in inches).
const FT: f64 = 12.0;
/// How far right of the storey's plan the roof level's plan is drawn (inches).
const ROOF_PLAN_X: f64 = 500.0 * FT;
/// The building: 50' square.
const SIDE: f64 = 50.0 * FT;
/// The roof slab's underside (12' up) and its thickness (6").
const ROOF_Z: f64 = 12.0 * FT;
const SLAB: f64 = 6.0;

/// A box from `lo` to `hi` (inches).
fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let mut vertices = Vec::new();
    for z in [lo[2], hi[2]] {
        for (x, y) in [(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])] {
            vertices.push(Vec3::new(x, y, z));
        }
    }
    let f = |v: [u32; 4]| MeshFace { v: v.to_vec(), hidden: 0 };
    let faces = vec![f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])];
    Mesh { vertices, faces, kind: MeshKind::Polyface }
}

/// A built object: the build's tags (`tags` after WALLGEN's application name), its colour.
fn put(d: &mut Drawing, layer: &str, tags: &[&str], rgb: (u8, u8, u8), m: Mesh) -> Handle {
    let mut x = vec![RawTag { code: 1001, value: APP.into() }];
    x.extend(tags.iter().map(|v| RawTag { code: 1000, value: v.to_string() }));
    if !d.layers.iter().any(|l| l.name.eq_ignore_ascii_case(layer)) {
        d.layers.push(cadaddy_engine::doc::Layer::new(layer));
    }
    let color = Color::True(cadaddy_color::Rgb(rgb.0, rgb.1, rgb.2));
    d.add(&Space::Model, Common { layer: layer.into(), color, xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap()
}

const MAGENTA: (u8, u8, u8) = (255, 0, 255);
const ORANGE: (u8, u8, u8) = (240, 130, 20);
const GREY: (u8, u8, u8) = (190, 190, 190);

/// The building, and its roof slab, conduit and hatch.
fn building() -> (Drawing, Handle, Handle, Handle) {
    let mut d = Drawing::new_imperial();
    // The storey: four exterior walls and its floor, built where its plan is.
    let t = 8.0;
    for (lo, hi) in [([0.0, 0.0], [SIDE, t]), ([SIDE - t, 0.0], [SIDE, SIDE]), ([0.0, SIDE - t], [SIDE, SIDE]), ([0.0, 0.0], [t, SIDE])] {
        put(&mut d, "A-WALL-EXTR", &["wall", "L1", "0", "type:EXTERIOR WALL"], GREY, box_mesh([lo[0], lo[1], 0.0], [hi[0], hi[1], ROOF_Z]));
    }
    put(&mut d, "A-FLOR", &["floor", "L1", "0", "type:SLAB"], GREY, box_mesh([0.0, 0.0, -SLAB], [SIDE, SIDE, 0.0]));
    // The roof level's conduit: 2" sticks 12"–24" under the roof slab, moved by the build from
    // over the roof level's plan (tagged).
    let stacked = format!("stacked:{},0", -ROOF_PLAN_X);
    let mut conduit = Handle(0);
    for k in 0..20 {
        let y = 2.0 * FT + k as f64 * 2.3 * FT;
        let z = ROOF_Z - 12.0 - (k % 3) as f64 * 6.0;
        conduit = put(
            &mut d,
            "3D-MEP-CONDUIT",
            &["mep", "Roof", "0", "system:E-BRANCH", "kind:conduit", "part:segment", "size:2", &stacked],
            MAGENTA,
            box_mesh([2.0 * FT, y - 1.0, z - 2.0], [SIDE - 2.0 * FT, y + 1.0, z]),
        );
    }
    // The roof slab a later step laid over the stacked storey (no `stacked:` tag).
    let slab = put(&mut d, "A-ROOF", &["roof", "Roof", "0"], GREY, box_mesh([0.0, 0.0, ROOF_Z], [SIDE, SIDE, ROOF_Z + SLAB]));
    // A roof hatch still over the roof level's own plan (no tag either: it moves).
    let (x, y, z) = (ROOF_PLAN_X + 20.0 * FT, 20.0 * FT, ROOF_Z + SLAB);
    let hatch = put(&mut d, "A-ROOF-HATCH", &["roof_hatch", "Roof", "0"], ORANGE, box_mesh([x, y, z], [x + 4.0 * FT, y + 4.0 * FT, z + 30.0]));
    let region = |x0: f64| json!([x0 - 10.0 * FT, -10.0 * FT, x0 + SIDE + 10.0 * FT, SIDE + 10.0 * FT]);
    let spec = json!({"levels": [
        {"name": "L1", "elevation_ft": 0.0, "height_ft": 12.0, "base": [0.0, 0.0], "region": region(0.0)},
        {"name": "Roof", "elevation_ft": 12.0, "height_ft": 10.0, "base": [ROOF_PLAN_X, 0.0], "region": region(ROOF_PLAN_X)},
    ]});
    d.building_spec = Some(spec.to_string()).into();
    (d, conduit, slab, hatch)
}

fn png_of(r: &Value) -> image::RgbaImage {
    let bytes = cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64");
    image::load_from_memory(&bytes).expect("a png").to_rgba8()
}

/// Pixels of `img` whose hue is near `rgb`'s (lit or not: the channels in the same order and
/// proportion within a third).
fn count(img: &image::RgbaImage, rgb: (u8, u8, u8)) -> usize {
    let want = [f64::from(rgb.0), f64::from(rgb.1), f64::from(rgb.2)];
    let top = want.iter().copied().fold(0.0, f64::max);
    img.pixels()
        .filter(|p| {
            let c = [f64::from(p.0[0]), f64::from(p.0[1]), f64::from(p.0[2])];
            let peak = c.iter().copied().fold(0.0, f64::max);
            peak > 60.0 && c.iter().zip(want).all(|(c, w)| (c / peak - w / top).abs() < 0.34)
        })
        .count()
}

#[test]
fn objects_already_in_the_stacked_building_are_not_moved_again() {
    let (d, conduit, slab, hatch) = building();
    let st = Stacking::of(&d);
    let o = st.offset("Roof").expect("the roof level moves");
    assert!((o - Vec2::new(-ROOF_PLAN_X, 0.0)).len() < 1e-6, "{o:?}");
    assert_eq!(st.offset("L1"), None, "the lowest level stays");
    let mv = |h: Handle| st.move_of(&d, d.model.get(h).expect("built"), "Roof");
    // Moved by the build (tagged): nothing left. Laid in the stacked building (untagged): stays.
    // Still over its own plan (untagged): its level's whole move.
    assert_eq!(mv(conduit), None);
    assert_eq!(mv(slab), None, "the roof slab already stands on the building");
    assert_eq!(mv(hatch).map(|m| (m - o).len() < 1e-6), Some(true), "{:?}", mv(hatch));
}

#[test]
fn a_parallel_render_of_the_whole_building_hides_the_conduit_under_its_roof() {
    let (d, ..) = building();
    let mut s = Session::new();
    s.open_drawing(d, "Stacked Roof", None);
    for style in ["realistic", "shaded"] {
        let r = s.execute("model.render", &json!({"style": style, "dir": [-1.0, -1.0, 0.75], "width": 640, "height": 480})).unwrap();
        let img = png_of(&r);
        let (conduit, hatch, roof) = (count(&img, MAGENTA), count(&img, ORANGE), count(&img, GREY));
        eprintln!("model.render {style} parallel: conduit {conduit} px, hatch {hatch} px, grey {roof} px ({r:.0})", r = r["projection"]);
        assert_eq!(r["projection"], json!("parallel"));
        // The slab hides every stick under it; the hatch stands on it.
        assert_eq!(conduit, 0, "{style}: the conduit under the roof shows ({conduit} px)");
        assert!(hatch > 20, "{style}: the roof hatch is moved onto the building ({hatch} px)");
    }
    // Under the roof (a section box below it) the conduit is there to see.
    let r = s
        .execute(
            "model.render",
            &json!({"style": "realistic", "dir": [-1.0, -1.0, 0.75], "width": 640, "height": 480,
                "section": {"min": [-1.0e5, -1.0e5, -100.0], "max": [1.0e5, 1.0e5, ROOF_Z - 1.0]}}),
        )
        .unwrap();
    let seen = count(&png_of(&r), MAGENTA);
    eprintln!("model.render realistic, cut under the roof: conduit {seen} px");
    assert!(seen > 200, "the conduit shows once the roof is cut away: {seen} px");
}
