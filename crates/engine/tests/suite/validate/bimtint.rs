//! The Systems view's see-through branch work (Q6695): each role draws at its own opacity and
//! tint from the view rules, so a dense branch field is a pale see-through tint of its system's
//! colour over the mains below it, while mains and equipment stay solid and strong. A made-up
//! one-storey building (`sample::bim_building`) with its MEP replaced by one panel, one feeder,
//! 200 branch conduits packed in a ceiling and a supply duct main running under them.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::bimlook;
use cadaddy_engine::cmd::wallgen::{APP, made_as};
use cadaddy_engine::doc::{Common, Drawing, EntityKind, Mesh, MeshFace, MeshKind, RawTag, Space, Transparency};
use cadaddy_engine::geom::{Vec2, Vec3};
use serde_json::json;

/// Inches a foot (the sample is in inches).
const FT: f64 = 12.0;

/// A box on the centreline `a`–`b` (feet), `t` inches thick, from `z0` to `z1` (feet).
fn run_box(a: [f64; 2], b: [f64; 2], t: f64, z0: f64, z1: f64) -> Mesh {
    let (a, b) = (Vec2::new(a[0] * FT, a[1] * FT), Vec2::new(b[0] * FT, b[1] * FT));
    let u = (b - a) * (1.0 / a.dist(b));
    let n = u.perp() * (t / 2.0);
    let mut vertices = Vec::new();
    for z in [z0 * FT, z1 * FT] {
        for p in [a - n, b - n, b + n, a + n] {
            vertices.push(Vec3::new(p.x, p.y, z));
        }
    }
    let f = |v: [u32; 4]| MeshFace { v: v.to_vec(), hidden: 0 };
    let faces = vec![f([3, 2, 1, 0]), f([4, 5, 6, 7]), f([0, 1, 5, 4]), f([1, 2, 6, 5]), f([2, 3, 7, 6]), f([3, 0, 4, 7])];
    Mesh { vertices, faces, kind: MeshKind::Polyface }
}

fn mep(d: &mut Drawing, kind: &str, part: &str, system: &str, size: &str, more: &[&str], m: Mesh) {
    let mut x = vec![RawTag { code: 1001, value: APP.into() }];
    for v in ["mep", "L1", "0", &format!("system:{system}"), &format!("kind:{kind}"), &format!("part:{part}"), &format!("size:{size}")]
        .into_iter()
        .chain(more.iter().copied())
    {
        x.push(RawTag { code: 1000, value: v.to_string() });
    }
    let layer = format!("3D-MEP-{}", kind.to_ascii_uppercase());
    if !d.layers.iter().any(|l| l.name.eq_ignore_ascii_case(&layer)) {
        d.layers.push(cadaddy_engine::doc::Layer::new(&layer));
    }
    d.add(&Space::Model, Common { layer: layer.as_str().into(), xdata: x.into(), ..Common::default() }, EntityKind::Mesh(m)).unwrap();
}

/// How many branch runs the ceiling holds, how far apart (feet) and where the field starts.
const BRANCHES: usize = 200;
const PITCH_FT: f64 = 1.0 / 12.0;
const FIELD_Y0: f64 = 24.0;
/// The duct main's centreline (x, feet), from y 6 to y 58 under the field.
const DUCT_X: f64 = 17.0;

