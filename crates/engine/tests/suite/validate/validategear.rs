//! E-GEAR-SPACE, E-GEAR-FILL, E-GEAR-SIZE (Q6151) on a made-up one-storey job (E-GEAR-BATH, Q6277,
//! on a guest room's job at the end): an electrical
//! room (11) west of a storage room (12), a partition between them with a 3 ft door that swings
//! into 11. In 11: distribution panel DPA on the south wall (a supply duct drawn 7 ft over it),
//! and panel LPB on the partition beside the door. Panel LPC stands in 12 with 30 in in front of it.
//! DPA's feeder comes in as four parallel sets of 500 kcmil on main lugs that take two per phase,
//! through a gutter too small for them; six 2" conduits leave through its top, whose drawn
//! conduit area is 16 x 4 in. LPB's record says the submittal's box is 24 in wide; it is built 20.

use std::path::{Path, PathBuf};

use cadaddy_engine::Session;
use serde_json::{Value, json};

fn layer(s: &mut Session, name: &str) {
    if s.execute("layer.new", &json!({"name": name, "current": true})).is_err() {
        s.execute("layer.current", &json!({"name": name})).unwrap();
    }
}

fn rect(s: &mut Session, a: [f64; 2], b: [f64; 2]) {
    s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap();
}

fn text(s: &mut Session, p: [f64; 2], t: &str, h: f64) {
    s.execute("text", &json!({"at": p, "text": t, "height": h})).unwrap();
}

