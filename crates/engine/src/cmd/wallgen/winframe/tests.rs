//! Q6828: a window's body is its frame at its installed plane, not the wall's depth.

use super::super::{PlanLevel, WallGen, plan_level};
use super::*;
use cadaddy_doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::Part;

fn said(marks: &[&str], depth: Option<f64>, plane: Option<Plane>, from: Origin) -> FrameSaid {
    FrameSaid {
        marks: marks.iter().map(|m| (*m).to_string()).collect(),
        depth_in: depth,
        plane,
        from,
        source: if from == Origin::Detail { "Sheet 5".into() } else { "window cut sheet.pdf".into() },
        quote: "made-up words".into(),
    }
}

#[test]
fn a_frame_depth_and_fin_are_read_off_a_notes_words() {
    let r = rules();
    let up = |t: &str| t.to_ascii_uppercase();
    assert_eq!(depth_of(&up("3 1/4\" vinyl window frame w/ integral nailing fin"), r), Some(3.25));
    assert_eq!(depth_of(&up("WINDOW FRAME DEPTH: 3-1/4\""), r), Some(3.25));
    assert_eq!(depth_of(&up("Frame depth 4.5 in"), r), Some(4.5));
    // Feet and inches are a size, not a frame's depth; a dimension far from any depth word is
    // something else.
    assert_eq!(depth_of(&up("WINDOW FRAME 3'-6\" WIDE"), r), None);
    assert_eq!(depth_of(&up("2\" GAP AT HEAD, SEALANT EACH SIDE OF THE WINDOW AND THEN A LONG RUN OF WORDS FRAME"), r), None);
    assert_eq!(plane_of(&up("integral nailing fin over WRB"), r), Some(Plane::Sheathing));
    assert_eq!(plane_of(&up("window centered in wall"), r), Some(Plane::Centre));
    // FIN is a whole word: a finish is no fin.
    assert_eq!(plane_of(&up("WINDOW SILL FINISH PER SCHEDULE"), r), None);
    let known = vec!["W1".to_string(), "W2".to_string(), "A".to_string()];
    assert_eq!(marks_in("WINDOW TYPES W1, W2: 3 1/4\" FRAME", &known, r), ["W1", "W2"]);
    // A letter alone is a mark only after a mark word.
    assert!(marks_in("A 3 1/4\" FRAME", &known, r).is_empty());
}

#[test]
fn a_window_details_note_on_a_sheet_says_the_frame() {
    let t = |v: &str, y: f64| TextItem { value: v.into(), at: Vec2::new(10.0, y), height: 0.1, rotation: 0.0 };
    let texts = vec![
        t("TYPICAL WINDOW SILL DETAIL", 9.0),
        t("3 1/4\" VINYL WINDOW FRAME", 5.0),
        t("W/ NAILING FIN ON SHEATHING", 4.85),
        t("5/8\" GYP. BD. RETURN", 2.0),
    ];
    let got = read_sheet(&texts, "Sheet 5", &[]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].depth_in, got[0].plane, got[0].from), (Some(3.25), Some(Plane::Sheathing), Origin::Detail));
    assert!(got[0].marks.is_empty(), "a typical detail is every window's");
}

#[test]
fn an_approved_window_submittal_says_the_frame_a_sent_back_one_nothing() {
    let known = vec!["W1".to_string(), "W2".to_string()];
    let text = "PRODUCT DATA\nWindow type W2\nSeries 100 single hung\nFrame depth: 3-1/4\"\nIntegral nailing fin\n";
    let p = read_product(text, "/made/up/08 50 00 windows.pdf", &known).expect("read");
    assert_eq!((p.depth_in, p.plane, p.from), (Some(3.25), Some(Plane::Sheathing), Origin::Product));
    assert_eq!(p.marks, ["W2"]);
    assert!(read_product(&format!("REVISE AND RESUBMIT\n{text}"), "windows.pdf", &known).is_none());
    assert!(window_file("/made/up/08 50 00 - Windows.pdf") && !window_file("/made/up/26 51 00 - Lighting.pdf"));
}