/// One storey with only these systems: a panel, a 2 in feeder (y 50), 200 3/4 in branch
/// conduits 1 in apart in the ceiling (y 24 … 40.6, x 2 … 32) and a 24 in supply duct main
/// a foot below them, across the field.
fn building() -> Session {
    let mut d = cadaddy_engine::sample::bim_building(1, 2);
    let old: Vec<_> = d.model.iter().filter(|e| made_as(e).as_deref() == Some("mep")).map(|e| e.handle).collect();
    for h in old {
        d.remove_entity(h);
    }
    mep(&mut d, "equipment", "equipment:panel", "", "", &["tag:LP-1", "title:PANEL"], run_box([4.0, 46.0], [7.0, 46.0], 6.0, 1.0, 6.0));
    mep(&mut d, "conduit", "segment", "E-FEEDER", "2", &[], run_box([5.0, 50.0], [32.0, 50.0], 2.0, 10.0, 10.17));
    for k in 0..BRANCHES {
        let y = FIELD_Y0 + PITCH_FT * k as f64;
        mep(&mut d, "conduit", "segment", "E-BRANCH", "0.75", &[], run_box([2.0, y], [32.0, y], 0.75, 10.0, 10.06));
    }
    mep(&mut d, "duct", "segment", "SA", "24x12", &["duct_type:supply"], run_box([DUCT_X, 6.0], [DUCT_X, 58.0], 24.0, 8.0, 9.0));
    let mut s = Session::new();
    s.open_drawing(d, "Sample Building", None);
    s.execute("bim.view", &json!({"view": "systems", "switches": {"branches": true}})).unwrap();
    s
}

/// The picture's size: about 3 in of building a pixel, the scale of a whole floor on a screen.
const SIZE: u32 = 260;

/// The building from above.
fn top(s: &mut Session) -> image::RgbaImage {
    let r = s.execute("model.render", &json!({"width": SIZE, "height": SIZE, "dir": [0.0, 0.0, 1.0], "ghost": true})).unwrap();
    let b = cadaddy_engine::cmd::file::base64_decode(r["png"].as_str().expect("a png")).expect("base64");
    if let Ok(path) = std::env::var("BIMTINT_PNG") {
        std::fs::write(path, &b).unwrap();
    }
    image::load_from_memory(&b).expect("a png").to_rgba8()
}

fn rgb(p: &image::Rgba<u8>) -> [i32; 3] {
    [i32::from(p.0[0]), i32::from(p.0[1]), i32::from(p.0[2])]
}

/// Electrical power's orange (red over blue), tinted or not (the shell's ghost is bluish).
fn orange(p: &image::Rgba<u8>) -> bool {
    let [r, _, b] = rgb(p);
    r > b + 15
}

/// The supply duct's blue (blue well over red).
fn blue(p: &image::Rgba<u8>) -> bool {
    let [r, _, b] = rgb(p);
    b > r + 40
}

/// How strongly coloured a pixel is.
fn chroma(p: &image::Rgba<u8>) -> i32 {
    let c = rgb(p);
    c.iter().max().unwrap() - c.iter().min().unwrap()
}

/// What the picture shows of the field and the systems around it.
#[derive(Debug)]
struct Read {
    /// How many rows the field takes (the longest stretch of rows mostly orange).
    field_rows: u32,
    /// The share of the duct's pixels under the middle of the field that read blue.
    duct_through: f64,
    /// The field's middle chroma away from the duct.
    field_chroma: i32,
    /// The strongest orange outside the field (the feeder and the panel).
    mains_chroma: i32,
}