/// A door block: its leaf line and its swing arc from the hinge.
fn door(s: &mut Session, at: [f64; 2], rotation: f64) {
    if s.doc().unwrap().block("DOOR-36").is_none() {
        let before: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
        s.execute("line", &json!({"points": [[0.0, 0.0], [36.0, 0.0]]})).unwrap();
        s.execute("arc", &json!({"center": [0, 0], "radius": 36, "start": 0, "end": 90})).unwrap();
        let hs: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).filter(|h| !before.contains(h)).collect();
        s.execute("block", &json!({"name": "DOOR-36", "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
    }
    s.execute("insert", &json!({"name": "DOOR-36", "at": at, "rotation": rotation})).unwrap();
}

fn panel(tag: &str, min: [f64; 2], max: [f64; 2], bottom_ft: f64, box_prop: &str, extra: Value) -> Value {
    let mut p = json!({
        "tag": tag, "kind": "panel", "level": "L1", "min": min, "max": max, "bottom_ft": bottom_ft, "height_ft": 50.0 / 12.0,
        "properties": {"BOX": box_prop}, "sources": {"size": "Gear submittal p.4"}, "confidence": 0.9,
    });
    if let (Some(o), Some(x)) = (p.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            o.insert(k.clone(), v.clone());
        }
    }
    p
}

fn feeder(tag: &str, from: &str, to: &str, sets: u32, size: &str, conduits: u32, conduit_in: f64, entry: &str) -> Value {
    json!({
        "tag": tag, "from": from, "to": to, "sets": sets, "phases": 3, "size": size, "material": "cu", "neutrals": 1, "grounds": 1,
        "ground_size": "#4", "conduits": conduits, "conduit_in": conduit_in, "entry": entry, "from_entry": entry,
        "source": format!("FEEDER SCHEDULE on X-601 row {tag}"),
    })
}

fn spec() -> Value {
    let sheet = |n: &str, title: &str, rect: [f64; 4]| json!({"number": n, "title": title, "discipline": "E", "source": "model", "rect": rect});
    json!({
        "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0], "region": [-100, -100, 1300, 700]}],
        "layers": [
            {"layer": "A-WALL", "role": "wall", "wall_type": "Partition"},
            {"layer": "A-DOOR", "role": "door"},
            {"layer": "A-ROOM-TAG", "role": "room_tag"}
        ],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": [
            {"name": "Electrical", "number": "11", "level": "L1"},
            {"name": "Storage", "number": "12", "level": "L1"}
        ],
        "schedule": {"tags": [{"mark": "11", "at": [140.0, 50.0], "level": "L1", "swings_into": "11", "source": "X-11"}]},
        "mep": {
            "systems": [{"name": "SA", "layer": "M-DUCT", "kind": "duct", "size_in": [12, 8], "bottom_ft": 7}],
            "runs": [{"system": "SA", "level": "L1", "points": [[30.0, -20.0], [30.0, 100.0]], "size_in": [12, 8], "bottoms_ft": [7.0], "id": "D1"}],
            "equipment": [
                panel("DPA", [20.0, 6.0], [40.0, 12.0], 2.0, "50 H x 20 W x 6 D in", json!({
                    "properties": {"BOX": "50 H x 20 W x 6 D in", "TOP CONDUIT AREA": "16 W x 4 D in, 64 sq in; drawn: Gear submittal p.4"},
                    "terminations": [{"point": "main", "lugs": 2, "wires_per_lug": 1, "range": "3/0-500 kcmil", "material": "cu", "supplied": true, "bending_in": 16.0, "source": "Gear submittal p.4"}],
                    "enclosure": {"top_entry_in": [16.0, 4.0], "bottom_entry_in": [0.0, 0.0], "gutter_in": [4.0, 4.0]}
                })),
                panel("LPB", [144.0, 70.0], [150.0, 90.0], 2.0, "50 H x 24 W x 6 D in", json!({})),
                panel("LPC", [250.0, 6.0], [270.0, 12.0], 2.0, "50 H x 20 W x 6 D in", json!({}))
            ],
            "feeders": [
                feeder("F4", "SWB", "DPA", 4, "500 kcmil", 4, 3.0, "bottom"),
                feeder("F2", "DPA", "LPB", 1, "#2", 6, 2.0, "top")
            ],
            "panel_schedules": [
                {"panel": "DPA", "source": "X-601", "header": {"volts/phase": "208Y/120V, 3PH, 4W", "location": "ELEC 11"},
                 "circuits": [{"number": "1", "description": "PANEL LPB"}, {"number": "3", "description": "PANEL LPC"}]},
                {"panel": "LPB", "source": "X-601", "header": {"volts/phase": "208Y/120V, 3PH, 4W"}, "circuits": []},
                {"panel": "LPC", "source": "X-601", "header": {"volts/phase": "208Y/120V, 3PH, 4W"}, "circuits": []}
            ]
        },
        "rfis": [{"id": "RFI-C1", "kind": "conflict", "level": "L1", "at": [30.0, 9.0], "sheets": ["X-501", "X-601"],
                  "about": "DPA feeder", "issue": "the one-line gives DPA a 400 A feeder; its schedule says 225 A", "assumed": "the schedule", "status": "open"}],
        "sheets": [
            sheet("X-501", "ONE-LINE DIAGRAM", [400.0, 300.0, 700.0, 500.0]),
            sheet("X-601", "PANEL SCHEDULES", [800.0, 300.0, 1100.0, 500.0])
        ]
    })
}

fn job() -> Session {
    job_on(spec())
}

fn job_on(spec: Value) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    // The shell (inside 6..294 x 6..180) and the partition at x 150..156.
    rect(&mut s, [0.0, 0.0], [300.0, 186.0]);
    rect(&mut s, [6.0, 6.0], [294.0, 180.0]);
    s.execute("line", &json!({"points": [[150.0, 6.0], [150.0, 180.0]]})).unwrap();
    s.execute("line", &json!({"points": [[156.0, 6.0], [156.0, 180.0]]})).unwrap();
    // LPC's room is only 30 in deep in front of it: a wall at y 42.
    s.execute("line", &json!({"points": [[156.0, 42.0], [294.0, 42.0]]})).unwrap();
    s.execute("line", &json!({"points": [[156.0, 48.0], [294.0, 48.0]]})).unwrap();
    layer(&mut s, "A-DOOR");
    door(&mut s, [153.0, 32.0], 90.0);
    layer(&mut s, "A-ROOM-TAG");
    text(&mut s, [78.0, 150.0], "11", 6.0);
    text(&mut s, [225.0, 150.0], "12", 6.0);
    // The schedule and one-line sheets' words.
    layer(&mut s, "E-ANNO-TEXT");
    text(&mut s, [420.0, 480.0], "ONE-LINE DIAGRAM", 8.0);
    text(&mut s, [820.0, 480.0], "PANEL SCHEDULE DPA", 8.0);
    let r = s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    s.execute("model.build", &json!({})).unwrap();
    s
}