#[test]
fn the_frame_comes_from_the_documents_first_its_kind_then_the_default() {
    let mut f = Frames::default();
    // Nothing said: the trade default, marked inferred with its basis.
    let d = f.frame(Some("W1"));
    assert_eq!((d.depth_in, d.plane, d.made), (3.25, Plane::Sheathing, Made::Inferred));
    assert!(d.basis.contains("assumed"), "{}", d.basis);
    // A storefront type by its row's words.
    f.rows = vec![("SF1".into(), "ALUMINUM STOREFRONT".into())];
    let sf = f.frame(Some("SF1"));
    assert_eq!((sf.depth_in, sf.plane), (4.5, Plane::Centre));
    // A typical detail, a type's own detail, an approved product.
    f.said = vec![said(&[], Some(2.5), Some(Plane::Sheathing), Origin::Detail), said(&["W2"], Some(4.0), None, Origin::Detail)];
    let w1 = f.frame(Some("W1"));
    assert_eq!((w1.depth_in, w1.plane, w1.made, w1.design.is_none()), (2.5, Plane::Sheathing, Made::Derived, true));
    assert!(w1.basis.contains("window detail Sheet 5"), "{}", w1.basis);
    assert_eq!(f.frame(Some("W2")).depth_in, 4.0, "the type's own detail before the typical one");
    f.said.push(said(&[], Some(3.25), None, Origin::Product));
    let w1 = f.frame(Some("W1"));
    assert_eq!(w1.depth_in, 3.25, "the approved product is what is installed");
    assert_eq!(w1.design.as_ref().map(|d| d.0), Some(2.5), "the detail's depth kept as the design value");
    assert_eq!(w1.plane, Plane::Sheathing);
}

// ─── The build ───────────────────────────────────────────────────────────────

/// Wall thickness, inches.
const T: f64 = 9.25;

fn push(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
    e.common.layer = layer.into();
    d.model.push(e);
}

/// A 20' × 10' room of 9 1/4" walls (inches), the south wall's outside face on y = 0, a 36"
/// opening in it at x 96–132 with glazing drawn across it. The spec's wall type `assembly` (or none),
/// its window W1 36" wide, and what the documents say of its frame.
fn planned(assembly: Option<serde_json::Value>, said: Vec<FrameSaid>) -> PlanLevel {
    let mut d = Drawing::new_imperial();
    let (w, h) = (240.0, 120.0);
    for (x0, x1) in [(0.0, 96.0), (132.0, w)] {
        push(&mut d, "A-WALL", (x0, 0.0), (x1, 0.0));
        push(&mut d, "A-WALL", (x0.max(T), T), (x1.min(w - T), T));
    }
    push(&mut d, "A-WALL", (96.0, 0.0), (96.0, T));
    push(&mut d, "A-WALL", (132.0, 0.0), (132.0, T));
    push(&mut d, "A-WALL", (0.0, h), (w, h));
    push(&mut d, "A-WALL", (T, h - T), (w - T, h - T));
    for x in [0.0, w] {
        push(&mut d, "A-WALL", (x, 0.0), (x, h));
    }
    push(&mut d, "A-WALL", (T, T), (T, h - T));
    push(&mut d, "A-WALL", (w - T, T), (w - T, h - T));
    push(&mut d, "A-GLAZ", (96.0, T / 2.0), (132.0, T / 2.0));
    let rules: cadaddy_walk3d::Rules = serde_json::from_value(serde_json::json!({
        "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 9.5, "ceiling_ft": 8, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "kind": "wall"}]
    }))
    .expect("rules");
    let mut wt = serde_json::json!({"name": "EXT", "thickness_in": T});
    if let Some(a) = assembly {
        wt["assembly"] = a;
    }
    let mut sp = BuildingSpec {
        layers: serde_json::from_value(serde_json::json!([{"layer": "A-WALL", "role": "wall", "wall_type": "EXT"}])).expect("layers"),
        wall_types: vec![serde_json::from_value(wt).expect("wall type")],
        ..BuildingSpec::default()
    };
    sp.schedule.rows = serde_json::from_value(serde_json::json!([{"kind": "window", "mark": "W1", "width_in": 36, "height_in": 48}])).expect("rows");
    WindowFrames { said }.store(&mut sp);
    let level = rules.levels[0].clone();
    let g = WallGen { rules, auto: false, slab_ft: 0.0, layers: None, spec: Some(sp) };
    let mut notes = Vec::new();
    let pl = plan_level(&d, &g, &level, 12.0, &mut notes);
    assert_eq!(pl.leaves.iter().filter(|l| l.window).count(), 1, "{notes:?}");
    pl
}

/// The window's body across its wall (y, inches: from, to) and its build tags.
fn body(pl: &PlanLevel) -> ((f64, f64), Vec<String>) {
    let ms = pl.meshes();
    let (_, m, _, tags, _) = ms.iter().find(|(p, ..)| *p == Part::Glass).expect("a window");
    let ys = m.vertices.iter().map(|v| v.y);
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    ((r(ys.clone().fold(f64::INFINITY, f64::min)), r(ys.fold(f64::NEG_INFINITY, f64::max))), tags.clone())
}