fn read(img: &image::RgbaImage) -> Read {
    let (w, h) = (img.width(), img.height());
    let mostly_orange = |y: u32| (0..w).filter(|x| orange(img.get_pixel(*x, y))).count() as f64 > 0.3 * f64::from(w);
    let (mut best, mut at) = ((0, 0), None::<u32>);
    for y in 0..=h {
        match (y < h && mostly_orange(y), at) {
            (true, None) => at = Some(y),
            (false, Some(a)) => {
                if y - a > best.1 - best.0 {
                    best = (a, y);
                }
                at = None;
            }
            _ => {}
        }
    }
    let field = best;
    assert!(field.1 - field.0 > 30, "the branch field reads as a band of rows: {field:?}");
    let outside = |y: u32| y + 3 < field.0 || y > field.1 + 3;
    let cols: Vec<u32> = (0..w).filter(|x| (0..h).filter(|y| outside(*y) && blue(img.get_pixel(*x, *y))).count() > 20).collect();
    assert!(!cols.is_empty(), "the duct shows outside the field");
    let duct_x = cols[cols.len() / 2];
    let (m0, m1) = (field.0 + (field.1 - field.0) / 4, field.1 - (field.1 - field.0) / 4);
    let under: Vec<&image::Rgba<u8>> = (m0..m1).map(|y| img.get_pixel(duct_x, y)).collect();
    let duct_through = under.iter().filter(|p| blue(p)).count() as f64 / under.len() as f64;
    // The field away from the duct: a column a quarter of the way in from the field's left.
    let xs: Vec<u32> = (0..w).filter(|x| orange(img.get_pixel(*x, (m0 + m1) / 2))).collect();
    let fx = xs[xs.len() / 4];
    let mut field_px: Vec<i32> = (m0..m1).map(|y| chroma(img.get_pixel(fx, y))).collect();
    field_px.sort_unstable();
    let field_chroma = field_px[field_px.len() / 2];
    let mains_chroma = (0..h)
        .filter(|y| outside(*y))
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| img.get_pixel(x, y))
        .filter(|p| orange(p))
        .map(chroma)
        .max()
        .unwrap_or(0);
    Read { field_rows: field.1 - field.0, duct_through, field_chroma, mains_chroma }
}

/// The finding's reproduction: 200 branch runs in a ceiling over a duct main drew as one opaque
/// orange block in the mains' own colour, hiding the duct under it. Now the branch field is a
/// pale see-through tint: the duct main reads through it, the field is clearly paler than the
/// feeder and the panel, and still reads as a field.
#[test]
fn branch_work_is_a_pale_see_through_tint_over_solid_mains_and_equipment() {
    let mut s = building();
    let img = top(&mut s);
    let r = read(&img);
    eprintln!("{r:?}");
    assert!(r.duct_through >= 0.8, "the duct main reads through the branch field: {r:?}");
    assert!(f64::from(r.field_chroma) < 0.6 * f64::from(r.mains_chroma), "branch work paler than the mains and equipment: {r:?}");
    assert!(r.field_chroma >= 20, "the branch field still reads: {r:?}");
    assert!(r.field_rows >= 50, "the whole field reads (about 17 ft at 4 px a foot): {r:?}");
    assert!(r.mains_chroma >= 150, "the feeder and the panel in strong colour: {r:?}");
}

/// The opacities and tints are rules (bim.view.rules): by role (main solid and full colour,
/// branch 0.35 and half way to white, devices and equipment solid), and a palette row can
/// override them for every role or for the roles it names.
#[test]
fn role_and_palette_row_opacity_and_tint_are_project_rules() {
    let mut s = building();
    let r = s.execute("bim.view.rules", &json!({})).unwrap();
    let rules = &r["rules"];
    assert_eq!(rules["systems_opacity"], json!({"main": 1.0, "branch": 0.35, "device": 1.0, "equipment": 1.0}), "{r}");
    assert_eq!(rules["systems_tint"], json!({"main": 0.0, "branch": 0.5, "device": 0.0, "equipment": 0.0}), "{r}");
    let default = read(&top(&mut s));
    // Branch work solid and in full colour again: the field hides the duct, as before the fix.
    s.execute("bim.view.rules", &json!({"rules": {"systems_opacity": {"branch": 1}, "systems_tint": {"branch": 0}}})).unwrap();
    let solid = read(&top(&mut s));
    assert!(solid.duct_through < 0.2, "a solid field hides the duct: {default:?} → {solid:?}");
    assert!(solid.field_chroma > default.field_chroma, "full colour: {default:?} → {solid:?}");
    // A palette row's own value for the roles it names, over the role's: electrical power's
    // branch work see-through again.
    let mut rows = rules["systems_palette"].clone();
    for row in rows.as_array_mut().unwrap() {
        if row["key"] == "electrical_power" {
            row["opacity"] = json!({"branch": 0.35});
            row["tint"] = json!(0.5);
        }
    }
    s.execute("bim.view.rules", &json!({"rules": {"systems_palette": rows}})).unwrap();
    let row = read(&top(&mut s));
    assert!(row.duct_through >= 0.8, "the row's own opacity: {solid:?} → {row:?}");
    // A row's single number counts for every role: the feeder pales too.
    let mut rows = rules["systems_palette"].clone();
    for row in rows.as_array_mut().unwrap() {
        if row["key"] == "electrical_power" {
            row["tint"] = json!(0.8);
        }
    }
    s.execute("bim.view.rules", &json!({"rules": {"systems_palette": rows}})).unwrap();
    let pale = read(&top(&mut s));
    assert!(pale.mains_chroma < solid.mains_chroma - 60, "the row's tint for every role: {solid:?} → {pale:?}");
    // Wrong shapes are refused; an agent sets them too.
    assert!(s.execute("bim.view.rules", &json!({"rules": {"systems_opacity": {"branch": "clear"}}})).is_err());
    let r = s.execute_agent("bim.view.rules", &json!({"rules": {"systems_opacity": {"device": 0.5}, "systems_tint": {"main": 0.1}}})).unwrap();
    assert_eq!(r["rules"]["systems_opacity"]["device"], json!(0.5), "{r}");
    assert_eq!(r["rules"]["systems_opacity"]["branch"], json!(0.35), "a project names only the roles it changes: {r}");
    assert_eq!(r["rules"]["systems_tint"]["main"], json!(0.1), "{r}");
}