fn screen(s: &mut Session, rules: &[&str]) -> (Value, Vec<Value>) {
    let r = s.execute("validate.prescreen", &json!({"level": "L1", "all": true, "limit": 50, "rules": rules})).unwrap();
    let mut fs: Vec<Value> = r["findings"].as_array().cloned().unwrap_or_default();
    // The next page's cursor (`next: {cursor}`).
    let mut cursor = r["next"]["cursor"].clone();
    while let Some(c) = cursor.as_u64() {
        let more = s.execute("validate.prescreen", &json!({"level": "L1", "all": true, "limit": 50, "cursor": c, "rules": rules})).unwrap();
        fs.extend(more["findings"].as_array().cloned().unwrap_or_default());
        cursor = more["next"]["cursor"].clone();
    }
    (r, fs)
}

/// The finding of `rule` about gear `tag` whose check starts with `check`.
fn finding<'a>(fs: &'a [Value], rule: &str, tag: &str, check: &str) -> &'a Value {
    fs.iter()
        .find(|f| f["rule"] == rule && f["tag"] == tag && f["measured"]["check"].as_str().is_some_and(|c| c.starts_with(check)))
        .unwrap_or_else(|| panic!("no {rule} {check} finding for {tag}: {}", Value::Array(fs.to_vec())))
}

#[test]
fn the_gear_rules_are_built_in_and_run_by_the_prescreen() {
    let mut s = Session::new();
    for id in ["E-GEAR-SPACE", "E-GEAR-FILL", "E-GEAR-SIZE"] {
        let r = s.execute("validate.rules", &json!({"id": id})).unwrap();
        let rule = &r["rules"][0];
        assert_eq!(rule["id"], id, "{r}");
        assert_eq!(rule["trade"], "electrical", "{r}");
        assert!(rule["how"].as_array().is_some_and(|h| !h.is_empty()), "{r}");
    }
    let mut s = job();
    let (r, _) = screen(&mut s, &["E-GEAR-SPACE", "E-GEAR-FILL", "E-GEAR-SIZE"]);
    for id in ["E-GEAR-SPACE", "E-GEAR-FILL", "E-GEAR-SIZE"] {
        assert!(r["checked"][id].is_object(), "{id}: {r}");
    }
}

#[test]
fn working_space_clear_short_and_crossed_by_a_door() {
    let mut s = job();
    let (_, fs) = screen(&mut s, &["E-GEAR-SPACE"]);
    // DPA faces 14 ft of room: clear, its ceiling 9 ft; the duct drawn 7 ft over it, in its
    // dedicated space, the build offset past its side (its drawn route kept on the run).
    let dp1 = finding(&fs, "E-GEAR-SPACE", "DPA", "working space");
    assert_eq!(dp1["verdict"], "pass", "{dp1}");
    assert_eq!(dp1["measured"]["volts_to_ground"], json!(120.0), "{dp1}");
    assert_eq!(finding(&fs, "E-GEAR-SPACE", "DPA", "headroom")["verdict"], "pass");
    let ded = finding(&fs, "E-GEAR-SPACE", "DPA", "dedicated space");
    assert_eq!(ded["verdict"], "pass", "{ded}");
    let g = s.execute("bspec.get", &json!({})).unwrap();
    let d1 = &g["spec"]["mep"]["runs"][0];
    assert_eq!((d1["id"].clone(), d1["corrections"][0]["key"].clone()), (json!("D1"), json!("route")), "{d1}");
    // The duct put back where it is drawn (no build since): it fails.
    let mut sp = g["spec"].clone();
    sp["mep"]["runs"][0]["points"] = json!([[30.0, -20.0], [30.0, 100.0]]);
    sp["mep"]["runs"][0]["bottoms_ft"] = json!([7.0]);
    s.execute("bspec.set", &json!({"spec": sp, "replace": true})).unwrap();
    let (_, fs) = screen(&mut s, &["E-GEAR-SPACE"]);
    let ded = finding(&fs, "E-GEAR-SPACE", "DPA", "dedicated space");
    assert_eq!(ded["verdict"], "fail", "{ded}");
    assert_eq!(ded["measured"]["through"][0]["run"], "D1", "{ded}");
    // LPB: the door beside it swings into 11 across its working space.
    let p2 = finding(&fs, "E-GEAR-SPACE", "LPB", "working space");
    assert_eq!(p2["verdict"], "fail", "{p2}");
    let doors = p2["measured"]["doors"].as_array().unwrap();
    assert!(doors.iter().any(|d| d["verdict"] == "fail" && d["swings_into"] == "11"), "{p2}");
    // LPC: a wall 30 in in front of it (36 in needed at 120 V).
    let p3 = finding(&fs, "E-GEAR-SPACE", "LPC", "working space");
    assert_eq!(p3["verdict"], "fail", "{p3}");
    let clear = p3["measured"]["clear_in"].as_f64().unwrap();
    assert!((clear - 30.0).abs() < 1.0, "{p3}");
}

