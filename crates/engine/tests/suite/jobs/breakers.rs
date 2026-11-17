//! Q6166 breakers: each panel-schedule row is a breaker inside its panel, with its trip, poles,
//! type, circuit, load and source row; typical room panels each take their schedule's set; spares
//! and spaces are counted; the BOM lists breakers by type, trip and poles per panel type and
//! level; plan circuits and schedule rows that don't meet are review items. Made-up buildings
//! only, in several schedule styles (a legend or none, a header count or none, a typical
//! schedule, circuits kept on the equipment record).

use cadaddy_engine::Session;
use cadaddy_engine::doc::Drawing;
use serde_json::{Value, json};

fn ckt(n: &str, desc: &str, amps: &str, poles: u32, codes: &[&str]) -> Value {
    json!({"number": n, "description": desc, "breaker": amps, "poles": poles, "protection": codes, "source": "X-2"})
}

fn device(id: &str, kind: &str, x: f64, circuit: &str) -> Value {
    json!({"id": id, "kind": kind, "level": "L1", "at_ft": [x, 10.0], "fields": {
        "type": {"value": "A", "source": "plan"},
        "symbol": {"value": format!("{:X}", 0x1F0 + (x * 10.0) as u64), "source": "plan"},
        "sheet": {"value": "X-101", "source": "plan"},
        "circuit": {"value": circuit, "source": "plan"}
    }})
}

/// A made-up building: panel LP1 (fed from MDP) with a legend and a header count, two typical
/// room panels U-101 and U-102 on a schedule `TYPICAL OF 3`, panel LP2 whose circuits are on
/// its equipment record only, and a schedule for a panel P9 the model doesn't have.
fn building() -> Session {
    building_routed(false)
}

/// [`building`], its circuits routed when `route`.
fn building_routed(route: bool) -> Session {
    built(spec(), route)
}

/// A session with `spec` stored and built.
fn built(spec: Value, route: bool) -> Session {
    let mut s = Session::empty();
    s.open_drawing(Drawing::new_imperial(), "Sample Floor Plan", None);
    s.execute("bspec.set", &json!({"replace": true, "spec": spec})).expect("spec");
    s.execute("model.build", &json!({"route": route})).expect("build");
    s
}

/// [`building`]'s spec.
fn spec() -> Value {
    json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "tags": [
            device("device:L1:1", "luminaire", 5.0, "LP1-1"),
            device("device:L1:2", "receptacle", 6.0, "LP1-2"),
            device("device:L1:3", "receptacle", 7.0, "LP1-2"),
            device("device:L1:4", "receptacle", 8.0, "LP1-9"),
            device("device:L1:5", "receptacle", 30.0, "U-1"),
            device("device:L1:6", "receptacle", 31.0, "U-2"),
            device("device:L1:7", "receptacle", 50.0, "U-1"),
            device("device:L1:8", "receptacle", 51.0, "U-13,15"),
            device("device:L1:9", "receptacle", 70.0, "U-1"),
            device("device:L1:10", "receptacle", 90.0, "LP2-1"),
            {"id": "circuit:L1:X-101:LP1-7", "kind": "circuit", "level": "L1", "at_ft": [2.0, 10.0], "fields": {
                "circuit": {"value": "LP1-7", "source": "plan"}, "panel": {"value": "LP1", "source": "plan"}
            }}
        ],
        "mep": {
            "equipment": [
                {"tag": "LP1", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2},
                {"tag": "U-101", "kind": "panel", "level": "L1", "min": [300, 110], "max": [314, 114], "height_ft": 2, "bottom_ft": 4,
                 "properties": {"PANEL": "U", "ROOM": "101"}},
                {"tag": "U-102", "kind": "panel", "level": "L1", "min": [500, 110], "max": [514, 114], "height_ft": 2, "bottom_ft": 4,
                 "properties": {"PANEL": "U", "ROOM": "102"}},
                {"tag": "LP2", "kind": "panel", "level": "L1", "min": [1000, 110], "max": [1020, 130], "height_ft": 3, "bottom_ft": 2,
                 "circuits": [
                     {"number": "1", "description": "OFFICE RCPT", "breaker": "20", "poles": 1, "source": "X-3"},
                     {"number": "3", "description": "WATER HEATER", "breaker": "30A", "poles": 2, "source": "X-3"},
                     {"number": "5", "description": "", "breaker": "", "poles": 1, "source": "X-3"}
                 ]},
                {"tag": "DPB-1", "kind": "damper_power_box", "level": "L1", "min": [700, 110], "max": [706, 114], "height_ft": 1, "bottom_ft": 9,
                 "properties": {"PANEL": "LP1", "CIRCUIT": "7"}},
                {"tag": "RTU-1", "kind": "rooftop_unit", "level": "L1", "min": [-300, 300], "max": [-200, 400], "height_ft": 4},
                {"tag": "MDP", "kind": "switchboard", "level": "L1", "min": [-200, 100], "max": [-150, 140], "height_ft": 7}
            ],
            "feeders": [{"tag": "F1", "from": "MDP", "to": "LP1", "sets": 1, "phases": 3, "size": "#1", "material": "cu", "neutrals": 1, "grounds": 1, "ground_size": "#6", "conduits": 1, "conduit_in": 1.5, "entry": "top"}],
            "panel_schedules": [
                {"panel": "LP1", "source": "X-2",
                 "header": {"aic rating": "10,000", "circuits": "12", "volts/phase": "208Y/120V, 3PH, 4W"},
                 "legend": {"GF": "GFCI BREAKER (PERSONNEL)", "ST": "REMOTE SHUNT TRIP", "LT": "HANDLE LOCK"},
                 "circuits": [
                     ckt("1", "LIGHTS", "20", 1, &["LT"]),
                     ckt("2", "BATH RCPT", "20", 1, &["GF"]),
                     ckt("3", "RTU-1 (HACR)", "40", 2, &[]),
                     ckt("4", "SPARE", "20", 1, &[]),
                     ckt("6", "SPACE", "", 1, &[]),
                     ckt("7", "COPIER", "20", 1, &["ST"]),
                     ckt("8", "SIGN", "20", 1, &[])
                 ]},
                {"panel": "U", "typical_of": 3, "source": "X-2",
                 "legend": {"AF": "ARC FAULT (COMBINATION)", "GF": "GROUND-FAULT, CLASS A"},
                 "circuits": [
                     ckt("1", "ROOM RCPT", "20", 1, &["AF"]),
                     ckt("2", "BATH RCPT", "20", 1, &["AF", "GF"]),
                     ckt("13", "ROOM HEAT PUMP", "20", 2, &[]),
                     ckt("4", "SPACE ONLY", "", 1, &[])
                 ]},
                {"panel": "MDP", "source": "X-2", "circuits": [
                    ckt("1", "PANELBOARD LP1", "100", 3, &[]), ckt("2", "PANELBOARD LP2", "100", 3, &[]), ckt("3", "SPACE", "", 3, &[])
                ]},
                {"panel": "P9", "source": "X-4", "circuits": [ckt("1", "PUMP", "15", 1, &[])]}
            ]
        }
    })
}

fn device_handles(s: &mut Session, circuit: &str) -> Vec<String> {
    let d = s.doc().expect("doc");
    d.model
        .iter()
        .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device"))
        .filter(|e| cadaddy_engine::doc::props::read(&e.common.xdata).get("circuit").map(|p| p.text()).as_deref() == Some(circuit))
        .map(|e| e.handle.hex())
        .collect()
}

fn panel_handle(s: &mut Session, tag: &str) -> String {
    let d = s.doc().expect("doc");
    d.model.iter().find(|e| cadaddy_engine::cmd::bimlook::made_tag(e, "tag") == Some(tag)).map(|e| e.handle.hex()).expect("panel")
}

