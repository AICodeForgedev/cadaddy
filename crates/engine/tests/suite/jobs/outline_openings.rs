//! Q6924: an outline element (a slab, pour, floor, ceiling or roof) takes openings. A slab on
//! grade over an elevator pit, a floor deck at a stair well and a shaft: `element.add` takes
//! `holes` (closed inner outlines) and builds the body and its area and volume less them;
//! `element.edit` adds openings (by outline, or cut round another element: a shaft, a pit, a
//! closed polyline drawn round a stair) and fills them back in, in place, so the element keeps
//! its handle, its properties and its takeoff line. Area = outer less the openings, and a point
//! inside an opening is not inside the body.

use cadaddy_engine::Session;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, LwPolyline, props};
use cadaddy_engine::geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

/// A one-level model (inches) with a closed polyline drawn round a stair well at (40, 20) ft,
/// 10 x 20 ft.
fn session() -> (Session, String) {
    let mut d = Drawing::new_imperial();
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let v = |x: f64, y: f64| PolyVertex { p: Vec2::new(x * 12.0, y * 12.0), ..PolyVertex::default() };
    let pl = LwPolyline {
        vertices: vec![v(40.0, 20.0), v(50.0, 20.0), v(50.0, 40.0), v(40.0, 40.0)],
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    };
    let mut e = Entity::new(h, EntityKind::LwPolyline(pl));
    e.common.layer = "A-FLOR-OPNG".into();
    d.model.push(e);
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let sp = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]},
                   {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    (s, h.hex())
}

fn entity(s: &Session, h: &str) -> Entity {
    let d = s.doc().expect("doc");
    (**d.model.get(Handle::parse_hex(h).expect("hex")).unwrap_or_else(|| panic!("{h} is in the model"))).clone()
}

fn prop(s: &Session, h: &str, k: &str) -> String {
    props::read(&entity(s, h).common.xdata).get(k).map(props::Prop::text).unwrap_or_default()
}

fn num(s: &Session, h: &str, k: &str) -> f64 {
    prop(s, h, k).parse().unwrap_or(f64::NAN)
}

/// The body's upward faces seen from above (plan triangles, drawing units).
fn tops(s: &Session, h: &str) -> Vec<[Vec2; 3]> {
    let e = entity(s, h);
    let EntityKind::Mesh(m) = &e.kind else { panic!("{h} is a mesh") };
    let mut out = Vec::new();
    for f in &m.faces {
        let p: Vec<_> = f.v.iter().filter_map(|i| m.vertices.get(*i as usize)).collect();
        for k in 1..p.len().saturating_sub(1) {
            let (a, b, c) = (p[0], p[k], p[k + 1]);
            let up = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if up > 1e-9 {
                out.push([Vec2::new(a.x, a.y), Vec2::new(b.x, b.y), Vec2::new(c.x, c.y)]);
            }
        }
    }
    out
}

/// Plan area of the body's top, square feet (the model is in inches).
fn top_sf(s: &Session, h: &str) -> f64 {
    tops(s, h).iter().map(|[a, b, c]| (*b - *a).cross(*c - *a) / 2.0).sum::<f64>() / 144.0
}

