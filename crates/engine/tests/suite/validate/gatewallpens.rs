//! Q6803 fix-gate-regress-407f9a077: Gate A on a plan drawn in pens. A heavy wall stands 1"
//! beside a longer, lighter partition (a rated wall beside a partition, as at a shaft or a
//! demising wall), with a wall teed onto the partition. Receptacles and switches are drawn on the
//! partition's faces, lights in the rooms on the switches' legs.
//!
//! Q6764 took every wall reading heaviest-first, so the heavy wall's face paired with the
//! partition's far face won over the partition's own reading: the partition was dropped and the
//! devices drawn on it were left off any wall. Gate A saw it as host pass % and G-HOST problems,
//! E-SWITCH-LEG problems and elements outside the building. Measured with `validate.measure`
//! (the gate's own numbers), every device drawn on a wall is on a wall face, every switch
//! controls the lights of its own room, and nothing is outside the building.
//!
//! The job builds its devices from the plan's tags and seats each in the wall it is drawn on.
//! With that wall dropped, a device was seated in another wall, often in another room (a switch
//! of one room on the far side of a tee, a receptacle of the room west of the partition in the
//! room east of it), where Gate A sees a switch controlling another room's lights, or a device
//! outside the building when the next wall is an outside one. Each built device stays in the
//! room it is drawn in, at its drawn spot.

use std::sync::Arc;

use cadaddy_engine::Session;
use cadaddy_engine::doc::props::{self, Prop, Source};
use cadaddy_engine::doc::{Attrib, AttribModes, AttribProps, Block, Entity, EntityKind, Insert, Line, Text};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// The plan's origin on the drawing (inches; 1 drawing unit = 1 inch).
const OX: f64 = 1200.0;
const OY: f64 = 1000.0;
const SW: f64 = 3456.0;
const SH: f64 = 2304.0;

/// The building, inches: 50' × 24', its outside wall 6" (heavy).
const W: f64 = 600.0;
const H: f64 = 288.0;
const T: f64 = 6.0;
/// The heavy wall: faces at these x, from the south wall's inside face up to `HEAVY_TOP`.
const HEAVY: (f64, f64) = (293.0, 299.0);
const HEAVY_TOP: f64 = 144.0;
/// The lighter partition 1" east of it, the building's full depth.
const PART: (f64, f64) = (300.0, 304.875);
/// A partition teed onto the partition's east face, running east to the outside wall.
const TEE: (f64, f64) = (200.0, 204.875);

fn at(p: [f64; 2]) -> [f64; 2] {
    [OX + p[0], OY + p[1]]
}

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("line", &json!({"points": [at(a), at(b)]})).unwrap();
}

fn text(s: &mut Session, p: [f64; 2], t: &str) {
    s.execute("text", &json!({"at": at(p), "text": t, "height": 6})).unwrap();
}

fn pen(s: &mut Session, mm: f64) {
    s.execute("lweight", &json!({"lineweight": mm})).unwrap();
}

/// The walls: outlines in a heavy pen (0.50 mm), the partitions in a lighter one (0.35 mm).
fn walls(s: &mut Session) {
    layer(s, "A-WALL");
    pen(s, 0.5);
    for i in [0.0, T] {
        line(s, [i, i], [W - i, i]);
        line(s, [W - i, i], [W - i, H - i]);
        line(s, [W - i, H - i], [i, H - i]);
        line(s, [i, H - i], [i, i]);
    }
    for x in [HEAVY.0, HEAVY.1] {
        line(s, [x, T], [x, HEAVY_TOP]);
    }
    pen(s, 0.35);
    for x in [PART.0, PART.1] {
        line(s, [x, T], [x, H - T]);
    }
    for y in [TEE.0, TEE.1] {
        line(s, [PART.1, y], [W - T, y]);
    }
}

