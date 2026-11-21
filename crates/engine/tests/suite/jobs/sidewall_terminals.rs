//! Wall- and duct-mounted air terminals (Q6849, trade practice M-TERMINAL-SIDEWALL): a register
//! or grille whose air device schedule row says it mounts on a wall or a duct is built as a
//! vertical face on the room side of the wall (or the duct's side or end) it is tagged at, W along
//! the face by H tall and a few inches deep, at the scheduled height (else the rule's: a supply's
//! top under the ceiling, a return's bottom low over the floor), never as a flat ceiling box and
//! never inside the wall. A ceiling one is still a flat box in the ceiling.

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{EntityKind, Mesh};
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

/// One 12' level (9' ceiling), a room 6" walls round it (inner faces x = -114 and 1194, y = -354
/// and 594; sheet units inches), the supply and return systems, a supply duct ending in the open
/// room, the schedule `rows` and the `terminals`.
fn spec(rows: Value, terminals: Value) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [-120.0, -360.0], [1200.0, 600.0]);
    rect(&mut s, [-114.0, -354.0], [1194.0, 594.0]);
    let duct = |name: &str| json!({"name": name, "layer": name, "kind": "duct", "size_in": [12, 10], "bottom_ft": 10});
    s.execute(
        "bspec.set",
        &json!({"replace": true, "spec": {
            "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "region": [-1000, -1000, 3000, 3000], "base": [0, 0]}],
            "layers": [{"layer": "A-WALL", "role": "wall"}],
            "mep": {
                "systems": [duct("SA"), duct("RA")],
                "runs": [{"system": "SA", "level": "L1", "points": [[400, 200], [690, 200]], "size_in": [12, 10], "bottoms_ft": [7.5]}],
                "terminals": terminals,
                "air_device_schedule": rows
            }
        }}),
    )
    .unwrap();
    s
}

fn row(tag: &str, cols: &[(&str, &str)]) -> Value {
    json!({"tag": tag, "properties": cols.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(), "source": "schedule"})
}

fn terminal(system: &str, kind: &str, tag: &str, at: [f64; 2], size: [f64; 2]) -> Value {
    json!({"system": system, "level": "L1", "at": at, "size_in": size, "bottom_ft": 8.5, "terminal_kind": kind, "tag": tag})
}

fn tags_of(e: &cadaddy_engine::doc::Entity) -> Vec<String> {
    e.common.xdata.iter().filter(|t| t.code == 1000).map(|t| t.value.clone()).collect()
}

/// The terminal meshes, each with its tags, by the mark its tag gives it.
fn terminal_by_mark(s: &Session, mark: &str) -> (Mesh, Vec<String>) {
    let found: Vec<(Mesh, Vec<String>)> = s
        .doc()
        .unwrap()
        .model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some("mep"))
        .filter(|e| tags_of(e).iter().any(|t| t.starts_with("part:terminal:")) && tags_of(e).iter().any(|t| t.ends_with(&format!("={mark}"))))
        .filter_map(|e| if let EntityKind::Mesh(m) = &e.kind { Some((m.clone(), tags_of(e))) } else { None })
        .collect();
    assert_eq!(found.len(), 1, "one terminal marked {mark}");
    found.into_iter().next().unwrap()
}

fn bbox(m: &Mesh) -> ([f64; 3], [f64; 3]) {
    m.vertices.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), v| {
        ([lo[0].min(v.x), lo[1].min(v.y), lo[2].min(v.z)], [hi[0].max(v.x), hi[1].max(v.y), hi[2].max(v.z)])
    })
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// Whether a plan box overlaps a wall body of the room (6" walls between the two outlines).
fn in_a_wall(lo: [f64; 3], hi: [f64; 3]) -> bool {
    let bodies = [[-120.0, -360.0, -114.0, 600.0], [1194.0, -360.0, 1200.0, 600.0], [-120.0, -360.0, 1200.0, -354.0], [-120.0, 594.0, 1200.0, 600.0]];
    bodies.iter().any(|b| lo[0] < b[2] - 1e-6 && hi[0] > b[0] + 1e-6 && lo[1] < b[3] - 1e-6 && hi[1] > b[1] + 1e-6)
}

