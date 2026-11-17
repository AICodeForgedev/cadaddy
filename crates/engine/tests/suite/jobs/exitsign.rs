//! fix-exit-sign-default-18in (Q6737): an exit sign no document gives a height is mounted over the
//! head of the door it serves (its bottom 6" over the head), never at a receptacle's 18"; with no
//! door near it, over the build's door head. A height a document prints for the sign itself (a
//! floor-level exit path marking) is kept. Made-up plans only.

use crate::helper::serial;
use cadaddy_engine::Session;
use cadaddy_engine::doc::{Arc, Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

fn push(d: &mut Drawing, layer: &str, kind: EntityKind) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, kind);
    e.common.layer = layer.into();
    d.model.push(e);
}

fn line_in(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    push(d, layer, EntityKind::Line(Line { a: Vec3 { x: a.0, y: a.1, z: 0.0 }, b: Vec3 { x: b.0, y: b.1, z: 0.0 } }));
}

fn wall(d: &mut Drawing, a: (f64, f64), b: (f64, f64)) {
    line_in(d, "A-WALL", (a.0 * 12.0, a.1 * 12.0), (b.0 * 12.0, b.1 * 12.0));
}

/// A corridor 30' x 10' (made up), 6" walls, a 3' door in its north wall between x = 8' and 11'
/// (hinged at the east jamb, drawn open into the corridor).
fn corridor() -> Drawing {
    let mut d = Drawing::new_imperial();
    let outer = [((0., 0.), (30.5, 0.)), ((30.5, 0.), (30.5, 10.)), ((30.5, 10.), (11., 10.)), ((8., 10.), (0., 10.)), ((0., 10.), (0., 0.))];
    let inner =
        [((0.5, 0.5), (30.0, 0.5)), ((30.0, 0.5), (30.0, 9.5)), ((30.0, 9.5), (11.0, 9.5)), ((8.0, 9.5), (0.5, 9.5)), ((0.5, 9.5), (0.5, 0.5))];
    for (a, b) in outer.into_iter().chain(inner) {
        wall(&mut d, a, b);
    }
    wall(&mut d, (8.0, 9.5), (8.0, 10.0));
    wall(&mut d, (11.0, 9.5), (11.0, 10.0));
    line_in(&mut d, "A-DOOR", (132.0, 114.0), (132.0, 78.0));
    push(
        &mut d,
        "A-DOOR",
        EntityKind::Arc(Arc {
            center: Vec3 { x: 132.0, y: 114.0, z: 0.0 },
            radius: 36.0,
            start: std::f64::consts::PI,
            end: 1.5 * std::f64::consts::PI,
        }),
    );
    d
}

fn device(x: f64, y: f64, mark: &str, kind: &str, extra: Value) -> Value {
    let mut fields = json!({
        "type": {"value": mark, "source": "plan"},
        "device_type": {"value": format!("{kind} {mark}"), "source": "plan"},
        "sheet": {"value": "E-901", "source": "plan"},
        "symbol": {"value": format!("1F{}", mark.len()), "source": "plan"},
    });
    if let (Some(f), Some(x)) = (fields.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            f.insert(k.clone(), json!({"value": v, "source": "plan"}));
        }
    }
    json!({"id": format!("device:L1:{x:.2},{y:.2}:{mark}"), "kind": kind, "level": "L1", "at_ft": [x, y], "fields": fields})
}

/// The corridor built with the build's door head `head_ft` and these devices.
fn job(head_ft: f64, tags: Vec<Value>) -> Session {
    let mut s = Session::new();
    s.open_drawing(corridor(), "Exit Sign Corridor", None);
    s.execute("layer.new", &json!({"name": "A-ROOM-TAG", "current": true})).expect("layer");
    s.execute("text", &json!({"at": [100.0, 50.0], "text": "CORRIDOR", "height": 6})).expect("text");
    s.execute("text", &json!({"at": [100.0, 40.0], "text": "1001", "height": 6})).expect("text");
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0]}],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}, {"layer": "A-DOOR", "role": "door"}, {"layer": "A-ROOM-TAG", "role": "room_tag"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "openings": {"enabled": true, "min_ft": 1.5, "max_ft": 16.0, "door_head_ft": head_ft, "window_head_ft": 7.0, "window_sill_ft": 2.0},
        "sheets": [{"number": "E-901", "level": "L1", "discipline": "E", "rect": [-24, -24, 600, 200],
                    "registration": {"reference": "E-901", "method": "reference", "a": 1, "b": 0, "tx": 0, "ty": 0}}],
        // The fixture schedule's exit sign row: no height, "CEILING/VARIES".
        "mep": {"fixture_schedule": [
            {"tag": "X1", "installation": "CEILING/VARIES", "description": "EXIT SIGN", "source": "E-001 LIGHT FIXTURE SCHEDULE"}
        ]},
        "tags": tags,
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

fn handle_of(s: &mut Session, mark: &str) -> String {
    let r = s.execute("bim.props.find", &json!({"where": {"type_mark": mark}, "limit": 10})).expect("find");
    let hs: Vec<String> = r["handles"].as_array().expect("handles").iter().filter_map(|h| h.as_str().map(str::to_string)).collect();
    assert_eq!(hs.len(), 1, "one device {mark}: {hs:?}");
    hs[0].clone()
}

fn props(s: &mut Session, mark: &str) -> Value {
    let h = handle_of(s, mark);
    s.execute("bim.props.get", &json!({"handle": h})).expect("get")["elements"][0]["props"].clone()
}

/// A device box's bottom and top (inches over the floor).
fn z_of(s: &mut Session, mark: &str) -> (f64, f64) {
    let h = Handle::parse_hex(&handle_of(s, mark)).expect("hex");
    let d = s.doc().expect("doc");
    let e = d.model.get(h).expect("device");
    let EntityKind::Mesh(m) = &e.kind else { panic!("a mesh") };
    m.vertices.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v.z), hi.max(v.z)))
}

