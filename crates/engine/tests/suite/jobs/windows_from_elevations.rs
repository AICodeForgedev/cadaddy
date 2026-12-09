//! A scheduled window type no plan places, drawn only on an exterior elevation (above the plan's
//! cut, a clerestory over a service window), is built where the elevation draws it (Q6929): cut
//! into the outermost wall of the elevation's facade at the distance from the facade's left end
//! (as seen from outside) and the sill the elevation draws, its size the schedule's, its basis
//! "from the elevation" (derived). An elevation whose facade is not the plan's is not placed, and
//! a type the plans already build enough of gets no second window.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn line(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    let p = |(x, y): (f64, f64)| Vec3 { x: x * 12.0, y: y * 12.0, z: 0.0 };
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: p(a), b: p(b) }));
    e.common.layer = "A-WALL".into();
    d.model.push(e);
}

/// A 30' × 14' building of 6" walls (feet), 14' high, with a 4' service window drawn in its
/// north wall (x 14–18, jambs and glazing) tagged S1. `rows`: the window schedule's rows;
/// `elevations`: the windows the exterior elevations draw (`trades.elevation_windows`). Built
/// and its properties filled.
fn building(rows: Value, elevations: Value) -> (Session, Value) {
    building_high(rows, elevations, 14.0)
}

/// [`building`], its storey `height_ft` high.
fn building_high(rows: Value, elevations: Value, height_ft: f64) -> (Session, Value) {
    building_box(rows, elevations, height_ft, 14.0)
}

/// [`building_high`], the building `depth_ft` deep (north to south) instead of 14'.
fn building_box(rows: Value, elevations: Value, height_ft: f64, depth_ft: f64) -> (Session, Value) {
    let n = depth_ft;
    let mut d = Drawing::new_imperial();
    // The north wall's faces, broken at the service window.
    for y in [n, n - 0.5] {
        let (x0, x1) = if y == n { (0.0, 30.0) } else { (0.5, 29.5) };
        line(&mut d, (x0, y), (14.0, y));
        line(&mut d, (18.0, y), (x1, y));
    }
    line(&mut d, (14.0, n - 0.5), (14.0, n));
    line(&mut d, (18.0, n - 0.5), (18.0, n));
    for (a, b) in [((0., n), (0., 0.)), ((0., 0.), (30., 0.)), ((30., 0.), (30., n))] {
        line(&mut d, a, b);
    }
    for (a, b) in [((0.5, n - 0.5), (0.5, 0.5)), ((0.5, 0.5), (29.5, 0.5)), ((29.5, 0.5), (29.5, n - 0.5))] {
        line(&mut d, a, b);
    }
    for y in [n - 0.3, n - 0.2] {
        let h = Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3 { x: 168.0, y: y * 12.0, z: 0.0 }, b: Vec3 { x: 216.0, y: y * 12.0, z: 0.0 } }));
        e.common.layer = "A-GLAZ".into();
        d.model.push(e);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    s.execute("layer.new", &json!({"name": "A-ANNO", "current": true})).expect("layer");
    s.execute("text", &json!({"at": [190.0, n * 12.0 + 14.0], "text": "S1", "height": 6})).expect("tag");
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": height_ft, "ceiling_ft": 10, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Exterior"}, {"layer": "A-GLAZ", "role": "window"}],
        "wall_types": [{"name": "Exterior", "thickness_in": 6}],
        "schedule": {"rows": rows},
        "trades": {"elevation_windows": elevations},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    let built = s.execute("model.build", &json!({})).expect("build");
    s.execute("bim.props.fill", &json!({})).expect("fill");
    (s, built)
}

/// The window schedule: the service window S1 (4' × 3'-8", sill 3') and the clerestory C4 over
/// it (16' × 4'), which no plan draws.
fn rows() -> Value {
    json!([
        {"kind": "window", "mark": "S1", "width_in": 48, "height_in": 44, "sill_ft": 3},
        {"kind": "window", "mark": "C4", "width_in": 192, "height_in": 48},
    ])
}

/// The north elevation's clerestory: 16' wide, 6' to 22' from the facade's left end as seen
/// from outside (the building's east end, x = 30'), sill 8'-0", head 12'-0"; the facade `facade_ft`
/// long.
fn clerestory(facade_ft: f64) -> Value {
    json!([{"mark": "C4", "facade": "north", "sheet": "QA-201", "view": "NORTH ELEVATION", "from_ft": 6.0, "to_ft": 22.0,
            "facade_ft": facade_ft, "sill_ft": 8.0, "head_ft": 12.0, "scale": "level lines"}])
}

/// The windows built: (props, the element's build tags).
fn windows(s: &mut Session) -> Vec<Value> {
    let hs: Vec<String> = s.doc().unwrap().model.iter().filter(|e| made_as(e).as_deref() == Some("window")).map(|e| e.handle.hex()).collect();
    hs.into_iter().map(|h| s.execute("bim.props.get", &json!({"handle": h})).expect("get")["elements"][0]["props"].clone()).collect()
}