#[test]
fn too_many_conduits_an_overfull_gutter_and_a_lug_too_small_fail() {
    let mut s = job();
    let (_, fs) = screen(&mut s, &["E-GEAR-FILL"]);
    // Six 2" conduits on a 16 x 4 in top: they don't pack.
    let top = finding(&fs, "E-GEAR-FILL", "DPA", "raceways top");
    assert_eq!(top["verdict"], "fail", "{top}");
    assert_eq!(top["measured"]["raceways"], json!(6), "{top}");
    assert!(top["measured"]["plate_from"].as_str().unwrap().contains("drawn"), "{top}");
    // Twelve 500 kcmil phase conductors (and their neutrals and grounds) in a 4 x 4 gutter.
    let gutter = finding(&fs, "E-GEAR-FILL", "DPA", "gutter");
    assert_eq!(gutter["verdict"], "fail", "{gutter}");
    assert!(gutter["measured"]["conductor_sq_in"].as_f64().unwrap() > 6.4, "{gutter}");
    // Four parallel sets on main lugs that take two per phase.
    let lugs = finding(&fs, "E-GEAR-FILL", "DPA", "lugs F4");
    assert_eq!(lugs["verdict"], "fail", "{lugs}");
    assert!(lugs["issue"].as_str().unwrap().contains("parallel"), "{lugs}");
    // 16 in at the lugs bends one 500 kcmil per terminal entering the wall opposite (14 in needed).
    assert_eq!(finding(&fs, "E-GEAR-FILL", "DPA", "bending F4")["verdict"], "pass");
    // DPA's schedule names LPC, which no feeder record gives: its count is unsure, never a pass.
    let named = finding(&fs, "E-GEAR-FILL", "DPA", "feeders");
    assert_eq!(named["verdict"], "unsure", "{named}");
    // LPB gives no gutter or bending space: missing, unsure.
    assert_eq!(finding(&fs, "E-GEAR-FILL", "LPB", "gutter")["verdict"], "unsure");
    assert_eq!(finding(&fs, "E-GEAR-FILL", "LPB", "bending F2")["verdict"], "unsure");
    // The build's own conflict about DPA's feeder comes in as a conflict.
    assert!(fs.iter().any(|f| f["rule"] == "E-GEAR-FILL" && f["verdict"] == "conflict" && f["source"] == "build"), "{}", Value::Array(fs.clone()));
}