/// The room each typical device stands in, as the fill would give it.
fn rooms(s: &mut Session) {
    let mut by_x: Vec<(f64, String)> = {
        let d = s.doc().expect("doc");
        d.model
            .iter()
            .filter(|e| cadaddy_engine::cmd::wallgen::made_as(e).as_deref() == Some("device"))
            .filter(|e| cadaddy_engine::doc::props::read(&e.common.xdata).get("panel").map(|p| p.text()).as_deref() == Some("U"))
            .map(|e| (cadaddy_engine::doc::entity_bounds(d, e, 0).min.x, e.handle.hex()))
            .collect()
    };
    by_x.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (x, h) in by_x {
        let room = if x < 40.0 * 12.0 {
            "101"
        } else if x < 60.0 * 12.0 {
            "102"
        } else {
            "103"
        };
        s.execute("bim.props.set", &json!({"handles": [h], "key": "room", "value": room})).expect("room");
    }
}

fn props_of(s: &mut Session, h: &str) -> Value {
    let v = s.execute("bim.props.get", &json!({"handles": [h]})).expect("props");
    v["elements"][0]["props"].clone()
}

fn breakers_of(s: &mut Session, panel: &str) -> Vec<Value> {
    let d = s.doc().expect("doc");
    let hs: Vec<String> = d
        .model
        .iter()
        .filter(|e| cadaddy_engine::cmd::bimlook::made_tag(e, "part") == Some("atom:breaker"))
        .filter(|e| cadaddy_engine::doc::props::read(&e.common.xdata).get("panel").map(|p| p.text()).as_deref() == Some(panel))
        .map(|e| e.handle.hex())
        .collect();
    hs.iter().map(|h| props_of(s, h)).collect()
}

fn val<'a>(p: &'a Value, k: &str) -> &'a Value {
    &p[k]["value"]
}

/// The project says what is in the panel: its breakers take that type, the print in their source.
#[test]
fn a_panels_breakers_as_built_outrank_its_printed_schedule() {
    let mut s = building();
    s.execute(
        "project.rules.set",
        &json!({"domain": "custom", "key": "breaker_protection.LP1", "value": "AF/GF", "tier": "field_verified", "source": "field report", "reason": "seen in the panel"}),
    )
    .unwrap();
    s.execute("bim.breakers", &json!({})).unwrap();
    let all = breakers_of(&mut s, "LP1");
    let room = all.iter().find(|b| val(b, "load") == "SIGN").unwrap_or_else(|| panic!("{all:#?}"));
    assert_eq!(val(room, "type"), "dual-function", "{room:#}");
    assert!(room["type"]["source"]["doc"].as_str().is_some_and(|d| d.contains("as built") && d.contains("prints none")), "{room:#}");
}