/// Whether a plan point (feet) is under the body's top.
fn covered(s: &Session, h: &str, x: f64, y: f64) -> bool {
    let q = Vec2::new(x * 12.0, y * 12.0);
    tops(s, h).iter().any(|[a, b, c]| {
        let side = |u: Vec2, v: Vec2| (v - u).cross(q - u);
        side(*a, *b) >= 0.0 && side(*b, *c) >= 0.0 && side(*c, *a) >= 0.0
    })
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

fn handle(v: &Value) -> String {
    v["element"]["handle"].as_str().expect("handle").to_string()
}

/// The takeoff line counting `h`: its area.
fn takeoff_sf(s: &mut Session, h: &str) -> f64 {
    let t = s.execute("bim.takeoff", &json!({"group_by": "level", "keep": false})).expect("takeoff");
    let line = t["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["elements"].as_array().is_some_and(|e| e.iter().any(|x| x.as_str() == Some(h))))
        .unwrap_or_else(|| panic!("{h} on a takeoff line: {t}"));
    line["area_sf"].as_f64().or_else(|| line["qty"].as_f64()).unwrap_or(f64::NAN)
}

#[test]
fn a_pour_over_a_pit_is_built_less_the_pit() {
    // The finding's repro: a 600 x 400 in pour with a 100 x 80 in pit at (250, 160).
    let (mut s, _) = session();
    let pit = [[250, 160], [350, 160], [350, 240], [250, 240]];
    let r = s
        .execute(
            "element.add",
            &json!({"family": "pour", "level": "L1", "unit": "in", "points": [[0, 0], [600, 0], [600, 400], [0, 400]], "size_in": [4], "holes": [pit]}),
        )
        .expect("pour");
    let h = handle(&r);
    let (outer, hole) = (600.0 * 400.0 / 144.0, 100.0 * 80.0 / 144.0);
    assert!(near(num(&s, &h, "area_sf"), outer - hole), "area = outer - pit: {}", prop(&s, &h, "area_sf"));
    assert!(near(num(&s, &h, "gross_area_sf"), outer) && near(num(&s, &h, "openings_area_sf"), hole), "gross and openings beside it");
    assert_eq!(prop(&s, &h, "openings"), "1");
    assert!(near(num(&s, &h, "volume_cf"), (outer - hole) * 4.0 / 12.0), "volume less the pit: {}", prop(&s, &h, "volume_cf"));
    assert!(near(top_sf(&s, &h), outer - hole), "the body's top is the outline less the pit: {}", top_sf(&s, &h));
    assert!(!covered(&s, &h, 300.0 / 12.0, 200.0 / 12.0), "the pit's middle is not in the pour");
    assert!(covered(&s, &h, 100.0 / 12.0, 100.0 / 12.0), "the rest of the pour is");
    assert_eq!(r["element"]["holes"].as_array().map(Vec::len), Some(1), "{r}");
    // A floor slab on the next level with two openings: its takeoff line is its net area.
    let w1 = [[2, 2], [8, 2], [8, 12], [2, 12]];
    let w2 = [[30, 2], [36, 2], [36, 8], [30, 8]];
    let r = s
        .execute(
            "element.add",
            &json!({"family": "floor", "level": "L2", "unit": "ft", "points": [[0, 0], [60, 0], [60, 30], [0, 30]], "holes": [w1, w2]}),
        )
        .expect("floor");
    let f = handle(&r);
    assert!(near(num(&s, &f, "area_sf"), 1800.0 - 60.0 - 36.0), "{}", prop(&s, &f, "area_sf"));
    assert!(near(takeoff_sf(&mut s, &f), 1704.0), "the takeoff counts the net area");
}

#[test]
fn openings_are_cut_and_filled_in_place() {
    let (mut s, stair) = session();
    let r = s
        .execute(
            "element.add",
            &json!({"family": "floor", "level": "L2", "unit": "ft", "points": [[0, 0], [60, 0], [60, 60], [0, 60]], "size_in": [6]}),
        )
        .expect("floor");
    let f = handle(&r);
    assert!(near(num(&s, &f, "area_sf"), 3600.0) && prop(&s, &f, "openings").is_empty());
    s.execute("bim.props.set", &json!({"handle": f, "key": "deck_type", "value": "Composite"})).expect("a property set since");
    // A shaft placed as a piece of its own, and the stair well's polyline: each cuts its outline.
    let shaft =
        s.execute("element.add", &json!({"family": "shaft", "level": "L2", "unit": "ft", "at": [10, 50], "size_in": [72, 96, 120]})).expect("shaft");
    let shaft = handle(&shaft);
    let e = s.execute("element.edit", &json!({"handle": f, "cut_by": [stair, shaft]})).expect("cut");
    assert_eq!(handle(&e), f, "edited in place");
    assert!(near(num(&s, &f, "area_sf"), 3600.0 - 200.0 - 48.0), "less the stair well and the shaft: {}", prop(&s, &f, "area_sf"));
    assert!(!covered(&s, &f, 45.0, 30.0) && !covered(&s, &f, 10.0, 50.0) && covered(&s, &f, 20.0, 20.0));
    assert_eq!(prop(&s, &f, "deck_type"), "Composite", "its properties stay");
    assert!(near(takeoff_sf(&mut s, &f), 3352.0), "its takeoff line follows");
    // One more by outline; then the stair well filled back in, then all of them.
    s.execute("element.edit", &json!({"handle": f, "unit": "ft", "add_holes": [[[20, 2], [22, 2], [22, 4], [20, 4]]]})).expect("add");
    assert_eq!(prop(&s, &f, "openings"), "3");
    assert!(near(num(&s, &f, "area_sf"), 3348.0));
    s.execute("element.edit", &json!({"handle": f, "unit": "ft", "remove_holes": [[45, 30]]})).expect("fill");
    assert!(near(num(&s, &f, "area_sf"), 3548.0) && covered(&s, &f, 45.0, 30.0), "{}", prop(&s, &f, "area_sf"));
    s.execute("element.edit", &json!({"handle": f, "holes": []})).expect("clear");
    assert!(near(num(&s, &f, "area_sf"), 3600.0) && near(top_sf(&s, &f), 3600.0));
    assert!(prop(&s, &f, "openings").is_empty() && prop(&s, &f, "gross_area_sf").is_empty(), "no stale opening values");
}

#[test]
fn openings_move_with_their_element_and_stay_through_rebuilds() {
    let (mut s, _) = session();
    let r = s
        .execute(
            "element.add",
            &json!({"family": "ceiling", "level": "L1", "unit": "ft", "points": [[0, 0], [20, 0], [20, 10], [0, 10]], "holes": [[[4, 4], [6, 4], [6, 6], [4, 6]]]}),
        )
        .expect("ceiling with a hatch");
    let c = handle(&r);
    assert!(near(num(&s, &c, "area_sf"), 196.0));
    s.execute("element.move", &json!({"handle": c, "delta_ft": [100, 0]})).expect("move");
    assert!(!covered(&s, &c, 105.0, 5.0) && covered(&s, &c, 102.0, 2.0), "the hatch moved with it");
    s.execute("model.build", &json!({"force": true})).expect("rebuild");
    assert!(near(num(&s, &c, "area_sf"), 196.0) && !covered(&s, &c, 105.0, 5.0), "kept through a rebuild");
    // Copies side by side carry their openings too.
    let r = s
        .execute(
            "element.add",
            &json!({"family": "roof", "level": "L2", "unit": "ft", "points": [[0, 0], [10, 0], [10, 10], [0, 10]], "holes": [[[4, 4], [6, 4], [6, 6], [4, 6]]], "repeat": {"count": 2, "spacing_in": 240, "direction": [1, 0]}}),
        )
        .expect("roofs");
    let two = r["elements"][1].as_str().expect("second").to_string();
    assert!(!covered(&s, &two, 25.0, 5.0) && covered(&s, &two, 22.0, 2.0));
}

#[test]
fn bad_openings_are_refused() {
    let (mut s, stair) = session();
    let slab = |holes: Value| json!({"family": "slab", "level": "L1", "unit": "ft", "points": [[0, 0], [20, 0], [20, 10], [0, 10]], "holes": holes});
    for p in [
        slab(json!([[[30, 30], [31, 30], [31, 31]]])),
        slab(json!([[[-1, -1], [21, -1], [21, 11], [-1, 11]]])),
        slab(json!([[[1, 1], [2, 1]]])),
        slab(json!([[[1, 1], [2, 1], [3, 1]]])),
        slab(json!([[[1, 1], [3, 1], [3, 3], [1, 3]], [[1.5, 1.5], [2, 1.5], [2, 2]]])),
        slab(json!("pit")),
        json!({"family": "joist", "level": "L1", "unit": "ft", "start": [0, 0], "end": [10, 0], "holes": [[[1, 1], [2, 1], [2, 2]]]}),
        json!({"family": "slab", "level": "L1", "unit": "ft", "points": [[0, 0], [20, 0], [20, 10], [0, 10]], "cut_by": ["FFFFFF"]}),
        json!({"family": "slab", "level": "L1", "unit": "ft", "points": [[0, 0], [20, 0], [20, 10], [0, 10]], "cut_by": [stair]}),
    ] {
        assert!(s.execute("element.add", &p).is_err(), "refused: {p}");
    }
    let r = s.execute("element.add", &slab(json!([[[1, 1], [3, 1], [3, 3], [1, 3]]]))).expect("slab");
    let h = handle(&r);
    assert!(s.execute("element.edit", &json!({"handle": h, "unit": "ft", "remove_holes": [[10, 8]]})).is_err(), "no opening there");
    assert!(near(num(&s, &h, "area_sf"), 196.0), "a refused edit changes nothing");
}