/// A wall type of 9 1/4": siding 1 1/4", furring 3/4", 1/2" sheathing, 2x6 studs, two layers
/// of 5/8" board inside.
fn layered() -> serde_json::Value {
    let l = |m: &str, t: f64, side: &str, cat: &str| serde_json::json!({"material": m, "thickness_in": t, "side": side, "category": cat});
    serde_json::json!({"layers": [
        l("siding", 1.25, "side1", "cladding"),
        l("furring", 0.75, "side1", "furring"),
        l("sheathing", 0.5, "side1", "sheathing"),
        l("2x6 studs", 5.5, "core", "framing"),
        l("5/8 board", 0.625, "side2", "board"),
        l("5/8 board", 0.625, "side2", "board"),
    ]})
}

/// Q6828: a 9 1/4" wall whose window detail gives a 3 1/4" frame with its fin on the sheathing:
/// the window's body is 3 1/4" deep, its outer face on the sheathing's face (2" in from the
/// outside face: the siding and furring), not the wall's whole depth. Before, it spanned the
/// wall and its casings (y −0.75 to 10.0, 10 3/4" deep).
#[test]
fn a_windows_body_is_its_detailed_frame_at_the_sheathing_plane() {
    let detail = said(&[], Some(3.25), Some(Plane::Sheathing), Origin::Detail);
    let ((y0, y1), tags) = body(&planned(Some(layered()), vec![detail]));
    assert!(((y1 - y0) - 3.25).abs() <= 0.125, "body {y0}..{y1}: {tags:?}");
    assert!((y0 - 2.0).abs() <= 0.125, "outer face on the sheathing: {y0}");
    assert!(tags.iter().any(|t| t == "frame_depth:3.25") && tags.iter().any(|t| t == "frame_plane:sheathing"), "{tags:?}");
    assert!(tags.iter().any(|t| t == "frame_status:derived"), "{tags:?}");
    assert!(tags.iter().any(|t| t.starts_with("frame_basis:window detail Sheet 5")), "{tags:?}");
}

/// Nothing documents the frame: the stated default (3 1/4", fin on the sheathing), marked
/// inferred with its basis; a wall type with no layers puts the fin at the wall's outside face.
#[test]
fn an_undocumented_window_takes_the_stated_default_with_its_basis() {
    let ((y0, y1), tags) = body(&planned(Some(layered()), Vec::new()));
    assert_eq!((y0, y1), (2.0, 5.25), "{tags:?}");
    assert!(tags.iter().any(|t| t == "frame_status:inferred"), "{tags:?}");
    assert!(tags.iter().any(|t| t.starts_with("frame_basis:assumed")), "{tags:?}");
    let ((y0, y1), tags) = body(&planned(None, Vec::new()));
    assert_eq!((y0, y1), (0.0, 3.25), "{tags:?}");
    assert!(tags.iter().any(|t| t.contains("no layers")), "{tags:?}");
}

/// A window in a wall with no outside found (no wall beyond either face: a lone wall) is
/// centred in it, the default frame's depth.
#[test]
fn a_window_with_no_outside_is_centred() {
    let parts = super::super::wall_with_window(Vec2::new(0.0, 0.0), Vec2::new(240.0, 0.0), T, 100.0, (96.0, 132.0, 24.0, 72.0));
    let (_, m) = parts.iter().find(|(p, _)| *p == "window").expect("a window");
    let (y0, y1) = m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.y), b.max(v.y)));
    assert!((y0 + y1).abs() <= 0.01 && ((y1 - y0) - 3.25).abs() <= 0.01, "{y0}..{y1}");
}

/// The approved product's depth over the detail's: the product built, the detail's depth kept
/// as the design value (a correction with its reason).
#[test]
fn an_approved_products_depth_is_built_the_details_kept_as_design() {
    let saids = vec![said(&[], Some(2.5), Some(Plane::Sheathing), Origin::Detail), said(&["W1"], Some(3.25), None, Origin::Product)];
    let pl = planned(Some(layered()), saids);
    let ((y0, y1), _) = body(&pl);
    assert_eq!((y0, y1), (2.0, 5.25));
    let ms = pl.meshes();
    let fix = ms.iter().find(|(p, ..)| *p == Part::Glass).and_then(|(.., f)| f.clone()).expect("a correction");
    assert_eq!((fix.key.as_str(), fix.design.as_str(), fix.corrected.as_str()), ("frame_depth", "2.500", "3.250"));
}