fn signs() -> Vec<Value> {
    vec![
        // On the north wall over the door, its schedule row "CEILING/VARIES" and no height.
        device(9.5, 9.75, "X1", "exit_sign", json!({})),
        // An exit sign by its words only (no kind read), on the south wall 9' from the door.
        device(20.0, 0.75, "X2", "device", json!({"device_type": "EXIT SIGN"})),
        // A floor-level exit path sign its typical plan prints at 8" AFF: kept.
        device(3.0, 0.75, "X3", "exit_sign", json!({"mount_height_in": "8", "mount_height_note": "X3 8\" AFF"})),
        // A receptacle: still the usual 18".
        device(5.0, 0.75, "R1", "receptacle", json!({})),
    ]
}

#[test]
fn an_exit_sign_with_no_printed_height_is_over_its_door_head_not_at_18_inches() {
    let _g = serial();
    // A 7'-6" door head: the sign's bottom 6" over it (96"), not the 90" of a wall light's rule.
    let mut s = job(7.5, signs());
    let x1 = props(&mut s, "X1");
    assert_eq!(x1["mount_height_from"]["value"], "door_head_rule", "{x1:#}");
    assert_eq!(x1["mount_height"]["source"]["kind"], "rule", "{x1:#}");
    let doc = x1["mount_height"]["source"]["doc"].as_str().unwrap_or_default().to_string();
    assert!(doc.contains("over the door head") && doc.contains("the door it serves") && doc.contains("7'-6\""), "the basis: {x1:#}");
    let (z0, _) = z_of(&mut s, "X1");
    assert!((z0 - 96.0).abs() < 0.5, "X1's bottom 6\" over the 7'-6\" head: {z0}");
    assert!(x1["host_wall"]["value"].as_str().is_some_and(|h| !h.is_empty()), "set in its wall: {x1:#}");
    // Nine feet from any door: over the build's door head all the same, saying so.
    let x2 = props(&mut s, "X2");
    assert_eq!(x2["mount_height_from"]["value"], "door_head_rule", "{x2:#}");
    assert!(x2["mount_height"]["source"]["doc"].as_str().is_some_and(|d| d.contains("no door")), "{x2:#}");
    let (z0, _) = z_of(&mut s, "X2");
    assert!((z0 - 96.0).abs() < 0.5, "X2's bottom over the build's door head: {z0}");
    // A height printed for the sign itself (exit path marking) is the documents': kept.
    let x3 = props(&mut s, "X3");
    assert_eq!((x3["mount_height"]["value"].clone(), x3["mount_height_from"]["value"].clone()), (json!(8.0), json!("enlarged_plan_note")), "{x3:#}");
    // A receptacle keeps the usual device height.
    let r1 = props(&mut s, "R1");
    assert_eq!((r1["mount_height"]["value"].clone(), r1["mount_height_from"]["value"].clone()), (json!(18.0), json!("default")), "{r1:#}");
    // The check: no exit sign's bottom below 80" unless a document gives its height.
    for mark in ["X1", "X2"] {
        let (z0, _) = z_of(&mut s, mark);
        assert!(z0 >= 80.0, "{mark} bottom at {z0}\"");
    }
}

#[test]
fn an_exit_sign_follows_its_doors_head_height() {
    let _g = serial();
    // A 7'-0" head: the bottom at 90".
    let mut s = job(7.0, signs());
    let (z0, _) = z_of(&mut s, "X1");
    assert!((z0 - 90.0).abs() < 0.5, "X1's bottom 6\" over the 7'-0\" head: {z0}");
    let x1 = props(&mut s, "X1");
    assert!(x1["mount_height"]["source"]["doc"].as_str().is_some_and(|d| d.contains("7'-0\"")), "{x1:#}");
    // No exit sign counts as a default height (the job's "defaults by kind" line).
    let r = s.execute("bim.props.find", &json!({"where": {"mount_height_from": "default"}, "limit": 50})).expect("find");
    let defaults: Vec<String> = r["handles"].as_array().into_iter().flatten().filter_map(|h| h.as_str().map(str::to_string)).collect();
    assert_eq!(defaults.len(), 1, "only the receptacle: {defaults:?}");
}
