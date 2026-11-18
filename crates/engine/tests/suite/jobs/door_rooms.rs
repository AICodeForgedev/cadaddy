//! A door's two rooms are the rooms past its wall's two faces (Q6765): on a corridor plan a room's
//! entry door near the wall the room shares with its neighbour is between the corridor and its
//! own room, never the two rooms either side of that wall. Its `to_room` is the room its leaf
//! opens into; a door with a side that has no room is reported.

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

/// How far east the second storey's plan is drawn, feet (the build stacks it over the first).
const L2_DX: f64 = 100.0;

/// A line, feet.
fn line_in(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let p = |q: (f64, f64)| Vec3 { x: q.0 * 12.0, y: q.1 * 12.0, z: 0.0 };
    push(d, layer, EntityKind::Line(Line { a: p(a), b: p(b) }));
}

/// A door drawn open: its leaf from the hinge to `open`, its swing from the shut end round to it
/// (feet; the arc counter-clockwise from `start` to `end`).
fn door(d: &mut Drawing, hinge: (f64, f64), open: (f64, f64), start: f64, end: f64) {
    line_in(d, "A-DOOR", hinge, open);
    let center = Vec3 { x: hinge.0 * 12.0, y: hinge.1 * 12.0, z: 0.0 };
    push(d, "A-DOOR", EntityKind::Arc(Arc { center, radius: 36.0, start, end }));
}

/// A made-up corridor plan (feet): a corridor 6' deep along the south, two rooms north of it
/// sharing a 6" wall at x = 20'..20.5'. Each room's 3' entry door is in the corridor wall
/// (y = 6'..6.5') half a foot from that shared wall, hinged at the jamb nearer it and opening
/// north into its own room. A 3' door in the east wall opens from outside into the corridor.
/// Drawn twice: the first storey's plan and, `L2_DX` east of it, the second's.
fn corridor_plan() -> Drawing {
    let mut d = Drawing::new_imperial();
    storey(&mut d, 0.0);
    storey(&mut d, L2_DX);
    d
}

fn storey(d: &mut Drawing, dx: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let at = |q: (f64, f64)| (q.0 + dx, q.1);
    let walls = [
        // The outside, outer face; the east wall's door at y = 1.5'..4.5'.
        ((0.0, 0.0), (40.5, 0.0)),
        ((40.5, 0.0), (40.5, 1.5)),
        ((40.5, 4.5), (40.5, 20.5)),
        ((40.5, 20.5), (0.0, 20.5)),
        ((0.0, 20.5), (0.0, 0.0)),
        // Its inner face.
        ((0.5, 0.5), (40.0, 0.5)),
        ((40.0, 0.5), (40.0, 1.5)),
        ((40.0, 4.5), (40.0, 20.0)),
        ((40.0, 20.0), (0.5, 20.0)),
        ((0.5, 20.0), (0.5, 0.5)),
        ((40.0, 1.5), (40.5, 1.5)),
        ((40.0, 4.5), (40.5, 4.5)),
        // The corridor wall: its corridor face, its rooms' face, the doors' jambs.
        ((0.5, 6.0), (16.5, 6.0)),
        ((19.5, 6.0), (21.0, 6.0)),
        ((24.0, 6.0), (40.0, 6.0)),
        ((0.5, 6.5), (16.5, 6.5)),
        ((19.5, 6.5), (20.0, 6.5)),
        ((20.5, 6.5), (21.0, 6.5)),
        ((24.0, 6.5), (40.0, 6.5)),
        ((16.5, 6.0), (16.5, 6.5)),
        ((19.5, 6.0), (19.5, 6.5)),
        ((21.0, 6.0), (21.0, 6.5)),
        ((24.0, 6.0), (24.0, 6.5)),
        // The wall the two rooms share.
        ((20.0, 6.5), (20.0, 20.0)),
        ((20.5, 6.5), (20.5, 20.0)),
    ];
    for (a, b) in walls {
        line_in(d, "A-WALL", at(a), at(b));
    }
    // West room's door: hinge at its east jamb (19.5', 6.5'), shut towards the west jamb, open north.
    door(d, at((19.5, 6.5)), at((19.5, 9.5)), FRAC_PI_2, PI);
    // East room's door: hinge at its west jamb (21', 6.5'), shut towards the east jamb, open north.
    door(d, at((21.0, 6.5)), at((21.0, 9.5)), 0.0, FRAC_PI_2);
    // The outside door: hinge at (40', 4.5'), shut towards (40', 1.5'), open west into the corridor.
    door(d, at((40.0, 4.5)), at((37.0, 4.5)), PI, 1.5 * PI);
}

