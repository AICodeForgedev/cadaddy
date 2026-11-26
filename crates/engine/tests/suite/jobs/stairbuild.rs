//! How a stair is built (Q6923): a turning landing as deep as the plan draws it (its CLEAR
//! dimension, else its outline), the risers a riser note gives, and an open stringer stair (a
//! stringer note at it) built as tread and riser boards on stringers, open under the flights;
//! `stairs.edit` changes the landing depth and the construction afterwards and re-builds only
//! that stair, in place.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Entity, EntityKind, Mesh};
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [a, b]})).unwrap();
}

fn text(s: &mut Session, at: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at, "text": t, "height": 4})).unwrap();
}

/// A flight of 8 treads 11" deep, 48" wide, between x 58 and 146 at y0..y0+48: its 9 nosing
/// lines and its two stringer lines.
fn flight(s: &mut Session, y0: f64) {
    for i in 0..=8 {
        let x = 58.0 + 11.0 * f64::from(i);
        line(s, [x, y0], [x, y0 + 48.0]);
    }
    line(s, [58.0, y0], [146.0, y0]);
    line(s, [58.0, y0 + 48.0], [146.0, y0 + 48.0]);
}

/// One storey 126" floor to floor; a U stair in a 96" x 220" shaft (its inside faces x 0..220,
/// y 0..96): two 48" flights of 8 treads (18 risers of 7"), up east from x 58 then back west,
/// turning on a landing from x 146 to the shaft's east face, 74" deep. `notes` go on the plan.
fn u_stair(notes: &[([f64; 2], &str)]) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-FLOR-STRS");
    flight(&mut s, 0.0);
    flight(&mut s, 48.0);
    text(&mut s, [40.0, 22.0], "UP");
    for (at, t) in notes {
        text(&mut s, *at, t);
    }
    // The shaft's inside faces, on a layer of their own.
    layer(&mut s, "A-AREA-OTLN");
    for (a, b) in [([0.0, 0.0], [220.0, 0.0]), ([220.0, 0.0], [220.0, 96.0]), ([220.0, 96.0], [0.0, 96.0]), ([0.0, 96.0], [0.0, 0.0])] {
        line(&mut s, a, b);
    }
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [
                {"name": "L1", "elevation_ft": 0, "height_ft": 10.5, "ceiling_ft": 9, "region": [-500, -500, 2000, 2000], "base": [0, 0]},
                {"name": "L2", "elevation_ft": 10.5, "height_ft": 10.5, "ceiling_ft": 9, "region": [4000, -500, 6000, 2000], "base": [4000, 0]}
            ],
            "layers": [{"layer": "A-FLOR-STRS", "role": "stair"}]
        }}),
    )
    .unwrap();
    s
}

const CLEAR: ([f64; 2], &str) = ([180.0, 60.0], "6'-2\" CLEAR");
const RISERS: ([f64; 2], &str) = ([100.0, 20.0], "18 EQ. RISERS");
const STRINGERS: ([f64; 2], &str) = ([60.0, -20.0], "2X TREADS & 3/4\" PLY RISERS ON (3) LSL STRINGERS W/ HANGERS");
const SOFFIT: ([f64; 2], &str) = ([60.0, -30.0], "5/8\" TYPE X GYP. BD. AT UNDERSIDE OF STAIR");

fn detected(s: &mut Session) -> Value {
    let r = s.execute("stairs.detect", &json!({})).unwrap();
    assert_eq!(r["stairs"].as_array().map(Vec::len), Some(1), "{r}");
    r["stairs"][0].clone()
}

fn stair_entity(s: &Session) -> Entity {
    let all: Vec<Entity> = s.doc().unwrap().model.iter().filter(|e| made_as(e).as_deref() == Some("stair")).map(|e| (**e).clone()).collect();
    assert_eq!(all.len(), 1, "one stair element");
    all.into_iter().next().unwrap()
}

fn mesh(e: &Entity) -> &Mesh {
    match &e.kind {
        EntityKind::Mesh(m) => m,
        _ => panic!("a stair is a mesh"),
    }
}

fn prop(e: &Entity, key: &str) -> Option<String> {
    let want = format!("prop:{key}=");
    e.common.xdata.iter().find_map(|t| t.value.strip_prefix(&want).map(str::to_string))
}

/// How far east the landing's top (63": 9 risers up) reaches.
fn landing_east(m: &Mesh) -> f64 {
    m.vertices.iter().filter(|v| (v.z - 63.0).abs() < 1e-6).map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
}