/// Whether a built wall's mesh is solid at (x, y, z), inches: inside one of its boxes.
fn wall_solid_at(s: &mut Session, x: f64, y: f64, z: f64) -> bool {
    s.doc().unwrap().model.iter().filter(|e| made_as(e).as_deref() == Some("wall")).any(|e| match &e.kind {
        EntityKind::Mesh(m) => m.vertices.chunks(8).any(|b| {
            let lo = b.iter().fold((f64::MAX, f64::MAX, f64::MAX), |a, v| (a.0.min(v.x), a.1.min(v.y), a.2.min(v.z)));
            let hi = b.iter().fold((f64::MIN, f64::MIN, f64::MIN), |a, v| (a.0.max(v.x), a.1.max(v.y), a.2.max(v.z)));
            x > lo.0 && x < hi.0 && y > lo.1 && y < hi.1 && z > lo.2 && z < hi.2
        }),
        _ => false,
    })
}

fn value(props: &Value, key: &str) -> Value {
    props[key]["value"].clone()
}

#[test]
fn a_type_drawn_only_on_an_elevation_is_built_in_its_facade_wall() {
    let (mut s, built) = building(rows(), clerestory(30.0));
    let ws = windows(&mut s);
    assert_eq!(ws.len(), 2, "the service window and the clerestory over it: {built}");
    let c4 = ws.iter().find(|p| value(p, "type_mark") == json!("C4")).unwrap_or_else(|| panic!("no C4 window: {ws:?}\n{built}"));
    assert_eq!(value(c4, "width"), json!(192.0), "{c4}");
    assert_eq!(value(c4, "height"), json!(48.0), "{c4}");
    assert_eq!(value(c4, "sill_height"), json!(96.0), "{c4}");
    assert_eq!(value(c4, "level"), json!("L1"), "{c4}");
    // Cut into the north wall, 6'-22' from its east end: x 8'-24'.
    let row = &built["elevation_windows"][0];
    assert_eq!((row["mark"].clone(), row["facade"].clone(), row["placed"].clone()), (json!("C4"), json!("north"), json!("cut")), "{built}");
    let w = s
        .doc()
        .unwrap()
        .model
        .iter()
        .find(|e| made_as(e).as_deref() == Some("window") && cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0).width() > 150.0)
        .map(|e| cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0))
        .expect("the clerestory's body");
    assert!((w.min.x - 96.0).abs() < 1.0 && (w.max.x - 288.0).abs() < 1.0, "x {} - {}", w.min.x, w.max.x);
    assert!(w.min.y > 160.0 && w.max.y < 172.0, "in the north wall: y {} - {}", w.min.y, w.max.y);
    // The north wall is open over it, in both pieces of the wall and in the header over the
    // service window between them, solid above its head and between it and the service window.
    for (x, z, open) in
        [(110.0, 120.0, true), (192.0, 120.0, true), (270.0, 120.0, true), (192.0, 156.0, false), (110.0, 156.0, false), (192.0, 90.0, false)]
    {
        assert_eq!(!wall_solid_at(&mut s, x, 165.0, z), open, "the north wall at x {x}, z {z}");
    }
    // Its basis: from the elevation, derived.
    let r = s.execute("bim.provenance", &json!({"part": "window", "list": 10})).expect("provenance");
    let listed: Vec<(String, String)> = r["listed"]
        .as_array()
        .expect("listed")
        .iter()
        .map(|e| (e["made"].as_str().unwrap_or("").to_string(), e["basis"].as_str().unwrap_or("").to_string()))
        .collect();
    assert!(listed.iter().any(|(m, b)| m == "derived" && b.starts_with("from the elevation")), "{listed:?}");
    // No type short of the schedule any more.
    assert_eq!(built["window_types_short"], json!([]), "{built}");
}