fn job() -> Session {
    let mut s = Session::new();
    s.open_drawing(corridor_plan(), "Sample Corridor Plan", None);
    s.execute("layer.new", &json!({"name": "A-ROOM-TAG", "current": true})).expect("layer");
    // Each room's tag at its middle (inches); the second storey's rooms numbered in the 300s.
    for (dx, n) in [(0.0, 200), (L2_DX * 12.0, 300)] {
        for (name, number, x, y) in [("GUEST ROOM", n + 1, 120.0, 156.0), ("GUEST ROOM", n + 2, 360.0, 156.0), ("CORRIDOR", n, 240.0, 36.0)] {
            s.execute("text", &json!({"at": [x + dx, y], "text": name, "height": 6})).expect("text");
            s.execute("text", &json!({"at": [x + dx, y - 10.0], "text": number.to_string(), "height": 6})).expect("text");
        }
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12, "stack": true,
        "levels": [
            {"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 600, 400], "base": [0, 0]},
            {"name": "L2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [1100, -100, 1800, 400], "base": [1200, 0]}
        ],
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "Partition"}, {"layer": "A-DOOR", "role": "door"}, {"layer": "A-ROOM-TAG", "role": "room_tag"}],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "openings": {"enabled": true, "min_ft": 1.5, "max_ft": 16.0, "door_head_ft": 7.0, "window_head_ft": 7.0, "window_sill_ft": 2.0},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({})).expect("build");
    s
}