/// What carries the look: each painted branch run has its tinted colour, a see-through
/// material of that colour and opacity, and the matching object transparency (its edges take
/// it); the feeder, the duct main and the panel stay solid in full palette colour.
#[test]
fn branch_runs_carry_their_tint_and_opacity_mains_and_equipment_stay_solid() {
    let mut s = building();
    let rules = s.execute("bim.view.rules", &json!({})).unwrap()["rules"].clone();
    let palette = |k: &str| -> [u8; 3] {
        let row = rules["systems_palette"].as_array().unwrap().iter().find(|r| r["key"] == k).unwrap();
        serde_json::from_value::<[u8; 3]>(row["rgb"].clone()).unwrap()
    };
    let power = palette("electrical_power");
    let pale = power.map(|c| (f64::from(c) + (255.0 - f64::from(c)) * 0.5).round() as u8);
    let d = bimlook::display(s.doc().unwrap()).expect("the Systems view");
    let true_rgb = |e: &cadaddy_engine::doc::Entity| match e.common.color {
        cadaddy_engine::doc::color::Color::True(c) => Some([c.0, c.1, c.2]),
        _ => None,
    };
    let (mut branches, mut solid) = (0, 0);
    for e in d.model.iter().filter(|e| made_as(e).as_deref() == Some("mep")) {
        let system = bimlook::made_tag(e, "system").unwrap_or("");
        let material: Option<&str> = e.common.material.as_deref();
        if system == "E-BRANCH" {
            assert_eq!(true_rgb(e), Some(pale), "a branch run half way to white");
            assert_eq!(e.common.transparency, Transparency::Percent(65), "a branch run 35 % opaque");
            let m = d.materials.iter().find(|m| Some(m.name.as_str()) == material).expect("a see-through material");
            assert!((m.opacity - 0.35).abs() < 1e-9, "{m:?}");
            assert_eq!([m.color.0, m.color.1, m.color.2], pale);
            branches += 1;
        } else {
            assert_eq!(material, None, "{system}: solid");
            assert_eq!(e.common.transparency, Transparency::ByLayer, "{system}: solid");
            let want = if system == "SA" { palette("supply_air") } else { power };
            assert_eq!(true_rgb(e), Some(want), "{system}: its palette colour");
            solid += 1;
        }
    }
    assert_eq!((branches, solid), (BRANCHES, 3));
}