#[test]
fn a_wireway_built_over_a_can_takes_the_raceways_its_top_cant() {
    let with_wireway = |long_in: f64, deep_in: f64| {
        let mut sp = spec();
        sp["mep"]["equipment"].as_array_mut().unwrap().push(json!({
            "tag": "DPA-WIREWAY", "kind": "wireway", "level": "L1",
            "min": [30.0 - long_in / 2.0, 9.0 - deep_in / 2.0], "max": [30.0 + long_in / 2.0, 9.0 + deep_in / 2.0],
            "bottom_ft": 6.2, "height_ft": deep_in / 12.0, "confidence": 0.5,
            "sources": {"status": "proposed"}, "properties": {"ABOVE": "DPA"}
        }));
        job_on(sp)
    };
    // Six 2" conduits don't pack on the can's 16 x 4 top (the test above); 48 x 6 holds them.
    let mut s = with_wireway(48.0, 6.0);
    let (_, fs) = screen(&mut s, &["E-GEAR-FILL"]);
    let top = finding(&fs, "E-GEAR-FILL", "DPA", "raceways top");
    assert_eq!(top["verdict"], "pass", "{top}");
    assert_eq!(top["measured"]["wireway"], "DPA-WIREWAY", "{top}");
    assert_eq!(top["measured"]["wireway_proposed"], json!(true), "{top}");
    assert_eq!(top["measured"]["plate_sq_in"], json!(64.0), "the can's top stays beside it: {top}");
    // A wireway too small for them is no fix.
    let mut s = with_wireway(12.0, 2.0);
    let (_, fs) = screen(&mut s, &["E-GEAR-FILL"]);
    let top = finding(&fs, "E-GEAR-FILL", "DPA", "raceways top");
    assert_eq!(top["verdict"], "fail", "{top}");
    assert!(top["issue"].as_str().unwrap().contains("too small"), "{top}");
}

#[test]
fn a_built_door_says_which_way_it_swings_with_no_door_tag() {
    let mut sp = spec();
    sp["schedule"] = json!({"tags": []});
    let mut s = job_on(sp);
    let (_, fs) = screen(&mut s, &["E-GEAR-SPACE"]);
    let doors: Vec<&Value> = fs
        .iter()
        .filter(|f| f["rule"] == "E-GEAR-SPACE" && f["measured"]["check"] == "working space")
        .flat_map(|f| f["measured"]["doors"].as_array().into_iter().flatten())
        .collect();
    assert!(doors.iter().all(|d| d["verdict"] != "unsure"), "the build knows its swing: {doors:?}");
}

#[test]
fn an_enclosure_built_another_size_than_the_submittal_fails() {
    let mut s = job();
    let (_, fs) = screen(&mut s, &["E-GEAR-SIZE"]);
    let dp1 = finding(&fs, "E-GEAR-SIZE", "DPA", "enclosure size");
    assert_eq!(dp1["verdict"], "pass", "{dp1}");
    assert_eq!(dp1["measured"]["model_from"], "built", "{dp1}");
    let p2 = finding(&fs, "E-GEAR-SIZE", "LPB", "enclosure size");
    assert_eq!(p2["verdict"], "fail", "{p2}");
    assert!(p2["issue"].as_str().unwrap().contains("width"), "{p2}");
}

