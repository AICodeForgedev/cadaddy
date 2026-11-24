//! An elevator's hoistway, pit and overrun built from its documents (Q6608): the shaft at the
//! clear size the submittal gives, where the plan's shaft walls are, never along the car outline
//! drawn inside it; a side the plan draws no wall on walled in the shaft's type; the pit below
//! the lowest landing to its depth; the overrun above the roof to the overhead, the roof unit
//! over it standing on its roof (its design base kept beside).

use cadaddy_engine::Session;
use cadaddy_engine::cmd::wallgen::made_as;
use cadaddy_engine::doc::{Arc, Drawing, Entity, EntityKind, Handle, Line};
use cadaddy_engine::geom::Vec3;
use serde_json::{Value, json};

/// A line in inches on `layer`.
fn line_in(d: &mut Drawing, layer: &str, a: (f64, f64), b: (f64, f64)) {
    let h = Handle(d.handseed.max(0x100));
    d.handseed = h.0 + 1;
    let mut e = Entity::new(h, EntityKind::Line(Line { a: Vec3 { x: a.0, y: a.1, z: 0.0 }, b: Vec3 { x: b.0, y: b.1, z: 0.0 } }));
    e.common.layer = layer.into();
    d.model.push(e);
}

/// The sides of the rectangle `lo..hi` (inches) whose `keep` is true (south, east, north, west).
fn sides(d: &mut Drawing, layer: &str, (x0, y0): (f64, f64), (x1, y1): (f64, f64), keep: [bool; 4]) {
    let all = [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))];
    for ((a, b), k) in all.into_iter().zip(keep) {
        if k {
            line_in(d, layer, a, b);
        }
    }
}

/// Plans side by side: storey `i`'s at x = 3000 i.
const STEP: f64 = 3000.0;
/// The shaft's clear box on each plan (inches, before the plan's x offset): 7'-4" x 5'-11".
const CLEAR: ((f64, f64), (f64, f64)) = ((300.0, 200.0), (388.0, 271.0));

/// The landing door's opening in the shaft's south wall (inches across, before the plan's x
/// offset): 3' wide.
const DOOR: (f64, f64) = (326.0, 362.0);

/// A storey: a 40' x 30' building of 8" walls, the hoistway's 8" walls (`east`: whether its east
/// wall is drawn; `door`: its south wall has the landing's door drawn, a swing door opening out)
/// and the car drawn inside it as a 4" double outline.
fn storey_with(d: &mut Drawing, ox: f64, east: bool, door: bool) {
    let all = [true; 4];
    sides(d, "A-WALL", (ox, 0.0), (ox + 480.0, 360.0), all);
    sides(d, "A-WALL", (ox + 8.0, 8.0), (ox + 472.0, 352.0), all);
    let ((x0, y0), (x1, y1)) = CLEAR;
    let keep = [!door, east, true, true];
    sides(d, "A-WALL", (ox + x0 - 8.0, y0 - 8.0), (ox + x1 + 8.0, y1 + 8.0), keep);
    sides(d, "A-WALL", (ox + x0, y0), (ox + x1, y1), keep);
    if door {
        for y in [y0 - 8.0, y0] {
            line_in(d, "A-WALL", (ox + x0 - if y < y0 { 8.0 } else { 0.0 }, y), (ox + DOOR.0, y));
            line_in(d, "A-WALL", (ox + DOOR.1, y), (ox + x1 + if y < y0 { 8.0 } else { 0.0 }, y));
        }
        // The leaf hinged at the west jamb, open out to the landing, and its swing.
        let hinge = (ox + DOOR.0, y0 - 8.0);
        line_in(d, "A-DOOR", hinge, (hinge.0, hinge.1 - 36.0));
        let h = Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        let center = Vec3 { x: hinge.0, y: hinge.1, z: 0.0 };
        let mut e = Entity::new(h, EntityKind::Arc(Arc { center, radius: 36.0, start: 1.5 * std::f64::consts::PI, end: 2.0 * std::f64::consts::PI }));
        e.common.layer = "A-DOOR".into();
        d.model.push(e);
    }
    // The car: 4" walls, 12" off the shaft's faces.
    sides(d, "A-WALL", (ox + x0 + 12.0, y0 + 12.0), (ox + x1 - 12.0, y1 - 12.0), all);
    sides(d, "A-WALL", (ox + x0 + 16.0, y0 + 16.0), (ox + x1 - 16.0, y1 - 16.0), all);
}