#[test]
fn wall_and_duct_mounted_registers_and_grilles_are_vertical_faces_on_their_wall_or_duct() {
    let rows = json!([
        row("SX-4", &[("TYPE", "SUPPLY REGISTER"), ("FACE SIZE", "12x8"), ("MOUNTING", "DUCT")]),
        row("RX-9", &[("DESCRIPTION", "RETURN GRILLE"), ("MOUNTING", "WALL"), ("REMARKS", "BOTTOM AT 6\" AFF")]),
        row("SX-6", &[("TYPE", "SUPPLY REGISTER"), ("MTG", "SIDEWALL / DUCT MOUNTED")]),
        row("CX-1", &[("TYPE", "SUPPLY DIFFUSER"), ("MOUNTING", "LAY-IN")]),
    ]);
    let mut s = spec(
        rows,
        json!([
            // A duct-mounted supply register tagged 14" off the north wall's room face (y = 594).
            terminal("SA", "supply_diffuser", "SX-4", [300.0, 580.0], [12.0, 8.0]),
            // A wall return grille 14" off the west wall's room face (x = -114), low.
            terminal("RA", "return_grille", "RX-9", [-100.0, 100.0], [24.0, 14.0]),
            // A duct-mounted supply register just past the end of the open-room duct (x = 690).
            terminal("SA", "supply_diffuser", "SX-6", [700.0, 200.0], [10.0, 6.0]),
            // A lay-in ceiling diffuser stays a flat box in the ceiling.
            terminal("SA", "supply_diffuser", "CX-1", [500.0, -100.0], [24.0, 24.0]),
        ]),
    );
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["terminals"], json!(4), "{r}");

    // SX-4: on the north wall's room face, its 12" along the wall (x), 3" deep out from the face
    // into the room (y 591..594), 8" tall with its top 6" under the 9' ceiling (94..102).
    let (m, tags) = terminal_by_mark(&s, "SX-4");
    let (lo, hi) = bbox(&m);
    assert!(near(hi[0] - lo[0], 12.0, 1e-6) && near((lo[0] + hi[0]) / 2.0, 300.0, 1e-6), "12\" along the wall at the tag: {lo:?} {hi:?}");
    assert!(near(hi[1], 594.0, 1e-6) && near(hi[1] - lo[1], 3.0, 1e-6), "flush on the room face, 3\" deep: {lo:?} {hi:?}");
    assert!(near(hi[2] - lo[2], 8.0, 1e-6) && near(hi[2], 102.0, 1e-6), "8\" tall, top 6\" under the ceiling: {lo:?} {hi:?}");
    assert!(tags.iter().any(|t| t == "prop:MOUNTING=duct"), "its mounting: {tags:?}");
    assert!(tags.iter().any(|t| t.starts_with("prop:HOST_WALL=")), "its host wall: {tags:?}");
    assert!(tags.iter().any(|t| t.starts_with("prop:MOUNT_BASIS=M-TERMINAL-SIDEWALL")), "the rule it follows: {tags:?}");

    // RX-9: on the west wall's room face (x -114..-111), 24" along it, 14" tall from 6" AFF.
    let (m, _) = terminal_by_mark(&s, "RX-9");
    let (lo, hi) = bbox(&m);
    assert!(near(lo[0], -114.0, 1e-6) && near(hi[0] - lo[0], 3.0, 1e-6), "flush on the room face, 3\" deep: {lo:?} {hi:?}");
    assert!(near(hi[1] - lo[1], 24.0, 1e-6) && near((lo[1] + hi[1]) / 2.0, 100.0, 1e-6), "24\" along the wall: {lo:?} {hi:?}");
    assert!(near(lo[2], 6.0, 1e-6) && near(hi[2], 20.0, 1e-6), "the schedule's 6\" AFF bottom, 14\" tall: {lo:?} {hi:?}");

    // SX-6: no wall near, on the duct's end face (x = 690) facing on along the duct, 10" across
    // it, 6" tall on the duct's centreline (7.5' + 5").
    let (m, tags) = terminal_by_mark(&s, "SX-6");
    let (lo, hi) = bbox(&m);
    assert!(near(lo[0], 690.0, 1e-6) && near(hi[0] - lo[0], 3.0, 1e-6), "on the duct's end, 3\" deep: {lo:?} {hi:?}");
    assert!(near(hi[1] - lo[1], 10.0, 1e-6) && near((lo[1] + hi[1]) / 2.0, 200.0, 1e-6), "10\" across the duct: {lo:?} {hi:?}");
    assert!(near((lo[2] + hi[2]) / 2.0, 95.0, 1e-6) && near(hi[2] - lo[2], 6.0, 1e-6), "on the duct's centreline: {lo:?} {hi:?}");
    assert!(tags.iter().any(|t| t == "prop:HOST=duct"), "hosted by its duct: {tags:?}");

    // The check: no wall- or duct-mounted terminal wider than tall in plan, none in a wall.
    for mark in ["SX-4", "RX-9", "SX-6"] {
        let (m, _) = terminal_by_mark(&s, mark);
        let (lo, hi) = bbox(&m);
        assert!((hi[0] - lo[0]).min(hi[1] - lo[1]) <= 4.0 + 1e-6, "{mark} is a vertical face, not a plan box: {lo:?} {hi:?}");
        assert!(!in_a_wall(lo, hi), "{mark} is not inside a wall body: {lo:?} {hi:?}");
    }

    // CX-1: the lay-in diffuser is still a flat 24x24 box in the 9' ceiling.
    let (m, _) = terminal_by_mark(&s, "CX-1");
    let (lo, hi) = bbox(&m);
    assert!(near(hi[0] - lo[0], 24.0, 1e-6) && near(hi[1] - lo[1], 24.0, 1e-6), "a plan box: {lo:?} {hi:?}");
    assert!(near(lo[2], 108.0, 1e-6), "in the ceiling: {lo:?} {hi:?}");

    // The spec keeps the heights the build used.
    let sp = s.execute("bspec.get", &json!({})).unwrap();
    let bottoms: Vec<(String, f64)> = sp["spec"]["mep"]["terminals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["tag"].as_str().unwrap_or("").to_string(), t["bottom_ft"].as_f64().unwrap_or(f64::NAN)))
        .collect();
    let of = |m: &str| bottoms.iter().find(|(t, _)| t == m).map_or(f64::NAN, |b| b.1);
    assert!(near(of("SX-4"), 94.0 / 12.0, 1e-6) && near(of("RX-9"), 0.5, 1e-6) && near(of("CX-1"), 9.0, 1e-6), "{bottoms:?}");
}