#[test]
fn each_schedule_row_is_a_breaker_inside_its_panel_with_what_the_row_says() {
    let mut s = building();
    let lp1 = breakers_of(&mut s, "LP1");
    // Seven rows: six breakers (one a spare), one space.
    assert_eq!(lp1.len(), 6, "{lp1:?}");
    let by_circuit = |c: &str| lp1.iter().find(|b| val(b, "circuit") == c).cloned().unwrap_or(Value::Null);
    let bath = by_circuit("LP1-2");
    assert_eq!(val(&bath, "type"), "GFCI", "{bath}");
    assert_eq!(val(&bath, "trip_a"), 20.0);
    assert_eq!(val(&bath, "poles"), 1);
    assert_eq!(val(&bath, "load"), "BATH RCPT");
    assert_eq!(val(&bath, "aic"), "10,000", "the panel header's rating: {bath}");
    assert_eq!(bath["type"]["source"]["kind"], "schedule");
    assert!(bath["type"]["source"]["doc"].as_str().is_some_and(|t| t.contains("GF: GFCI BREAKER (PERSONNEL)")), "{bath}");
    assert!(val(&bath, "source_row").as_str().is_some_and(|t| t.starts_with("X-2 panel LP1 row 2")), "{bath}");
    // A handle lock is no protection; a description's HACR and a legend's shunt trip are types.
    assert_eq!(val(&by_circuit("LP1-1"), "type"), "standard");
    let rtu = by_circuit("LP1-3,5");
    assert_eq!((val(&rtu, "type"), val(&rtu, "poles"), val(&rtu, "size")), (&json!("HACR"), &json!(2), &json!("40A 2P")), "{rtu}");
    assert_eq!(val(&by_circuit("LP1-7"), "type"), "shunt");
    assert_eq!(val(&by_circuit("LP1-4"), "spare"), "true");
    // The panel: its breakers among what it connects to, its spares, spaces and poles.
    let ph = panel_handle(&mut s, "LP1");
    let pp = props_of(&mut s, &ph);
    assert_eq!((val(&pp, "breakers"), val(&pp, "spares"), val(&pp, "spaces")), (&json!(5), &json!(1), &json!(1)), "{pp}");
    assert_eq!(val(&pp, "poles_used"), 7, "1+1+2+1+1+1: {pp}");
    assert_eq!(val(&pp, "poles_total"), 12, "the header's count: {pp}");
    let cn = val(&pp, "connects").as_str().unwrap_or_default().to_string();
    assert_eq!(lp1.iter().filter(|b| b["connects"]["value"].as_str().is_some_and(|c| c.contains(&ph))).count(), 6);
    assert!(cn.split(',').count() >= 6, "{cn}");
    // Gear whose `PANEL` is the panel feeding it (a damper's power box) holds no breakers; it is
    // a load on its circuit, linked to the breaker.
    assert!(breakers_of(&mut s, "DPB-1").is_empty());
    let dpb = panel_handle(&mut s, "DPB-1");
    let copier = by_circuit("LP1-7");
    assert!(val(&copier, "connects").as_str().is_some_and(|c| c.split(',').any(|h| h == dpb)), "{copier}");
    let b = val(&props_of(&mut s, &dpb), "breaker_handle").as_str().unwrap_or_default().to_string();
    assert_eq!(val(&props_of(&mut s, &b), "circuit"), "LP1-7");
    // A switchboard numbering its breakers (1, 2, 3 of three poles each), not their poles.
    let mh = panel_handle(&mut s, "MDP");
    let mp = props_of(&mut s, &mh);
    assert_eq!(
        (val(&mp, "breakers"), val(&mp, "spaces"), val(&mp, "poles_used"), val(&mp, "poles_total")),
        (&json!(2), &json!(3), &json!(6), &json!(9)),
        "{mp}"
    );
    assert!(breakers_of(&mut s, "MDP").iter().any(|b| val(b, "circuit") == "MDP-2" && val(b, "poles") == 3));
    // A panel whose circuits are on its equipment record: those rows; a blank row is a space.
    let lp2 = breakers_of(&mut s, "LP2");
    assert_eq!(lp2.len(), 2, "{lp2:?}");
    assert!(lp2.iter().any(|b| val(b, "size") == "30A 2P" && val(b, "type") == "standard" && val(b, "load") == "WATER HEATER"), "{lp2:?}");
    // Counted in the model's index.
    let n = s.execute("bim.count", &json!({"kind": "breakers", "group_by": "type"})).expect("count");
    assert_eq!(n["from"], "index");
    let typed: Vec<(String, u64)> = n["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| (r["type"].as_str().unwrap_or_default().to_string(), r["count"].as_u64().unwrap_or(0)))
        .collect();
    assert!(typed.contains(&("GFCI".into(), 1)) && typed.contains(&("shunt".into(), 1)), "{n}");
}

#[test]
fn typical_room_panels_each_take_the_schedules_breakers_and_their_rooms_devices() {
    let mut s = building();
    for tag in ["U-101", "U-102"] {
        let b = breakers_of(&mut s, tag);
        // Three breakers each; the 2-pole one takes 13 and 15; SPACE ONLY is a space.
        assert_eq!(b.len(), 3, "{tag}: {b:?}");
        assert!(b.iter().any(|x| val(x, "type") == "dual-function" && val(x, "circuit") == "U-2"), "{b:?}");
        assert!(b.iter().any(|x| val(x, "type") == "AFCI" && val(x, "room") == tag.trim_start_matches("U-")), "{b:?}");
        assert!(b.iter().any(|x| val(x, "circuit") == "U-13,15" && val(x, "poles") == 2), "{b:?}");
        let pp = {
            let h = panel_handle(&mut s, tag);
            props_of(&mut s, &h)
        };
        assert_eq!((val(&pp, "poles_used"), val(&pp, "spaces"), val(&pp, "poles_total")), (&json!(4), &json!(1), &json!(16)), "{pp}");
    }
    // The rooms known (the fill's), each device links to its room panel's breaker.
    rooms(&mut s);
    let r = s.execute("bim.breakers", &json!({})).expect("breakers");
    let u101 = breakers_of(&mut s, "U-101");
    let room_rcpt = u101.iter().find(|x| val(x, "circuit") == "U-1").cloned().unwrap_or_default();
    assert_eq!(val(&room_rcpt, "devices"), 1, "{room_rcpt}");
    for h in device_handles(&mut s, "U-1") {
        let p = props_of(&mut s, &h);
        let room = val(&p, "room").as_str().unwrap_or_default().to_string();
        let b = val(&p, "breaker_handle").as_str().map(str::to_string);
        if room == "103" {
            assert!(b.is_none(), "no panel U-103 in the model: {p}");
        } else {
            let bp = props_of(&mut s, b.as_deref().unwrap_or_default());
            assert_eq!(val(&bp, "panel"), format!("U-{room}").as_str(), "{bp}");
            assert_eq!(val(&bp, "circuit"), "U-1");
        }
    }
    // The 2-pole label `U-13,15` finds its breaker by its first number.
    let ptac = device_handles(&mut s, "U-13,15");
    assert_eq!(ptac.len(), 1);
    let p = props_of(&mut s, &ptac[0]);
    assert!(val(&p, "breaker_handle").is_string(), "{p}");
    // bim.chain from a device names its breaker.
    let chain = s.execute("bim.chain", &json!({"handle": ptac[0]})).expect("chain");
    assert_eq!(chain["breaker"]["poles"], 2, "{chain}");
    assert_eq!(chain["breaker"]["panel"], "U-102", "{chain}");
    // Typical of 3, two built; room 103's devices have no panel.
    let t = r["typical"].as_array().expect("typical").iter().find(|t| t["panel_type"] == "U").cloned().unwrap_or_default();
    assert_eq!((t["typical_of"].as_u64(), t["panels_built"].as_u64(), t["rooms_without_panel"].as_u64()), (Some(3), Some(2), Some(1)), "{r}");
    assert_eq!(t["rooms"], json!(["103"]));
}

#[test]
fn the_bom_lists_breakers_by_type_trip_and_poles_per_panel_type_and_level() {
    let mut s = building();
    let bom = s.execute("bim.bom", &json!({})).expect("bom");
    let lines: Vec<&Value> = bom["lines"].as_array().expect("lines").iter().filter(|l| l["category"] == "breakers").collect();
    let line = |item: &str, size: &str| lines.iter().find(|l| l["item"] == item && l["size"] == size).map(|l| l["net"].as_f64().unwrap_or(0.0));
    // The typical room panels' breakers: one set per built room panel.
    assert_eq!(line("Circuit breaker, AFCI, panel U", "20A 1P"), Some(2.0), "{lines:?}");
    assert_eq!(line("Circuit breaker, dual-function AFCI/GFCI, panel U", "20A 1P"), Some(2.0));
    assert_eq!(line("Circuit breaker, panel U", "20A 2P"), Some(2.0));
    // LP1: lights, the spare and the sign are standard 20 A single-pole breakers.
    assert_eq!(line("Circuit breaker, panel LP1", "20A 1P"), Some(3.0), "{lines:?}");
    assert_eq!(line("Circuit breaker, GFCI, panel LP1", "20A 1P"), Some(1.0));
    assert_eq!(line("Circuit breaker, HACR, panel LP1", "40A 2P"), Some(1.0));
    assert_eq!(line("Circuit breaker, shunt trip, panel LP1", "20A 1P"), Some(1.0));
    assert!(lines.iter().all(|l| l["level"] == "L1" && l["trade"] == "electrical" && l["unit"] == "each"), "{lines:?}");
    // The switchboard's feeder breakers: MDP is gear of the model too.
    assert_eq!(line("Circuit breaker, panel MDP", "100A 3P"), Some(2.0));
}

#[test]
fn plan_circuits_and_schedule_rows_that_dont_meet_are_review_items() {
    let mut s = building();
    let r = s.execute("bim.breakers", &json!({"rebuild": false})).expect("breakers");
    let m: Vec<(String, String, String)> = r["mismatches"]
        .as_array()
        .expect("mismatches")
        .iter()
        .map(|m| {
            (
                m["kind"].as_str().unwrap_or_default().into(),
                m["panel"].as_str().unwrap_or_default().into(),
                m["circuit"].as_str().unwrap_or_default().into(),
            )
        })
        .collect();
    // A device on LP1-9: no row 9.
    assert!(m.contains(&("plan_no_row".into(), "LP1".into(), "LP1-9".into())), "{m:?}");
    // The sign's row: nothing on the plans; the copier's row has a homerun tag; RTU-1's row
    // names equipment the model has; MDP's row feeds a panel; spares and spaces never count.
    assert!(m.contains(&("row_no_plan".into(), "LP1".into(), "LP1-8".into())), "{m:?}");
    for c in ["LP1-7", "LP1-3", "LP1-4", "LP1-6", "MDP-1", "MDP-2", "LP1-1", "LP1-2"] {
        assert!(!m.iter().any(|x| x.2 == c), "{c}: {m:?}");
    }
    // LP2's water heater row: nothing on the plans either.
    assert!(m.contains(&("row_no_plan".into(), "LP2".into(), "LP2-3".into())), "{m:?}");
    // A schedule with no panel in the model.
    assert!(m.iter().any(|x| x.0 == "no_panel" && x.1 == "P9"), "{m:?}");
    assert_eq!(r["schedules_without_panel"], json!(["P9"]));
    // In the review queue as conflicts; resolving one records the decision.
    let list = s.execute("review.list", &json!({"kind": "conflict", "limit": 50})).expect("list");
    let items = list["items"].as_array().expect("items");
    let plan = items.iter().find(|i| i["title"].as_str().is_some_and(|t| t.contains("LP1-9"))).cloned().expect("LP1-9 item");
    assert!(plan["title"].as_str().is_some_and(|t| t.contains("no breaker")), "{plan}");
    let next = s.execute("review.next", &json!({"id": plan["id"]})).expect("next");
    assert_eq!(next["item"]["detail"]["breakers"], "plan_no_row", "{next}");
    let done = s
        .execute("review.resolve", &json!({"id": plan["id"], "answer": "the plans are right", "citation": {"kind": "drawing", "document": "X-101"}}))
        .expect("resolve");
    assert_eq!(done["resolved"], plan["id"], "{done}");
}

/// Q6619: the plans and schedules that don't meet are objects the build can't complete; the
/// requirements pass raises each as an RFI on its objects, measured over the step's objects.
#[test]
fn plan_circuits_and_rows_that_dont_meet_are_rfis_the_build_raises() {
    let mut s = building();
    let r = s.execute("rfi.read", &json!({"apply": true})).expect("rfi.read");
    let check = |id: &str| r["requirements"]["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_default();
    let sched = check("E-CIRCUIT-SCHEDULED");
    assert_eq!(sched["ran"], true, "{sched}");
    assert!(sched["findings"].as_u64().unwrap() >= 1 && sched["objects"].as_u64().unwrap() > 0, "{sched}");
    assert!(check("E-BREAKER-LOAD")["findings"].as_u64().unwrap() >= 2, "{}", check("E-BREAKER-LOAD"));
    let panels = check("E-SCHEDULE-PANEL");
    assert_eq!(panels["findings"], 1, "{panels}");
    assert_eq!(panels["objects"].as_u64().unwrap(), panels["met_by_documents"].as_u64().unwrap() + 1, "the schedules, one with no panel: {panels}");
    assert_eq!(sched["objects"].as_u64().unwrap(), sched["met_by_documents"].as_u64().unwrap() + sched["missing"].as_u64().unwrap(), "{sched}");
    let list = s.execute("rfi.list", &json!({"kind": "requirement"})).expect("list");
    let items = list["items"].as_array().expect("items");
    let lp19 = items.iter().find(|i| i["about"] == "panel LP1 circuit LP1-9").cloned().expect("LP1-9");
    assert!(lp19["issue"].as_str().unwrap().contains("no breaker"), "{lp19}");
    assert_eq!(lp19["before"], "rough_in");
    assert_eq!(lp19["severity"], "high");
    let lp23 = items.iter().find(|i| i["about"] == "panel LP2 circuit LP2-3").cloned().expect("LP2-3");
    assert!(lp23["proposed"].as_str().unwrap().contains("spare"), "{lp23}");
    // Raised again, nothing doubles.
    s.execute("rfi.read", &json!({"apply": true})).expect("again");
    assert_eq!(s.execute("rfi.list", &json!({"kind": "requirement"})).unwrap()["total"], list["total"]);
}

#[test]
fn a_rebuild_replaces_the_breakers_and_keeps_the_count_index_true() {
    let mut s = building();
    let first = s.execute("bim.count", &json!({"kind": "breaker"})).expect("count")["count"].clone();
    s.execute("bim.breakers", &json!({})).expect("again");
    s.execute("bim.breakers", &json!({})).expect("again");
    let n = s.execute("bim.count", &json!({"kind": "breaker", "verify": true})).expect("count");
    assert_eq!(n["count"], first, "{n}");
    assert_eq!(n["verify"]["matches"], true, "{n}");
    // 6 in LP1, 3 in each room panel, 2 in LP2, 2 in MDP.
    assert_eq!(first, json!(16));
    // Each breaker's body is inside its panel's box.
    let d = s.doc().expect("doc");
    for e in d.model.iter().filter(|e| cadaddy_engine::cmd::bimlook::made_tag(e, "part") == Some("atom:breaker")) {
        let ps = cadaddy_engine::doc::props::read(&e.common.xdata);
        let panel = ps.get("panel").map(|p| p.text()).unwrap_or_default();
        let p = d.model.iter().find(|x| cadaddy_engine::cmd::bimlook::made_tag(x, "tag") == Some(panel.as_str())).expect("its panel");
        let (b, pb) = (cadaddy_engine::doc::entity_bounds(d, e, 0), cadaddy_engine::doc::entity_bounds(d, p, 0));
        assert!(
            b.min.x >= pb.min.x - 1e-6 && b.max.x <= pb.max.x + 1e-6 && b.min.y >= pb.min.y - 1e-6 && b.max.y <= pb.max.y + 1e-6,
            "{panel}: {b:?} in {pb:?}"
        );
    }
}

#[test]
fn a_breaker_corrected_on_its_schedule_row_is_built_as_installed_the_printed_one_kept() {
    // Q6216 with Q6176: the drawings give the unit 40 A; its approved submittal allows at most
    // 35 A, so the job corrected the schedule row (the printed breaker in `design_breaker`) and the
    // record says why. The breaker is built at 35 A, its design 40 A beside it with the rule.
    let mut s = building();
    let mut sp = s.execute("bspec.get", &json!({})).expect("spec")["spec"].clone();
    let rows = sp["mep"]["panel_schedules"][0]["circuits"].as_array_mut().expect("rows");
    let rtu = rows.iter_mut().find(|c| c["description"] == "RTU-1 (HACR)").expect("row");
    rtu["breaker"] = json!("35");
    rtu["design_breaker"] = json!("40");
    sp["mep"]["equipment_electrical"] = json!([{
        "tag": "RTU-1", "source_panel": "LP1", "drawing_ocpd": "40A/2P", "max_ocpd_a": 35.0, "source": "submittal Unit Data.pdf",
        "corrected_ocpd": "35A/2P", "correction_reason": "RTU-1: drawings 40A/2P, its submittal allows at most 35 A (submittal Unit Data.pdf)",
        "correction_rule": "NEC 440.22(C)"
    }]);
    s.execute("bspec.set", &json!({"replace": true, "spec": sp})).expect("spec");
    s.execute("model.build", &json!({"route": false})).expect("build");
    let lp1 = breakers_of(&mut s, "LP1");
    let rtu = lp1.iter().find(|b| val(b, "circuit") == "LP1-3,5").cloned().unwrap_or(Value::Null);
    assert_eq!((val(&rtu, "trip_a"), val(&rtu, "size")), (&json!(35.0), &json!("35A 2P")), "installed: {rtu}");
    assert_eq!((val(&rtu, "design:trip_a"), val(&rtu, "design:size")), (&json!("40"), &json!("40A 2P")), "design kept: {rtu}");
    assert!(val(&rtu, "correction:trip_a").as_str().is_some_and(|t| t.starts_with("NEC 440.22(C)") && t.contains("at most 35 A")), "{rtu}");
    // The other rows as printed.
    let lights = lp1.iter().find(|b| val(b, "circuit") == "LP1-1").cloned().unwrap_or(Value::Null);
    assert_eq!(val(&lights, "trip_a"), 20.0);
    assert!(lights.get("design:trip_a").is_none(), "{lights}");
    // A second build finds and corrects it the same way: the design is never overwritten.
    s.execute("model.build", &json!({"route": false})).expect("build");
    let rtu = breakers_of(&mut s, "LP1").into_iter().find(|b| val(b, "circuit") == "LP1-3,5").unwrap_or(Value::Null);
    assert_eq!(val(&rtu, "design:trip_a"), "40", "{rtu}");
}

/// The circuit, panel and links of an element, compactly: `key=value` for each.
fn links(s: &mut Session, h: &str) -> Value {
    let p = props_of(s, h);
    let keys = ["circuit", "panel", "fed_from", "fed_from_handle", "breaker_handle", "breaker", "circuit_description", "box", "connects", "fed_by"];
    Value::Object(keys.iter().map(|k| (k.to_string(), p[*k]["value"].clone())).collect())
}

fn breaker_circuit(s: &mut Session, h: &str) -> Value {
    let b = links(s, h)["breaker_handle"].as_str().unwrap_or_default().to_string();
    if b.is_empty() { Value::Null } else { val(&props_of(s, &b), "circuit").clone() }
}

/// Q6501: a device copied from another and given a new circuit and panel by property keeps none
/// of its source's derived links: its panel element, its breaker, its row and the feed walk all
/// follow the new values (LP2's row 1, where the source's links named LP1, whose row 1 is
/// lighting), at once and after a re-route; set back, the source's links come back.
#[test]
fn a_copied_device_given_a_new_circuit_and_panel_takes_its_new_panels_links() {
    let mut s = building_routed(true);
    s.execute("bim.props.fill", &json!({})).expect("fill");
    s.execute("bim.breakers", &json!({})).expect("breakers");
    let src = device_handles(&mut s, "LP1-2").into_iter().next().expect("a device on LP1-2");
    let (lp1, lp2) = (panel_handle(&mut s, "LP1"), panel_handle(&mut s, "LP2"));
    let before = links(&mut s, &src);
    assert_eq!(before["fed_from_handle"], json!(lp1), "the source's link: {before:#}");
    assert!(before["box"].is_string() && before["fed_by"].is_string(), "the source is routed: {before:#}");
    // A copy: none of its source's place (its box, what it connects to, what feeds it); its
    // circuit links its own, from its own circuit (the same panel and breaker here).
    let copy =
        s.execute("copy", &json!({"handles": [src], "delta": [0.0, 96.0]})).expect("copy")["handles"][0].as_str().expect("the copy").to_string();
    let c = links(&mut s, &copy);
    assert!(c["box"].is_null() && c["connects"].is_null() && c["fed_by"].is_null(), "a copy keeps its source's place: {c:#}");
    assert_eq!(c["fed_from_handle"], json!(lp1), "{c:#}");
    assert_eq!(breaker_circuit(&mut s, &copy), "LP1-2");
    // A new circuit and panel: every derived link from them, at once.
    s.execute("bim.props.set", &json!({"handles": [copy], "props": {"circuit": "LP2-1", "panel": "LP2"}})).expect("set");
    let c = links(&mut s, &copy);
    assert_eq!(c["fed_from_handle"], json!(lp2), "{c:#}");
    assert_eq!(c["fed_from"], "panel LP2, circuit LP2-1", "{c:#}");
    assert_eq!(c["circuit_description"], "OFFICE RCPT", "LP2's row 1, not LP1's row 2: {c:#}");
    assert_eq!(breaker_circuit(&mut s, &copy), "LP2-1", "{c:#}");
    // Routed again and the breakers built again: on LP2's circuit 1, reached through its raceway.
    s.execute("conduit.reroute", &json!({})).expect("reroute");
    s.execute("bim.breakers", &json!({})).expect("breakers");
    assert_eq!(breaker_circuit(&mut s, &copy), "LP2-1");
    let chain = s.execute("bim.chain", &json!({"handle": copy})).expect("chain");
    assert_eq!(chain["source"]["handle"], json!(lp2), "{chain:#}");
    let b = chain["breaker"]["handle"].as_str().unwrap_or_default().to_string();
    assert_eq!(val(&props_of(&mut s, &b), "circuit"), "LP2-1", "{chain:#}");
    // The source is as it was.
    assert_eq!(links(&mut s, &src)["fed_from_handle"], json!(lp1));
    assert_eq!(breaker_circuit(&mut s, &src), "LP1-2");
    // The copy is a person's (Q6620): recorded as an added item, its properties its own (no
    // override); set back, its links are LP1's again.
    let list = s.execute("override.list", &json!({})).expect("list");
    let mine: Vec<&str> =
        list["overrides"].as_array().into_iter().flatten().filter(|o| o["element"] == json!(copy)).filter_map(|o| o["kind"].as_str()).collect();
    assert_eq!(mine, ["add"], "{list:#}");
    s.execute("bim.props.set", &json!({"handles": [copy], "props": {"circuit": "LP1-2", "panel": "LP1"}})).expect("set back");
    s.execute("bim.breakers", &json!({})).expect("breakers");
    let c = links(&mut s, &copy);
    assert_eq!((&c["circuit"], &c["fed_from_handle"]), (&json!("LP1-2"), &json!(lp1)), "{c:#}");
    assert_eq!(breaker_circuit(&mut s, &copy), "LP1-2");
}

/// Q6501: a circuit set without its panel takes the panel its label names, and the links follow.
#[test]
fn a_circuit_set_alone_takes_the_panel_its_label_names() {
    let mut s = building();
    s.execute("bim.props.fill", &json!({})).expect("fill");
    let h = device_handles(&mut s, "LP1-9").into_iter().next().expect("a device on LP1-9");
    s.execute("bim.props.set", &json!({"handles": [h], "key": "circuit", "value": "LP2-3"})).expect("set");
    let c = links(&mut s, &h);
    assert_eq!(c["panel"], "LP2", "{c:#}");
    assert_eq!(c["fed_from_handle"], json!(panel_handle(&mut s, "LP2")), "{c:#}");
    assert_eq!(c["circuit_description"], "WATER HEATER", "{c:#}");
    assert_eq!(breaker_circuit(&mut s, &h), "LP2-3");
}

/// Q6501: a model saved with a panel link left from another panel (before links followed their
/// circuit) is linked by its own panel when the breakers are built: never to the other panel's
/// breaker of the same number.
#[test]
fn a_stale_panel_link_never_puts_a_device_on_another_panels_breaker() {
    let mut s = building();
    s.execute("bim.props.fill", &json!({})).expect("fill");
    let h = device_handles(&mut s, "LP2-1").into_iter().next().expect("a device on LP2-1");
    let lp1 = panel_handle(&mut s, "LP1");
    {
        let d = s.doc_mut().expect("doc");
        let eh = cadaddy_engine::doc::Handle::parse_hex(&h).expect("handle");
        d.modify_entity(eh, |e| {
            let mut ps = cadaddy_engine::doc::props::read(&e.common.xdata);
            ps.set("fed_from_handle", cadaddy_engine::doc::props::Prop::new(lp1.clone(), cadaddy_engine::doc::props::Source::computed()));
            e.common.xdata = cadaddy_engine::doc::props::write(&e.common.xdata, &ps).into();
        })
        .expect("stale link");
    }
    s.execute("bim.breakers", &json!({})).expect("breakers");
    assert_eq!(breaker_circuit(&mut s, &h), "LP2-1", "{:#}", links(&mut s, &h));
}

/// Q6319: a circuit label naming a panel no panel schedule, one-line or riser has (another
/// trade's mark printed beside a thermostat, read as `QX-1`) is never a panel: no panel schedule
/// lists it, its devices are fed from no panel (the label kept as printed, the design value
/// beside), and each such panel is one review item. A panel only the one-line names is still a
/// panel (its devices are on it, its missing schedule the review item it always was); equipment
/// whose tag reads like a panel's is not one.
#[test]
fn a_circuit_label_naming_no_panel_of_the_documents_is_for_review_never_a_panel() {
    let mut sp = spec();
    let tags = sp["tags"].as_array_mut().expect("tags");
    tags.push(device("device:L1:11", "thermostat", 110.0, "QX-1"));
    tags.push(device("device:L1:12", "thermostat", 111.0, "ZT-2"));
    tags.push(device("device:L1:13", "equipment_connection", 112.0, "ZT-2"));
    tags.push(device("device:L1:14", "receptacle", 113.0, "DPX-3"));
    tags.push(json!({"id": "circuit:L1:X-101:ZT-5", "kind": "circuit", "level": "L1", "at_ft": [114.0, 10.0], "fields": {
        "circuit": {"value": "ZT-5", "source": "plan"}, "panel": {"value": "ZT", "source": "plan"}
    }}));
    // A heat pump whose tag reads like a panel's (`HP-`): equipment, never a panel.
    sp["mep"]["equipment"]
        .as_array_mut()
        .expect("equipment")
        .push(json!({"tag": "HP-7", "kind": "heat_pump", "level": "L1", "min": [1200, 300], "max": [1236, 336], "height_ft": 3, "bottom_ft": 0}));
    // DPX: a panel the one-line feeds (no schedule printed for it).
    sp["mep"]["feeders"].as_array_mut().expect("feeders").push(json!({"tag": "F2", "from": "MDP", "to": "DPX", "sets": 1, "phases": 3, "size": "#4", "material": "cu", "neutrals": 1, "grounds": 1, "ground_size": "#8", "conduits": 1, "conduit_in": 1.25, "entry": "top"}));
    let mut s = built(sp, false);
    // Built: the label as printed, what feeds it corrected, the design value beside.
    let qx = device_handles(&mut s, "QX-1").into_iter().next().expect("the QX-1 device");
    let p = props_of(&mut s, &qx);
    assert_eq!(val(&p, "circuit"), "QX-1", "{p:#}");
    assert!(val(&p, "fed_from").as_str().is_some_and(|f| f.contains("no panel of the documents")), "{p:#}");
    assert_eq!(val(&p, "design:fed_from"), "panel QX, circuit QX-1", "{p:#}");
    assert!(val(&p, "correction:fed_from").as_str().is_some_and(|c| c.contains("one-line")), "{p:#}");
    let dpx = device_handles(&mut s, "DPX-3").into_iter().next().expect("the DPX-3 device");
    assert_eq!(val(&props_of(&mut s, &dpx), "fed_from"), "panel DPX, circuit DPX-3");

    // The breakers: one review item per panel only labels name, the circuit tag's too.
    let r = s.execute("bim.breakers", &json!({"limit": 100})).expect("breakers");
    assert_eq!(r["unknown_panels"], json!(["QX", "ZT"]), "{r:#}");
    let ms = r["mismatches"].as_array().expect("mismatches");
    let of = |panel: &str| ms.iter().filter(|m| m["panel"] == panel).cloned().collect::<Vec<_>>();
    let zt = of("ZT");
    assert_eq!(zt.len(), 1, "{zt:?}");
    assert_eq!(
        (zt[0]["kind"].clone(), zt[0]["devices"].clone(), zt[0]["circuit"].clone()),
        (json!("unknown_panel"), json!(2), json!("ZT-2, ZT-5")),
        "{zt:?}"
    );
    assert!(zt[0]["title"].as_str().is_some_and(|t| t.contains("no panel is made")), "{zt:?}");
    assert_eq!(of("QX").first().map(|m| m["kind"].clone()), Some(json!("unknown_panel")));
    // The one-line's panel: its schedule is what is missing, not the panel.
    assert!(of("DPX").iter().all(|m| m["kind"] == "no_schedule") && !of("DPX").is_empty(), "{:?}", of("DPX"));
    // Again: the same items, the design value never overwritten.
    let again = s.execute("bim.breakers", &json!({"limit": 100})).expect("breakers again");
    assert_eq!(again["unknown_panels"], json!(["QX", "ZT"]));
    assert_eq!(val(&props_of(&mut s, &qx), "design:fed_from"), "panel QX, circuit QX-1");

    // The panel schedule: no QX or ZT panel; their circuits under review.
    let sc = s.execute("bim.schedule", &json!({"kind": "panel"})).expect("schedule");
    let panels: Vec<&str> = sc["panels"].as_array().expect("panels").iter().filter_map(|p| p["panel"].as_str()).collect();
    assert!(!panels.contains(&"QX") && !panels.contains(&"ZT") && !panels.contains(&"HP-7"), "{panels:?}");
    assert!(panels.contains(&"LP1") && panels.contains(&"DPX"), "{panels:?}");
    assert!(sc["rows"].as_array().expect("rows").iter().all(|r| r["panel"] != "QX" && r["panel"] != "ZT"), "{:#}", sc["rows"]);
    let review: Vec<&str> = sc["review"].as_array().expect("review").iter().filter_map(|p| p["panel"].as_str()).collect();
    assert_eq!(review, ["QX", "ZT"], "{:#}", sc["review"]);
    assert!(sc["notes"].as_array().expect("notes").iter().any(|n| n.as_str().is_some_and(|n| n.contains("listed under review"))));

    // In the review queue as conflicts.
    let list = s.execute("review.list", &json!({"kind": "conflict", "limit": 50})).expect("list");
    let item =
        list["items"].as_array().expect("items").iter().find(|i| i["title"].as_str().is_some_and(|t| t.contains("QX-1"))).cloned().expect("QX item");
    let next = s.execute("review.next", &json!({"id": item["id"]})).expect("next");
    assert_eq!(next["item"]["detail"]["breakers"], "unknown_panel", "{next}");
}

/// Q6319: with no panel schedule, one-line, riser or gear in the documents, nothing says which
/// panels exist: the panel schedule groups the circuits by the panel their labels name, as before.
#[test]
fn with_no_panel_documented_the_panel_schedule_groups_by_the_labels() {
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "tags": [device("device:L1:1", "receptacle", 5.0, "PQ-1"), device("device:L1:2", "receptacle", 6.0, "PQ-1")]
    });
    let mut s = built(spec, false);
    let h = device_handles(&mut s, "PQ-1").into_iter().next().expect("a PQ-1 device");
    assert_eq!(val(&props_of(&mut s, &h), "fed_from"), "panel PQ, circuit PQ-1");
    let sc = s.execute("bim.schedule", &json!({"kind": "panel"})).expect("schedule");
    assert!(sc["panels"].as_array().expect("panels").iter().any(|p| p["panel"] == "PQ"), "{sc:#}");
    assert!(sc.get("review").is_none(), "{sc:#}");
}