fn storey(d: &mut Drawing, ox: f64, east: bool) {
    storey_with(d, ox, east, false);
}

/// The test building, its spec stored; the session. `stray`: Level 1 draws another wall 1'-4"
/// east of the shaft's (9'-4" from its west wall's face; the tracer pairs its line with the
/// shaft's east wall line there, so that storey shows the stray wall's face, not the shaft's).
fn building_with(stray: bool) -> Session {
    let mut d = Drawing::default();
    storey(&mut d, 0.0, true);
    if stray {
        sides(&mut d, "A-WALL", (412.0, 192.0), (420.0, 282.0), [false, true, false, true]);
    }
    // Level 2 draws no east wall for the shaft (with the stray wall, it does: the other two
    // storeys agree on the shaft's width).
    storey(&mut d, STEP, stray);
    storey(&mut d, 2.0 * STEP, true);
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let ((x0, y0), (x1, y1)) = CLEAR;
    let mut levels = Vec::new();
    let mut circulation = Vec::new();
    for (i, (name, elev)) in [("Level 1", 0.0), ("Level 2", 10.0), ("Level 3", 20.0), ("Roof", 30.0)].into_iter().enumerate() {
        let ox = STEP * i as f64;
        levels.push(json!({"name": name, "elevation_ft": elev, "height_ft": 10, "ceiling_ft": 9, "base": [ox, 0], "region": [ox - 100.0, -100, ox + 1000.0, 1000]}));
        if i < 3 {
            // The trace a plan tracer makes of it: the car's inside.
            circulation.push(json!({"kind": "hoistway", "level": name, "name": "ELEV.", "at": [ox + 344.0, 237.0],
                "rects": [[[ox + x0 + 16.0, y0 + 16.0], [ox + x1 - 16.0, y1 - 16.0]]]}));
        }
    }
    // A unit on the roof plan over the shaft.
    let r = 3.0 * STEP;
    let unit = [[r + 320.0, 220.0], [r + 360.0, 220.0], [r + 360.0, 250.0], [r + 320.0, 250.0]];
    let spec = json!({
        "version": 1, "units_per_foot": 12, "stack": false,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "CMU-8"}],
        "wall_types": [{"name": "CMU-8", "thickness_in": 8}],
        "circulation": circulation,
        "exterior": {"equipment": [{"name": "EF-X", "level": "Roof", "outline": unit, "height_ft": 3.0}]},
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s
}

fn building() -> Session {
    building_with(false)
}

/// The built elements made as `part` on `level`: (handle, plan bounds, z range).
fn made(s: &Session, part: &str, level: &str) -> Vec<(Handle, [f64; 4], (f64, f64), Entity)> {
    let d = s.doc().unwrap();
    d.model
        .iter()
        .filter(|e| made_as(e).as_deref() == Some(part))
        .filter(|e| cadaddy_engine::cmd::bspec::made_level(e).is_some_and(|l| l == level))
        .filter_map(|e| {
            let EntityKind::Mesh(m) = &e.kind else { return None };
            let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            let mut z = (f64::INFINITY, f64::NEG_INFINITY);
            for v in &m.vertices {
                b = [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)];
                z = (z.0.min(v.z), z.1.max(v.z));
            }
            Some((e.handle, b, z, (**e).clone()))
        })
        .collect()
}

fn xdata_has(e: &Entity, what: &str) -> bool {
    e.common.xdata.iter().any(|t| t.value.contains(what))
}