/// The heights of the stair's flat faces straight over (or under) plan point `p`, low to high.
fn flat_faces_over(m: &Mesh, p: [f64; 2]) -> Vec<f64> {
    let mut out: Vec<f64> = m
        .faces
        .iter()
        .filter_map(|f| {
            let q: Vec<_> = f.v.iter().map(|i| m.vertices[*i as usize]).collect();
            let z = q[0].z;
            if q.iter().any(|v| (v.z - z).abs() > 1e-6) {
                return None;
            }
            // Inside: on one side of every edge.
            let sides: Vec<f64> = (0..q.len())
                .map(|i| (q[(i + 1) % q.len()].x - q[i].x) * (p[1] - q[i].y) - (q[(i + 1) % q.len()].y - q[i].y) * (p[0] - q[i].x))
                .collect();
            (sides.iter().all(|s| *s > 1e-9) || sides.iter().all(|s| *s < -1e-9)).then_some((z * 1e6).round() / 1e6)
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

/// The stair's points on the floor it starts from.
fn on_floor(m: &Mesh) -> usize {
    m.vertices.iter().filter(|v| v.z.abs() < 1e-6).count()
}

#[test]
fn a_turning_landing_is_read_as_deep_as_its_clear_dimension_or_its_outline() {
    // Its CLEAR dimension.
    let mut s = u_stair(&[CLEAR]);
    let st = detected(&mut s);
    assert_eq!(st["landing_depth_in"], json!(74.0), "{st}");
    assert!(st["basis"]["landing_depth_in"].as_str().unwrap().starts_with("drawn: the landing's dimension"), "{st}");
    // No dimension: the landing's outline (the shaft's face 74" past the flights' heads).
    let mut s = u_stair(&[]);
    let st = detected(&mut s);
    assert_eq!(st["landing_depth_in"], json!(74.0), "{st}");
    assert!(st["basis"]["landing_depth_in"].as_str().unwrap().contains("outline"), "{st}");
    // A clear dimension across the landing (its width) is not its depth.
    let mut s = u_stair(&[([180.0, 60.0], "8'-0\" CLEAR")]);
    let st = detected(&mut s);
    assert!(st["basis"]["landing_depth_in"].as_str().unwrap().contains("outline"), "{st}");
}

#[test]
fn a_riser_note_gives_the_risers_and_outranks_the_tread_lines() {
    // The note agrees with the plan's treads: kept, and said.
    let mut s = u_stair(&[RISERS]);
    let st = detected(&mut s);
    assert_eq!(st["risers"], json!(18), "{st}");
    assert!(st["basis"]["risers"].as_str().unwrap().contains("agree"), "{st}");
    // 20 risers noted where the plan's lines count 18: the note wins, on the flight it is at.
    let mut s = u_stair(&[([100.0, 20.0], "20 EQ. RISERS")]);
    let st = detected(&mut s);
    assert_eq!(st["risers"], json!(20), "{st}");
    assert_eq!((st["runs"][0]["treads"].clone(), st["runs"][1]["treads"].clone()), (json!(10), json!(8)), "{st}");
    assert!(st["basis"]["risers"].as_str().unwrap().contains("counted 18"), "{st}");
}

#[test]
fn a_stringer_note_makes_an_open_stringer_stair_built_of_boards_on_stringers() {
    let mut s = u_stair(&[CLEAR, RISERS, STRINGERS]);
    let st = detected(&mut s);
    assert_eq!((st["construction"].clone(), st["stringers"].clone(), st["soffit"].clone()), (json!("open_stringer"), json!(3), Value::Null), "{st}");
    s.execute("stairs.detect", &json!({"store": true})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["stairs"], json!(1), "{r}");
    let e = stair_entity(&s);
    let m = mesh(&e);
    // The landing runs to the shaft's face, 74" past the heads (x 146 → 220), not 48".
    assert!((landing_east(m) - 220.0).abs() < 1.0, "{}", landing_east(m));
    // Open under the flights: on the floor stand only the first riser board (4 points) and the
    // three stringers' seats (2 each); a solid stair stands every step on it.
    assert_eq!(on_floor(m), 4 + 3 * 2, "{:?}", m.vertices.iter().filter(|v| v.z.abs() < 1e-6).collect::<Vec<_>>());
    // Each tread is a 1½" board: straight under its middle the stair's body is its top and its
    // underside 1½" lower, nothing down to the floor.
    for k in 1..=8 {
        let top = 7.0 * f64::from(k);
        let x = 58.0 + 11.0 * f64::from(k) - 5.5;
        assert_eq!(flat_faces_over(m, [x, 12.0]), vec![top - 1.5, top], "tread {k}");
    }
    // Its properties say how it is built, and from what.
    assert_eq!(prop(&e, "CONSTRUCTION").as_deref(), Some("open_stringer"));
    assert_eq!(prop(&e, "LANDING_DEPTH_IN").as_deref(), Some("74"));
    assert_eq!(prop(&e, "STRINGERS_PER_FLIGHT").as_deref(), Some("3"));
    assert_eq!(prop(&e, "UNDERSIDE").as_deref(), Some("open"));
    assert_eq!(prop(&e, "RISERS").as_deref(), Some("18"));
    assert!(prop(&e, "STRINGERS_BASIS").is_some_and(|b| b.starts_with("drawn: the note")), "{:?}", e.common.xdata);
    assert!(prop(&e, "LANDING_DEPTH_BASIS").is_some_and(|b| b.starts_with("drawn: the landing's dimension")), "{:?}", e.common.xdata);
}

#[test]
fn an_open_stair_boarded_under_gets_its_soffit_and_stringers_by_the_rule_when_not_given() {
    let mut s = u_stair(&[CLEAR, ([60.0, -20.0], "WOOD STAIR ON LSL STRINGERS"), SOFFIT]);
    let st = detected(&mut s);
    assert_eq!(
        (st["construction"].clone(), st["stringers"].clone(), st["soffit"].clone()),
        (json!("open_stringer"), Value::Null, json!(true)),
        "{st}"
    );
    s.execute("stairs.detect", &json!({"store": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let e = stair_entity(&s);
    // 48" wide, stringers at most 18" apart: 4 a flight (by the trade rule, said so).
    assert_eq!(prop(&e, "STRINGERS_PER_FLIGHT").as_deref(), Some("4"));
    assert!(prop(&e, "STRINGERS_BASIS").is_some_and(|b| b.starts_with("inferred: A-STAIR-OPEN-STRINGER")), "{:?}", e.common.xdata);
    assert_eq!(prop(&e, "UNDERSIDE").as_deref(), Some("board"));
    // On the floor: the first riser, four stringer seats and the board's foot.
    assert_eq!(on_floor(mesh(&e)), 4 + 4 * 2 + 2);
    // Under a tread past where the board clears the floor: the tread, then the board.
    let under = flat_faces_over(mesh(&e), [58.0 + 11.0 * 7.5, 12.0]);
    assert_eq!(under.len(), 2, "the board is sloped, not flat: {under:?}");
}

#[test]
fn stairs_edit_changes_the_landing_and_construction_and_rebuilds_just_that_stair() {
    // Built as read: solid, no stringer note; its landing as drawn.
    let mut s = u_stair(&[CLEAR]);
    s.execute("stairs.detect", &json!({"store": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let before = stair_entity(&s);
    assert_eq!(prop(&before, "CONSTRUCTION").as_deref(), Some("solid"));
    assert!((landing_east(mesh(&before)) - 220.0).abs() < 1.0);
    assert!(on_floor(mesh(&before)) > 30, "a solid stair stands every step on the floor");
    let others = s.doc().unwrap().model.len();
    // Open stringer, 3 stringers, a 60" landing.
    let r = s.execute("stairs.edit", &json!({"name": "s1", "construction": "open stringer", "stringers": 3, "landing_depth_in": 60})).unwrap();
    assert_eq!(r["rebuilt"]["stairs"], json!(1), "{r}");
    assert_eq!(r["stair"]["construction"], json!("open_stringer"));
    let after = stair_entity(&s);
    assert_eq!(after.handle, before.handle, "re-built in place");
    assert_eq!(s.doc().unwrap().model.len(), others, "nothing else added or taken away");
    assert!((landing_east(mesh(&after)) - 206.0).abs() < 1.0, "{}", landing_east(mesh(&after)));
    assert_eq!(on_floor(mesh(&after)), 4 + 3 * 2);
    assert_eq!(prop(&after, "LANDING_DEPTH_BASIS").as_deref(), Some("user: stairs.edit"));
    assert_eq!(prop(&after, "CONSTRUCTION_BASIS").as_deref(), Some("user: stairs.edit"));
    // The guard moved with the landing's edge.
    let guard: Vec<Mesh> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("guard"))
        .filter_map(|e| if let EntityKind::Mesh(m) = &e.kind { Some(m.clone()) } else { None })
        .collect();
    assert_eq!(guard.len(), 1);
    assert!(guard[0].vertices.iter().all(|v| v.x < 208.0), "{:?}", guard[0].vertices);
    // Back to solid and the landing as drawn by default (null: as wide as the stair).
    s.execute("stairs.edit", &json!({"name": "S1", "construction": "solid", "landing_depth_in": null})).unwrap();
    let solid = stair_entity(&s);
    assert!((landing_east(mesh(&solid)) - 194.0).abs() < 1.0, "{}", landing_east(mesh(&solid)));
    assert!(on_floor(mesh(&solid)) > 30);
    // Undo puts the open stair back.
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(on_floor(mesh(&stair_entity(&s))), 4 + 3 * 2);
    // Bad edits are errors.
    assert!(s.execute("stairs.edit", &json!({"name": "S9", "construction": "solid"})).is_err());
    assert!(s.execute("stairs.edit", &json!({"name": "S1", "construction": "steel pan"})).is_err());
    assert!(s.execute("stairs.edit", &json!({"name": "S1", "landing_depth_in": -4})).is_err());
    assert!(s.execute("stairs.edit", &json!({"name": "S1"})).is_err());
}