/// Q6350: a breaker's type comes from its schedule row when the row's codes name its protection;
/// a row that names none is decided per circuit by what it serves, never one type for a whole
/// panel. A guest unit's 120 V single-pole circuit is AFCI (NEC 210.12), a GFCI load with no
/// receptacle to carry a GFCI device takes it at the breaker (dual-function in a unit), a
/// two-pole is standard; a schedule that types its other rows keeps its printed type as design.
#[test]
fn a_breaker_row_without_a_type_code_is_typed_by_what_its_circuit_serves() {
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "unit_instances": [{"number": "N1", "type": "A"}, {"number": "N2", "type": "B"}],
        "tags": [
            device("device:L1:1", "gfci_receptacle", 5.0, "H-3"),
            device("device:L1:2", "receptacle", 6.0, "H-1"),
        ],
        "mep": {
            "equipment": [
                {"tag": "H", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2},
                {"tag": "K-N1", "kind": "panel", "level": "L1", "min": [300, 110], "max": [314, 114], "height_ft": 2, "bottom_ft": 4,
                 "properties": {"PANEL": "K", "ROOM": "N1"}},
                {"tag": "K-N2", "kind": "panel", "level": "L1", "min": [500, 110], "max": [514, 114], "height_ft": 2, "bottom_ft": 4,
                 "properties": {"PANEL": "K", "ROOM": "N2"}},
                {"tag": "EWC-1", "kind": "water_cooler", "level": "L1", "min": [40, 110], "max": [42, 112], "height_ft": 3, "bottom_ft": 0,
                 "properties": {"PANEL": "H", "CIRCUIT": "5"}}
            ],
            "panel_schedules": [
                {"panel": "K", "typical_of": 2, "source": "X-2",
                 "header": {"volts/phase": "208Y/120V, 1PH, 3W"},
                 "legend": {"AF": "ARC FAULT (COMBINATION)", "GF": "GROUND-FAULT, CLASS A", "LT": "HANDLE LOCK"},
                 "circuits": [
                     ckt("1", "ROOM RCPT", "20", 1, &["AF"]),
                     ckt("2", "BATH RCPT", "20", 1, &["AF", "GF"]),
                     ckt("3", "DESK RCPT", "20", 1, &[]),
                     ckt("4", "DISHWASHER", "20", 1, &["LT"]),
                     ckt("5", "ROOM HEAT PUMP", "20", 2, &[]),
                     ckt("9", "WATER HEATER", "30", 1, &[])
                 ]},
                {"panel": "H", "source": "X-3",
                 "header": {"volts/phase": "208Y/120V, 3PH, 4W"},
                 "circuits": [
                     ckt("1", "CORRIDOR RCPT", "20", 1, &[]),
                     ckt("3", "VENDING RCPT", "20", 1, &[]),
                     ckt("5", "DRINKING FOUNTAIN EWC-1", "20", 1, &[])
                 ]}
            ]
        }
    });
    let mut s = built(spec, false);
    let by_row = |bs: &[Value], n: &str| bs.iter().find(|b| val(b, "circuit_number") == n).cloned().unwrap_or_else(|| panic!("row {n}: {bs:?}"));
    for unit in ["K-N1", "K-N2"] {
        let bs = breakers_of(&mut s, unit);
        let ty = |n: &str| val(&by_row(&bs, n), "type").as_str().unwrap_or_default().to_string();
        // The row's codes decide where they name protection.
        assert_eq!(ty("1"), "AFCI", "{unit}");
        assert_eq!(ty("2"), "dual-function", "{unit}");
        assert_eq!(val(&by_row(&bs, "1"), "type_basis"), "schedule");
        // A unit's single-pole 120 V 20 A circuit with no code: AFCI by NEC 210.12, the printed
        // standard kept as its design (the schedule types its other rows).
        let desk = by_row(&bs, "3");
        assert_eq!(val(&desk, "type"), "AFCI", "{desk}");
        assert_eq!(val(&desk, "type_basis"), "circuit");
        assert!(desk["type"]["source"].to_string().contains("210.12"), "{desk}");
        assert_eq!(val(&desk, "design:type"), "standard", "{desk}");
        assert_eq!(desk["design:type"]["source"]["kind"], "schedule", "{desk}");
        // A dishwasher with no receptacle on its circuit: its GFCI at the breaker too.
        assert_eq!(ty("4"), "dual-function", "{unit}");
        // Two-pole (208 V) and a 30 A circuit: no AFCI rule; standard, no correction.
        assert_eq!(ty("5"), "standard");
        assert_eq!(ty("9"), "standard");
        assert!(val(&by_row(&bs, "5"), "design:type").is_null());
    }
    // A house panel whose schedule types nothing: per circuit too, outside any unit.
    let bs = breakers_of(&mut s, "H");
    let ty = |n: &str| val(&by_row(&bs, n), "type").as_str().unwrap_or_default().to_string();
    assert_eq!(ty("1"), "standard", "no unit, no GFCI load");
    // A vending machine's GFCI receptacle carries its ground fault: the breaker is standard.
    assert_eq!(ty("3"), "standard");
    assert!(by_row(&bs, "3")["type_basis"]["note"].to_string().contains("receptacle"), "{bs:?}");
    // A drinking fountain wired straight to its circuit: GFCI at the breaker (NEC 422.5).
    assert_eq!(ty("5"), "GFCI");
    assert!(val(&by_row(&bs, "5"), "design:type").is_null(), "an untyped schedule printed no type to keep");
    // The report counts types by what they rest on.
    let r = s.execute("bim.breakers", &json!({"rebuild": false})).expect("report");
    let count = |ty: &str, basis: &str| {
        r["by_basis"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == ty && b["basis"] == basis)
            .map(|b| b["count"].as_u64().unwrap_or(0))
            .sum::<u64>()
    };
    assert_eq!(count("AFCI", "schedule"), 2, "{r}");
    assert_eq!(count("AFCI", "circuit"), 2, "{r}");
    assert_eq!(count("dual-function", "circuit"), 2, "{r}");
    assert_eq!(count("GFCI", "circuit"), 1, "{r}");
    assert_eq!(r["types_corrected"], 4, "{r}");
}