#[test]
fn an_elevation_of_another_facade_length_or_a_type_built_already_places_nothing() {
    // The elevation's facade is 40' long, the plan's 30': not the same facade.
    let (mut s, built) = building(rows(), clerestory(40.0));
    assert_eq!(windows(&mut s).len(), 1, "{built}");
    assert_eq!(built["elevation_windows"], json!([]), "{built}");
    assert_eq!(built["window_types_short"], json!([{"mark": "C4", "built": 0, "scheduled": 1}]), "{built}");
    let notes = built["notes"].as_array().expect("notes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(notes.contains("not the same facade"), "{notes}");
    // The service window is drawn on the plan: its elevation gives it no second window.
    let s1 = json!([{"mark": "S1", "facade": "north", "sheet": "QA-201", "view": "NORTH ELEVATION", "from_ft": 12.0, "to_ft": 16.0,
                     "facade_ft": 30.0, "sill_ft": 3.0, "head_ft": 6.67, "scale": "level lines"}]);
    let (mut s, built) = building(rows(), s1);
    assert_eq!(windows(&mut s).len(), 1, "{built}");
    assert_eq!(built["elevation_windows"], json!([]), "{built}");
}

/// The plan drawn turned a quarter: the elevations name the plan's north wall their
/// east facade (the north elevation is the plan's west end). The facades' lengths fit the plan
/// turned either way round; the service window the plan places where the east elevation draws
/// windows settles which, and the clerestory is cut into the plan's north wall. With no window of
/// the plan's where the elevations draw one the turn is not settled: nothing is placed and the
/// note says so.
#[test]
fn a_plan_drawn_turned_is_registered_by_the_facades_and_the_windows_it_places() {
    let east = |mark: &str, from: f64, to: f64, sill: f64, head: f64| {
        json!({"mark": mark, "facade": "east", "sheet": "QA-201", "view": "EAST ELEVATION", "from_ft": from, "to_ft": to,
               "facade_ft": 30.0, "sill_ft": sill, "head_ft": head, "scale": "level lines"})
    };
    let end = json!({"mark": "S1", "facade": "north", "sheet": "QA-201", "view": "NORTH ELEVATION", "from_ft": 5.0, "to_ft": 9.0,
                     "facade_ft": 14.0, "sill_ft": 3.0, "head_ft": 6.67, "scale": "level lines"});
    let (mut s, built) = building(rows(), json!([east("C4", 6.0, 22.0, 8.0, 12.0), east("S1", 12.0, 16.0, 3.0, 6.67), end]));
    let ws = windows(&mut s);
    assert_eq!(ws.len(), 2, "{built}");
    let row = &built["elevation_windows"][0];
    assert_eq!((row["mark"].clone(), row["facade"].clone(), row["plan_side"].clone()), (json!("C4"), json!("east"), json!("north")), "{built}");
    let w = s
        .doc()
        .unwrap()
        .model
        .iter()
        .find(|e| made_as(e).as_deref() == Some("window") && cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0).width() > 150.0)
        .map(|e| cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0))
        .expect("the clerestory's body");
    assert!((w.min.x - 96.0).abs() < 1.0 && (w.max.x - 288.0).abs() < 1.0, "x {} - {}", w.min.x, w.max.x);
    assert!(w.min.y > 160.0 && w.max.y < 172.0, "in the north wall: y {} - {}", w.min.y, w.max.y);
    let notes = built["notes"].as_array().expect("notes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(notes.contains("the elevations' north facade is the plan's west side"), "{notes}");
    // Drawn on the 14' facades only, where the plan places no window: turned east or west
    // alike, so not settled.
    let end = json!({"mark": "C4", "facade": "north", "sheet": "QA-201", "view": "NORTH ELEVATION", "from_ft": 1.0, "to_ft": 13.0,
                     "facade_ft": 14.0, "sill_ft": 8.0, "head_ft": 12.0, "scale": "level lines"});
    let (mut s, built) = building(rows(), json!([end]));
    assert_eq!(windows(&mut s).len(), 1, "{built}");
    assert_eq!(built["elevation_windows"], json!([]), "{built}");
    let notes = built["notes"].as_array().expect("notes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(notes.contains("the plan's north is not settled"), "{notes}");
}

/// The clerestory's head (12') over the storey's walls (11' high): built when the elevation draws
/// the facade standing over it (its top 16'), the outside wall over the walls' tops left open for
/// it; refused when the elevation gives no facade top.
#[test]
fn a_window_rising_over_the_walls_top_is_built_where_the_facade_stands_over_it() {
    let mut c4 = clerestory(30.0);
    c4[0]["top_ft"] = json!(16.0);
    let (mut s, built) = building_high(rows(), c4, 11.0);
    assert_eq!(windows(&mut s).len(), 2, "{built}");
    assert_eq!(built["window_types_short"], json!([]), "{built}");
    let notes = built["notes"].as_array().expect("notes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(notes.contains("its head (12.00 ft) stands over the wall's top (") && notes.contains("left open for it"), "{notes}");
    let (mut s, built) = building_high(rows(), clerestory(30.0), 11.0);
    assert_eq!(windows(&mut s).len(), 1, "{built}");
    let notes = built["notes"].as_array().expect("notes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(notes.contains("stands over the wall's top"), "{notes}");
}

/// A building 16' deep: its east and west walls are outside runs as long as the clerestory is
/// wide, with no opening in them. The type the north elevation draws is still cut where the
/// elevation draws it (the north wall over the service window), never set in a side wall by its
/// width alone (Q6955's rule for types no document places).
#[test]
fn a_type_an_elevation_draws_is_not_set_in_a_wall_of_its_width() {
    let (mut s, built) = building_box(rows(), clerestory(30.0), 14.0, 16.0);
    assert_eq!(windows(&mut s).len(), 2, "{built}");
    let row = &built["elevation_windows"][0];
    assert_eq!((row["mark"].clone(), row["facade"].clone(), row["placed"].clone()), (json!("C4"), json!("north"), json!("cut")), "{built}");
    let w = s
        .doc()
        .unwrap()
        .model
        .iter()
        .find(|e| made_as(e).as_deref() == Some("window") && cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0).width() > 150.0)
        .map(|e| cadaddy_engine::doc::entity_bounds(s.doc().unwrap(), e, 0))
        .expect("the clerestory's body in the north wall");
    assert!(w.min.y > 184.0 && w.max.y < 196.0, "in the north wall: y {} - {}", w.min.y, w.max.y);
    assert_eq!(built["window_types_short"], json!([]), "{built}");
}