/// Each built door on `level`: (x of its middle, feet; from_room; to_room) as its props say.
fn door_rooms(s: &mut Session, level: &str) -> Vec<(f64, Option<String>, Option<String>)> {
    let r = s.execute("bim.props.find", &json!({"kind": "door", "limit": 50})).expect("find");
    let hs: Vec<String> = r["handles"].as_array().expect("handles").iter().filter_map(|h| h.as_str().map(str::to_string)).collect();
    let mut out = Vec::new();
    for h in hs {
        let g = s.execute("bim.props.get", &json!({"handle": h})).expect("get");
        let p = &g["elements"][0]["props"];
        let text = |k: &str| p[k]["value"].as_str().map(str::to_string);
        if text("level").as_deref() != Some(level) {
            continue;
        }
        let at = s.execute("bim.element", &json!({"handle": h})).ok().and_then(|v| v["at"][0].as_f64()).unwrap_or(f64::NAN);
        out.push((at, text("from_room"), text("to_room")));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// `n`: the storey's corridor number (its rooms n + 1, n + 2).
fn entry_doors_are_between_the_corridor_and_their_own_rooms(doors: &[(f64, Option<String>, Option<String>)], n: u32, what: &str) {
    let s = |v: u32| Some(v.to_string());
    let west = doors.iter().find(|d| d.0 > 15.0 && d.0 < 20.5).unwrap_or_else(|| panic!("{what}: the west room's door: {doors:?}"));
    let east = doors.iter().find(|d| d.0 > 20.5 && d.0 < 26.0).unwrap_or_else(|| panic!("{what}: the east room's door: {doors:?}"));
    // From the corridor into each door's own room (its leaf opens into the room).
    assert_eq!((west.1.clone(), west.2.clone()), (s(n), s(n + 1)), "{what}: west room's entry door: {doors:?}");
    assert_eq!((east.1.clone(), east.2.clone()), (s(n), s(n + 2)), "{what}: east room's entry door: {doors:?}");
}

#[test]
fn a_rooms_entry_door_by_the_wall_it_shares_is_between_the_corridor_and_its_own_room() {
    let _g = serial();
    let mut s = job();
    let built = s.execute("bim.props.find", &json!({"kind": "door", "limit": 50})).expect("find");
    assert_eq!(built["handles"].as_array().map(Vec::len), Some(6), "three doors a storey: {built:#}");
    // The fill names them from the rooms past the wall's faces, on the stacked storey too.
    s.execute("bim.props.fill", &json!({})).expect("fill");
    for (level, n) in [("L1", 200), ("L2", 300)] {
        entry_doors_are_between_the_corridor_and_their_own_rooms(&door_rooms(&mut s, level), n, &format!("bim.props.fill {level}"));
    }
    // rooms.graph does too, and connects each corridor to its rooms.
    let g = s.execute("rooms.graph", &json!({})).expect("graph");
    for (level, n) in [("L1", 200), ("L2", 300)] {
        let doors = door_rooms(&mut s, level);
        entry_doors_are_between_the_corridor_and_their_own_rooms(&doors, n, &format!("rooms.graph {level}"));
        // The outside door: the corridor it opens into, nothing on the other side.
        let outside = doors.iter().find(|d| d.0 > 38.0).unwrap_or_else(|| panic!("the outside door: {doors:?}"));
        assert_eq!((outside.1.clone(), outside.2.clone()), (None, Some(n.to_string())), "{level}: {doors:?}");
    }
    let mut edges: Vec<(String, String)> = g["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|e| (e["from"].as_str().unwrap_or_default().to_string(), e["to"].as_str().unwrap_or_default().to_string()))
        .collect();
    edges.sort();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(edges, [pair("200", "201"), pair("200", "202"), pair("300", "301"), pair("300", "302")], "{g:#}");
    assert_eq!(g["by_swing"], 6, "each door's to_room by its swing: {g:#}");
    // The outside doors (no room on their from side) are reported, and nothing else.
    assert_eq!(g["reported"]["count"], 2, "{g:#}");
    for r in g["reported"]["first"].as_array().expect("reported") {
        assert!(r["why"].as_str().is_some_and(|w| w.contains("no room on its from side")), "{g:#}");
    }
    // Run again: the same.
    s.execute("rooms.graph", &json!({})).expect("again");
    entry_doors_are_between_the_corridor_and_their_own_rooms(&door_rooms(&mut s, "L2"), 300, "rooms.graph again");
}

#[test]
fn hostile_door_rooms_never_panic() {
    let _g = serial();
    let mut s = Session::new();
    // No model, no rooms, no doors.
    let g = s.execute("rooms.graph", &json!({})).expect("empty");
    assert_eq!(g["connected"], 0, "{g:#}");
    assert_eq!(g["reported"]["count"], 0, "{g:#}");
    let _ = s.execute("rooms.graph", &json!({"set": "yes"}));
    let _: Value = s.execute("rooms.graph", &json!({"set": false})).unwrap_or(Value::Null);
}

/// Q6783: the base round each room is its wall faces less every door in them, a door between two
/// rooms in both, on a storey built one by one and on the storey stacked over it alike. The guest
/// rooms' entry doors are drawn open square to their wall (as a typical unit's plan draws them):
/// their element's box is 1 1/2' into the room, and the rooms are traced through the open doorway
/// round the swing (the corridor's outline takes in each swing's quarter circle, the guest room's
/// leaves it out). No base runs round a swing or across a doorway.
#[test]
fn the_base_round_a_room_is_its_faces_less_its_doors() {
    let _g = serial();
    let mut s = job();
    let counted = s.execute("bim.count", &json!({"kind": "base", "group_by": "room"})).expect("count");
    let base_of = |number: &str| -> f64 {
        counted["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["room"].as_str().is_some_and(|l| l.ends_with(&format!(" {number}"))))
            .filter_map(|r| r["length_ft"].as_f64())
            .sum()
    };
    // The faces (feet): each guest room 19.5' x 13.5' with its 3' entry door; the corridor
    // 39.5' x 5.5' with the two entry doors and the 3' outside door.
    let guest = 2.0 * (19.5 + 13.5) - 3.0;
    let corridor = 2.0 * (39.5 + 5.5) - 9.0;
    for (level, n) in [("L1", 200u32), ("L2", 300)] {
        for (number, want) in [(n, corridor), (n + 1, guest), (n + 2, guest)] {
            let got = base_of(&number.to_string());
            assert!((got - want).abs() <= 0.01 * want, "{level} room {number}: base {got:.2} ft, its faces less its doors {want:.2} ft: {counted:#}");
        }
    }
}