/// Q6591: a panel schedule's header goes on its panel: bus, main, volts and phase, enclosure,
/// AIC and mounting, and the schedule, each with the schedule as its source; a typical
/// schedule's on each room panel of its type; the gear submittal's catalog parts the job keeps
/// on the record are its product. Two header layouts; gear fed from a panel takes none of it.
#[test]
fn a_panel_schedules_header_goes_on_its_panels() {
    let mut sp = spec();
    let scheds = sp["mep"]["panel_schedules"].as_array_mut().expect("schedules");
    scheds[0]["header"] = json!({"bus amps": "225A", "main size / type": "MLO", "mounting": "SURFACE",
        "volts/phase": "208Y/120V, 3PH, 4W", "nema rating": "NEMA 1", "aic rating": "10,000", "ground bus": "YES"});
    scheds[1]["header"] = json!({"bus rating": "125 A", "main": "100A MCB", "mtg": "RECESSED", "voltage": "120/240V", "phase": "1"});
    let lp1 = sp["mep"]["equipment"].as_array_mut().expect("equipment").iter_mut().find(|e| e["tag"] == "LP1").expect("LP1");
    lp1["properties"] = json!({"CATALOG_NUMBER": "QX30ML225, enclosure BX36, trim TR36S"});
    lp1["sources"] = json!({"catalog_number": "panelboard submittal p.4"});
    let mut s = built(sp, false);
    // The job reads the gear submittals after the model is built: catalog parts its record takes
    // then reach its element through the fill.
    let mut now = s.execute("bspec.get", &json!({})).expect("spec")["spec"].clone();
    let u = now["mep"]["equipment"].as_array_mut().expect("equipment").iter_mut().find(|e| e["tag"] == "U-101").expect("U-101");
    u["properties"]["CATALOG_NUMBER"] = json!("LC24M125");
    s.execute("bspec.set", &json!({"replace": true, "spec": now})).expect("spec again");
    let fill = s.execute("bim.props.fill", &json!({})).expect("fill");
    assert!(fill["filled"]["equipment"]["bus_amps"].as_u64().unwrap_or(0) >= 3, "{fill}");

    let h = panel_handle(&mut s, "LP1");
    let p = props_of(&mut s, &h);
    let v = |p: &Value, k: &str| val(p, k).clone();
    assert_eq!((v(&p, "bus_amps"), p["bus_amps"]["unit"].clone()), (json!(225), json!("A")), "{p:#}");
    assert_eq!(
        (v(&p, "main"), v(&p, "mounting"), v(&p, "voltage"), v(&p, "phase")),
        (json!("MLO"), json!("surface"), json!("208Y/120V"), json!("3PH, 4W"))
    );
    assert_eq!((v(&p, "enclosure"), v(&p, "aic"), v(&p, "schedule")), (json!("NEMA 1"), json!("10,000"), json!("panel LP1 schedule (X-2)")));
    assert_eq!(
        (p["voltage"]["source"]["kind"].clone(), p["voltage"]["source"]["doc"].clone()),
        (json!("schedule"), json!("panel LP1 schedule (X-2)"))
    );
    assert_eq!(v(&p, "catalog_number"), json!("QX30ML225, enclosure BX36, trim TR36S"));
    assert_eq!(
        (p["catalog_number"]["source"]["kind"].clone(), p["catalog_number"]["source"]["doc"].clone()),
        (json!("submittal"), json!("panelboard submittal p.4"))
    );

    // The typical schedule's header on both room panels of its type, said typical.
    for tag in ["U-101", "U-102"] {
        let h = panel_handle(&mut s, tag);
        let p = props_of(&mut s, &h);
        assert_eq!((v(&p, "bus_amps"), v(&p, "main"), v(&p, "mounting")), (json!(125), json!("100A MCB"), json!("flush")), "{tag}: {p:#}");
        assert_eq!((v(&p, "voltage"), v(&p, "phase")), (json!("120/240V"), json!("1PH")));
        assert_eq!(v(&p, "schedule"), json!("panel U schedule (X-2), typical of 3"));
        assert_eq!(v(&p, "catalog_number"), if tag == "U-101" { json!("LC24M125") } else { Value::Null }, "{tag}: {p:#}");
        assert!(p["mounting"]["note"].as_str().is_some_and(|n| n.contains("RECESSED") && n.contains("every panel of its type")), "{p:#}");
    }
    // A damper's power box fed from LP1 and a rooftop unit: no panel header; a switchboard whose
    // schedule prints none: its schedule only.
    for tag in ["DPB-1", "RTU-1"] {
        let h = panel_handle(&mut s, tag);
        let p = props_of(&mut s, &h);
        assert!(p["bus_amps"].is_null() && p["schedule"].is_null() && p["voltage"].is_null(), "{tag}: {p:#}");
    }
    let h = panel_handle(&mut s, "MDP");
    let p = props_of(&mut s, &h);
    assert_eq!(v(&p, "schedule"), json!("panel MDP schedule (X-2)"), "{p:#}");
    assert!(p["bus_amps"].is_null(), "{p:#}");
    // A panel whose circuits its own record holds: that is its schedule.
    let h = panel_handle(&mut s, "LP2");
    assert_eq!(v(&props_of(&mut s, &h), "schedule"), json!("panel LP2 schedule (X-3)"));

    // Completeness counts them: every panel with a header has its fields.
    let c = s.execute("bim.completeness", &json!({"kind": "panel"})).expect("completeness");
    let f = &c["kinds"]["panel"]["fields"];
    assert_eq!((f["bus_amps"]["documented"].as_u64(), f["schedule"]["documented"].as_u64()), (Some(3), Some(4)), "{c:#}");

    // A person's value stays.
    let h = panel_handle(&mut s, "LP1");
    s.execute("bim.props.set", &json!({"handles": [h], "key": "mounting", "value": "flush"})).expect("set");
    s.execute("bim.props.fill", &json!({})).expect("fill again");
    assert_eq!(v(&props_of(&mut s, &h), "mounting"), json!("flush"));
}