/// Device blocks at building points (inches) on `layer`, each with a TYPE attribute.
fn place(s: Session, devs: &[([f64; 2], &str, &str)]) -> (Session, Vec<String>) {
    let mut d = (*s.doc().unwrap()).clone();
    let style = d.model.iter().find_map(|e| if let EntityKind::Text(t) = &e.kind { Some(t.clone()) } else { None }).unwrap();
    if !d.blocks.contains_key("DEV") {
        let mut b = Block::new("DEV");
        let h = d.new_handle();
        b.entities.push(Entity::new(h, EntityKind::Line(Line { a: Vec3::new(-2.0, 0.0, 0.0), b: Vec3::new(2.0, 0.0, 0.0) })));
        d.blocks.insert("DEV".into(), Arc::new(b));
    }
    let mut hs = Vec::new();
    for (p, ty, lay) in devs {
        let attribs = vec![Attrib {
            tag: "TYPE".into(),
            text: Text { value: ty.to_string(), ..style.clone() },
            invisible: true,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        }];
        let q = at(*p);
        let ins = Insert {
            block: "DEV".into(),
            insert: Vec3::new(q[0], q[1], 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs,
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        let h = d.new_handle();
        let mut e = Entity::new(h, EntityKind::Insert(ins));
        e.common.layer = lay.to_string().into();
        d.model.push(e);
        hs.push(h.hex());
    }
    let mut s2 = Session::empty();
    s2.open_drawing(d, "Sample Job", None);
    (s2, hs)
}

/// Store properties on objects, as the job's readers do.
fn set_props(s: Session, sets: &[(&str, &str, &str)]) -> Session {
    let mut d = (*s.doc().unwrap()).clone();
    for (handle, key, value) in sets {
        let h = cadaddy_engine::doc::Handle::parse_hex(handle).unwrap();
        d.modify_entity(h, |e| {
            let mut store = props::read(&e.common.xdata);
            store.set(key, Prop::new(json!(value), Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &store).into();
        })
        .unwrap();
    }
    let mut s2 = Session::empty();
    s2.open_drawing(d, "Sample Job", None);
    s2
}

fn spec() -> Value {
    let wall = json!({"ceiling": false, "aff_ft": 1.5, "size_ft": [0.25, 0.1, 0.33]});
    let switch = json!({"ceiling": false, "aff_ft": 4.0, "size_ft": [0.25, 0.1, 0.33]});
    let lum = json!({"ceiling": true, "aff_ft": 9.0, "size_ft": [0.5, 0.5, 0.3]});
    json!({
        "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [OX, OY], "region": [0, 0, SW, SH]}],
        "layers": [
            {"layer": "A-WALL", "role": "wall", "wall_type": "X"},
            {"layer": "E-POWR", "role": "device"},
            {"layer": "E-LITE", "role": "device"},
            {"layer": "A-ROOM-TAG", "role": "room_tag"}
        ],
        "wall_types": [{"name": "X", "thickness_in": 6}],
        "rooms": [{"name": "Office", "number": "901"}, {"name": "Office", "number": "902"}, {"name": "Office", "number": "903"}],
        "devices": {"by_type": {"DUPLEX": wall, "S": switch, "A": lum}},
        "sheets": [
            {"number": "X-901", "title": "FLOOR PLAN - LEVEL ONE", "discipline": "A", "level": "L1", "source": "model", "rect": [0.0, 0.0, SW, SH],
             "registration": {"reference": "X-901", "method": "reference", "a": 1.0, "b": 0.0, "tx": 0.0, "ty": 0.0, "matched": 4}}
        ]
    })
}

/// The rooms: 901 west of the partition, 902 east of it south of the tee, 903 north of the tee.
/// Each has a switch on a wall face and a light on its leg; receptacles on the partition's two
/// faces (beside the heavy wall and past its end) and on the heavy wall.
fn build() -> Session {
    let mut s = Session::new();
    walls(&mut s);
    pen(&mut s, 0.25);
    layer(&mut s, "A-ROOM-TAG");
    text(&mut s, [150.0, 60.0], "901");
    text(&mut s, [450.0, 60.0], "902");
    text(&mut s, [450.0, 240.0], "903");
    layer(&mut s, "G-FRAME");
    s.execute("pline", &json!({"vertices": [[0.0, 0.0], [SW, 0.0], [SW, SH], [0.0, SH]], "closed": true})).unwrap();
    let devs: [([f64; 2], &str, &str); 10] = [
        // Receptacles: the partition's east face in 902 (beside the heavy wall) and 903, its
        // west face in 901 past the heavy wall's end, the heavy wall's west face in 901.
        ([PART.1, 96.0], "DUPLEX", "E-POWR"),
        ([PART.1, 240.0], "DUPLEX", "E-POWR"),
        ([PART.0, 240.0], "DUPLEX", "E-POWR"),
        ([HEAVY.0, 72.0], "DUPLEX", "E-POWR"),
        // Switches on the partition's faces, one per room.
        ([PART.1, 180.0], "S", "E-LITE"),
        ([PART.1, 262.0], "S", "E-LITE"),
        ([PART.0, 200.0], "S", "E-LITE"),
        // A light in each room.
        ([450.0, 110.0], "A", "E-LITE"),
        ([450.0, 255.0], "A", "E-LITE"),
        ([150.0, 150.0], "A", "E-LITE"),
    ];
    let (mut s, h) = place(s, &devs);
    s.execute("bspec.set", &json!({"spec": spec(), "replace": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    let kind = |s: &mut Session, hs: &[&String], k: &str| {
        s.execute("bim.source", &json!({"handles": hs, "status": "fixed", "source": "X-911", "kind": k})).unwrap();
    };
    kind(&mut s, &[&h[0], &h[1], &h[2], &h[3]], "receptacle");
    kind(&mut s, &[&h[4], &h[5], &h[6]], "switch");
    kind(&mut s, &[&h[7], &h[8], &h[9]], "luminaire");
    let mut sets: Vec<(&str, &str, &str)> = Vec::new();
    for x in &h[4..] {
        sets.push((x, "switch_leg", "a"));
    }
    for x in &h[4..7] {
        sets.push((x, "type", "switch, single pole"));
    }
    set_props(s, &sets)
}

fn metric(r: &Value, k: &str) -> f64 {
    r["metrics"][k].as_f64().unwrap_or_else(|| panic!("no metric {k} in {}", r["metrics"]))
}

#[test]
fn gate_a_devices_drawn_on_a_lighter_partition_beside_a_heavy_wall_stay_hosted_in_their_rooms() {
    let mut s = build();
    let r = s.execute("validate.measure", &json!({"commit": "made-up", "label": "pens", "rooms": ["901", "902", "903"]})).unwrap();
    let m = &r["metrics"];
    let gate = [
        ("gate_a.host_pass_pct", metric(&r, "gate_a.host_pass_pct")),
        ("gate_a.host_fail", metric(&r, "gate_a.host_fail")),
        ("gate_a.outside_building", metric(&r, "gate_a.outside_building")),
        ("building.G-HOST.problems", metric(&r, "building.G-HOST.problems")),
        ("building.E-SWITCH-LEG.problems", metric(&r, "building.E-SWITCH-LEG.problems")),
        ("building.E-SWITCH-LEG.accuracy_pct", metric(&r, "building.E-SWITCH-LEG.accuracy_pct")),
        ("rooms.found", metric(&r, "rooms.found")),
    ];
    eprintln!("GATE {gate:?}");
    // Every device drawn on a wall face is on one: 4 receptacles and 3 switches.
    assert_eq!(metric(&r, "gate_a.host_pass"), 7.0, "{gate:?} {m}");
    assert_eq!(metric(&r, "gate_a.host_pass_pct"), 100.0, "{gate:?} {m}");
    assert_eq!(metric(&r, "building.G-HOST.problems"), 0.0, "{gate:?} {m}");
    // Every switch controls the light of its own room.
    assert_eq!((metric(&r, "building.E-SWITCH-LEG.problems"), metric(&r, "building.E-SWITCH-LEG.accuracy_pct")), (0.0, 100.0), "{gate:?} {m}");
    // Nothing outside the building, and the three rooms traced.
    assert_eq!(metric(&r, "gate_a.outside_building"), 0.0, "{gate:?} {m}");
    assert_eq!(metric(&r, "rooms.found"), 3.0, "{gate:?} {m}");
}

/// The plan's devices for the job to build (tags read off the plan): spot (inches), kind, type
/// mark, mounting height (inches) and the room it is drawn in.
const TAGGED: [([f64; 2], &str, &str, &str, &str); 10] = [
    ([PART.1 + 1.0, 96.0], "receptacle", "R1", "18", "902"),
    ([PART.1 + 1.0, 240.0], "receptacle", "R1", "18", "903"),
    ([PART.0 - 1.0, 240.0], "receptacle", "R1", "18", "901"),
    ([HEAVY.0 - 1.0, 72.0], "receptacle", "R1", "18", "901"),
    ([PART.1 + 1.0, 180.0], "switch", "S", "48", "902"),
    ([PART.1 + 1.0, 262.0], "switch", "S", "48", "903"),
    ([PART.0 - 1.0, 200.0], "switch", "S", "48", "901"),
    ([450.0, 110.0], "luminaire", "A", "108", "902"),
    ([450.0, 255.0], "luminaire", "A", "108", "903"),
    ([150.0, 150.0], "luminaire", "A", "108", "901"),
];

/// The same plan with its devices as tags, built by the job's device build.
fn build_tagged() -> Session {
    let mut s = Session::new();
    walls(&mut s);
    pen(&mut s, 0.25);
    layer(&mut s, "A-ROOM-TAG");
    text(&mut s, [150.0, 60.0], "901");
    text(&mut s, [450.0, 60.0], "902");
    text(&mut s, [450.0, 240.0], "903");
    let tags: Vec<Value> = TAGGED
        .iter()
        .map(|(p, k, sym, h, _)| {
            let q = at(*p);
            let a = [q[0] / 12.0, q[1] / 12.0];
            json!({"id": format!("device:1:{},{}", a[0], a[1]), "kind": k, "level": "L1", "at_ft": a, "fields": {
                "symbol": {"value": sym, "source": "plan"}, "sheet": {"value": "E-1", "source": "plan"},
                "circuit": {"value": "A-1", "source": "plan"}, "switch_leg": {"value": "a", "source": "plan"},
                "mount_height_in": {"value": h, "source": "note"}
            }})
        })
        .collect();
    let mut sp = spec();
    sp["tags"] = json!(tags);
    s.execute("bspec.set", &json!({"spec": sp, "replace": true})).unwrap();
    s.execute("model.build", &json!({})).unwrap();
    s
}

#[test]
fn gate_a_job_built_devices_stay_in_the_room_and_wall_they_are_drawn_on() {
    let mut s = build_tagged();
    let r = s.execute("validate.prescreen", &json!({"level": "L1", "all": true, "limit": 80, "rules": ["G-HOST", "E-SWITCH-LEG"]})).unwrap();
    let fs: Vec<Value> = r["findings"].as_array().cloned().unwrap_or_default();
    let brief: Vec<String> = fs.iter().map(|f| format!("{} {} {} at {} in {}", f["rule"], f["verdict"], f["handle"], f["at"], f["area"])).collect();
    // Every wall device drawn on the plan: one G-HOST pass in its own room, within a foot of
    // its drawn spot (seated in the wall it is drawn 1" in front of).
    for (p, kind, _, _, room) in TAGGED.iter().filter(|t| t.1 != "luminaire") {
        let q = [(at(*p)[0] - OX) / 12.0, (at(*p)[1] - OY) / 12.0];
        let here = fs.iter().filter(|f| f["rule"] == "G-HOST" && f["verdict"] == "pass").find(|f| {
            let a = f["at"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).unwrap_or_default();
            a.len() == 2 && (a[0] - q[0]).hypot(a[1] - q[1]) <= 1.0 && f["area"] == format!("L1/{room}")
        });
        assert!(here.is_some(), "the {kind} drawn at {q:?} ft in {room}: none on a wall there in its room: {brief:#?}");
    }
    // The gate's own numbers on the job-built model.
    let m = s.execute("validate.measure", &json!({"commit": "made-up", "rooms": ["901", "902", "903"]})).unwrap();
    let g = |k: &str| m["metrics"][k].as_f64().unwrap_or(f64::NAN);
    let gate = [
        ("gate_a.host_pass_pct", g("gate_a.host_pass_pct")),
        ("gate_a.outside_building", g("gate_a.outside_building")),
        ("building.E-SWITCH-LEG.pass", g("building.E-SWITCH-LEG.pass")),
        ("building.E-SWITCH-LEG.problems", g("building.E-SWITCH-LEG.problems")),
    ];
    eprintln!("GATE-JOB {gate:?}");
    assert_eq!(gate.map(|x| x.1), [100.0, 0.0, 3.0, 0.0], "{gate:?} {brief:#?}");
}