#[test]
fn gear_with_no_record_of_its_documents_is_never_a_pass() {
    let mut s = job();
    // Take away LPC's box record and every schedule: no size, no voltage.
    let mut sp: Value = serde_json::from_str(&s.execute("bspec.get", &json!({})).unwrap()["spec"].to_string()).unwrap();
    if let Some(eq) = sp["mep"]["equipment"].as_array_mut() {
        for e in eq.iter_mut().filter(|e| e["tag"] == "LPC") {
            e["properties"] = json!({});
            e["sources"] = json!({});
        }
    }
    sp["mep"]["panel_schedules"] = json!([]);
    s.execute("bspec.set", &json!({"spec": sp, "replace": true})).unwrap();
    let (_, fs) = screen(&mut s, &["E-GEAR-SIZE", "E-GEAR-SPACE", "E-GEAR-FILL"]);
    assert_eq!(finding(&fs, "E-GEAR-SIZE", "LPC", "enclosure size")["verdict"], "unsure");
    // No voltage: the depth it needs isn't known (and 2 ft is short of any).
    let ws = finding(&fs, "E-GEAR-SPACE", "LPC", "working space");
    assert_ne!(ws["verdict"], "pass", "{ws}");
    assert_eq!(finding(&fs, "E-GEAR-FILL", "LPC", "raceways")["verdict"], "unsure");
    // Nothing its record would decide passes; its dedicated space and headroom are measured on
    // the built model alone.
    let measured = |f: &Value| f["measured"]["check"] == "dedicated space" || f["measured"]["check"] == "headroom";
    assert!(fs.iter().all(|f| f["tag"] != "LPC" || f["verdict"] != "pass" || measured(f)), "{}", Value::Array(fs.clone()));
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cadaddy-vgear-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

#[test]
fn an_electrical_room_packet_carries_the_gear_the_riser_and_the_schedules() {
    let mut s = job();
    let out = dir("elec");
    s.execute("validate.packet", &json!({"area": "L1/11", "out_dir": out.to_string_lossy()})).unwrap();
    let o = read_json(&out.join("objects.json"));
    let gear = o["gear"]["gear"].as_array().unwrap_or_else(|| panic!("{}", o["gear"]));
    let tags: Vec<&str> = gear.iter().filter_map(|g| g["tag"].as_str()).collect();
    assert!(tags.contains(&"DPA") && tags.contains(&"LPB") && !tags.contains(&"LPC"), "{tags:?}");
    let dp1 = gear.iter().find(|g| g["tag"] == "DPA").unwrap();
    assert_eq!(dp1["feeders"].as_array().unwrap().len(), 2, "{dp1}");
    let m = read_json(&out.join("manifest.json"));
    let prints = m["prints"].as_array().unwrap();
    assert!(prints.iter().any(|c| c["kind"] == "gear_riser" && c["sheet"] == "X-501"), "{m}");
    assert!(prints.iter().any(|c| c["kind"] == "panel_schedule" && c["sheet"] == "X-601"), "{m}");
    let pre = o["prescreen"]["findings"].as_array().unwrap();
    assert!(pre.iter().any(|f| f["rule"] == "E-GEAR-SPACE"), "{}", o["prescreen"]);
    let rules = read_json(&out.join("rules.json"));
    let ids: Vec<&str> = rules["rules"].as_array().unwrap().iter().filter_map(|r| r["id"].as_str()).collect();
    for id in ["E-GEAR-SPACE", "E-GEAR-FILL", "E-GEAR-SIZE"] {
        assert!(ids.contains(&id), "{id}: {ids:?}");
    }
    let prompt = std::fs::read_to_string(out.join("prompt.md")).unwrap();
    assert!(prompt.contains("`gear`"), "{prompt}");
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn hostile_gear_records_do_not_panic() {
    let mut s = job();
    let mut sp: Value = serde_json::from_str(&s.execute("bspec.get", &json!({})).unwrap()["spec"].to_string()).unwrap();
    sp["mep"]["equipment"] = json!([
        {"tag": "X", "kind": "panel", "level": "L1", "min": [1e308, -1e308], "max": [-1e308, 1e308], "bottom_ft": 1e308, "height_ft": 1e308,
         "properties": {"BOX": "1e400 H x NaN W x -3 D in"}, "enclosure": {"top_entry_in": [1e308, 1e308], "bottom_entry_in": [-1, -1], "gutter_in": [1e-308, 1e308]},
         "terminations": [{"point": "main", "lugs": 4294967295u64, "wires_per_lug": 4294967295u64, "range": "999999 kcmil-1", "bending_in": 1e308}]},
        {"tag": "", "kind": "switchboard", "level": "nowhere", "min": [0, 0], "max": [0, 0], "bottom_ft": 0, "height_ft": 0}
    ]);
    sp["mep"]["feeders"] = json!([
        {"tag": "Z", "from": "X", "to": "X", "sets": 4294967295u64, "phases": 4294967295u64, "size": "1/0/0", "conduits": 4294967295u64, "conduit_in": 1e308, "entry": "sideways"}
    ]);
    s.execute("bspec.set", &json!({"spec": sp, "replace": true})).unwrap();
    let r = s.execute("validate.prescreen", &json!({"rules": ["E-GEAR-SPACE", "E-GEAR-FILL", "E-GEAR-SIZE"], "all": true}));
    assert!(r.is_ok(), "{r:?}");
}

/// The utility's pad-mounted transformer outside the building (Q6307): site gear on its pad,
/// which no wall hosts, isn't a floater for G-HOST; the same box without the site mark still is.
#[test]
fn site_gear_outside_the_building_is_not_a_wall_floater() {
    let host_fail = |site: bool| {
        let mut spec = spec();
        let mut x = json!({
            "tag": "UTIL-T1", "kind": "transformer", "level": "L1", "min": [450.0, 60.0], "max": [520.0, 124.0], "bottom_ft": 0.0, "height_ft": 5.0,
            "properties": {"MOUNTING": "pad-mounted on grade, outdoors"}, "sources": {"status": "proposed"}, "confidence": 0.5,
        });
        if site {
            x["sources"]["site"] = json!("outside the building");
        }
        spec["mep"]["equipment"].as_array_mut().unwrap().push(x);
        let mut s = job_on(spec);
        let (r, fs) = screen(&mut s, &["G-HOST"]);
        let fail = fs.iter().any(|f| f["rule"] == "G-HOST" && f["verdict"] == "fail" && f["kind"] == "transformer");
        (fail, r)
    };
    let (fail, r) = host_fail(true);
    assert!(!fail, "{r}");
    assert!(r.to_string().contains("site equipment on its pad outside the building"), "{r}");
    let (fail, r) = host_fail(false);
    assert!(fail, "a transformer with no site mark and no wall near still floats: {r}");
}

/// A plumbing fixture's tag where the architectural plan draws it (`drawn`), else at its tag.
fn fixture_tag(id: &str, fixture: &str, at_in: [f64; 2], drawn: bool) -> Value {
    json!({
        "id": format!("device:{id}"), "kind": "plumbing_fixture", "level": "L1", "at_ft": [at_in[0] / 12.0, at_in[1] / 12.0],
        "fields": {
            "fixture": {"value": fixture, "source": "schedule"},
            "position_provenance": {"value": if drawn { "drawn" } else { "inferred" }, "source": if drawn { "plan" } else { "rule" }}
        }
    })
}

/// E-GEAR-BATH (Q6277, NEC 240.24(E)) on a made-up storey: guest room 201 (inside 6..200 x
/// 6..180) with its bath 201B traced as a room of its own in its corner (inside 6..96 x 6..120:
/// a lavatory and a water closet drawn there), and storage room 12 east of a partition at x
/// 200..206, with a lavatory and a water closet of its own. Panel G-201A hangs on the bath face of
/// the bath's partition, G-201B on its bedroom face; P-12 faces the storage room's fixtures.
fn guest_job(drawn: bool) -> Session {
    let mut s = Session::new();
    layer(&mut s, "A-WALL");
    rect(&mut s, [0.0, 0.0], [300.0, 186.0]);
    rect(&mut s, [6.0, 6.0], [294.0, 180.0]);
    // The unit's demising partition, x 200..206.
    s.execute("line", &json!({"points": [[200.0, 6.0], [200.0, 180.0]]})).unwrap();
    s.execute("line", &json!({"points": [[206.0, 6.0], [206.0, 180.0]]})).unwrap();
    // The bath: its east partition (x 96..102) and its north wall (y 120..126).
    s.execute("pline", &json!({"vertices": [[96.0, 6.0], [96.0, 120.0], [6.0, 120.0]], "closed": false})).unwrap();
    s.execute("pline", &json!({"vertices": [[102.0, 6.0], [102.0, 126.0], [6.0, 126.0]], "closed": false})).unwrap();
    layer(&mut s, "A-ROOM-TAG");
    text(&mut s, [150.0, 150.0], "201", 6.0);
    text(&mut s, [50.0, 100.0], "201B", 6.0);
    text(&mut s, [250.0, 150.0], "12", 6.0);
    let room_panel = |tag: &str, min: [f64; 2], max: [f64; 2]| {
        json!({
            "tag": tag, "kind": "panel", "level": "L1", "min": min, "max": max, "bottom_ft": 4.5, "height_ft": 2.0,
            "properties": {"ROOM": "201"}, "sources": {"position": "typical-room plan lettering"}, "confidence": 0.9,
        })
    };
    let spec = json!({
        "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "base": [0, 0], "region": [-100, -100, 400, 300]}],
        "layers": [
            {"layer": "A-WALL", "role": "wall", "wall_type": "Partition"},
            {"layer": "A-ROOM-TAG", "role": "room_tag"}
        ],
        "wall_types": [{"name": "Partition", "thickness_in": 6}],
        "rooms": [
            {"name": "Guest Room", "number": "201", "level": "L1"},
            {"name": "Bath", "number": "201B", "level": "L1"},
            {"name": "Storage", "number": "12", "level": "L1"}
        ],
        "tags": [
            fixture_tag("P-1", "LAVATORY", [30.0, 100.0], drawn),
            fixture_tag("P-2", "WATER CLOSET", [24.0, 30.0], drawn),
            fixture_tag("P-3", "LAVATORY", [260.0, 100.0], drawn),
            fixture_tag("P-4", "WATER CLOSET", [260.0, 30.0], drawn)
        ],
        "mep": {
            "equipment": [
                room_panel("G-201A", [90.0, 50.0], [96.0, 64.0]),
                room_panel("G-201B", [102.0, 50.0], [108.0, 64.0]),
                json!({
                    "tag": "P-12", "kind": "panel", "level": "L1", "min": [206.0, 50.0], "max": [212.0, 64.0], "bottom_ft": 4.5,
                    "height_ft": 2.0, "properties": {"ROOM": "12"}, "sources": {}, "confidence": 0.9,
                })
            ],
            "panel_schedules": [
                {"panel": "G-201A", "source": "X-601", "header": {"volts/phase": "120/208V, 1PH, 3W"}, "circuits": []},
                {"panel": "G-201B", "source": "X-601", "header": {"volts/phase": "120/208V, 1PH, 3W"}, "circuits": []},
                {"panel": "P-12", "source": "X-601", "header": {"volts/phase": "120/208V, 1PH, 3W"}, "circuits": []}
            ]
        }
    });
    let r = s.execute("bspec.set", &json!({"spec": spec, "replace": true})).unwrap();
    assert!(r["errors"].as_array().is_none_or(|e| e.is_empty()), "{r}");
    s.execute("model.build", &json!({})).unwrap();
    s
}

#[test]
fn a_panel_facing_a_guest_bath_fails_nec_240_24_e() {
    let mut s = Session::new();
    let r = s.execute("validate.rules", &json!({"id": "E-GEAR-BATH"})).unwrap();
    assert_eq!(r["rules"][0]["id"], "E-GEAR-BATH", "{r}");
    let mut s = guest_job(true);
    let (r, fs) = screen(&mut s, &["E-GEAR-BATH"]);
    assert!(r["checked"]["E-GEAR-BATH"].is_object(), "{r}");
    // G-201A faces west into the bath: its lavatory and water closet drawn there.
    let a = finding(&fs, "E-GEAR-BATH", "G-201A", "bathroom");
    assert_eq!(a["verdict"], "fail", "{a}");
    assert_eq!(a["measured"]["faces"], "plan west (-x)", "{a}");
    assert_eq!(a["measured"]["bathroom"]["basin"]["fixture"], "device:P-1", "{a}");
    assert_eq!(a["measured"]["bathroom"]["with"]["fixture"], "device:P-2", "{a}");
    assert_eq!(a["measured"]["code"], "NEC 240.24(E)", "{a}");
    // G-201B, on the bedroom face of the same wall: the bath's fixtures are behind it.
    let b = finding(&fs, "E-GEAR-BATH", "G-201B", "bathroom");
    assert_eq!(b["verdict"], "pass", "{b}");
    assert_eq!(b["measured"]["faces"], "plan east (+x)", "{b}");
    // P-12 faces a lavatory and a water closet, in a storage room: not an occupancy the rule covers.
    assert!(!fs.iter().any(|f| f["rule"] == "E-GEAR-BATH" && f["tag"] == "P-12"), "{}", Value::Array(fs.clone()));
    // The same fixtures only at their tags (nothing drawn near them): unsure, never a pass.
    let mut s = guest_job(false);
    let (_, fs) = screen(&mut s, &["E-GEAR-BATH"]);
    assert_eq!(finding(&fs, "E-GEAR-BATH", "G-201A", "bathroom")["verdict"], "unsure");
    assert_eq!(finding(&fs, "E-GEAR-BATH", "G-201B", "bathroom")["verdict"], "pass");
}