/// Whether a circuit value is one label, a panel and its numbers only (`U-13,15`).
fn one_label(c: &str) -> bool {
    let Some((p, n)) = c.split_once('-') else { return false };
    !p.is_empty()
        && p.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
        && !n.is_empty()
        && n.split(',').all(|x| !x.is_empty() && x.chars().all(|ch| ch.is_ascii_digit()))
}

/// Q6733: equipment whose circuit is printed as a whole schedule cell, the typical panel's copy
/// with the numbers and the row's load and breaker (`U-101 13,15 (ROOM HEAT PUMP, 20 A 2 P)`),
/// takes the schedule's circuit on its panel's schedule name, the copy as its unit's own panel,
/// the breaker and poles of the row and the load as its `circuit_description`; the takeoff's
/// panels are the schedules', not one per copy. Made-up building: typical panel U copied as
/// U-101 and U-102.
#[test]
fn a_circuit_printed_as_a_whole_schedule_cell_is_the_schedules_circuit_on_its_panel() {
    let mut sp = spec();
    let tags = sp["tags"].as_array_mut().expect("tags");
    // A through-wall unit's connection tagged with the cell; a cell of bare numbers with the copy
    // printed as its panel; the same with the row's words after it and no brackets.
    let mut conn = device("device:L1:20", "equipment_connection", 35.0, "U-101 13,15 (ROOM HEAT PUMP, 20 A 2 P)");
    conn["fields"]["type"] = json!({"value": "J", "source": "plan"});
    tags.push(conn);
    let mut bare = device("device:L1:21", "equipment_connection", 55.0, "13,15");
    bare["fields"]["panel"] = json!({"value": "U-102", "source": "plan"});
    tags.push(bare);
    tags.push(device("device:L1:22", "equipment_connection", 56.0, "U-102-13,15 ROOM HEAT PUMP 20A 2P"));
    // A fan whose record holds the copy and the cell (the schedule's electrical columns).
    sp["mep"]["equipment"].as_array_mut().expect("equipment").push(json!({
        "tag": "EF-7", "kind": "exhaust_fan", "level": "L1", "min": [2400, 2400], "max": [2412, 2412], "height_ft": 1, "bottom_ft": 8,
        "properties": {"PANEL": "U-102", "CIRCUIT": "13,15 (ROOM HEAT PUMP, 20 A 2 P)"}
    }));
    // Routed: the connection built at the fan (it has none drawn) carries the schedule's circuit.
    let mut routed = built(sp.clone(), true);
    let conns: Vec<Value> = {
        let d = routed.doc().expect("doc");
        let hs: Vec<String> = d
            .model
            .iter()
            .filter(|e| {
                let ps = cadaddy_engine::doc::props::read(&e.common.xdata);
                ps.get("placed_by").is_some_and(|p| p.text() == "E-EQUIP-DISCONNECT") && ps.get("serves").is_some_and(|p| p.text() == "EF-7")
            })
            .map(|e| e.handle.hex())
            .collect();
        hs
    }
    .iter()
    .map(|h| props_of(&mut routed, h))
    .collect();
    assert_eq!(conns.len(), 1, "{conns:#?}");
    let c = &conns[0];
    assert_eq!((val(c, "circuit"), val(c, "panel"), val(c, "unit_panel")), (&json!("U-13,15"), &json!("U"), &json!("U-102")), "{c:#}");
    let mut s = built(sp, false);
    // As the job does after its build: the fill, then the breakers.
    s.execute("bim.props.fill", &json!({})).expect("fill");
    s.execute("bim.breakers", &json!({})).expect("breakers");
    let by_id = |s: &mut Session, id: &str| -> String {
        let d = s.doc().expect("doc");
        d.model
            .iter()
            .find(|e| cadaddy_engine::cmd::bimlook::made_tag(e, "devid") == Some(id))
            .map(|e| e.handle.hex())
            .unwrap_or_else(|| panic!("no element for {id}"))
    };
    let unit_tag = |id: &str| if id.ends_with(":20") { "U-101" } else { "U-102" };
    let u101 = panel_handle(&mut s, "U-101");
    let u102 = panel_handle(&mut s, "U-102");
    let cases = [("device:L1:20", u101.clone()), ("device:L1:21", u102.clone()), ("device:L1:22", u102.clone())];
    for (id, unit) in &cases {
        let h = by_id(&mut s, id);
        let p = props_of(&mut s, &h);
        let l = links(&mut s, &h);
        assert_eq!((val(&p, "circuit"), val(&p, "panel")), (&json!("U-13,15"), &json!("U")), "{id}: {p:#}");
        assert_eq!(l["fed_from_handle"], json!(unit), "{id}: the copy the cell names feeds it: {l:#} {p:#}");
        assert_eq!(l["circuit_description"], "ROOM HEAT PUMP", "{id}: {l:#}");
        assert_eq!((val(&p, "breaker"), val(&p, "poles")), (&json!("20"), &json!(2)), "{id}: {p:#}");
        // The copy's breaker: the schedule's circuit on the unit's own panel.
        let b = props_of(&mut s, l["breaker_handle"].as_str().unwrap_or_default());
        assert_eq!((val(&b, "panel"), val(&b, "circuit")), (&json!(unit_tag(id)), &json!("U-13,15")), "{id}: {b:#}");
        // The printed cell is kept beside it.
        assert!(p["circuit"]["note"].as_str().is_some_and(|n| n.contains("13,15")), "{id}: {p:#}");
    }
    let fan = panel_handle(&mut s, "EF-7");
    let p = props_of(&mut s, &fan);
    assert_eq!((val(&p, "circuit"), val(&p, "panel"), val(&p, "unit_panel")), (&json!("U-13,15"), &json!("U"), &json!("U-102")), "{p:#}");
    assert_eq!((val(&p, "breaker"), val(&p, "poles"), val(&p, "circuit_description")), (&json!("20"), &json!(2), &json!("ROOM HEAT PUMP")), "{p:#}");

    // The check: every device's and equipment's circuit is one label naming a panel schedule.
    let schedules = ["LP1", "U", "MDP", "P9", "LP2"];
    let d = s.doc().expect("doc");
    let mut bad = Vec::new();
    for e in d.model.iter() {
        let made = cadaddy_engine::cmd::wallgen::made_as(e);
        // Equipment fed by a branch circuit (gear's own circuit is its feeder).
        let gear = ["LP1", "LP2", "U-101", "U-102", "MDP"];
        let mep_equipment = made.as_deref() == Some("mep")
            && cadaddy_engine::cmd::bimlook::made_tag(e, "part").is_some_and(|p| p.starts_with("equipment"))
            && cadaddy_engine::cmd::bimlook::made_tag(e, "tag").is_some_and(|t| !gear.contains(&t));
        if made.as_deref() != Some("device") && !mep_equipment {
            continue;
        }
        let ps = cadaddy_engine::doc::props::read(&e.common.xdata);
        let Some(c) = ps.get("circuit").map(|p| p.text()).filter(|c| !c.is_empty()) else { continue };
        let panel = ps.get("panel").map(|p| p.text()).unwrap_or_default();
        if !one_label(&c) || !schedules.contains(&panel.as_str()) || !c.starts_with(&format!("{panel}-")) {
            bad.push(format!("{}: circuit {c:?} panel {panel:?}", e.handle.hex()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");

    // A person's own circuit on another panel: its panel's links, not the copy the cell named.
    let h = by_id(&mut s, "device:L1:20");
    s.execute("bim.props.set", &json!({"handles": [h], "key": "circuit", "value": "LP1-2"})).expect("set");
    let l = links(&mut s, &h);
    assert_eq!((l["circuit"].clone(), l["panel"].clone()), (json!("LP1-2"), json!("LP1")), "{l:#}");
    assert_eq!(l["fed_from_handle"], json!(panel_handle(&mut s, "LP1")), "{l:#}");
}

/// Q6750: a multi-pole breaker is numbered by its first pole whichever row printed its text: a
/// schedule kept with a three-pole row's middle number (`33` of `31,33,35`, as the plans name the
/// circuit) still builds a breaker whose `circuit_number` is 31, its circuit `LP3-31,33,35`.
#[test]
fn a_multi_pole_breakers_number_is_its_first_pole() {
    let spec = json!({
        "version": 1, "units_per_foot": 12,
        "levels": [{"name": "L1", "elevation_ft": 0, "height_ft": 12, "ceiling_ft": 9, "base": [0, 0]}],
        "tags": [device("device:L1:1", "receptacle", 5.0, "LP3-1"), device("device:L1:2", "motor", 9.0, "LP3-31,33,35")],
        "mep": {
            "equipment": [{"tag": "LP3", "kind": "panel", "level": "L1", "min": [-24, 110], "max": [-4, 130], "height_ft": 4, "bottom_ft": 2}],
            "panel_schedules": [{"panel": "LP3", "source": "X-2", "circuits": [
                ckt("1", "RCPT", "20", 1, &[]),
                ckt("33", "EXHAUST FAN", "15", 3, &[]),
                ckt("43", "LIGHTS", "20", 1, &[])
            ]}]
        }
    });
    let mut s = built(spec, false);
    let all = breakers_of(&mut s, "LP3");
    let fan = all.iter().find(|b| val(b, "load") == "EXHAUST FAN").unwrap_or_else(|| panic!("{all:#?}"));
    assert_eq!(val(fan, "circuit"), "LP3-31,33,35", "{fan:#}");
    assert_eq!(val(fan, "circuit_number"), "31", "{fan:#}");
    let one = all.iter().find(|b| val(b, "load") == "RCPT").unwrap_or_else(|| panic!("{all:#?}"));
    assert_eq!(val(one, "circuit_number"), "1", "{one:#}");
}