/// The walls of a storey inside the shaft's clear box (less 3").
fn walls_inside(s: &Session, level: &str, ox: f64) -> usize {
    let ((x0, y0), (x1, y1)) = CLEAR;
    made(s, "wall", level)
        .iter()
        .filter(|(_, b, _, _)| {
            let c = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            c.0 > ox + x0 + 3.0 && c.0 < ox + x1 - 3.0 && c.1 > y0 + 3.0 && c.1 < y1 - 3.0
        })
        .count()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn the_shaft_pit_and_overrun_are_built_from_the_elevator_submittal() {
    let mut s = building();
    let read = s
        .execute("elevator.read", &json!({"text": "--- page 2 of 5 ---\nHOISTWAY 7'-4\" x 5'-11\", PIT 4'-8\", OVERHEAD 13'-10\"\n"}))
        .expect("elevator.read");
    assert_eq!(read["applied"], json!(true), "{read}");
    let built = s.execute("model.build", &json!({})).expect("build");
    let h = &built["hoistways"];
    assert_eq!(h["hoistways"], json!(3), "{h}");
    // Each storey's shaft is the submittal's clear size, at the shaft's walls, not the car's.
    for sh in h["shafts"].as_array().unwrap() {
        let c = sh["clear_ft"].as_array().unwrap();
        assert!(near(c[0].as_f64().unwrap(), 88.0 / 12.0, 0.02) && near(c[1].as_f64().unwrap(), 71.0 / 12.0, 0.02), "{sh}");
        assert_eq!(sh["size_from"], json!(["submittal", "submittal"]), "{sh}");
        let b = &sh["box"];
        let ox = if sh["level"] == json!("Level 2") {
            STEP
        } else if sh["level"] == json!("Level 3") {
            2.0 * STEP
        } else {
            0.0
        };
        assert!(near(b[0][0].as_f64().unwrap(), ox + 300.0, 0.5) && near(b[0][1].as_f64().unwrap(), 200.0, 0.5), "{sh}");
    }
    // No wall inside the shaft on any storey: the car's outline is no wall.
    for (i, l) in ["Level 1", "Level 2", "Level 3"].iter().enumerate() {
        assert_eq!(walls_inside(&s, l, STEP * i as f64), 0, "{l}: {h}");
    }
    // Level 2 draws no east wall: the shaft's wall stands there, of the shaft's type.
    let east: Vec<_> = made(&s, "wall", "Level 2").into_iter().filter(|(_, _, _, e)| xdata_has(e, "hoistway:ELEV.")).collect();
    assert_eq!(east.len(), 1, "{h}");
    let (_, b, z, e) = &east[0];
    assert!(near(b[0], STEP + 388.0, 0.5) && near(b[2], STEP + 396.0, 0.5) && near(b[1], 192.0, 0.5) && near(b[3], 279.0, 0.5), "{b:?}");
    assert!(near(z.0, 120.0, 0.01) && near(z.1, 240.0, 0.01), "{z:?}");
    assert!(xdata_has(e, "type:CMU-8") && xdata_has(e, "derived"), "{:?}", e.common.xdata);
    // The pit: 4'-8" below Level 1 (and its slab under it).
    let pits = made(&s, "hoistway-pit", "Level 1");
    assert_eq!(pits.len(), 1, "{h}");
    let (_, _, z, e) = &pits[0];
    assert!(near(z.1, 0.0, 0.01) && near(z.0, -56.0 - 12.0, 0.01), "{z:?}");
    assert!(xdata_has(e, "derived") && xdata_has(e, "pit_depth"), "{:?}", e.common.xdata);
    // The overrun: on the roof plan over the shaft, from the roof (30') to the overhead over
    // Level 3 (20' + 13'-10"), roofed (1').
    let over = made(&s, "elevator-overrun", "Roof");
    assert_eq!(over.len(), 1, "{h}");
    let (_, b, z, e) = &over[0];
    let top = (20.0 + 13.0 + 10.0 / 12.0) * 12.0;
    assert!(near(z.0, 360.0, 0.01) && near(z.1, top + 12.0, 0.01), "{z:?}");
    assert!(b[0] < 3.0 * STEP + 300.0 && b[2] > 3.0 * STEP + 388.0, "{b:?}");
    assert!(xdata_has(e, "derived"), "{:?}", e.common.xdata);
    // The roof unit over it stands on its roof, its design base kept.
    let units = made(&s, "equipment", "Roof");
    assert_eq!(units.len(), 1, "{built}");
    let (_, _, z, e) = &units[0];
    assert!(near(z.0, top + 12.0, 0.01), "{z:?}");
    assert!(xdata_has(e, "base_elevation_ft"), "{:?}", e.common.xdata);
    assert_eq!(h["equipmentOnOverrun"], json!(1), "{h}");
}

#[test]
fn with_no_submittal_the_shaft_is_the_plans_and_the_pit_and_overrun_follow_trade_practice() {
    let mut s = building();
    let built = s.execute("model.build", &json!({})).expect("build");
    let h = &built["hoistways"];
    assert_eq!(h["hoistways"], json!(3), "{h}");
    // The shaft's walls round the car, never the car.
    let l1 = h["shafts"].as_array().unwrap().iter().find(|x| x["level"] == json!("Level 1")).unwrap();
    let c = l1["clear_ft"].as_array().unwrap();
    assert!(near(c[0].as_f64().unwrap(), 88.0 / 12.0, 0.02) && near(c[1].as_f64().unwrap(), 71.0 / 12.0, 0.02), "{l1}");
    assert_eq!(walls_inside(&s, "Level 1", 0.0), 0, "{h}");
    let pits = made(&s, "hoistway-pit", "Level 1");
    assert_eq!(pits.len(), 1, "{h}");
    assert!(xdata_has(&pits[0].3, "inferred") && xdata_has(&pits[0].3, "trade practice"), "{:?}", pits[0].3.common.xdata);
    let over = made(&s, "elevator-overrun", "Roof");
    assert_eq!(over.len(), 1, "{h}");
    assert!(xdata_has(&over[0].3, "inferred"), "{:?}", over[0].3.common.xdata);
    let _: &Value = &built;
}

#[test]
fn elevator_read_needs_a_source_and_reads_a_submittal_file() {
    let mut s = building();
    assert!(s.execute("elevator.read", &json!({})).is_err());
    assert!(s.execute("elevator.read", &json!({"files": 3})).is_err());
    let dir = std::env::temp_dir().join(format!("cadaddy-hoistway-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Lift Submittal.txt"), "CLEAR HOISTWAY WIDTH 7'-4\"\nCLEAR HOISTWAY DEPTH 5'-11\"\n").unwrap();
    std::fs::write(dir.join("Fixture Data.txt"), "HOISTWAY 9'-0\" x 9'-0\"\n").unwrap();
    let r = s.execute("elevator.read", &json!({"files": [dir.to_string_lossy()]})).expect("read");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(r["files"], json!(["Lift Submittal.txt"]), "{r}");
    assert_eq!(r["elevator_data"]["width_ft"].as_array().map(Vec::len), Some(1), "{r}");
    assert!(near(r["elevator_data"]["depth_ft"][0].as_f64().unwrap(), 71.0 / 12.0, 1e-6), "{r}");
    let spec = s.execute("bspec.get", &json!({})).unwrap();
    assert!(spec["spec"]["elevator_data"]["width_ft"].is_array(), "{spec}");
}

/// A shop drawing's widths read twice, the misread one first: the storey whose walls happen to
/// fit it too still takes the one every storey's walls agree with (one shaft, one size).
#[test]
fn every_storey_of_one_shaft_takes_the_size_the_storeys_walls_agree_with() {
    let mut s = building_with(true);
    let text = "9'-4\" HOISTWAY WIDTH
7'-4\" HOISTWAY WIDTH
HOISTWAY DEPTH 5'-11\"
";
    let read = s.execute("elevator.read", &json!({"text": text})).expect("elevator.read");
    assert_eq!(read["elevator_data"]["width_ft"].as_array().map(Vec::len), Some(2), "{read}");
    let built = s.execute("model.build", &json!({})).expect("build");
    let h = &built["hoistways"];
    for sh in h["shafts"].as_array().unwrap() {
        let c = sh["clear_ft"].as_array().unwrap();
        assert!(near(c[0].as_f64().unwrap(), 88.0 / 12.0, 0.02) && near(c[1].as_f64().unwrap(), 71.0 / 12.0, 0.02), "{h}");
    }
    assert_eq!(h["pits"], json!(1), "{h}");
    assert_eq!(h["overruns"], json!(1), "{h}");
}

/// The building with every storey's landing door drawn in the shaft's south wall: a swing door,
/// as plans draw the hoistway's landing openings. Doors are read from the plan's door layer.
fn building_with_landing_doors() -> Session {
    let mut d = Drawing::default();
    for i in 0..3 {
        storey_with(&mut d, STEP * i as f64, true, true);
    }
    let mut s = Session::empty();
    s.open_drawing(d, "Sample Floor Plan", None);
    let ((x0, y0), (x1, y1)) = CLEAR;
    let mut levels = Vec::new();
    let mut circulation = Vec::new();
    for (i, (name, elev)) in [("Level 1", 0.0), ("Level 2", 10.0), ("Level 3", 20.0), ("Roof", 30.0)].into_iter().enumerate() {
        let ox = STEP * i as f64;
        levels.push(json!({"name": name, "elevation_ft": elev, "height_ft": 10, "ceiling_ft": 9, "base": [ox, 0], "region": [ox - 100.0, -100, ox + 1000.0, 1000]}));
        if i < 3 {
            circulation.push(json!({"kind": "hoistway", "level": name, "name": "ELEV.", "at": [ox + 344.0, 237.0],
                "rects": [[[ox + x0 + 16.0, y0 + 16.0], [ox + x1 - 16.0, y1 - 16.0]]]}));
        }
    }
    let spec = json!({
        "version": 1, "units_per_foot": 12, "stack": false,
        "levels": levels,
        "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "CMU-8"}, {"layer": "A-DOOR", "role": "door"}],
        "wall_types": [{"name": "CMU-8", "thickness_in": 8}],
        "openings": {"enabled": true, "min_ft": 1.5, "max_ft": 16.0, "door_head_ft": 7.0, "window_head_ft": 7.0, "window_sill_ft": 2.0},
        "circulation": circulation,
    });
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s
}

/// All the parts made as `part`, any level.
fn made_any(s: &Session, part: &str) -> Vec<(Handle, [f64; 4], (f64, f64), Entity)> {
    ["Level 1", "Level 2", "Level 3", "Roof"].iter().flat_map(|l| made(s, part, l)).collect()
}

/// Q6863: what the elevator's shop drawings draw in the hoistway is built, not the shaft alone: an
/// entrance at every landing in the wall its landing door is drawn in (the plan's swing door
/// there replaced, kept as the design value), the car's and the counterweight's rails the
/// hoistway's full height at the DBG the submittal gives, the counterweight, the buffers, the pit
/// ladder, a hall station at every landing, the hoist beam.
#[test]
fn the_hoistways_entrances_rails_and_equipment_are_built_from_the_shop_drawings() {
    let mut s = building_with_landing_doors();
    // Doors are read at the shaft: the swing doors the plan draws there.
    let text = "--- page 3 of 9 ---\nHOISTWAY 7'-4\" x 5'-11\", PIT 4'-8\", OVERHEAD 13'-10\"\n3'-2\" CLEAR OPENING   OPENING HEIGHT 7'-1\"\nLABELS - 1-1/2 HOUR U.L.\nCAR DBG 5'-2\"\nCWT DBG 2'-1\"\nSIDE COUNTERWEIGHT\n";
    let read = s.execute("elevator.read", &json!({"text": text})).expect("elevator.read");
    assert_eq!(read["elevator_data"]["car_dbg_ft"], json!(62.0 / 12.0), "{read}");
    let built = s.execute("model.build", &json!({})).expect("build");
    let h = &built["hoistways"];
    let eq = &h["equipment"];
    assert_eq!(eq["elevators"], json!(1), "{eq}");
    let el = &eq["elevator"][0];
    // Every landing has an entrance, on the south wall its door is drawn in.
    assert_eq!(el["landings"], json!(3), "{el}");
    assert_eq!(el["entrances"], json!(3), "{el}");
    assert_eq!(el["entrance_sides"], json!(["south", "south", "south"]), "{el}");
    for (i, l) in ["Level 1", "Level 2", "Level 3"].iter().enumerate() {
        let ox = STEP * i as f64;
        for part in ["elevator-sill", "elevator-header", "elevator-door-panel", "elevator-frame-head", "elevator-hall-station"] {
            assert_eq!(made(&s, part, l).len(), 1, "{l} {part}: {eq}");
        }
        assert_eq!(made(&s, "elevator-frame-jamb", l).len(), 2, "{l}: {eq}");
        // The panel closes the drawn opening's middle (3'-2" clear, 1" lap each side), at the
        // shaft's south face, from the landing floor to the opening's height.
        let (_, b, z, e) = &made(&s, "elevator-door-panel", l)[0];
        let mid = (DOOR.0 + DOOR.1) / 2.0;
        assert!(near((b[0] + b[2]) / 2.0, ox + mid, 0.5) && near(b[2] - b[0], 38.0 + 2.0, 0.5), "{b:?}");
        assert!(near(b[1], 200.0, 0.5), "{b:?}");
        assert!(near(z.0, 120.0 * i as f64, 0.01) && near(z.1, 120.0 * i as f64 + 85.0, 0.01), "{z:?}");
        assert!(xdata_has(e, "fire_rating") && xdata_has(e, "1-1/2 hr") && xdata_has(e, "derived"), "{:?}", e.common.xdata);
        // The swing door the plan drew there is gone, kept on the entrance as the design value.
        assert!(xdata_has(e, "design:landing_door"), "{:?}", e.common.xdata);
        let doors: Vec<_> =
            made(&s, "door", l).into_iter().filter(|(_, b, _, _)| b[1] > 150.0 && b[3] < 210.0 && b[0] > ox + 290.0 && b[2] < ox + 400.0).collect();
        assert!(doors.is_empty(), "{l}: {doors:?}");
    }
    assert_eq!(eq["doorsReplaced"], json!(3), "{eq}");
    // Four rails, each the hoistway's height: the pit floor (4'-8" under Level 1) to its ceiling
    // (13'-10" over Level 3); the car's blades 5'-2" apart.
    let rails = made(&s, "elevator-rail", "Level 1");
    assert_eq!(rails.len(), 4, "{eq}");
    let ceiling = (20.0 * 12.0) + 166.0;
    for (_, _, z, e) in &rails {
        assert!(near(z.0, -56.0, 0.01) && near(z.1, ceiling, 0.01), "{z:?}");
        assert!(xdata_has(e, "length"), "{:?}", e.common.xdata);
    }
    assert!(near(el["rail_length_ft"].as_f64().unwrap(), (56.0 + 240.0 + 166.0) / 12.0, 0.01), "{el}");
    let car: Vec<_> = rails.iter().filter(|r| xdata_has(&r.3, "\"value\":\"car\"")).collect();
    assert_eq!(car.len(), 2, "{eq}");
    let (a, b) = (car[0].1, car[1].1);
    let gap = if a[0] < b[0] { b[0] - a[2] } else { a[0] - b[2] };
    assert!(near(gap, 62.0, 0.01), "{gap}");
    // Inside the shaft.
    for (_, b, _, _) in &rails {
        assert!(b[0] >= 300.0 - 0.01 && b[2] <= 388.0 + 0.01 && b[1] >= 200.0 - 0.01 && b[3] <= 271.0 + 0.01, "{b:?}");
    }
    // The counterweight between its rails, at the top of its travel; the buffers on the pit
    // floor (two under the car, one under the counterweight); the ladder from the pit floor; the
    // hoist beam under the hoistway's ceiling.
    assert_eq!(made(&s, "elevator-counterweight", "Level 1").len(), 1, "{eq}");
    let bufs = made(&s, "elevator-buffer", "Level 1");
    assert_eq!(bufs.len(), 3, "{eq}");
    assert!(bufs.iter().all(|(_, _, z, _)| near(z.0, -56.0, 0.01)), "{bufs:?}");
    let ladder = made(&s, "pit-ladder", "Level 1");
    assert_eq!(ladder.len(), 1, "{eq}");
    assert!(near(ladder[0].2.0, -56.0, 0.01) && near(ladder[0].2.1, 48.0, 0.01), "{:?}", ladder[0].2);
    let beam = made(&s, "hoist-beam", "Level 1");
    assert_eq!(beam.len(), 1, "{eq}");
    assert!(beam[0].2.1 < ceiling && beam[0].2.1 > ceiling - 24.0, "{:?}", beam[0].2);
    // Every part answers to its hoistway.
    for p in ["elevator-rail", "elevator-sill", "pit-ladder", "hoist-beam"] {
        assert!(made_any(&s, p).iter().all(|x| xdata_has(&x.3, "hoistway:ELEV.")), "{p}");
    }
}

/// With no shop drawing and no landing door drawn, each landing still gets its entrance (on the
/// shaft's side facing the floor, the wall opened for it) and the rest of the hoistway, every
/// part marked inferred with its trade-practice basis.
#[test]
fn with_no_shop_drawing_the_hoistway_equipment_follows_trade_practice() {
    let mut s = building();
    let built = s.execute("model.build", &json!({})).expect("build");
    let eq = &built["hoistways"]["equipment"];
    let el = &eq["elevator"][0];
    assert_eq!(el["entrances"], json!(3), "{eq}");
    assert_eq!(el["entrance_sides"], json!(["south", "south", "south"]), "{eq}");
    assert!(eq["wallsOpened"].as_u64().unwrap() >= 3, "{eq}");
    assert_eq!(el["rails"], json!(4), "{eq}");
    for part in ["elevator-door-panel", "elevator-rail", "elevator-counterweight", "pit-ladder"] {
        let all = made_any(&s, part);
        assert!(!all.is_empty(), "{part}: {eq}");
        assert!(all.iter().all(|x| xdata_has(&x.3, "inferred") && xdata_has(&x.3, "trade practice")), "{part}: {:?}", all[0].3.common.xdata);
    }
    assert!(eq["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap_or("").contains("no landing door")), "{eq}");
}