/// A sidewall register whose schedule row says nothing of its mounting but whose type says so,
/// tagged by a soffit: on the soffit's room-side face, inside the soffit's drop.
#[test]
fn a_sidewall_register_in_a_soffit_is_on_the_soffits_face() {
    let mut s = spec(
        json!([row("SX-8", &[("TYPE", "SIDEWALL SUPPLY REGISTER"), ("SIZE", "14x6")])]),
        json!([terminal("SA", "supply_diffuser", "SX-8", [500.0, 556.0], [14.0, 6.0])]),
    );
    // A 2' soffit along the north wall, its underside at 8' (up to the 9' ceiling).
    let mut sp = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
    sp["rcp"] =
        json!({"soffits": [{"level": "L1", "outline": [[-114, 570], [1194, 570], [1194, 594], [-114, 594]], "height_ft": 8.0, "top_ft": 9.0}]});
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).unwrap();
    let r = s.execute("model.build", &json!({})).unwrap();
    assert_eq!(r["terminals"], json!(1), "{r}");
    let (m, tags) = terminal_by_mark(&s, "SX-8");
    let (lo, hi) = bbox(&m);
    assert!(near(hi[1], 570.0, 1e-6) && near(hi[1] - lo[1], 3.0, 1e-6), "on the soffit's room face (y = 570), 3\" deep: {lo:?} {hi:?}");
    assert!(near(hi[0] - lo[0], 14.0, 1e-6), "14\" along the soffit: {lo:?} {hi:?}");
    assert!(lo[2] >= 96.0 - 1e-6 && hi[2] <= 108.0 + 1e-6, "inside the soffit's drop (8'..9'): {lo:?} {hi:?}");
    assert!(tags.iter().any(|t| t == "prop:MOUNTING=wall") && tags.iter().any(|t| t == "prop:HOST=soffit"), "{tags:?}");
}
